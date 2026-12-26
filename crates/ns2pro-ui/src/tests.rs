use super::*;
use ns2pro_dbus::{Active, Availability, Device, PATH, SERVICE, ServiceError, Source};
use zbus::object_server::SignalEmitter;

#[test]
fn replay_permission_errors_explain_how_to_restore_normal_replay() {
    let denied = || ServiceError::PermissionDenied("private diagnostic".into());
    let hint = model::error_message(Action::Replay(Transport::Usb), denied());
    assert!(hint.contains("/dev/uinput"));
    assert!(hint.contains("without --replay-uinput"));
    assert!(!hint.contains("private diagnostic"));
    assert!(!model::error_message(Action::Connect(8), denied()).contains("uinput"));
}

fn saved() -> Device {
    Device {
        id: 8,
        label: "Pro Controller".into(),
        transport: Transport::Bluetooth,
        saved: true,
    }
}

#[test]
fn only_ready_transports_offer_live_commands() {
    let mut state = Snapshot {
        devices: vec![saved()],
        ..Snapshot::default()
    };
    for unavailable in [Availability::Unavailable, Availability::PermissionDenied] {
        state.bluetooth = unavailable;
        let options = model::controls(&state, state.devices.first());
        assert!(options.discovery.is_none());
        assert!(options.connection.is_none());
        assert_eq!(options.forget, Some(Action::Forget(8)));
        assert!(options.can_replay);
    }
    state.bluetooth = Availability::Ready;
    assert_eq!(
        model::controls(&state, state.devices.first()).connection,
        Some(Action::Reconnect(8))
    );
    state.discovering = true;
    assert_eq!(
        model::controls(&state, state.devices.first()).connection,
        Some(Action::Select(8))
    );
    state.source = Source::Replay;
    assert_eq!(
        model::controls(&state, state.devices.first()),
        Controls {
            replaying: true,
            ..Controls::default()
        }
    );
}

#[test]
fn missing_invalid_empty_and_stale_battery_readings_are_distinct() {
    let mut state = Snapshot {
        active: Some(Active {
            transport: Transport::Usb,
            connected: true,
            device_id: Some(1),
        }),
        ..Snapshot::default()
    };
    state.input.external_power = Some(true);
    assert_eq!(
        model::battery(&state).0,
        "Battery unknown  ·  External power  ·  Charging unknown"
    );
    for invalid in [(0, 0), (10, 9)] {
        state.input.level = Some(invalid);
        assert_eq!(
            model::battery(&state),
            (
                "Battery invalid  ·  External power  ·  Charging unknown".into(),
                0.0
            )
        );
    }
    state.input.level = Some((0, 9));
    assert_eq!(model::battery(&state).1, 0.0);
    state.input.charging = Some(true);
    assert_eq!(
        model::battery(&state).0,
        "Battery 0/9  ·  External power  ·  Charging"
    );
    state.input.level = Some((6, 9));
    state.input.charging = Some(false);
    assert_eq!(
        model::battery(&state),
        (
            "Battery 6/9  ·  External power  ·  Not charging".to_string(),
            6.0 / 9.0
        )
    );
    state.input.level = Some((9, 9));
    assert_eq!(model::battery(&state).1, 1.0);
    state.active.as_mut().unwrap().connected = false;
    assert_eq!(model::battery(&state), ("Battery unavailable".into(), 0.0));
    state.active = None;
    assert_eq!(
        model::battery(&state),
        ("Battery unavailable".to_string(), 0.0)
    );
}

struct TestService(Snapshot);

impl TestService {
    async fn publish(&mut self, emitter: &SignalEmitter<'_>) -> Result<(), ServiceError> {
        self.0.revision += 1;
        Self::state_changed(emitter, &self.0).await?;
        Ok(())
    }
}

#[zbus::interface(name = "io.github.Ilchampo.NS2Pro1.Controller")]
impl TestService {
    fn get_snapshot(&self) -> (Snapshot,) {
        (self.0.clone(),)
    }

    fn get_usb_issue(&self) -> Option<ns2pro_dbus::UsbIssue> {
        (self.0.usb == Availability::PermissionDenied)
            .then_some(ns2pro_dbus::UsbIssue::ConfigurationDenied)
    }

    async fn start_discovery(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.0.discovering = true;
        if !self.0.devices.is_empty() {
            self.0.devices.push(Device {
                id: 9,
                saved: false,
                ..saved()
            });
        }
        self.publish(&emitter).await
    }

    async fn stop_discovery(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.0.discovering = false;
        self.0.usb = Availability::PermissionDenied;
        self.0.devices = vec![
            Device {
                id: 4,
                label: "Wired controller".into(),
                transport: Transport::Usb,
                saved: false,
            },
            saved(),
        ];
        self.publish(&emitter).await
    }

