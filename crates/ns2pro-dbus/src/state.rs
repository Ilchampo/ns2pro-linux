//! Version 1 wire values. Never send private core bitsets or Rust enum ordinals.

use ns2pro_core as core;
use serde::{Deserialize, Serialize};
use serde_repr::{Deserialize_repr, Serialize_repr};
use zbus::zvariant::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize_repr, Deserialize_repr, Type)]
#[repr(u32)]
pub enum Source {
    Live = 0,
    Replay = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize_repr, Deserialize_repr, Type)]
#[repr(u32)]
pub enum Availability {
    Unavailable = 0,
    Ready = 1,
    PermissionDenied = 2,
}

/// Optional detail for a Bluetooth adapter or connection failure. Separate from the
/// v1 snapshot so existing clients keep decoding the three availability codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize_repr, Deserialize_repr, Type)]
#[repr(u32)]
pub enum BluetoothIssue {
    Unavailable = 0,
    Missing = 1,
    Disabled = 2,
    Denied = 3,
    Connect = 4,
    Services = 5,
    Characteristics = 6,
    Subscribe = 7,
    Initialize = 8,
    Reports = 9,
    Output = 10,
    NativeDenied = 11,
    OutputDenied = 12,
    OutputMissing = 13,
}

/// Detailed failure for the latest USB attempt. Never include device paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize_repr, Deserialize_repr, Type)]
#[repr(u32)]
pub enum UsbIssue {
    HidrawDenied = 0,
    NativeDenied = 1,
    ConfigurationDenied = 2,
    OutputDenied = 3,
    OutputMissing = 4,
    Output = 5,
    Busy = 6,
    Missing = 7,
    Timeout = 8,
    Protocol = 9,
    Io = 10,
}

// Keep the wire numbers independent of the model's declaration order.
macro_rules! model_enum {
    ($name:ident { $($variant:ident = $number:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize_repr, Deserialize_repr, Type)]
        #[repr(u32)]
        pub enum $name { $($variant = $number),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }

        impl From<core::$name> for $name {
            fn from(value: core::$name) -> Self {
                match value { $(core::$name::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for core::$name {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

model_enum!(Transport { Usb = 0, Bluetooth = 1 });

model_enum!(Button {
    A = 0, B = 1, X = 2, Y = 3, L = 4, R = 5, ZL = 6, ZR = 7,
    LeftStick = 8, RightStick = 9, Plus = 10, Minus = 11, Home = 12,
    Capture = 13, C = 14, GL = 15, GR = 16,
});

model_enum!(DPad {
    Neutral = 0, Up = 1, UpRight = 2, Right = 3, DownRight = 4,
    Down = 5, DownLeft = 6, Left = 7, UpLeft = 8,
});

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Device {
    /// Opaque handle valid only for this daemon owner.
    pub id: u64,
    pub label: String,
    pub transport: Transport,
    pub saved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Active {
    pub transport: Transport,

    /// False until the first valid report.
    pub connected: bool,

    /// Simulated controllers have no device handle.
    pub device_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Input {
    pub pressed: Vec<Button>,
    pub dpad: DPad,
    pub left: (i16, i16),
    pub right: (i16, i16),

    /// Remaining units and capacity on the controller's native scale.
    pub level: Option<(u8, u8)>,
    pub voltage_mv: Option<u16>,
    pub external_power: Option<bool>,
    pub charging: Option<bool>,
}

/// A battery tuple was present but could not represent a native reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid battery level")]
pub struct InvalidBatteryLevel;

impl Input {
    /// Validate the v1 tuple without treating an absent reading as an empty battery.
    /// A known zero is `Ok(Some(level))` with zero remaining units.
    pub fn battery_level(&self) -> Result<Option<core::BatteryLevel>, InvalidBatteryLevel> {
        self.level
            .map(|(remaining, capacity)| {
                core::BatteryLevel::new(remaining, capacity).ok_or(InvalidBatteryLevel)
            })
            .transpose()
    }
}

impl From<core::Report> for Input {
    fn from(report: core::Report) -> Self {
        Self {
            pressed: Button::ALL
                .iter()
                .copied()
                .filter(|button| report.buttons.contains((*button).into()))
                .collect(),
            dpad: report.dpad.into(),
            left: (report.left_stick.x, report.left_stick.y),
            right: (report.right_stick.x, report.right_stick.y),
            level: report
                .power
                .level
                .map(|level| (level.remaining(), level.capacity())),
            voltage_mv: report.power.voltage_mv,
            external_power: report.power.external_power,
            charging: report.power.charging,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Snapshot {
    pub revision: u64,
    pub source: Source,

    pub usb: Availability,
    pub bluetooth: Availability,
    pub discovering: bool,
    pub devices: Vec<Device>,

    /// None when disconnected, including between replay attempts.
    pub active: Option<Active>,
    pub input: Input,
}

impl Snapshot {
    /// Capture the connection and input together, including the core's neutral
    /// report while connecting or disconnected.
    pub fn update_controller(&mut self, controller: &core::Controller, device_id: Option<u64>) {
        use core::Connection;

        self.active = match controller.connection() {
            Connection::Disconnected => None,
            Connection::Connecting(transport) | Connection::Connected(transport) => Some(Active {
                transport: transport.into(),
                connected: matches!(controller.connection(), Connection::Connected(_)),
                device_id,
            }),
        };
        self.input = controller.report().into();
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            source: Source::Live,
            usb: Availability::Unavailable,
            bluetooth: Availability::Unavailable,
            discovering: false,
            devices: vec![],
            active: None,
            input: core::Report::default().into(),
        }
    }
}
