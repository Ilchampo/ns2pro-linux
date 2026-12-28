use std::collections::HashSet;

use ns2pro_core::{Button, Buttons, DPad, Power, Stick};
use ns2pro_fixtures::{Rejection, synthetic};

#[test]
fn every_case_has_unique_wire_inputs_and_matching_framing() {
    let cases = synthetic();
    let mut names = HashSet::new();
    let mut usb = HashSet::new();
    let mut ble = HashSet::new();

    for case in &cases {
        assert!(names.insert(&case.name), "{}", case.name);
        assert!(usb.insert(&case.usb), "{}", case.name);
        assert!(
            ble.insert((case.characteristic, &case.notification)),
            "{}",
            case.name
        );

        let (&id, payload) = case.usb.split_first().unwrap();
        assert!(case.name.starts_with(&format!("synthetic/{id:02x}/")));
        assert_eq!(payload, case.notification, "{}", case.name);

        let uuid = match id {
            0x05 => "ab7de9be-89fe-49ad-828f-118f09df7fd2",
            0x09 => "7492866c-ec3e-4619-8258-32755ffcc0f8",
            0x07 => "cc1bbbb5-7354-4d32-a716-a81cb241a32a",
            _ => panic!("unexpected report ID in {}", case.name),
        };
        assert_eq!(case.characteristic, uuid);

        if case.expected.is_ok() {
            assert_eq!(payload.len(), 63);
            assert_eq!(payload[0], 0x42); // Counter, not a second report ID.
        }
    }
}

#[test]
fn individual_buttons_use_distinct_single_bits_in_both_layouts() {
    let cases = synthetic();

    for id in [0x05, 0x09] {
        let mut masks = HashSet::new();
        let mut states = Vec::new();

        for case in cases
            .iter()
            .filter(|c| c.usb[0] == id && c.name.contains("/button-"))
        {
            let bits = if id == 0x05 {
                &case.notification[4..8]
            } else {
                &case.notification[2..5]
            };
            assert_eq!(bits.iter().map(|b| b.count_ones()).sum::<u32>(), 1);
            assert!(masks.insert(bits), "{}", case.name);

            let buttons = case.expected.unwrap().buttons;
            assert_ne!(buttons, Buttons::default());
            assert!(!states.contains(&buttons));
            states.push(buttons);
        }

        assert_eq!(states.len(), 17);
    }
}

#[test]
fn stick_and_dpad_scenarios_match_across_layouts() {
    let cases = synthetic();

    for (id, stick_offset) in [(0x05, 10), (0x09, 5)] {
        let find = |scenario: &str| {
            let name = format!("synthetic/{id:02x}/{scenario}");
            cases.iter().find(|c| c.name == name).unwrap()
        };

        let idle = find("idle").expected.unwrap();
        assert_eq!(idle.left_stick, Stick::default());
        assert_eq!(idle.right_stick, Stick::default());
        assert_eq!(find("dpad-UpLeft").expected.unwrap().dpad, DPad::UpLeft);

        let limits = find("limits").expected.unwrap();
        assert_eq!(limits.left_stick, Stick { x: -2048, y: 2047 });
        assert_eq!(limits.right_stick, Stick { x: 2047, y: -2048 });

        // Little-endian packed 0x123 / 0xabc, with center 0x800.
        let mixed = find("asymmetric");
        assert_eq!(
            &mixed.notification[stick_offset..stick_offset + 3],
            &[0x23, 0xc1, 0xab]
        );
        assert_eq!(
            mixed.expected.unwrap().left_stick,
            Stick {
                x: 0x123 - 0x800,
                y: 0xabc - 0x800
            }
        );
    }
}

#[test]
fn pro_gl_and_power_cases_have_explicit_expected_values() {
    let cases = synthetic();
    let find = |name| cases.iter().find(|c| c.name == name).unwrap();

    let gl = find("synthetic/09/button-GL");
    assert_eq!(&gl.usb[..6], &[0x09, 0x42, 0x18, 0, 0, 0x08]);
    assert!(gl.expected.unwrap().buttons.contains(Button::GL));

    let power = |name| find(name).expected.unwrap().power;
    assert_eq!(power("synthetic/05/idle"), Power::default());
    assert_eq!(power("synthetic/09/empty").level.unwrap().remaining(), 0);

    let charging = power("synthetic/09/charging");
    assert_eq!(charging.charging, Some(true));
    assert_eq!(charging.level.unwrap().capacity(), 9);

    let full = power("synthetic/09/full-plugged-in");
    assert_eq!(full.external_power, Some(true));
    assert_eq!(full.charging, Some(false));
}

#[test]
fn invalid_cases_isolate_truncation_wrong_device_and_motion_overflow() {
    let mut short = Vec::new();
    let mut unsupported = Vec::new();
    let mut malformed = Vec::new();

    for case in synthetic() {
        match case.expected {
            Err(Rejection::TooShort) => short.push((case.usb[0], case.notification.len())),
            Err(Rejection::Unsupported) => unsupported.push((case.usb[0], case.notification.len())),
            Err(Rejection::Malformed) => malformed.push((case.usb[0], case.notification[14])),
            Ok(_) => {}
        }
    }

    assert_eq!(short, [(0x05, 15), (0x09, 10)]);
    assert_eq!(unsupported, [(0x07, 63)]);
    assert_eq!(malformed, [(0x09, 41)]);
}
