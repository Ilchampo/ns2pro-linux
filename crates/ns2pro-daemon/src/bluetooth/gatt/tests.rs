use super::*;
use crate::bluetooth::{COMPANY, Event as ScanEvent};
use async_channel::{Receiver, Sender};
use ns2pro_dbus::{Button, Snapshot, Transport};
use ns2pro_protocol::{COMMON_UUID, PRO_UUID};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Trace {
    writes: Vec<Vec<u8>>,
    subscribed: bool,
    released: bool,
    closed: bool,
}

type Log = Rc<RefCell<Trace>>;

struct Lease(Log);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.borrow_mut().released = true;
    }
}

#[derive(Default, PartialEq, Eq)]
enum Scenario {
    #[default]
    Stream,
    Timeout,
    Unresolved,
    Delayed,
    StalledCleanup,
    MissingService,
    NoInput,
    Denied,
    RejectedWrite,
    LostDuringSetup,
    NativeDenied,
}

struct Script {
    scenario: Scenario,
    log: Log,
    uuid: &'static str,
    data: Receiver<Vec<u8>>,
    loss: std::sync::Arc<tokio::sync::Notify>,
}

impl Link for Script {
    type Service = ();

    async fn open(&mut self, attempt: &Attempt) -> Result<Lost, Fault> {
        assert_eq!(attempt.address, [7; 6]);
        assert_eq!(attempt.adapter, "hci0");

        let loss = self.loss.clone();
        Ok(Box::pin(async move { loss.notified().await }))
    }

    async fn connect(&mut self) -> Result<(), Fault> {
        if self.scenario == Scenario::Timeout {
            return std::future::pending().await;
        }
        Ok(())
    }

    async fn resolve(&self) -> Result<(), Fault> {
        match self.scenario {
            Scenario::Unresolved | Scenario::StalledCleanup => std::future::pending().await,
            Scenario::Delayed => {
                tokio::time::sleep(SETUP - Duration::from_millis(100)).await;
                Ok(())
            }
            Scenario::MissingService => Err(Fault::Missing),
            _ => Ok(()),
        }
    }

    async fn channels(&self, _: ()) -> Result<impl Channels, Fault> {
        if self.scenario == Scenario::NoInput {
            return Err(Fault::Missing);
        }
        Ok(self)
    }

    fn native(&self) -> Result<NativeInput, Fault> {
        if self.scenario == Scenario::NativeDenied {
            return Err(Fault::Denied);
        }
        Ok(NativeInput::Usable) // Tests must never open uinput.
    }

    async fn close(&mut self) -> Result<(), Fault> {
        if self.scenario == Scenario::StalledCleanup {
            return std::future::pending().await;
        }

        let mut log = self.log.borrow_mut();
        assert_eq!(log.subscribed, log.released);
        assert!(!log.closed);
        log.closed = true;
        Ok(())
    }
}

impl Channels for &Script {
    async fn subscribe(&self) -> Result<(&'static str, Notifications), Fault> {
        if self.scenario == Scenario::Denied {
            return Err(Fault::Denied);
        }

        self.log.borrow_mut().subscribed = true;
        let lease = Lease(self.log.clone());
        let stream = self.data.clone().map(move |bytes| {
            let _keep = &lease;
            bytes
        });
        Ok((self.uuid, Box::pin(stream)))
    }

    async fn write(&self, command: &[u8]) -> Result<(), Fault> {
        self.log.borrow_mut().writes.push(command.to_vec());

        match self.scenario {
            Scenario::RejectedWrite => Err(Fault::Denied),
            Scenario::LostDuringSetup => {
                self.loss.notify_one();
                std::future::pending().await
            }
            _ => Ok(()),
        }
    }
}

fn connecting() -> (Mutex<Playback>, Attempt, Receiver<Snapshot>) {
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, _) = async_channel::bounded(1);
    let mut state = Playback::new(updates, ticks, crate::Mode::Live);

    state.adapter_changed(Ok("hci0".into()));
    state.start_discovery().unwrap();
    let token = state.bluetooth.scan.as_ref().unwrap().token;
    state.discovery_event(
        token,
        ScanEvent::Advertisement([7; 6], COMPANY, vec![1, 0, 3, 0x7e, 5, 0x69, 0x20]),
    );

    let id = state.current.devices[0].id;
    state.connect(id).unwrap(); // Select
    assert!(state.current.active.is_none());
    state.connect(id).unwrap(); // Connect
    assert!(!state.current.active.as_ref().unwrap().connected);
    assert!(state.start(Transport::Usb).is_err());
    assert!(state.start_discovery().is_err());

    let attempt = state.bluetooth.attempt.clone().unwrap();
    while changes.try_recv().is_ok() {}
    (Mutex::new(state), attempt, changes)
}

