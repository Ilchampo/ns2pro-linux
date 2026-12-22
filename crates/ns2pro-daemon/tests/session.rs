use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    time::Duration,
};

use async_io::Timer;
use futures_lite::{StreamExt, future};
use ns2pro_dbus::{
    Button, ClientError, SERVICE, ServiceError, Snapshot, Source, Subscription, Transport,
};
use rustix::process::{Pid, Signal, kill_process};
use zbus::{Connection, connection::Builder, fdo::DBusProxy};

// Reap both the private bus and daemon processes even on a failed assertion.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    fn private_bus() -> (Self, String) {
        let mut bus = Self(
            Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut address = String::new();
        BufReader::new(bus.0.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(!address.trim().is_empty());
        (bus, address.trim().to_owned())
    }

    fn daemon(address: &str) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_ns2pro-daemon"))
                .arg("--replay-only")
                .env("DBUS_SESSION_BUS_ADDRESS", address)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    fn signal(&self, signal: Signal) {
        kill_process(Pid::from_child(&self.0), signal).unwrap();
    }

    async fn expect_exit(mut self, success: bool, expected_log: &str) {
        let status = loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                break status;
            }
            Timer::after(Duration::from_millis(10)).await;
        };
        let mut stdout = String::new();
        let mut stderr = String::new();
        self.0
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut stdout)
            .unwrap();
        self.0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        assert_eq!(status.success(), success, "{status} {stderr}");
        assert!(stdout.is_empty());
        assert_eq!(stderr, expected_log);
    }
}

async fn connect(address: &str) -> Connection {
    Builder::address(address).unwrap().build().await.unwrap()
}

async fn start(address: &str, bus: &Connection) -> (Process, Subscription) {
    let dbus = DBusProxy::new(bus).await.unwrap();
    let mut owners = dbus
        .receive_name_owner_changed_with_args(&[(0, SERVICE)])
        .await
        .unwrap();
    let daemon = Process::daemon(address);
    while owners
        .next()
        .await
        .unwrap()
        .args()
        .unwrap()
        .new_owner()
        .is_none()
    {}
    let (subscription, initial) = Subscription::open(bus).await.unwrap();
    assert_eq!(initial, Snapshot::default());
    (daemon, subscription)
}

#[test]
fn daemon_lifecycle_on_a_private_bus() {
    let (private_bus, address) = Process::private_bus();
    async_io::block_on(future::or(exercise(&address, private_bus), async {
        Timer::after(Duration::from_secs(30)).await;
        panic!("daemon test timed out");
    }));
}

async fn exercise(address: &str, private_bus: Process) {
    let bus = connect(address).await;
    let (daemon, mut observer) = start(address, &bus).await;
    Process::daemon(address)
        .expect_exit(false, "ns2pro-daemon: service already running\n")
        .await;
    let proxy = observer.commands();
    assert_eq!(proxy.get_usb_issue().await.unwrap(), None);
    assert_eq!(
        proxy.get_bluetooth_issue().await.unwrap(),
        Some(ns2pro_dbus::BluetoothIssue::Unavailable)
    );
    assert!(matches!(
        proxy.start_discovery().await,
        Err(ServiceError::Unavailable(_))
    ));
    assert!(matches!(
        proxy.connect(123456789).await,
        Err(ServiceError::Unavailable(_))
    ));
    assert!(matches!(
        proxy.stop_simulation().await,
        Err(ServiceError::InvalidState(_))
    ));

    // Leave one independent subscriber unread throughout both runs.
    let slow = connect(address).await;
    let (_unread, _) = Subscription::open(&slow).await.unwrap();
    for &transport in Transport::ALL {
        check_session(address, &mut observer, transport).await;
    }

    observer
        .commands()
        .start_simulation(Transport::Usb)
        .await
        .unwrap();
    let first = observer.next_change().await.unwrap();
    assert_eq!(first.source, Source::Replay);
    observer.commands().stop_simulation().await.unwrap();
    let stopped = observer.commands().get_snapshot().await.unwrap();
    assert_eq!(stopped.source, Source::Live);
    assert_eq!(stopped.input, Snapshot::default().input);
    while observer.next_change().await.unwrap().revision < stopped.revision {}

    observer
        .commands()
        .start_simulation(Transport::Bluetooth)
        .await
        .unwrap();
    while !observer
        .next_change()
        .await
        .unwrap()
        .input
        .pressed
        .contains(&Button::A)
    {}
    daemon.signal(Signal::TERM);
    daemon.expect_exit(true, "").await;
    // Depending on bus delivery, owner loss may precede the queued neutral state.
    loop {
        match observer.next_change().await {
            Err(ClientError::OwnerLost) => break,
            Ok(snapshot) => assert_eq!(snapshot.input, Snapshot::default().input),
            other => panic!("unexpected shutdown result {other:?}"),
        }
    }
    assert!(matches!(
        Subscription::open(&bus).await,
        Err(ClientError::Unavailable)
    ));
    let (restarted, _fresh) = start(address, &bus).await;
    restarted.signal(Signal::INT);
    restarted.expect_exit(true, "").await;

    let (last, _client) = start(address, &bus).await;
    drop(private_bus);
    last.expect_exit(false, "ns2pro-daemon: lost session bus ownership\n")
        .await;
}

