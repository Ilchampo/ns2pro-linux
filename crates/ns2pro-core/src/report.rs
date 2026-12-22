//! Decoded controller values shared by live and replayed sessions.

/// Physical button labels, independent of the wire format and game mappings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L,
    R,
    ZL,
    ZR,
    LeftStick,
    RightStick,
    Plus,
    Minus,
    Home,
    Capture,
    C,
    GL,
    GR,
}

/// A set of simultaneously held buttons. Its bits are private to this crate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buttons(u32);

impl Buttons {
    pub fn set(&mut self, button: Button, pressed: bool) {
        let mask = 1 << button as u32;
        if pressed {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }

    pub fn contains(self, button: Button) -> bool {
        self.0 & (1 << button as u32) != 0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DPad {
    #[default]
    Neutral,
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

/// Centered at (0, 0), with positive X to the right and positive Y up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stick {
    pub x: i16,
    pub y: i16,
}

/// Battery reading in the source's own units. Zero is a known empty battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryLevel {
    remaining: u8,
    capacity: u8,
}

impl BatteryLevel {
    /// For example, three out of four bars is represented by `new(3, 4)`.
    pub fn new(remaining: u8, capacity: u8) -> Option<Self> {
        (capacity > 0 && remaining <= capacity).then_some(Self {
            remaining,
            capacity,
        })
    }

    pub fn remaining(self) -> u8 {
        self.remaining
    }

    pub fn capacity(self) -> u8 {
        self.capacity
    }
}

/// Each reading is independently optional. External power can be present
/// even when the battery has finished charging.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Power {
    pub level: Option<BatteryLevel>,
    /// Raw battery voltage in millivolts, independent of any charge estimate.
    pub voltage_mv: Option<u16>,
    pub charging: Option<bool>,
    pub external_power: Option<bool>,
}

/// A complete snapshot. The default releases all controls and clears power data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub buttons: Buttons,
    pub dpad: DPad,
    pub left_stick: Stick,
    pub right_stick: Stick,
    pub power: Power,
}