fn script(scenario: Scenario) -> (Script, Sender<Vec<u8>>, Log) {
    let (send, data) = async_channel::unbounded();
    let log = Log::default();

    (
        Script {
            scenario,
            data,
            log: log.clone(),
            uuid: PRO_UUID,
            loss: Default::default(),
        },
        send,
        log,
    )
}

fn packet(uuid: &str, name: &str) -> Vec<u8> {
    let case = ns2pro_fixtures::synthetic()
        .into_iter()
        .find(|c| c.characteristic == uuid && c.name.ends_with(name))
        .unwrap();

    assert_eq!(
        ns2pro_protocol::decode_usb(&case.usb).unwrap(),
        ns2pro_protocol::decode_ble(uuid, &case.notification).unwrap()
    );
    case.notification
}

#[tokio::test(start_paused = true)]
async fn first_value_is_not_ready_then_buttons_sticks_and_power_reach_snapshots() {
    let (state, attempt, changes) = connecting();
    let (link, send, log) = script(Scenario::Stream);

    let check = async {
        send.try_send(packet(PRO_UUID, "idle")).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(changes.is_empty());
        assert!(
            !state
                .lock()
                .unwrap()
                .current
                .active
                .as_ref()
                .unwrap()
                .connected
        );

        send.try_send(packet(PRO_UUID, "button-A")).unwrap();
        let held = changes.recv().await.unwrap();
        assert_eq!(held.active.unwrap().device_id, Some(attempt.id));
        assert_eq!(held.input.pressed, [Button::A]);
        assert_eq!(held.input.level, Some((6, 9)));

        send.try_send(packet(PRO_UUID, "asymmetric")).unwrap();
        let moved = changes.recv().await.unwrap();
        assert_eq!(moved.input.left, (-1757, 700));
        assert_eq!(moved.input.right, (391, -428));

        send.try_send(packet(PRO_UUID, "charging")).unwrap();
        let charging = changes.recv().await.unwrap();
        assert_eq!(charging.input.level, Some((3, 9)));
        assert_eq!(charging.input.charging, Some(true));
        assert_eq!(charging.input.external_power, Some(true));

        send.try_send(vec![0; 62]).unwrap();
        let neutral = changes.recv().await.unwrap();
        assert!(neutral.active.is_none());
        assert_eq!(neutral.input, Snapshot::default().input);
    };

    tokio::join!(serve(&state, &attempt, link), check);
    assert_eq!(
        state.lock().unwrap().bluetooth.issue(),
        Some(Issue::Reports)
    );

    let trace = log.borrow();
    assert_eq!(
        trace.writes,
        [
            vec![12, 0x91, 1, 2, 0, 4, 0, 0, 0x2f, 0, 0, 0],
            vec![12, 0x91, 1, 4, 0, 4, 0, 0, 0x2f, 0, 0, 0],
        ]
    );
    assert!(trace.closed && trace.released);
}

