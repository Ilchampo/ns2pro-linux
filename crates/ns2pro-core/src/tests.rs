use super::*;

fn held_inputs() -> Report {
    let mut buttons = Buttons::default();
    for button in [Button::A, Button::C, Button::GL, Button::GR] {
        buttons.set(button, true);
    }

    Report {
        buttons,
        dpad: DPad::DownLeft,
        left_stick: Stick { x: i16::MIN, y: 42 },
        right_stick: Stick { x: -9, y: i16::MAX },
        power: Power {
            level: BatteryLevel::new(3, 4),
            voltage_mv: Some(3850),
            charging: Some(false),
            external_power: Some(true),
        },
    }
}

#[test]
fn extra_buttons_are_independent() {
    let mut buttons = held_inputs().buttons;
    buttons.set(Button::GL, false);

    assert!(!buttons.contains(Button::GL));
    assert!(buttons.contains(Button::C));
    assert!(buttons.contains(Button::GR));
    assert!(buttons.contains(Button::A));
    assert!(!buttons.contains(Button::B));
}

#[test]
fn power_preserves_unknown_empty_and_the_reported_scale() {
    let unknown = Power::default();
    assert_eq!(unknown.level, None);
    assert_eq!(unknown.charging, None);
    assert_eq!(unknown.external_power, None);

    let empty = BatteryLevel::new(0, 4).unwrap();
    assert_ne!(Some(empty), unknown.level);
    assert_eq!(empty.remaining(), 0);
    assert_eq!(empty.capacity(), 4);

    assert_eq!(BatteryLevel::new(5, 4), None);
    assert_eq!(BatteryLevel::new(0, 0), None);
}

#[test]
fn readiness_requires_input_and_each_report_replaces_the_previous_one() {
    let mut controller = Controller::default();
    assert_eq!(controller.connection(), Connection::Disconnected);

    let session = controller.begin(Transport::Usb);
    assert_eq!(
        controller.connection(),
        Connection::Connecting(Transport::Usb)
    );
    assert_eq!(controller.report(), Report::default());

    assert!(controller.apply(&session.clone(), Event::Report(held_inputs())));
    assert_eq!(
        controller.connection(),
        Connection::Connected(Transport::Usb)
    );
    assert_eq!(controller.report(), held_inputs());

    assert!(controller.apply(&session, Event::Report(Report::default())));
    assert_eq!(controller.report(), Report::default());
    assert_eq!(
        controller.connection(),
        Connection::Connected(Transport::Usb)
    );
}

#[test]
fn every_terminal_event_clears_input_and_rejects_late_reports() {
    for event in [
        Event::Disconnected,
        Event::TimedOut,
        Event::InitializationFailed,
    ] {
        let mut controller = Controller::default();
        let session = controller.begin(Transport::Bluetooth);
        assert!(controller.apply(&session, Event::Report(held_inputs())));

        assert!(controller.apply(&session, event));
        assert!(!controller.apply(&session, Event::Report(held_inputs())));

        assert_eq!(controller.connection(), Connection::Disconnected);

        let report = controller.report();
        assert_eq!(report.buttons, Buttons::default());
        assert_eq!(report.dpad, DPad::Neutral);
        assert_eq!(report.left_stick, Stick { x: 0, y: 0 });
        assert_eq!(report.right_stick, Stick { x: 0, y: 0 });
        assert_eq!(report.power, Power::default());
    }
}

#[test]
fn failed_initialization_cannot_complete_during_a_retry() {
    let mut controller = Controller::default();
    let first = controller.begin(Transport::Bluetooth);
    assert!(controller.apply(&first, Event::InitializationFailed));
    assert_eq!(controller.connection(), Connection::Disconnected);

    let retry = controller.begin(Transport::Bluetooth);
    assert!(!controller.apply(&first, Event::Report(held_inputs())));
    assert_eq!(
        controller.connection(),
        Connection::Connecting(Transport::Bluetooth)
    );
    assert_eq!(controller.report(), Report::default());

    assert!(controller.apply(&retry, Event::Report(held_inputs())));
    assert!(!controller.apply(&first, Event::TimedOut));
    assert_eq!(
        controller.connection(),
        Connection::Connected(Transport::Bluetooth)
    );
    assert_eq!(controller.report(), held_inputs());
}

#[test]
fn switching_transports_releases_controls_and_ignores_the_old_source() {
    let mut controller = Controller::default();
    let wireless = controller.begin(Transport::Bluetooth);
    assert!(controller.apply(&wireless, Event::Report(held_inputs())));

    let wired = controller.begin(Transport::Usb);
    assert_eq!(controller.report(), Report::default());
    assert!(controller.apply(&wired, Event::Report(Report::default())));

    assert!(!controller.apply(&wireless, Event::Report(held_inputs())));
    assert!(!controller.apply(&wireless, Event::Disconnected));

    assert_eq!(controller.report(), Report::default());
    assert_eq!(
        controller.connection(),
        Connection::Connected(Transport::Usb)
    );
}
