//! Decode a complete USB read or Bluetooth LE notification into one snapshot.
//! Only submit a successful result to the controller as `Event::Report`.
//! No device access, calibration or controller state is needed.
//!
//! ```
//! use ns2pro_core::{Controller, Event, Session};
//! use ns2pro_protocol::{decode_usb, DecodeError};
//!
//! fn on_usb_read(controller: &mut Controller, session: &Session, bytes: &[u8])
//!     -> Result<bool, DecodeError>
//! {
//!     let report = decode_usb(bytes)?;
//!     Ok(controller.apply(session, Event::Report(report)))
//! }
//! ```

use ns2pro_core::{BatteryLevel, Button, Buttons, DPad, Power, Report, Stick};

/// Common input notification (USB report 0x05).
pub const COMMON_UUID: &str = "ab7de9be-89fe-49ad-828f-118f09df7fd2";
/// Pro Controller input notification (USB report 0x09).
pub const PRO_UUID: &str = "7492866c-ec3e-4619-8258-32755ffcc0f8";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("missing USB report ID")]
    MissingReportId,
    #[error("unsupported USB input report ID {0:#04x}")]
    UnsupportedReportId(u8),
    #[error("unsupported Bluetooth input characteristic")]
    UnsupportedCharacteristic,
    #[error("expected 63 input payload bytes, received {0}")]
    InvalidLength(usize),
    #[error("motion data length {0} exceeds the 40-byte field")]
    InvalidMotionLength(u8),
    #[error("battery level {0} is outside 0..=9")]
    InvalidBatteryLevel(u8),
    #[error("opposing D-pad directions pressed simultaneously")]
    ConflictingDirections,
}

enum Layout {
    Common,
    Pro,
}

/// Decode one USB report including the leading report ID.
pub fn decode_usb(packet: &[u8]) -> Result<Report, DecodeError> {
    let (&id, payload) = packet.split_first().ok_or(DecodeError::MissingReportId)?;
    let layout = match id {
        0x05 => Layout::Common,
        0x09 => Layout::Pro,
        _ => return Err(DecodeError::UnsupportedReportId(id)),
    };
    decode(layout, payload)
}

/// Decode a GATT notification. The characteristic selects the layout, so the
/// first byte of the value is part of the counter even when it looks like an ID.
pub fn decode_ble(characteristic: &str, value: &[u8]) -> Result<Report, DecodeError> {
    let layout = if characteristic.eq_ignore_ascii_case(COMMON_UUID) {
        Layout::Common
    } else if characteristic.eq_ignore_ascii_case(PRO_UUID) {
        Layout::Pro
    } else {
        return Err(DecodeError::UnsupportedCharacteristic);
    };
    decode(layout, value)
}

fn decode(layout: Layout, payload: &[u8]) -> Result<Report, DecodeError> {
    let data: &[u8; 63] = payload
        .try_into()
        .map_err(|_| DecodeError::InvalidLength(payload.len()))?;
    match layout {
        Layout::Common => common(data),
        Layout::Pro => pro(data),
    }
}

// Offsets are relative to the payload. The layouts use different button bits
// even for the same physical face buttons.
fn common(data: &[u8; 63]) -> Result<Report, DecodeError> {
    let (right, center, left, grip) = (data[4], data[5], data[6], data[7]);
    let voltage = u16::from_le_bytes([data[31], data[32]]);
    let charging = match data[33] {
        0x34 => Some(true),
        0x20 => Some(false),
        _ => None,
    };

    Ok(Report {
        buttons: buttons([
            (Button::Y, right & 0x01),
            (Button::X, right & 0x02),
            (Button::B, right & 0x04),
            (Button::A, right & 0x08),
            (Button::R, right & 0x40),
            (Button::ZR, right & 0x80),
            (Button::Minus, center & 0x01),
            (Button::Plus, center & 0x02),
            (Button::RightStick, center & 0x04),
            (Button::LeftStick, center & 0x08),
            (Button::Home, center & 0x10),
            (Button::Capture, center & 0x20),
            (Button::C, center & 0x40),
            (Button::L, left & 0x40),
            (Button::ZL, left & 0x80),
            (Button::GR, grip & 0x01),
            (Button::GL, grip & 0x02),
        ]),
        dpad: dpad(left, [0x02, 0x04, 0x01, 0x08])?,
        left_stick: stick(data[10], data[11], data[12]),
        right_stick: stick(data[13], data[14], data[15]),
        power: Power {
            voltage_mv: (voltage != 0).then_some(voltage),
            charging,
            ..Power::default()
        },
    })
}

fn pro(data: &[u8; 63]) -> Result<Report, DecodeError> {
    if data[14] > 40 {
        return Err(DecodeError::InvalidMotionLength(data[14]));
    }
    let power = data[1];
    let raw_level = (power >> 2) & 0x0f;
    let level =
        BatteryLevel::new(raw_level, 9).ok_or(DecodeError::InvalidBatteryLevel(raw_level))?;
    let (right, left, center) = (data[2], data[3], data[4]);

    Ok(Report {
        buttons: buttons([
            (Button::B, right & 0x01),
            (Button::A, right & 0x02),
            (Button::Y, right & 0x04),
            (Button::X, right & 0x08),
            (Button::R, right & 0x10),
            (Button::ZR, right & 0x20),
            (Button::Plus, right & 0x40),
            (Button::RightStick, right & 0x80),
            (Button::L, left & 0x10),
            (Button::ZL, left & 0x20),
            (Button::Minus, left & 0x40),
            (Button::LeftStick, left & 0x80),
            (Button::Home, center & 0x01),
            (Button::Capture, center & 0x02),
            (Button::GR, center & 0x04),
            (Button::GL, center & 0x08),
            (Button::C, center & 0x10),
        ]),
        dpad: dpad(left, [0x08, 0x02, 0x01, 0x04])?,
        left_stick: stick(data[5], data[6], data[7]),
        right_stick: stick(data[8], data[9], data[10]),
        power: Power {
            level: Some(level),
            external_power: Some(power & 1 != 0),
            charging: Some(power & 2 != 0),
            voltage_mv: None,
        },
    })
}

fn buttons(fields: [(Button, u8); 17]) -> Buttons {
    let mut held = Buttons::default();
    for (button, bits) in fields {
        held.set(button, bits != 0);
    }
    held
}

// Masks run clockwise from Up in both layouts.
fn dpad(byte: u8, masks: [u8; 4]) -> Result<DPad, DecodeError> {
    Ok(match masks.map(|mask| byte & mask != 0) {
        [false, false, false, false] => DPad::Neutral,
        [true, false, false, false] => DPad::Up,
        [true, true, false, false] => DPad::UpRight,
        [false, true, false, false] => DPad::Right,
        [false, true, true, false] => DPad::DownRight,
        [false, false, true, false] => DPad::Down,
        [false, false, true, true] => DPad::DownLeft,
        [false, false, false, true] => DPad::Left,
        [true, false, false, true] => DPad::UpLeft,
        _ => return Err(DecodeError::ConflictingDirections),
    })
}

// Two unsigned 12-bit axes share the middle byte. Use the nominal center
// until hardware calibration is available. Positive Y points up.
fn stick(low: u8, shared: u8, high: u8) -> Stick {
    let x = i16::from(low) | (i16::from(shared & 0x0f) << 8);
    let y = i16::from(shared >> 4) | (i16::from(high) << 4);
    Stick {
        x: x - 2048,
        y: y - 2048,
    }
}
