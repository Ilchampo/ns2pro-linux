use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::Duration,
};

use futures_lite::future;
use ns2pro_core::{BatteryLevel, Controller, Event, Report};
use ns2pro_dbus::{
    Availability, Button, ClientError, DPad, Device, InvalidBatteryLevel, PATH, SERVICE,
    ServiceError, Snapshot, Source, Subscription, Transport,
};
use zbus::{Connection, connection::Builder, object_server::SignalEmitter};

// Use a private address even on a developer's running desktop.
struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Bus {
    fn start() -> (Self, String) {
        let mut bus = Self(
            Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("install dbus-daemon for session bus tests"),
        );

        let mut address = String::new();
        BufReader::new(bus.0.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(!address.trim().is_empty());

        (bus, address.trim().to_owned())
    }
}

struct TestService {
    state: Snapshot,
    disconnect_on_read: bool,
}

#[zbus::interface(name = "io.github.Ilchampo.NS2Pro1.Controller")]
impl TestService {
    async fn get_snapshot(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> (Snapshot,) {
        let snapshot = self.state.clone();
        if self.disconnect_on_read {
            self.disconnect_on_read = false;

            // Both signals arrive before the method reply. Only the second
            // is newer than the state captured at the start of the call.
            Self::state_changed(&emitter, &snapshot).await.unwrap();
            self.state.update_controller(&Controller::default(), None);
            self.state.revision += 1;
            Self::state_changed(&emitter, &self.state).await.unwrap();
        }

        (snapshot,)
    }

    fn start_discovery(&self) -> Result<(), ServiceError> {
        Err(ServiceError::PermissionDenied(
            "Bluetooth access denied".into(),
        ))
    }

    fn stop_discovery(&self) -> Result<(), ServiceError> {
        Err(ServiceError::InvalidState("not scanning".into()))
    }

    fn connect(&self, id: u64) -> Result<(), ServiceError> {
        Err(ServiceError::UnknownDevice(format!("unknown handle {id}")))
    }

    fn disconnect(&self) -> Result<(), ServiceError> {
        Err(ServiceError::InvalidState("disconnected".into()))
    }

    fn reconnect(&self, _id: u64) -> Result<(), ServiceError> {
        Err(ServiceError::Unavailable("adapter offline".into()))
    }

    fn forget(&self, _id: u64) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported("wired controller".into()))
    }

    async fn start_simulation(
        &mut self,
        transport: Transport,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        if self.state.source == Source::Replay {
            return Err(ServiceError::Busy("already replaying".into()));
        }

        let mut controller = Controller::default();
        let _session = controller.begin(transport.into());
        self.state.update_controller(&controller, None);
        self.state.source = Source::Replay;
        self.state.revision += 1;
        Self::state_changed(&emitter, &self.state).await?;
        Ok(())
    }

    async fn stop_simulation(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.state.update_controller(&Controller::default(), None);
        self.state.source = Source::Live;
        self.state.revision += 1;
        Self::state_changed(&emitter, &self.state).await?;
        Ok(())
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, snapshot: &Snapshot) -> zbus::Result<()>;
}

async fn serve(address: &str, state: Snapshot, disconnect_on_read: bool) -> Connection {
    Builder::address(address)
        .unwrap()
        .name(SERVICE)
        .unwrap()
        .serve_at(
            PATH,
            TestService {
                state,
                disconnect_on_read,
            },
        )
        .unwrap()
        .build()
        .await
        .unwrap()
}

fn held() -> Snapshot {
    let mut controller = Controller::default();
    let session = controller.begin(ns2pro_core::Transport::Bluetooth);

    let mut report = Report::default();
    report.buttons.set(ns2pro_core::Button::C, true);
    report.buttons.set(ns2pro_core::Button::GR, true);
    report.dpad = ns2pro_core::DPad::DownLeft;
    report.left_stick.x = -2048;
    report.right_stick.y = 2047;

    report.power.level = BatteryLevel::new(0, 9);
    report.power.voltage_mv = Some(3500);
    report.power.external_power = Some(true);
    report.power.charging = Some(false);
    controller.apply(&session, Event::Report(report));

    let mut snapshot = Snapshot {
        revision: 41,
        bluetooth: Availability::Ready,
        devices: vec![Device {
            id: 7,
            label: "Test controller".into(),
            transport: Transport::Bluetooth,
            saved: true,
        }],
        ..Snapshot::default()
    };
    snapshot.update_controller(&controller, Some(7));
    snapshot
}

#[test]
fn subscription_survives_a_racing_disconnect_and_detects_restart() {
    let (_bus, address) = Bus::start();
    future::block_on(future::or(exercise(&address), async {
        async_io::Timer::after(Duration::from_secs(15)).await;
        panic!("session bus test timed out");
    }));
}

