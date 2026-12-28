use super::*;
use crate::gamepad::NativeInput;
use async_channel::{Receiver, Sender};
use ns2pro_dbus::Snapshot;

const PRO: [u8; 7] = [1, 0, 3, 0x7e, 5, 0x69, 0x20];

fn found(n: u8) -> Event {
    Event::Advertisement([n; 6], COMPANY, PRO.to_vec())
}

fn service() -> (Mutex<Playback>, Receiver<Snapshot>) {
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, _) = async_channel::bounded(1);

    (
        Mutex::new(Playback::new(updates, ticks, crate::Mode::Live)),
        changes,
    )
}

#[test]
fn saturated_writer_keeps_latest_selection_and_finishes_forget_after_caller_leaves() {
    use std::sync::mpsc;

    let (state, _changes) = service();
    let state = Arc::new(state);
    let (started, writes) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let limit = Duration::from_secs(5);

    let writer = saved::start_writer(&state, move |snapshot| {
        started
            .send((snapshot.automatic, snapshot.records.len()))
            .unwrap();
        if snapshot.automatic == Some(1) {
            gate.recv_timeout(limit).unwrap();
        }
        Ok(())
    })
    .unwrap();

    let select = |byte: u8| {
        state.lock().unwrap().bluetooth.remember(Candidate {
            id: u64::from(byte),
            address: [byte; 6],
        });
    };

    select(1);
    assert_eq!(writes.recv_timeout(limit).unwrap(), (Some(1), 1));
    for byte in 2..=8 {
        select(byte);
    }

    {
        let mut s = state.lock().unwrap();
        s.show_saved();
        drop(s.forget(8).unwrap());
        assert!(matches!(s.forget(1), Err(ServiceError::Busy(_))));
        s.shutdown();
    }

    release.send(()).unwrap();
    assert_eq!(writes.recv_timeout(limit).unwrap(), (Some(8), 8));
    assert_eq!(writes.recv_timeout(limit).unwrap(), (None, 7));
    assert_eq!(
        writes.recv_timeout(limit),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    writer.join().unwrap();

    let s = state.lock().unwrap();
    assert!(s.bluetooth.saved.automatic.is_none());
    assert!(s.current.devices.iter().all(|device| device.id != 8));
}

#[test]
fn identify_only_nintendo_pro_advertisements() {
    assert!(pro_controller(COMPANY, &PRO));
    assert!(!pro_controller(0x057e, &PRO));

    for len in 0..7 {
        assert!(!pro_controller(COMPANY, &PRO[..len]));
    }

    for product in [0x2009u16, 0x2066, 0x2067, 0x2068, 0x6920] {
        let mut data = PRO;
        data[5..].copy_from_slice(&product.to_le_bytes());
        assert!(!pro_controller(COMPANY, &data));
    }

    let mut other_vendor = PRO;
    other_vendor[3] = 0;
    assert!(!pro_controller(COMPANY, &other_vendor));
}

#[test]
fn cancellation_removal_and_new_scans_retire_handles_and_callbacks() {
    let (state, _changes) = service();
    let mut s = state.lock().unwrap();
    s.adapter_changed(Ok("hci0".into()));

    s.start_discovery().unwrap();
    let first = s.bluetooth.scan.as_ref().unwrap().token;
    assert!(matches!(s.start_discovery(), Err(ServiceError::Busy(_))));
    assert!(matches!(
        s.start(Transport::Usb),
        Err(ServiceError::Busy(_))
    ));

    s.discovery_event(first, found(1));
    let id = s.current.devices[0].id;
    s.discovery_event(first, Event::Removed([1; 6]));
    assert!(s.current.devices.is_empty());
    assert!(matches!(s.connect(id), Err(ServiceError::UnknownDevice(_))));
    assert!(s.current.discovering);

    s.discovery_event(first, found(1));
    assert_ne!(s.current.devices[0].id, id);
    s.stop_discovery().unwrap();
    assert!(s.current.devices.is_empty());

    s.start_discovery().unwrap();
    s.discovery_event(first, found(1));
    assert!(s.current.devices.is_empty());

    s.shutdown();
    assert!(!s.current.discovering);
}

#[test]
fn adapter_recovery_and_selection_preserve_usb_and_replay() {
    let (state, _changes) = service();
    let mut s = state.lock().unwrap();

    for issue in [
        Issue::Missing,
        Issue::Disabled,
        Issue::Unavailable,
        Issue::Denied,
    ] {
        s.adapter_changed(Err(issue));
        assert_eq!(s.bluetooth.issue(), Some(issue));
        if issue == Issue::Denied {
            assert!(matches!(
                s.start_discovery(),
                Err(ServiceError::PermissionDenied(_))
            ));
        } else {
            assert!(matches!(
                s.start_discovery(),
                Err(ServiceError::Unavailable(_))
            ));
        }
    }

    s.adapter_changed(Ok("hci0".into()));
    s.start_discovery().unwrap();
    let token = s.bluetooth.scan.as_ref().unwrap().token;
    s.discovery_event(token, found(5));
    let id = s.current.devices[0].id;

    let wired = Device {
        id: 1,
        label: "USB".into(),
        transport: Transport::Usb,
        saved: false,
    };
    s.usb_devices(vec![wired.clone()], Some(1));
    assert!(s.current.discovering && s.current.active.is_none());

    s.connect(id).unwrap();
    assert_eq!(s.current.devices.len(), 2);
    s.usb_devices(vec![wired.clone()], None);
    assert_eq!(s.current.devices[1].id, id);

    s.adapter_changed(Err(Issue::Disabled));
    assert_eq!(s.current.devices, [wired]);
    s.connect(1).unwrap();
    assert!(matches!(s.start_discovery(), Err(ServiceError::Busy(_))));
    s.disconnect().unwrap();

    s.start(Transport::Bluetooth).unwrap();
    let replay = s.current.clone();
    s.adapter_changed(Ok("hci1".into()));
    assert_eq!(s.current, replay);
    assert!(matches!(s.start_discovery(), Err(ServiceError::Busy(_))));
}

// Exercise the same cancellation and timer loop as the system BlueR worker.
struct Script {
    events: Receiver<Result<Event, Issue>>,
    lifecycle: Sender<&'static str>,
}

struct Lease(Sender<&'static str>);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.try_send("stopped").unwrap();
    }
}