async fn check_session(address: &str, observer: &mut Subscription, transport: Transport) {
    let initiator = connect(address).await;
    let (client, initial) = Subscription::open(&initiator).await.unwrap();
    client.commands().start_simulation(transport).await.unwrap();
    drop(client);
    initiator.close().await.unwrap();

    // Compare every event with the same independently checked trace used
    // by the CLI, including neutral disconnects between connection attempts.
    let mut expected = Vec::new();
    ns2pro_replay::replay(transport.into(), |step, controller| {
        let mut snapshot = Snapshot {
            source: Source::Replay,
            revision: initial.revision + expected.len() as u64 + 1,
            ..Snapshot::default()
        };
        snapshot.update_controller(controller, None);
        expected.push((step.to_owned(), snapshot));
    })
    .unwrap();

    let mut joined = false;
    let idle = Snapshot {
        revision: initial.revision + expected.len() as u64 + 1,
        ..Snapshot::default()
    };
    for (step, expected_state) in expected {
        let state = observer.next_change().await.unwrap();
        assert_eq!(state, expected_state, "{transport:?} at {step}");
        if !joined && state.input.pressed.contains(&Button::A) {
            joined = true;
            let late = connect(address).await;
            let (client, snapshot) = Subscription::open(&late).await.unwrap();
            assert_eq!(snapshot.source, Source::Replay);
            assert!(snapshot.revision >= state.revision);
            assert!(matches!(
                client.commands().start_simulation(transport).await,
                Err(ServiceError::Busy(_))
            ));
            assert!(matches!(
                client.commands().disconnect().await,
                Err(ServiceError::Busy(_))
            ));
        }
    }
    assert!(joined);
    assert_eq!(observer.next_change().await.unwrap(), idle);
    assert_eq!(observer.commands().get_snapshot().await.unwrap(), idle);
}

#[test]
fn diagnostics_tolerate_missing_services_and_omit_bus_details() {
    let (_bus, address) = Process::private_bus();
    let output = Command::new(env!("CARGO_BIN_EXE_ns2pro-daemon"))
        .arg("--diagnostics")
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .env("DBUS_SYSTEM_BUS_ADDRESS", &address)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let report = String::from_utf8(output.stdout).unwrap();
    for field in [
        "ns2pro-linux=",
        "kernel=",
        "bluez=",
        "bluez-service=absent",
        "daemon=unreachable",
        "active=unknown",
    ] {
        assert!(report.contains(field), "{report}");
    }
    assert!(!report.contains("unix:"));
    assert!(!report.contains(&address));
}