async fn exercise(address: &str) {
    let client = Builder::address(address).unwrap().build().await.unwrap();
    assert!(matches!(
        Subscription::open(&client).await,
        Err(ClientError::Unavailable)
    ));

    let first = serve(address, held(), true).await;
    let (mut old, initial) = Subscription::open(&client).await.unwrap();
    assert_eq!(initial, held());
    assert_eq!(initial.input.level, Some((0, 9)));
    assert_eq!(initial.input.pressed, [Button::C, Button::GR]);
    assert_eq!(initial.input.dpad, DPad::DownLeft);
    assert_eq!(initial.input.left, (-2048, 0));
    assert_eq!(initial.input.right, (0, 2047));

    let disconnected = old.next_change().await.unwrap();
    assert_eq!(disconnected.revision, 42);
    assert_eq!(disconnected.active, None);
    assert_eq!(disconnected.input, Snapshot::default().input);

    first.close().await.unwrap();
    let second = serve(address, Snapshot::default(), false).await;
    assert!(matches!(
        old.next_change().await,
        Err(ClientError::OwnerLost)
    ));
    assert!(matches!(
        old.commands().connect(7).await,
        Err(ServiceError::Bus(_))
    ));

    let (mut new, initial) = Subscription::open(&client).await.unwrap();
    assert_eq!(initial, Snapshot::default());

    let proxy = new.commands();
    assert!(matches!(
        proxy.start_discovery().await,
        Err(ServiceError::PermissionDenied(_))
    ));
    assert!(matches!(
        proxy.stop_discovery().await,
        Err(ServiceError::InvalidState(_))
    ));

    assert!(matches!(
        proxy.connect(7).await,
        Err(ServiceError::UnknownDevice(_))
    ));
    assert!(matches!(
        proxy.disconnect().await,
        Err(ServiceError::InvalidState(_))
    ));
    assert!(matches!(
        proxy.reconnect(7).await,
        Err(ServiceError::Unavailable(_))
    ));
    assert!(matches!(
        proxy.forget(7).await,
        Err(ServiceError::Unsupported(_))
    ));

    for &transport in Transport::ALL {
        new.commands().start_simulation(transport).await.unwrap();
        let replay = new.next_change().await.unwrap();
        assert_eq!(replay.source, Source::Replay);
        assert_eq!(replay.active.unwrap().transport, transport);
        assert!(matches!(
            new.commands().start_simulation(transport).await,
            Err(ServiceError::Busy(_))
        ));

        new.commands().stop_simulation().await.unwrap();
        let stopped = new.next_change().await.unwrap();
        assert_eq!(stopped.source, Source::Live);
        assert_eq!(stopped.active, None);
    }

    let emitter = SignalEmitter::new(&second, PATH).unwrap();
    TestService::state_changed(&emitter, &held()).await.unwrap();
    assert!(matches!(
        new.next_change().await,
        Err(ClientError::RevisionGap)
    ));
}

#[test]
fn battery_level_distinguishes_absence_invalid_tuples_and_native_units() {
    let mut input = Snapshot::default().input;
    assert_eq!(input.battery_level(), Ok(None));

    for tuple in [(0, 0), (1, 0), (10, 9)] {
        input.level = Some(tuple);
        assert_eq!(input.battery_level(), Err(InvalidBatteryLevel));
    }

    for tuple in [(0, 9), (3, 4), (9, 9), (255, 255)] {
        input.level = Some(tuple);
        let level = input.battery_level().unwrap().unwrap();
        assert_eq!((level.remaining(), level.capacity()), tuple);
    }
}

#[test]
#[ignore = "build the watch-power example and set WATCH_POWER to its path"]
fn watch_power_once_requires_live_power_on_a_private_bus() {
    let program = std::env::var_os("WATCH_POWER").expect("set WATCH_POWER to the built example");
    let check = |state: Option<Snapshot>, code, expected: &str| {
        let (_bus, address) = Bus::start();
        let _server = state.map(|state| future::block_on(serve(&address, state, false)));

        let output = Command::new("timeout")
            .arg("10s")
            .arg(&program)
            .arg("--once")
            .env("DBUS_SESSION_BUS_ADDRESS", address)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let line = String::from_utf8(output.stdout).unwrap();
        // Ignore elapsed time, but require exactly one sanitized reading.
        assert_eq!(line.trim_end().split_once(' ').unwrap().1, expected);
    };

    check(None, 1, "service unavailable power=unavailable");
    check(
        Some(Snapshot::default()),
        1,
        "LIVE disconnected power=unavailable",
    );

    check(
        Some(held()),
        0,
        "LIVE Bluetooth level=0/9 mV=3500 external=yes charging=no",
    );

    let mut voltage_only = held();
    voltage_only.input.level = None;
    voltage_only.input.external_power = None;
    voltage_only.input.charging = None;
    check(
        Some(voltage_only),
        0,
        "LIVE Bluetooth level=unknown mV=3500 external=unknown charging=unknown",
    );

    let replay = Snapshot {
        source: Source::Replay,
        ..held()
    };
    check(
        Some(replay),
        1,
        "DEMO Bluetooth level=0/9 mV=3500 external=yes charging=no",
    );

    let mut invalid = held();
    invalid.input.level = Some((10, 9));
    check(
        Some(invalid),
        1,
        "LIVE Bluetooth level=invalid mV=3500 external=yes charging=no",
    );
}

#[test]
fn snapshot_preserves_the_v1_signature() {
    use zbus::zvariant::Type;

    assert_eq!(
        Snapshot::SIGNATURE.to_string(),
        "(tuuuba(tsub)a(ubat)(auu(nn)(nn)a(yy)aqabab))"
    );
}
