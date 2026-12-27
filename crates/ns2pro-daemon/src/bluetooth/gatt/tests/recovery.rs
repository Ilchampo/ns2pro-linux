use super::*;
use crate::{
    Service,
    bluetooth::{Adapter, Backend, saved, worker},
};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, MutexGuard},
    thread::JoinHandle,
};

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
            assert!(
                s.bluetooth_report(&old, Report::default(), NativeInput::Usable)
                    .is_err()
            );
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

fn state_directory(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ns2pro-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}

fn restore(dir: &Path) -> (Playback, Receiver<Snapshot>) {
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, _) = async_channel::bounded(1);
    let mut s = Playback::new(updates, ticks, crate::Mode::Live);
    s.restore_bluetooth(Some(dir.to_owned()));
    (s, changes)
}

fn restored_snapshot(dir: &Path) -> Snapshot {
    let (restarted, _changes) = restore(dir);
    restarted.current
}

struct Daemon {
    service: Service,
    writer: JoinHandle<()>,
    _changes: Receiver<Snapshot>,
}

impl Daemon {
    fn new(playback: Playback, changes: Receiver<Snapshot>) -> Self {
        let state = Arc::new(Mutex::new(playback));
        let writer = saved::start(&state)
            .unwrap()
            .expect("usable state directory");

        Self {
            service: Service(state),
            writer,
            _changes: changes,
        }
    }

    fn connecting(dir: &Path) -> (Self, Attempt) {
        let (state, attempt, changes) = connecting();
        let mut playback = state.into_inner().unwrap();
        playback.restore_bluetooth(Some(dir.to_owned()));
        (Self::new(playback, changes), attempt)
    }

    fn restart(dir: &Path) -> Self {
        let (playback, changes) = restore(dir);
        Self::new(playback, changes)
    }

    fn state(&self) -> MutexGuard<'_, Playback> {
        self.service.0.lock().unwrap()
    }

    fn report(&self, attempt: &Attempt) -> Result<(), Failure> {
        self.state()
            .bluetooth_report(attempt, Report::default(), NativeInput::Usable)
    }

    async fn flush(&self) {
        saved::flush(&self.service.0).await;
    }

    fn shutdown(self) {
        self.state().shutdown();
        self.writer.join().unwrap();
    }
}

