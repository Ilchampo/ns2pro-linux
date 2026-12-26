//! Paired synthetic USB and Bluetooth inputs. See the crate README for sources
//! and the assumptions behind the expected values.

use ns2pro_core::{BatteryLevel, Button, DPad, Power, Report, Stick};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    TooShort,
    Unsupported,
    Malformed,
}

/// Two wire representations of the same scenario. An error means that neither
/// representation should produce a report or update the controller.
#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,

    /// Complete USB read, including its report ID.
    pub usb: Vec<u8>,

    /// GATT characteristic UUID identifying the Bluetooth report layout.
    pub characteristic: &'static str,

    /// Notification value, without the USB report ID.
    pub notification: Vec<u8>,

    pub expected: Result<Report, Rejection>,
}

const COMMON: (u8, &str) = (0x05, "ab7de9be-89fe-49ad-828f-118f09df7fd2");
const PRO: (u8, &str) = (0x09, "7492866c-ec3e-4619-8258-32755ffcc0f8");
const JOYCON_LEFT: (u8, &str) = (0x07, "cc1bbbb5-7354-4d32-a716-a81cb241a32a");

fn pair(
    (id, characteristic): (u8, &'static str),
    name: &str,
    payload: &[u8],
    expected: Result<Report, Rejection>,
) -> Case {
    Case {
        name: format!("synthetic/{id:02x}/{name}"),
        usb: [&[id], payload].concat(),
        characteristic,
        notification: payload.to_vec(),
        expected,
    }
}

// Offsets in the tables below are relative to the payload, excluding the USB ID.
// Keep the bytes literal and separate from the expected state. No codec is used.
fn common_idle() -> [u8; 63] {
    let mut data = [0; 63];
    data[0] = 0x42;
    data[10..16].copy_from_slice(&[0x00, 0x08, 0x80, 0x00, 0x08, 0x80]);
    data[41] = 1;

    data
}

fn pro_idle() -> [u8; 63] {
    let mut data = [0; 63];
    data[..12].copy_from_slice(&[
        0x42, 0x18, 0, 0, 0, 0x00, 0x08, 0x80, 0x00, 0x08, 0x80, 0x30,
    ]);

    data
}

fn powered(level: u8, external: bool, charging: bool) -> Power {
    Power {
        level: Some(BatteryLevel::new(level, 9).unwrap()),
        voltage_mv: None,
        external_power: Some(external),
        charging: Some(charging),
    }
}

// Both layouts describe identical controls but supply different power data.
fn controls(name: &str, common: &[u8], pro: &[u8], mut expected: Report) -> [Case; 2] {
    let common_case = pair(COMMON, name, common, Ok(expected));
    expected.power = powered(6, false, false);

    [common_case, pair(PRO, name, pro, Ok(expected))]
}

/// Synthetic inputs and independent expectations for both transports.
pub fn synthetic() -> Vec<Case> {
    let common = common_idle();
    let pro = pro_idle();
    let mut cases = Vec::from(controls("idle", &common, &pro, Report::default()));

    // Button, common (offset, mask), Pro (offset, mask).
    for (button, (common_byte, common_mask), (pro_byte, pro_mask)) in [
        (Button::A, (4, 0x08), (2, 0x02)),
        (Button::B, (4, 0x04), (2, 0x01)),
        (Button::X, (4, 0x02), (2, 0x08)),
        (Button::Y, (4, 0x01), (2, 0x04)),
        (Button::L, (6, 0x40), (3, 0x10)),
        (Button::R, (4, 0x40), (2, 0x10)),
        (Button::ZL, (6, 0x80), (3, 0x20)),
        (Button::ZR, (4, 0x80), (2, 0x20)),
        (Button::LeftStick, (5, 0x08), (3, 0x80)),
        (Button::RightStick, (5, 0x04), (2, 0x80)),
        (Button::Plus, (5, 0x02), (2, 0x40)),
        (Button::Minus, (5, 0x01), (3, 0x40)),
        (Button::Home, (5, 0x10), (4, 0x01)),
        (Button::Capture, (5, 0x20), (4, 0x02)),
        (Button::C, (5, 0x40), (4, 0x10)),
        (Button::GL, (7, 0x02), (4, 0x08)),
        (Button::GR, (7, 0x01), (4, 0x04)),
    ] {
        let mut c = common;
        let mut p = pro;
        c[common_byte] = common_mask;
        p[pro_byte] = pro_mask;

        let name = format!("button-{button:?}");
        let mut expected = Report::default();
        expected.buttons.set(button, true);

        cases.extend(controls(&name, &c, &p, expected));
    }

    for (direction, common_bits, pro_bits) in [
        (DPad::Up, 0x02, 0x08),
        (DPad::Right, 0x04, 0x02),
        (DPad::Down, 0x01, 0x01),
        (DPad::Left, 0x08, 0x04),
        (DPad::UpRight, 0x06, 0x0a),
        (DPad::DownRight, 0x05, 0x03),
        (DPad::DownLeft, 0x09, 0x05),
        (DPad::UpLeft, 0x0a, 0x0c),
    ] {
        let mut c = common;
        let mut p = pro;
        c[6] = common_bits;
        p[3] = pro_bits;

        let name = format!("dpad-{direction:?}");
        let expected = Report {
            dpad: direction,
            ..Report::default()
        };

        cases.extend(controls(&name, &c, &p, expected));
    }

    for (name, packed, left_stick, right_stick) in [
        (
            "near-center",
            [0x01, 0xf8, 0x7f, 0xff, 0x17, 0x80],
            Stick { x: 1, y: -1 },
            Stick { x: -1, y: 1 },
        ),
        (
            "asymmetric",
            [0x23, 0xc1, 0xab, 0x87, 0x49, 0x65],
            Stick { x: -1757, y: 700 },
            Stick { x: 391, y: -428 },
        ),
        (
            "limits",
            [0x00, 0xf0, 0xff, 0xff, 0x0f, 0x00],
            Stick { x: -2048, y: 2047 },
            Stick { x: 2047, y: -2048 },
        ),
        (
            "opposite-limits",
            [0xff, 0x0f, 0x00, 0x00, 0xf0, 0xff],
            Stick { x: 2047, y: -2048 },
            Stick { x: -2048, y: 2047 },
        ),
    ] {
        let mut c = common;
        let mut p = pro;
        c[10..16].copy_from_slice(&packed);
        p[5..11].copy_from_slice(&packed);

        let expected = Report {
            left_stick,
            right_stick,
            ..Report::default()
        };

        cases.extend(controls(name, &c, &p, expected));
    }

    for (name, bits, power) in [
        ("empty", 0x00, powered(0, false, false)),
        ("charging", 0x0f, powered(3, true, true)),
        ("full-plugged-in", 0x25, powered(9, true, false)),
    ] {
        let mut p = pro;
        p[1] = bits;

        let expected = Report {
            power,
            ..Report::default()
        };

        cases.push(pair(PRO, name, &p, Ok(expected)));
    }

    let mut malformed = pro;
    malformed[14] = 41; // Only 40 bytes are available for motion data.

    cases.extend([
        pair(
            COMMON,
            "short-stick",
            &common[..15],
            Err(Rejection::TooShort),
        ),
        pair(PRO, "short-stick", &pro[..10], Err(Rejection::TooShort)),
        pair(
            JOYCON_LEFT,
            "wrong-device",
            &pro,
            Err(Rejection::Unsupported),
        ),
        pair(
            PRO,
            "motion-overflow",
            &malformed,
            Err(Rejection::Malformed),
        ),
    ]);

    cases
}

/// Pro reports for a held press, followed by a malformed idle packet.
/// The last packet would release A if a decoder accepted it.
pub fn replay_frames() -> [Case; 5] {
    let mut data = pro_idle();
    let mut expected = Report {
        power: powered(6, false, false),
        ..Report::default()
    };
    let idle = pair(PRO, "idle", &data, Ok(expected));

    data[0] += 1;
    data[2] = 0x02;
    expected.buttons.set(Button::A, true);
    let press = pair(PRO, "press-A", &data, Ok(expected));

    data[0] += 1;
    data[6] = 0x0c; // Packed X = 0xc00, Y stays centered.
    expected.left_stick.x = 1024;
    let moved = pair(PRO, "move-stick", &data, Ok(expected));

    data[0] += 1;
    data[1] = 0x14;
    expected.power = powered(5, false, false);
    let battery = pair(PRO, "battery-change", &data, Ok(expected));

    let mut invalid = pro_idle();
    invalid[0] = data[0] + 1;
    invalid[14] = 41;
    let malformed = pair(PRO, "malformed", &invalid, Err(Rejection::Malformed));

    [idle, press, moved, battery, malformed]
}
