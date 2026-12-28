//! One Linux output slot. The input is the core report already captured in
//! the daemon snapshot, before any notifications can be dropped for slow clients.

use crate::Mode;
use std::io;

use evdev::{
    AbsoluteAxisCode as Axis, AbsoluteAxisEvent, BusType, InputEvent, KeyCode as Key, KeyEvent,
};
use ns2pro_core::Stick;
use ns2pro_dbus::{Button, DPad, Input, Snapshot, Source};

const BUTTONS: [(Button, Key); 17] = [
    (Button::B, Key::BTN_SOUTH),
    (Button::A, Key::BTN_EAST),
    (Button::X, Key::BTN_NORTH),
    (Button::Y, Key::BTN_WEST),
    (Button::L, Key::BTN_TL),
    (Button::R, Key::BTN_TR),
    (Button::ZL, Key::BTN_TL2),
    (Button::ZR, Key::BTN_TR2),
    (Button::Minus, Key::BTN_SELECT),
    (Button::Plus, Key::BTN_START),
    (Button::Home, Key::BTN_MODE),
    (Button::LeftStick, Key::BTN_THUMBL),
    (Button::RightStick, Key::BTN_THUMBR),
    (Button::Capture, Key::BTN_TRIGGER_HAPPY1),
    (Button::C, Key::BTN_TRIGGER_HAPPY2),
    (Button::GL, Key::BTN_TRIGGER_HAPPY3),
    (Button::GR, Key::BTN_TRIGGER_HAPPY4),
];

// X reaches the negative limit and inverted Y reaches the positive limit.
// Advertise the same symmetric range for both.
const STICK_LIMIT: i32 = Stick::RAW_CENTER as i32;
const AXES: [(Axis, i32); 6] = [
    (Axis::ABS_X, STICK_LIMIT),
    (Axis::ABS_Y, STICK_LIMIT),
    (Axis::ABS_RX, STICK_LIMIT),
    (Axis::ABS_RY, STICK_LIMIT),
    (Axis::ABS_HAT0X, 1),
    (Axis::ABS_HAT0Y, 1),
];

#[derive(Default)]
struct Frame {
    keys: [bool; BUTTONS.len()],
    axes: [i32; AXES.len()],
}

impl Frame {
    fn from_input(input: &Input) -> Self {
        use DPad::*;

        let (x, y) = match input.dpad {
            Neutral => (0, 0),
            Up => (0, -1),
            UpRight => (1, -1),
            Right => (1, 0),
            DownRight => (1, 1),
            Down => (0, 1),
            DownLeft => (-1, 1),
            Left => (-1, 0),
            UpLeft => (-1, -1),
        };

        // Clamp in controller units, then widen before inverting Y for Linux.
        let stick = |v: i16| i32::from(v.clamp(Stick::AXIS_MIN, Stick::AXIS_MAX));

        Self {
            keys: BUTTONS.map(|(button, _)| input.pressed.contains(&button)),
            axes: [
                stick(input.left.0),
                -stick(input.left.1),
                stick(input.right.0),
                -stick(input.right.1),
                x,
                y,
            ],
        }
    }

    fn events(&self, previous: Option<&Self>) -> Vec<InputEvent> {
        let mut events = Vec::new();

        for (i, (_, key)) in BUTTONS.iter().enumerate() {
            if previous.is_none_or(|old| old.keys[i] != self.keys[i]) {
                events.push(*KeyEvent::new(*key, i32::from(self.keys[i])));
            }
        }

        for (i, (axis, _)) in AXES.iter().enumerate() {
            if previous.is_none_or(|old| old.axes[i] != self.axes[i]) {
                events.push(*AbsoluteAxisEvent::new(*axis, self.axes[i]));
            }
        }

        events
    }
}

type Writer = Box<dyn FnMut(&[InputEvent]) -> io::Result<()> + Send>;

/// Native Linux input for the selected controller. Probe errors stay errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeInput {
    /// No current probe result, for example after a disconnect.
    Unknown,
    Usable,
    /// A successful probe found no usable native gamepad.
    Unavailable,
}

/// Only the recovery category may leave the output layer, never OS error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputError {
    Denied,
    Missing,
    Failed,
}

impl From<io::Error> for OutputError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::NotFound => Self::Missing,
            _ => Self::Failed,
        }
    }
}

pub fn native(path: &std::path::Path, bus: BusType) -> io::Result<bool> {
    let device = evdev::Device::from_fd(std::fs::File::open(path)?.into())?;
    let id = device.input_id();
    if id.bus_type() != bus || id.vendor() != 0x057e || id.product() != 0x2069 {
        return Ok(false);
    }

    let keys = [
        Key::BTN_SOUTH,
        Key::BTN_EAST,
        Key::BTN_NORTH,
        Key::BTN_WEST,
        Key::BTN_TL,
        Key::BTN_TR,
        Key::BTN_TL2,
        Key::BTN_TR2,
    ];
    let axes = [
        Axis::ABS_X,
        Axis::ABS_Y,
        Axis::ABS_RX,
        Axis::ABS_RY,
        Axis::ABS_HAT0X,
        Axis::ABS_HAT0Y,
    ];

    if device
        .supported_keys()
        .is_some_and(|set| keys.iter().all(|k| set.contains(*k)))
        && device
            .supported_absolute_axes()
            .is_some_and(|set| axes.iter().all(|a| set.contains(*a)))
    {
        // Require working kernel state queries, even with the controls at rest.
        device.get_key_state()?;
        device.get_abs_state()?;
        return Ok(true);
    }

    Ok(false)
}

