use ns2pro_core::{Button, Controller, DPad, Event, Power, Report, Transport};
use ns2pro_fixtures::{Rejection, synthetic};
use ns2pro_protocol::{COMMON_UUID, DecodeError, PRO_UUID, decode_ble, decode_usb};

fn check_result(
    name: &str,
    expected: Result<Report, Rejection>,
    actual: Result<Report, DecodeError>,
) {
    match (expected, actual) {
        (Ok(want), Ok(got)) => assert_eq!(got, want, "{name}"),
        (Err(Rejection::TooShort), Err(DecodeError::InvalidLength(n))) if n < 63 => {}
        (
            Err(Rejection::Unsupported),
            Err(DecodeError::UnsupportedReportId(_) | DecodeError::UnsupportedCharacteristic),
        ) => {}
        (Err(Rejection::Malformed), Err(DecodeError::InvalidMotionLength(41))) => {}
        _ => panic!("{name}: expected {expected:?}, got {actual:?}"),
    }
}

#[test]
fn both_transports_match_every_independent_fixture() {
    for case in synthetic() {
        check_result(&case.name, case.expected, decode_usb(&case.usb));
        check_result(
            &case.name,
            case.expected,
            decode_ble(case.characteristic, &case.notification),
        );
    }
}

#[test]
fn rejected_packets_leave_the_last_good_report_intact() {
    let mut controller = Controller::default();
    let session = controller.begin(Transport::Usb);

    let mut good = Report::default();
    good.buttons.set(Button::GL, true);
    good.left_stick.x = 1024;
    good.power.external_power = Some(true);
    assert!(controller.apply(&session, Event::Report(good)));

    for case in synthetic()
        .into_iter()
        .filter(|case| case.expected.is_err())
    {
        for result in [
            decode_usb(&case.usb),
            decode_ble(case.characteristic, &case.notification),
        ] {
            let applied = result.map(|report| controller.apply(&session, Event::Report(report)));

            assert!(applied.is_err(), "{}", case.name);
            assert_eq!(controller.report(), good, "{}", case.name);
        }
    }
}

#[test]
fn wrong_framing_and_every_truncated_prefix_are_rejected() {
    assert_eq!(decode_usb(&[]), Err(DecodeError::MissingReportId));
    assert_eq!(
        decode_usb(&[0xff]),
        Err(DecodeError::UnsupportedReportId(0xff))
    );
    assert_eq!(
        decode_ble("unknown", &[0; 63]),
        Err(DecodeError::UnsupportedCharacteristic)
    );

    for (id, uuid) in [(5, COMMON_UUID), (9, PRO_UUID)] {
        let mut packet = [0u8; 65];
        packet[0] = id;

        for len in (0..63).chain([64]) {
            let error = Err(DecodeError::InvalidLength(len));
            assert_eq!(decode_usb(&packet[..=len]), error);
            assert_eq!(decode_ble(uuid, &packet[1..=len]), error);
        }
    }
}

#[test]
fn multiple_held_buttons_and_diagonals_survive_both_layouts() {
    let mut common = [0; 64];
    common[0] = 5;
    common[5..9].copy_from_slice(&[0x08, 0x40, 0x86, 0x03]);

    let mut pro = [0; 63];
    pro[0] = 9; // Counter happens to match the USB report ID.
    pro[2..5].copy_from_slice(&[0x02, 0x2a, 0x1c]);

    let usb = decode_usb(&common).unwrap();
    let ble = decode_ble(&PRO_UUID.to_ascii_uppercase(), &pro).unwrap();

    for button in [Button::A, Button::ZL, Button::GL, Button::GR, Button::C] {
        assert!(usb.buttons.contains(button));
    }

    assert_eq!(usb.buttons, ble.buttons);
    assert_eq!(usb.dpad, DPad::UpRight);
    assert_eq!(usb.dpad, ble.dpad);
}

// Send identical synthetic telemetry through both transport entry points.
// Only USB includes the leading report ID.
fn decode_power(id: u8, uuid: &str, data: &[u8; 63]) -> Result<Power, DecodeError> {
    let mut usb = [0; 64];
    usb[0] = id;
    usb[1..].copy_from_slice(data);

    let result = decode_ble(uuid, data).map(|report| report.power);
    assert_eq!(decode_usb(&usb).map(|report| report.power), result);

    result
}

#[test]
fn common_power_keeps_voltage_and_never_guesses_a_level() {
    let mut data = [0; 63];
    data[31..33].copy_from_slice(&3850u16.to_le_bytes());

    for (code, charging) in [(0x34, Some(true)), (0x20, Some(false)), (0xff, None)] {
        data[33] = code;
        assert_eq!(
            decode_power(0x05, COMMON_UUID, &data).unwrap(),
            Power {
                voltage_mv: Some(3850),
                charging,
                ..Power::default()
            }
        );
    }
}

#[test]
fn pro_power_keeps_the_scale_and_flags_independent() {
    let mut data = [0; 63];

    for byte in 0u8..=255 {
        data[1] = byte;
        let result = decode_power(0x09, PRO_UUID, &data);
        let level = (byte >> 2) & 15;

        if level > 9 {
            assert_eq!(result, Err(DecodeError::InvalidBatteryLevel(level)));
            continue;
        }

        let power = result.unwrap();
        let reading = power.level.unwrap();

        assert_eq!((reading.remaining(), reading.capacity()), (level, 9));
        assert_eq!(power.voltage_mv, None);
        assert_eq!(power.external_power, Some(byte & 1 != 0));
        assert_eq!(power.charging, Some(byte & 2 != 0));
    }
}

#[test]
fn impossible_directions_and_motion_overflow_are_errors() {
    for (uuid, offset, opposite) in [(COMMON_UUID, 6, 0x0c), (PRO_UUID, 3, 0x09)] {
        let mut data = [0; 63];
        data[offset] = opposite;
        assert_eq!(
            decode_ble(uuid, &data),
            Err(DecodeError::ConflictingDirections)
        );
    }

    let mut pro = [0; 63];
    pro[14] = 40;
    assert!(decode_ble(PRO_UUID, &pro).is_ok());

    pro[14] = 255;
    assert_eq!(
        decode_ble(PRO_UUID, &pro),
        Err(DecodeError::InvalidMotionLength(255))
    );
}