#[tokio::test]
async fn memory_only_preferences_do_not_start_a_writer_or_wait_on_storage() {
    let (state, attempt, _changes) = connecting();
    let service = Service(Arc::new(state));
    assert!(saved::start(&service.0).unwrap().is_none());

    service
        .0
        .lock()
        .unwrap()
        .bluetooth_report(&attempt, Report::default(), NativeInput::Usable)
        .unwrap();

    service.disconnect().await.unwrap();
    assert!(service.get_snapshot().0.devices[0].saved);
    service.forget(attempt.id).await.unwrap();
    assert!(service.get_snapshot().0.devices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn failed_save_retries_on_reconnect_but_not_on_every_report() {
    let dir = state_directory("reconnect");
    let file = dir.join("bluetooth");
    let (daemon, attempt) = Daemon::connecting(&dir);

    // Block the final rename after loading a valid, empty directory.
    fs::create_dir(&file).unwrap();
    daemon.report(&attempt).unwrap();
    daemon.flush().await;
    assert!(daemon.service.get_snapshot().0.devices[0].saved);
    assert_eq!(daemon.state().bluetooth.saved.automatic, Some(attempt.id));

    fs::remove_dir(&file).unwrap();
    daemon.report(&attempt).unwrap();
    daemon.flush().await;
    assert!(!file.exists());

    {
        let mut s = daemon.state();
        s.end_bluetooth(&attempt, Some(Failure(Issue::Reports, Fault::Lost)));
        assert!(s.cancel_retry());
    }
    daemon.service.reconnect(attempt.id).unwrap();
    let retry = daemon.state().bluetooth.attempt.clone().unwrap();
    daemon.flush().await;
    assert!(!file.exists());

    daemon.report(&retry).unwrap();
    daemon.flush().await;
    assert!(file.is_file());
    daemon.shutdown();

    let (restarted, _changes) = restore(&dir);
    assert_eq!(restarted.current.devices.len(), 1);
    assert_eq!(
        restarted.bluetooth.saved.records[0].address,
        attempt.address
    );
    assert_eq!(
        restarted.current.active.unwrap().device_id,
        Some(restarted.current.devices[0].id)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(start_paused = true)]
async fn failed_save_preserves_the_last_file_and_retries_the_latest_choice() {
    let dir = state_directory("manual");
    let file = dir.join("bluetooth");
    let (daemon, attempt) = Daemon::connecting(&dir);
    let service = &daemon.service;
    daemon.report(&attempt).unwrap();
    daemon.flush().await;
    let original = fs::read(&file).unwrap();

    // Block temporary file creation without touching the previous preference.
    let blocked = dir.join(format!(".bluetooth-{}", std::process::id()));
    fs::create_dir(&blocked).unwrap();
    assert!(matches!(
        service.disconnect().await,
        Err(ServiceError::Failed(_))
    ));
    assert!(service.get_snapshot().0.active.is_none());
    assert!(daemon.state().bluetooth.saved.automatic.is_none());

    assert!(matches!(
        service.forget(attempt.id).await,
        Err(ServiceError::Failed(_))
    ));
    assert!(service.get_snapshot().0.devices[0].saved);
    assert_eq!(fs::read(&file).unwrap(), original);
    fs::remove_dir(&blocked).unwrap();

    // Cancel setup before input can rearm automatic recovery.
    service.reconnect(attempt.id).unwrap();
    let cancelled = daemon.state().bluetooth.attempt.clone().unwrap();
    service.disconnect().await.unwrap();
    let manual = restored_snapshot(&dir);
    assert_eq!(manual.devices.len(), 1);
    assert!(manual.active.is_none());

    service.forget(attempt.id).await.unwrap();
    assert!(daemon.report(&cancelled).is_err());
    daemon.shutdown();
    assert!(restored_snapshot(&dir).devices.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(start_paused = true)]
async fn restart_restores_only_last_stream_and_forget_preserves_the_other_device() {
    let dir = state_directory("restart");
    let (daemon, attempt) = Daemon::connecting(&dir);
    let service = &daemon.service;
    daemon.report(&attempt).unwrap();
    service.disconnect().await.unwrap();
    assert!(restored_snapshot(&dir).active.is_none());

    service.start_discovery().unwrap();
    let second = {
        let mut s = daemon.state();
        let token = s.bluetooth.scan.as_ref().unwrap().token;
        for byte in [7, 8] {
            s.discovery_event(
                token,
                ScanEvent::Advertisement([byte; 6], COMPANY, vec![1, 0, 3, 0x7e, 5, 0x69, 0x20]),
            );
        }
        assert_eq!(s.current.devices[0].id, attempt.id);
        s.current.devices[1].id
    };

    service.connect(second).unwrap();
    service.connect(second).unwrap();
    let active = daemon.state().bluetooth.attempt.clone().unwrap();
    daemon.report(&active).unwrap();
    assert!(matches!(
        service.forget(second).await,
        Err(ServiceError::Busy(_))
    ));

    // Shutdown must drain the last automatic save before restart.
    daemon.shutdown();
    let file = dir.join("bluetooth");
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);

    let restarted = Daemon::restart(&dir);
    let service = &restarted.service;
    let snapshot = service.get_snapshot().0;
    assert_eq!(snapshot.devices.len(), 2);
    assert!(snapshot.devices.iter().all(|d| d.saved));
    let last = snapshot.devices[1].id;
    assert_eq!(snapshot.active.unwrap().device_id, Some(last));
    assert_eq!(snapshot.input, Snapshot::default().input);

    service.disconnect().await.unwrap();
    assert!(restored_snapshot(&dir).active.is_none());

    // A failed atomic replacement must leave both saved entries visible.
    let backup = dir.join("backup");
    fs::rename(&file, &backup).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        service.forget(last).await,
        Err(ServiceError::Failed(_))
    ));
    assert_eq!(service.get_snapshot().0.devices.len(), 2);
    fs::remove_dir(&file).unwrap();
    fs::rename(backup, &file).unwrap();

    service.forget(last).await.unwrap();
    assert!(service.reconnect(last).is_err());
    assert!(service.connect(last).is_err());
    restarted.shutdown();

    let remaining = Daemon::restart(&dir);
    let service = &remaining.service;
    let snapshot = service.get_snapshot().0;
    assert_eq!(snapshot.devices.len(), 1);
    assert_eq!(remaining.state().bluetooth.saved.records[0].address, [7; 6]);

    let id = snapshot.devices[0].id;
    remaining.state().adapter_changed(Ok("hci0".into()));
    service.start_discovery().unwrap();
    service.stop_discovery().unwrap();
    service.start_simulation(Transport::Usb).unwrap();
    service.stop_simulation().unwrap();

    remaining.state().adapter_changed(Ok("hci0".into()));
    service.reconnect(id).unwrap();
    service.disconnect().await.unwrap();
    service.forget(id).await.unwrap();
    remaining.shutdown();
    assert!(restored_snapshot(&dir).devices.is_empty());

    fs::write(&file, "auto 07:07:07:07:07:07\ninvalid").unwrap();
    assert!(restored_snapshot(&dir).devices.is_empty());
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