    async fn connect(
        &mut self,
        id: u64,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        if self.0.discovering {
            assert_eq!(id, 9);
            self.0.discovering = false;
            return self.publish(&emitter).await;
        }
        if id == 9 {
            self.0.active = Some(Active {
                transport: Transport::Bluetooth,
                connected: false,
                device_id: Some(id),
            });
            self.publish(&emitter).await?;
            return Ok(());
        }
        assert_eq!(id, 4);
        Err(ServiceError::PermissionDenied("private diagnostic".into()))
    }

    async fn reconnect(
        &mut self,
        id: u64,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        assert_eq!(id, 8);
        self.0.active = Some(Active {
            transport: Transport::Bluetooth,
            connected: false,
            device_id: Some(id),
        });
        self.publish(&emitter).await
    }

    async fn disconnect(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.0.active = None;
        self.publish(&emitter).await
    }

    async fn forget(
        &mut self,
        id: u64,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.0.devices.retain(|device| device.id != id);
        self.publish(&emitter).await
    }

    async fn start_simulation(
        &mut self,
        transport: Transport,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), ServiceError> {
        self.0.source = Source::Replay;
        self.0.active = Some(Active {
            transport,
            device_id: None,
            connected: true,
        });
        self.0.input.level = Some((5, 9));
        self.0.input.charging = Some(true);
        self.0.input.pressed = vec![ns2pro_dbus::Button::A];
        self.0.input.left = (1024, 0);
        self.publish(&emitter).await
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, snapshot: &Snapshot) -> zbus::Result<()>;
}

async fn until(done: impl Fn() -> bool) {
    while !done() {
        glib::timeout_future(Duration::from_millis(10)).await;
    }
}

#[gtk::test]
#[ignore = "requires a private session bus and display, see README"]
async fn gtk_manager_against_test_service() {
    glib::future_with_timeout(Duration::from_secs(12), exercise())
        .await
        .unwrap();
}

async fn exercise() {
    let state = Snapshot {
        usb: Availability::Ready,
        bluetooth: Availability::Ready,
        ..Snapshot::default()
    };
    let service = zbus::connection::Builder::session()
        .unwrap()
        .serve_at(PATH, TestService(state))
        .unwrap()
        .replace_existing_names(false)
        .allow_name_replacements(false)
        .name(SERVICE)
        .unwrap()
        .build()
        .await
        .unwrap();
    let window = gtk::ApplicationWindow::builder()
        .title("NS2Pro test")
        .default_width(610)
        .build();
    let manager = Manager::new(&window);
    let view = &manager.view;
    window.present();
    assert!(!view.scan.is_sensitive());
    assert_eq!(view.status.text(), "Service offline");
    let watch = glib::spawn_future_local(manager.clone().watch());
    until(|| view.scan.is_sensitive()).await;
    assert!(view.scan.mnemonic_activate(false));
    until(|| manager.state.borrow().discovering && !manager.pending.get()).await;
    assert!(!view.devices.is_mapped());
    assert!(view.empty.text().contains("No controllers found"));
    assert!(view.scan.label().unwrap().contains("Stop"));
    view.scan.emit_clicked();
    until(|| !manager.state.borrow().devices.is_empty() && !manager.pending.get()).await;
    until(|| view.usb_issue.get() == Some(ns2pro_dbus::UsbIssue::ConfigurationDenied)).await;
    view.connection.emit_clicked();
    until(|| !manager.pending.get()).await;
    assert!(view.notice.text().starts_with("Permission denied"));
    assert!(!view.notice.text().contains("private diagnostic"));
    view.devices.set_selected(1);
    assert!(view.forget.is_visible());
    view.connection.emit_clicked();
    until(|| manager.state.borrow().active.is_some() && !manager.pending.get()).await;
    assert_eq!(view.status.text(), "Reconnecting…");
    assert!(!view.play_usb.is_sensitive());
    assert!(view.connection.label().unwrap().contains("Disconnect"));
    view.connection.emit_clicked();
    until(|| manager.state.borrow().active.is_none() && !manager.pending.get()).await;
    view.forget.emit_clicked();
    assert!(view.cancel.is_visible());
    assert!(view.notice.text().contains("pairings will stay unchanged"));
    view.cancel.emit_clicked();
    assert_eq!(manager.state.borrow().devices.len(), 2);
    view.forget.emit_clicked();
    view.forget.emit_clicked();
    until(|| manager.state.borrow().devices.len() == 1 && !manager.pending.get()).await;
    view.scan.emit_clicked();
    until(|| manager.state.borrow().discovering && !manager.pending.get()).await;
    view.devices.set_selected(1);
    assert!(view.connection.label().unwrap().contains("Select"));
    view.connection.emit_clicked();
    until(|| !manager.state.borrow().discovering && !manager.pending.get()).await;
    assert!(view.connection.label().unwrap().contains("Connect"));
    assert!(view.connection.is_sensitive());
    assert_eq!(view.status.text(), "Disconnected");
    view.connection.emit_clicked();
    until(|| manager.state.borrow().active.is_some() && !manager.pending.get()).await;
    assert_eq!(view.status.text(), "Connecting…");
    assert!(!view.play_ble.is_sensitive());
    view.connection.emit_clicked();
    until(|| manager.state.borrow().active.is_none() && !manager.pending.get()).await;
    view.play_usb.emit_clicked();
    until(|| view.stop.is_visible() && !manager.pending.get()).await;
    assert_eq!(view.source.text(), "SIMULATED  ·  USB");
    assert_eq!(
        view.battery.text(),
        "Battery 5/9  ·  Power source unknown  ·  Charging"
    );
    assert_eq!(view.tester.held.text(), "A");
    let current = manager.state.borrow().clone();

    // ILC-24: a full pad can stop charging while still on external power.
    // Changing only this flag must update the displayed source.
    let mut full = current.clone();
    full.input.level = Some((9, 9));
    full.input.charging = Some(false);
    for (external, source) in [
        (Some(true), "External power"),
        (Some(false), "On battery"),
        (None, "Power source unknown"),
    ] {
        full.input.external_power = external;
        view.render(&full, true, &model::controls(&full, None), false, false);
        assert_eq!(
            view.battery.text(),
            format!("Battery 9/9  ·  {source}  ·  Not charging")
        );
    }
    watch.abort();
    window.close();

    // A newly opened window must restore the held press from GetSnapshot
    // without starting another simulation or waiting for a signal.
    let window = gtk::ApplicationWindow::builder().default_width(610).build();
    let manager = Manager::new(&window);
    let view = &manager.view;
    window.present();
    let watch = glib::spawn_future_local(manager.clone().watch());
    until(|| manager.proxy.borrow().is_some()).await;
    assert_eq!(*manager.state.borrow(), current);
    assert_eq!(view.tester.held.text(), "A");
    service.close().await.unwrap();
    until(|| manager.proxy.borrow().is_none()).await;
    assert_eq!(*manager.state.borrow(), Snapshot::default());
    assert!(!view.play_usb.is_sensitive());
    assert_eq!(view.status.text(), "Service offline");
    assert_eq!(view.battery.text(), "Battery unavailable");
    assert_eq!(view.tester.held.text(), "Released");
    assert_eq!(view.tester.last.text(), "Last press  —");
    assert!(!view.source.text().contains("SIMULATED"));
    watch.abort();
    window.close();
}