#[tokio::test(start_paused = true)]
async fn failures_report_the_stage_and_release_all_resources() {
    use Scenario::*;

    for (scenario, issue) in [
        (Timeout, Issue::Connect),
        (Unresolved, Issue::Services),
        (MissingService, Issue::Services),
        (NoInput, Issue::Characteristics),
        (Denied, Issue::Subscribe),
        (RejectedWrite, Issue::Initialize),
        (LostDuringSetup, Issue::Initialize),
        (Stream, Issue::Reports), // subscribed but no input
    ] {
        let (state, attempt, changes) = connecting();
        let (link, _send, log) = script(scenario);

        serve(&state, &attempt, link).await;

        let trace = log.borrow();
        assert!(trace.closed);
        if matches!(issue, Issue::Services | Issue::Characteristics) {
            assert!(!trace.subscribed);
            assert!(trace.writes.is_empty());
        }

        assert_eq!(state.lock().unwrap().bluetooth.issue(), Some(issue));

        let idle = changes.try_recv().unwrap();
        assert!(idle.active.is_none());
        assert_eq!(idle.input, Snapshot::default().input);
        assert!(changes.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn common_input_and_manual_disconnect_reject_stale_events() {
    let (state, attempt, changes) = connecting();
    let (mut link, send, log) = script(Scenario::Stream);
    link.uuid = COMMON_UUID;
    send.try_send(packet(COMMON_UUID, "idle")).unwrap();
    send.try_send(packet(COMMON_UUID, "button-A")).unwrap();

    let cancel = async {
        let held = changes.recv().await.unwrap();
        assert!(held.active.unwrap().connected);
        assert_eq!(held.input.pressed, [Button::A]);
        assert_eq!(held.input.level, None);

        let mut s = state.lock().unwrap();
        s.disconnect().unwrap();
        assert_eq!(s.current.input, Snapshot::default().input);

        s.connect(attempt.id).unwrap();
        assert!(
            s.bluetooth_report(&attempt, Report::default(), NativeInput::Usable)
                .is_err()
        );
    };

    tokio::join!(serve(&state, &attempt, link), cancel);
    assert!(log.borrow().released && log.borrow().closed);

    let mut s = state.lock().unwrap();
    assert!(!s.current.active.as_ref().unwrap().connected);
    assert!(s.bluetooth.issue().is_none());

    s.shutdown();
    assert!(s.current.active.is_none());
}

#[tokio::test(start_paused = true)]
async fn disconnect_cancels_a_pending_connect_without_waiting_for_its_timeout() {
    let (state, attempt, changes) = connecting();
    let (link, _send, log) = script(Scenario::Timeout);
    let start = Instant::now();

    let cancel = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        state.lock().unwrap().disconnect().unwrap();
    };
    tokio::join!(serve(&state, &attempt, link), cancel);

    assert!(start.elapsed() < CONNECT);
    assert!(log.borrow().closed);
    assert!(changes.try_recv().unwrap().active.is_none());
    assert!(changes.is_empty());
    assert!(state.lock().unwrap().bluetooth.issue().is_none());
}

mod handoff;
mod logind;
mod recovery;

#[tokio::test(start_paused = true)]
async fn denied_native_probe_is_distinct_from_bluez_denial_and_never_enables_fallback() {
    let (state, attempt, changes) = connecting();
    let (link, send, log) = script(Scenario::NativeDenied);
    for name in ["idle", "button-A"] {
        send.try_send(packet(PRO_UUID, name)).unwrap();
    }

    serve(&state, &attempt, link).await;

    assert!(log.borrow().released);
    assert_eq!(
        state.lock().unwrap().bluetooth.issue(),
        Some(Issue::NativeDenied)
    );

    let idle = changes.try_recv().unwrap();
    assert!(idle.active.is_none());
    assert_eq!(idle.input, Snapshot::default().input);
    assert!(changes.is_empty());
}

#[tokio::test(start_paused = true)]
async fn delayed_service_requires_live_reports_before_ready() {
    let (state, attempt, changes) = connecting();
    let (link, send, log) = script(Scenario::Delayed);
    for name in ["idle", "button-A"] {
        send.try_send(packet(PRO_UUID, name)).unwrap();
    }

    let check = async {
        tokio::time::sleep(SETUP / 2).await;
        assert!(changes.is_empty());
        assert!(!log.borrow().subscribed);
        let ready = changes.recv().await.unwrap();
        assert!(ready.active.unwrap().connected);
        assert_eq!(ready.input.pressed, [Button::A]);
        state.lock().unwrap().disconnect().unwrap();
    };
    tokio::join!(serve(&state, &attempt, link), check);
    assert!(log.borrow().closed);
}

#[tokio::test(start_paused = true)]
async fn cancelled_or_lost_discovery_does_not_wait_for_timeout_or_subscribe() {
    for cancel in [true, false] {
        let (state, attempt, changes) = connecting();
        let (link, _send, log) = script(Scenario::Unresolved);
        let loss = link.loss.clone();
        let start = Instant::now();

        let stop = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if cancel {
                state.lock().unwrap().disconnect().unwrap();
            } else {
                loss.notify_one();
            }
        };
        tokio::join!(serve(&state, &attempt, link), stop);

        assert!(start.elapsed() < SETUP);
        assert!(log.borrow().closed && !log.borrow().subscribed);
        assert!(changes.try_recv().unwrap().active.is_none());
        assert_eq!(
            state.lock().unwrap().bluetooth.issue(),
            (!cancel).then_some(Issue::Services)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stalled_cleanup_is_bounded_and_never_delays_neutral_input() {
    let (state, attempt, changes) = connecting();
    let (link, _send, _) = script(Scenario::StalledCleanup);
    let start = Instant::now();
    let check = async {
        let idle = changes.recv().await.unwrap();
        assert!(idle.active.is_none());
        assert_eq!(idle.input, Snapshot::default().input);
        assert_eq!(start.elapsed(), SETUP);
    };
    tokio::join!(serve(&state, &attempt, link), check);
    assert_eq!(start.elapsed(), SETUP + CLOSE);
}