#[cfg(test)]
fn open() -> io::Result<Writer> {
    panic!("unexpected uinput access, install a scripted writer in the test");
}

#[cfg(not(test))]
fn open() -> io::Result<Writer> {
    use evdev::{AbsInfo, AttributeSet, InputId, UinputAbsSetup, uinput::VirtualDevice};

    let keys: AttributeSet<_> = BUTTONS.iter().map(|&(_, key)| key).collect();
    let mut builder = VirtualDevice::builder()?
        .name("NS2Pro Virtual Gamepad")
        .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 1))
        .with_keys(&keys)?;

    for (axis, limit) in AXES {
        let info = AbsInfo::new(0, -limit, limit, 0, 0, 0);
        builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, info))?;
    }

    let mut device = builder.build()?;
    Ok(Box::new(move |events| device.emit(events)))
}

struct Pad {
    write: Writer,
    last: Option<Frame>,

    // A button already down on the old transport needs a release before
    // the same physical press can trigger another Linux key-down.
    held: [bool; BUTTONS.len()],
    hat: [i32; 2],
}

impl Pad {
    fn new(write: Writer) -> Self {
        Self {
            write,
            last: Some(Frame::default()),
            held: [false; BUTTONS.len()],
            hat: [0; 2],
        }
    }

    fn handoff(&mut self) -> io::Result<()> {
        if let Some(previous) = &self.last {
            for (held, down) in self.held.iter_mut().zip(previous.keys) {
                *held |= down;
            }

            for (held, value) in self.hat.iter_mut().zip(&previous.axes[4..]) {
                if *value != 0 {
                    *held = *value;
                }
            }
        }

        self.send(Frame::default())
    }

    fn input(&mut self, mut frame: Frame) -> io::Result<()> {
        for (down, held) in frame.keys.iter_mut().zip(&mut self.held) {
            *held &= *down;
            *down &= !*held;
        }

        for (value, held) in frame.axes[4..].iter_mut().zip(&mut self.hat) {
            if *value == *held {
                *value = 0;
            } else {
                *held = 0;
            }
        }

        self.send(frame)
    }

    fn send(&mut self, frame: Frame) -> io::Result<()> {
        let events = frame.events(self.last.as_ref());
        if !events.is_empty() {
            // A failed write may already have applied part of a frame.
            // In that case Drop must reset every capability.
            self.last = None;
            (self.write)(&events)?;
            self.last = Some(frame);
        }

        Ok(())
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        let _ = self.send(Frame::default());
        // Dropping the writer closes the uinput fd even if the reset failed.
    }
}

pub struct Gamepad {
    mode: Mode,
    pad: Option<Pad>,
}

impl Gamepad {
    pub fn new(mode: Mode) -> Self {
        Self { mode, pad: None }
    }

    /// Release before switching sources. Preserve the same uinput fd for
    /// games that opened it once. A failed reset must retire that fd.
    pub fn handoff(&mut self) {
        if let Some(mut pad) = self.pad.take() {
            if pad.handoff().is_ok() {
                self.pad = Some(pad);
            }
        }
    }

    /// Recheck on every report, even when the controls haven't changed.
    pub fn update(&mut self, state: &Snapshot, native: NativeInput) -> Result<(), OutputError> {
        self.update_with(state, native, open)
    }

    fn update_with(
        &mut self,
        state: &Snapshot,
        native: NativeInput,
        create: impl FnOnce() -> io::Result<Writer>,
    ) -> Result<(), OutputError> {
        let connected = state.active.as_ref().is_some_and(|active| active.connected);
        let enabled = match state.source {
            Source::Live => {
                self.mode == Mode::Live && connected && native == NativeInput::Unavailable
            }
            // One device for the entire development replay. Keep its slot
            // neutral between scripted attempts so games needn't reopen it.
            Source::Replay => self.mode == Mode::ReplayUinput,
        };

        if !enabled {
            if let Some(mut pad) = self.pad.take() {
                pad.send(Frame::default())?;
            }
            return Ok(());
        }

        // Take ownership until the write succeeds. On any error the pad
        // releases its controls and closes before returning to the caller.
        let mut pad = match self.pad.take() {
            Some(pad) => pad,
            None => Pad::new(create()?),
        };

        pad.input(if connected {
            Frame::from_input(&state.input)
        } else {
            Frame::default()
        })?;

        self.pad = Some(pad);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