#[test]
fn a_present_usb_device_can_retry_without_claiming_it_is_ready() {
    let mut state = Snapshot {
        devices: vec![Device {
            transport: Transport::Usb,
            saved: false,
            ..saved()
        }],
        ..Snapshot::default()
    };
    for status in [Availability::Unavailable, Availability::PermissionDenied] {
        state.usb = status;
        assert_eq!(
            model::controls(&state, state.devices.first()).connection,
            Some(Action::Connect(8))
        );
        assert_eq!(model::status(&state), "Disconnected");
    }
}

#[test]
fn recovery_names_the_failed_operation_and_a_non_root_next_step() {
    use ns2pro_dbus::{BluetoothIssue, UsbIssue};
    for (issue, operation, step) in [
        (UsbIssue::ConfigurationDenied, "configuration", "udev"),
        (UsbIssue::HidrawDenied, "hidraw", "udev"),
        (UsbIssue::NativeDenied, "evdev", "seat"),
        (UsbIssue::OutputDenied, "/dev/uinput", "ns2pro-uinput"),
        (UsbIssue::OutputMissing, "gamepad", "module"),
    ] {
        let text = model::usb_recovery(issue);
        assert!(text.contains(operation) && text.contains(step));
        assert!(!text.contains("sudo"));
    }
    assert!(model::bluetooth_recovery(BluetoothIssue::Unavailable).contains("bluetooth.service"));
    assert!(model::bluetooth_recovery(BluetoothIssue::Denied).contains("system bus"));
    assert!(model::bluetooth_recovery(BluetoothIssue::NativeDenied).contains("evdev"));
    assert!(model::bluetooth_recovery(BluetoothIssue::OutputMissing).contains("module"));
}

#[test]
fn background_failures_refresh_diagnostics_while_wireless_reports_do_not() {
    let mut s = Snapshot {
        active: Some(Active {
            transport: Transport::Bluetooth,
            connected: true,
            device_id: Some(8),
        }),
        devices: vec![saved()],
        ..Snapshot::default()
    };
    let mut next = s.clone();
    next.revision += 1;
    assert!(!model::input_only(&s, &next));
    next.input.pressed.push(ns2pro_dbus::Button::A);
    assert!(model::input_only(&s, &next));
    s.usb = Availability::PermissionDenied;
    assert!(!model::input_only(&s, &next));
}
