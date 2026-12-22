use super::*;
use crate::bluetooth::{Adapter, Backend, worker};
use std::{cell::Cell, fs, os::unix::fs::PermissionsExt};

struct Radio(Rc<Cell<bool>>);
impl Backend for Radio {
    async fn adapter(&mut self) -> Adapter {
        self.0
            .get()
            .then(|| "hci0".to_owned())
            .ok_or(Issue::Missing)
    }
    async fn scan(&self, _: &str, _: impl FnMut(ScanEvent)) -> Result<(), Issue> {
        panic!("recovery must not start discovery")
    }
}

async fn connected(changes: &Receiver<Snapshot>) -> Snapshot {
    loop {
        let s = changes.recv().await.unwrap();
        if s.active.as_ref().is_some_and(|a| a.connected) {
            return s;
        }
        assert_eq!(s.input, Snapshot::default().input);
    }
}

#[tokio::test(start_paused = true)]
async fn sleep_adapter_loss_and_host_resume_replace_one_stream_and_cancel_the_next() {
    let (state, old, changes) = connecting();
    let powered = Rc::new(Cell::new(true));
    let logs = RefCell::new(Vec::<Log>::new());
    let (senders, receivers) = async_channel::unbounded();
    let open = || {
        if let Some(last) = logs.borrow().last() {
            assert!(last.borrow().released && last.borrow().closed);
        }
        let (link, send, log) = script(Scenario::Stream);
        logs.borrow_mut().push(log);
        send.try_send(packet(PRO_UUID, "idle")).unwrap();
        send.try_send(packet(PRO_UUID, "button-A")).unwrap();
        senders.try_send(send).unwrap();
        link
    };
    let exercise = async {
        let initial = connected(&changes).await;
        assert!(initial.devices[0].saved);
        assert_eq!(initial.input.pressed, [Button::A]);
        let first = receivers.recv().await.unwrap();
        powered.set(false);
        // Controller sleeps without a final release. Silence must neutralize
        // both held input and power before the first adapter probe.
        let lost = changes.recv().await.unwrap();
        assert!(lost.active.is_none());
        assert_eq!(lost.input, Snapshot::default().input);
        assert!(changes.recv().await.unwrap().active.is_some());
        assert_eq!(
            changes.recv().await.unwrap().bluetooth,
            ns2pro_dbus::Availability::Unavailable
        );
        assert!(first.is_closed());
        assert_eq!(logs.borrow().len(), 1);
        powered.set(true);
        assert_eq!(connected(&changes).await.devices, initial.devices);
        let second = receivers.recv().await.unwrap();
        {
            let mut s = state.lock().unwrap();
            assert!(s.bluetooth_report(&old, Report::default(), true).is_err());
            assert_eq!(s.current.input, initial.input);
            s.prepare_for_sleep(true);
            assert_eq!(s.current.input, Snapshot::default().input);
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(second.is_closed());
        assert_eq!(logs.borrow().len(), 2);
        state.lock().unwrap().prepare_for_sleep(false);
        assert_eq!(connected(&changes).await.input, initial.input);
        drop(receivers.recv().await.unwrap());
        let lost = changes.recv().await.unwrap();
        assert_eq!(lost.input, Snapshot::default().input);
        // A fourth failure in a short time cannot refill the retry budget.
        assert!(state.lock().unwrap().current.active.is_none());
        state.lock().unwrap().reconnect(old.id).unwrap();
        connected(&changes).await;
        drop(receivers.recv().await.unwrap());
        assert!(changes.recv().await.unwrap().active.is_none());
        assert!(changes.recv().await.unwrap().active.is_some());
        state.lock().unwrap().disconnect().unwrap();
        tokio::time::sleep(Duration::from_secs(45)).await;
        assert_eq!(logs.borrow().len(), 4);
        let mut s = state.lock().unwrap();
        assert!(s.current.active.is_none());
        assert!(s.bluetooth.retry.is_none());
        assert!(s.bluetooth.issue().is_none());
        s.shutdown();
    };
    timeout(Duration::from_secs(150), async {
        tokio::join!(worker(&state, Radio(powered.clone()), open), exercise);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn restart_restores_only_last_stream_and_forget_preserves_the_other_device() {
    let dir = std::env::temp_dir().join(format!("ns2pro-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let (updates, _changes) = async_channel::bounded(32);
    let restore = || {
        let (ticks, _) = async_channel::bounded(1);
        let mut s = Playback::new(updates.clone(), ticks, false);
        s.restore_bluetooth(Some(dir.clone()));
        s
    };
    let (state, attempt, _changes) = connecting();
    let mut s = state.lock().unwrap();
    s.restore_bluetooth(Some(dir.clone()));
    s.bluetooth_report(&attempt, Report::default(), true)
        .unwrap();
    s.disconnect().unwrap();
    assert!(restore().current.active.is_none());
    s.start_discovery().unwrap();
    let token = s.bluetooth.scan.as_ref().unwrap().token;
    for byte in [7, 8] {
        s.discovery_event(
            token,
            ScanEvent::Advertisement([byte; 6], COMPANY, vec![1, 0, 3, 0x7e, 5, 0x69, 0x20]),
        );
    }
    assert_eq!(s.current.devices[0].id, attempt.id);
    let second = s.current.devices[1].id;
    s.connect(second).unwrap();
    s.connect(second).unwrap();
    let active = s.bluetooth.attempt.clone().unwrap();
    s.bluetooth_report(&active, Report::default(), true)
        .unwrap();
    assert!(matches!(s.forget(second), Err(ServiceError::Busy(_))));
    s.shutdown();
    drop(s);
    let file = dir.join("bluetooth");
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let mut restarted = restore();
    assert_eq!(restarted.current.devices.len(), 2);
    assert!(restarted.current.devices.iter().all(|d| d.saved));
    let last = restarted.current.devices[1].id;
    assert_eq!(
        restarted.current.active.as_ref().unwrap().device_id,
        Some(last)
    );
    assert_eq!(restarted.current.input, Snapshot::default().input);
    restarted.disconnect().unwrap();
    assert!(restore().current.active.is_none());
    // A failed atomic replacement must leave both saved entries visible.
    let backup = dir.join("backup");
    fs::rename(&file, &backup).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        restarted.forget(last),
        Err(ServiceError::Failed(_))
    ));
    assert_eq!(restarted.current.devices.len(), 2);
    fs::remove_dir(&file).unwrap();
    fs::rename(backup, &file).unwrap();
    restarted.forget(last).unwrap();
    assert!(restarted.reconnect(last).is_err());
    assert!(restarted.connect(last).is_err());
    let mut remaining = restore();
    assert_eq!(remaining.current.devices.len(), 1);
    assert_eq!(remaining.bluetooth.saved.records[0].address, [7; 6]);
    let id = remaining.current.devices[0].id;
    remaining.adapter_changed(Ok("hci0".into()));
    remaining.start_discovery().unwrap();
    remaining.stop_discovery().unwrap();
    remaining.start(Transport::Usb).unwrap();
    remaining.stop().unwrap();
    remaining.adapter_changed(Ok("hci0".into()));
    remaining.reconnect(id).unwrap();
    remaining.disconnect().unwrap();
    remaining.forget(id).unwrap();
    assert!(restore().current.devices.is_empty());
    fs::write(&file, "auto 07:07:07:07:07:07\ninvalid").unwrap();
    assert!(restore().current.devices.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(start_paused = true)]
async fn repeated_connect_timeouts_exhaust_backoff_and_leave_manual_reconnect() {
    let (state, first, changes) = connecting();
    let start = Instant::now();
    let opened = RefCell::new(Vec::new());
    let open = || {
        opened.borrow_mut().push(start.elapsed());
        if opened.borrow().len() == 1 {
            let (link, send, _) = script(Scenario::Stream);
            for name in ["idle", "button-A"] {
                send.try_send(packet(PRO_UUID, name)).unwrap();
            }
            // Close the input stream immediately after reaching readiness.
            link
        } else {
            script(Scenario::Timeout).0
        }
    };
    let exercise = async {
        tokio::time::sleep(Duration::from_secs(90)).await;
        // Each failed connection consumes ten seconds, plus 1, 3, 7 seconds
        // of backoff. No polling after that may reopen the controller.
        assert_eq!(*opened.borrow(), [0, 1, 14, 31].map(Duration::from_secs));
        let mut s = state.lock().unwrap();
        assert_eq!(s.bluetooth.issue(), Some(Issue::Connect));
        assert_eq!(s.current.input, Snapshot::default().input);
        assert!(s.current.active.is_none());
        assert!(s.bluetooth.saved.automatic.is_none());
        s.reconnect(first.id).unwrap();
        s.disconnect().unwrap();
        s.shutdown();
        drop(changes);
    };
    tokio::join!(
        worker(&state, Radio(Rc::new(Cell::new(true))), open),
        exercise
    );
}