impl Backend for Script {
    async fn adapter(&mut self) -> Adapter {
        Ok("hci0".into())
    }

    async fn scan(&self, name: &str, mut emit: impl FnMut(Event)) -> Result<(), Issue> {
        assert_eq!(name, "hci0");
        let _lease = Lease(self.lifecycle.clone());
        self.lifecycle.try_send("started").unwrap();

        loop {
            emit(self.events.recv().await.unwrap()?);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn scripted_scan_selects_one_private_address_and_stops_on_every_exit() {
    let (state, changes) = service();
    let (send, events) = async_channel::unbounded();
    let (lifecycle, log) = async_channel::unbounded();

    let exercise = async {
        assert_eq!(changes.recv().await.unwrap().bluetooth, Availability::Ready);
        assert!(log.is_empty());

        state.lock().unwrap().start_discovery().unwrap();
        assert!(changes.recv().await.unwrap().discovering);
        assert_eq!(log.recv().await.unwrap(), "started");

        send.try_send(Ok(Event::Advertisement([1; 6], 0, PRO.to_vec())))
            .unwrap();
        send.try_send(Ok(found(0xab))).unwrap();
        send.try_send(Ok(found(0xab))).unwrap();
        send.try_send(Ok(found(0xcd))).unwrap();

        let first = changes.recv().await.unwrap();
        let both = changes.recv().await.unwrap();
        assert_eq!(first.devices.len(), 1);
        assert_eq!(both.devices.len(), 2);
        assert_eq!(first.devices[0], both.devices[0]);
        assert_eq!(both.devices[1].label, "Nintendo Switch 2 Pro Controller 2");

        let id = both.devices[1].id;
        state.lock().unwrap().connect(id).unwrap();
        let selected = changes.recv().await.unwrap();
        assert!(!selected.discovering);
        assert!(selected.active.is_none());
        assert_eq!(selected.devices, [both.devices[1].clone()]);
        assert_eq!(
            state.lock().unwrap().bluetooth.candidates[0].address,
            [0xcd; 6]
        );
        assert_eq!(log.recv().await.unwrap(), "stopped");

        state.lock().unwrap().start_discovery().unwrap();
        assert!(changes.recv().await.unwrap().devices.is_empty());
        assert_eq!(log.recv().await.unwrap(), "started");
        state.lock().unwrap().stop_discovery().unwrap();
        assert!(!changes.recv().await.unwrap().discovering);
        assert_eq!(log.recv().await.unwrap(), "stopped");

        state.lock().unwrap().start_discovery().unwrap();
        assert!(changes.recv().await.unwrap().discovering);
        assert_eq!(log.recv().await.unwrap(), "started");
        tokio::time::advance(SCAN_TIME - Duration::from_millis(1)).await;
        assert!(state.lock().unwrap().current.discovering);
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!changes.recv().await.unwrap().discovering);
        assert_eq!(log.recv().await.unwrap(), "stopped");

        state.lock().unwrap().start_discovery().unwrap();
        assert!(changes.recv().await.unwrap().discovering);
        assert_eq!(log.recv().await.unwrap(), "started");
        send.try_send(Err(Issue::Denied)).unwrap();
        let denied = changes.recv().await.unwrap();
        assert!(!denied.discovering);
        assert_eq!(denied.bluetooth, Availability::PermissionDenied);
        assert_eq!(log.recv().await.unwrap(), "stopped");

        assert_eq!(changes.recv().await.unwrap().bluetooth, Availability::Ready);
        state.lock().unwrap().start_discovery().unwrap();
        assert_eq!(log.recv().await.unwrap(), "started");
        state.lock().unwrap().shutdown();
        assert_eq!(log.recv().await.unwrap(), "stopped");
    };

    timeout(Duration::from_secs(60), async {
        tokio::join!(run(&state, Script { events, lifecycle }), exercise);
    })
    .await
    .unwrap();
}

#[test]
fn valid_usb_during_discovery_stops_scan_and_ignores_late_advertisements() {
    let (state, _changes) = service();
    let mut s = state.lock().unwrap();
    s.adapter_changed(Ok("hci0".into()));
    s.start_discovery().unwrap();
    let token = s.bluetooth.scan.as_ref().unwrap().token;
    s.discovery_event(token, found(1));

    let wired = Device {
        id: 1,
        label: "USB".into(),
        transport: Transport::Usb,
        saved: false,
    };
    s.usb_devices(vec![wired.clone()], Some(1));
    let (_, session) = s.usb_request().unwrap();
    assert!(s.current.discovering);

    s.usb_report(
        &session,
        ns2pro_core::Report::default(),
        NativeInput::Usable,
    )
    .unwrap();
    s.discovery_event(token, found(2));
    assert!(!s.current.discovering);
    assert_eq!(s.current.devices, [wired]);
    assert_eq!(s.current.active.as_ref().unwrap().transport, Transport::Usb);

    s.usb_failed(&session, crate::usb::Error::Removed);
    assert!(s.current.active.is_none());
    assert!(s.bluetooth.retry.is_none());
}
