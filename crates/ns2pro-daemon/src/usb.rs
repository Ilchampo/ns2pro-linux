//! One blocking USB worker. No discovery, HID reads or bulk transfers under
//! the service lock. A cancelled attempt cannot publish into its replacement.

mod hidraw;
mod linux;

use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crate::{
    gamepad::{NativeInput, OutputError},
    playback::Playback,
};
use ns2pro_core::{Report, Session};
use ns2pro_dbus::{Device, Transport, UsbIssue};

const SCAN: Duration = Duration::from_millis(250);
const HID_RETRIES: usize = 4;
const PROBE: Duration = Duration::from_millis(200);
const TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    Missing,
    Denied,
    NativeDenied,
    ConfigurationDenied,
    OutputDenied,
    OutputMissing,
    Output,
    Timeout,
    Removed,
    Protocol,
    Io,
    Cancelled,
}

impl From<OutputError> for Error {
    fn from(error: OutputError) -> Self {
        match error {
            OutputError::Denied => Self::OutputDenied,
            OutputError::Missing => Self::OutputMissing,
            OutputError::Failed => Self::Output,
        }
    }
}

impl Error {
    pub fn issue(self) -> Option<UsbIssue> {
        Some(match self {
            Self::Busy => UsbIssue::Busy,
            Self::Missing => UsbIssue::Missing,
            Self::Denied => UsbIssue::HidrawDenied,
            Self::NativeDenied => UsbIssue::NativeDenied,
            Self::ConfigurationDenied => UsbIssue::ConfigurationDenied,
            Self::OutputDenied => UsbIssue::OutputDenied,
            Self::OutputMissing => UsbIssue::OutputMissing,
            Self::Output => UsbIssue::Output,
            Self::Timeout => UsbIssue::Timeout,
            Self::Protocol => UsbIssue::Protocol,
            Self::Io => UsbIssue::Io,
            Self::Removed | Self::Cancelled => return None,
        })
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Busy => "configuration interface busy, close other controller software and retry",
            Self::Missing => "missing USB configuration interface or bulk endpoints",
            Self::Denied => "controller hidraw read denied",
            Self::NativeDenied => "controller evdev capability check denied",
            Self::ConfigurationDenied => "controller USB configuration access denied",
            Self::OutputMissing => "virtual gamepad unavailable, check the uinput module",
            Self::OutputDenied => "check the daemon user's read/write access to /dev/uinput",
            Self::Output => "cannot create or update gamepad, check that uinput is available",
            Self::Timeout => "no valid USB input or reply, reconnect with a data cable",
            Self::Removed => "controller removed",
            Self::Protocol => "invalid USB configuration reply",
            Self::Io => "USB transfer failed, reconnect the controller",
            Self::Cancelled => "connection cancelled",
        }
    }
}

type Result<T> = std::result::Result<T, Error>;

trait Config {
    fn write(&mut self, packet: &[u8]) -> Result<usize>;
    fn reply(&mut self, buffer: &mut [u8]) -> Result<usize>;
}

trait Input {
    type Claim: Config;

    fn native(&self) -> Result<NativeInput>;
    fn claim(&self) -> Result<Self::Claim>;
    fn read(&mut self, timeout: Duration, buffer: &mut [u8]) -> Result<usize>;
}

// Linux v7.4 hid-nintendo{,-switch2-usb}.c. Only enable buttons and
// analog input. No flash access, pairing, LEDs or rumble commands.
fn configure(mut claim: impl Config, current: &impl Fn() -> bool) -> Result<()> {
    let commands: &[(u8, u8, &[u8])] = &[
        (0x0c, 0x02, &[3, 0, 0, 0]), // feature mask
        (0x0c, 0x04, &[3, 0, 0, 0]), // enable features
        (0x03, 0x0a, &[9, 0, 0, 0]), // Pro report
        (0x03, 0x0d, &[1, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
    ];

    for &(command, sub, data) in commands {
        if !current() {
            return Err(Error::Cancelled);
        }

        let mut request = vec![command, 0x91, 0, sub, 0, data.len() as u8, 0, 0];
        request.extend_from_slice(data);
        if claim.write(&request)? != request.len() {
            return Err(Error::Io);
        }

        let mut reply = [0; 64];
        let len = claim.reply(&mut reply)?;
        // Byte five can be 0xf8 even on a header-only response.
        if len < 8 || reply[..4] != [command, 1, 0, sub] {
            return Err(Error::Protocol);
        }
    }

    Ok(())
}

fn next_report(
    input: &mut impl Input,
    timeout: Duration,
    current: &impl Fn() -> bool,
) -> Result<Report> {
    let deadline = Instant::now() + timeout;
    // Leave room to distinguish an oversized packet from a valid 64-byte read.
    let mut packet = [0; 65];

    loop {
        if !current() {
            return Err(Error::Cancelled);
        }

        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(Error::Timeout)?;
        let len = input.read(remaining, &mut packet)?;
        if let Ok(report) = ns2pro_protocol::decode_usb(&packet[..len]) {
            return Ok(report);
        }
        // Invalid reports never refresh the deadline or the held controls.
    }
}

fn stream(
    mut input: impl Input,
    current: impl Fn() -> bool,
    mut publish: impl FnMut(Report, NativeInput) -> Result<()>,
) -> Result<()> {
    // Fail early on access errors before sending any configuration commands.
    input.native()?;

    let mut report = match next_report(&mut input, PROBE, &current) {
        Err(Error::Timeout) if current() => {
            configure(input.claim()?, &current)?;
            next_report(&mut input, TIMEOUT, &current)?
        }
        other => other?,
    };

    // A native gamepad can appear while the first HID read is pending.
    let mut native = input.native()?;
    let mut checked = Instant::now();

    loop {
        if !current() {
            return Err(Error::Cancelled);
        }

        if checked.elapsed() >= SCAN {
            native = input.native()?;
            checked = Instant::now();
        }

        publish(report, native)?;
        report = next_report(&mut input, TIMEOUT, &current)?;
    }
}

#[derive(Default)]
struct Catalog {
    entries: Vec<(u64, hidraw::Port)>,
    last_id: u64,
}

impl Catalog {
    fn refresh(&mut self, ports: Vec<hidraw::Port>, service: &mut Playback) {
        let mut attached = None;
        self.entries.retain(|(_, port)| ports.contains(port));

        for port in ports {
            if !self.entries.iter().any(|(_, p)| *p == port) {
                self.last_id += 1;
                self.entries.push((self.last_id, port));
                attached.get_or_insert(self.last_id);
            }
        }

        let devices = self
            .entries
            .iter()
            .map(|(id, _)| Device {
                id: *id,
                label: format!("Nintendo Switch 2 Pro Controller · USB {id}"),
                transport: Transport::Usb,
                saved: false,
            })
            .collect();
        service.usb_devices(devices, attached);
    }
}

pub fn watch(state: Arc<Mutex<Playback>>) {
    let mut catalog = Catalog::default();

    loop {
        let ports = hidraw::discover();
        let request = {
            let mut service = state.lock().unwrap();
            if service.stopping() {
                return;
            }

            if service.current.source == ns2pro_dbus::Source::Live {
                catalog.refresh(ports, &mut service);
            }
            service.usb_request()
        };

        let Some((id, session)) = request else {
            thread::sleep(SCAN);
            continue;
        };

        let result = catalog
            .entries
            .iter()
            .find(|(key, _)| *key == id)
            .ok_or(Error::Removed)
            .and_then(|(_, port)| {
                connect(
                    &state,
                    &session,
                    || linux::Reader::open(port),
                    thread::sleep,
                )
            });

        if let Err(error) = result {
            state.lock().unwrap().usb_failed(&session, error);
        }
    }
}

fn connect<I: Input>(
    state: &Mutex<Playback>,
    session: &Session,
    mut open: impl FnMut() -> Result<I>,
    mut wait: impl FnMut(Duration),
) -> Result<()> {
    // Discovery can precede the active seat's hidraw ACL. Keep the original
    // session pending, and never replay configuration or a live stream.
    let mut retries = HID_RETRIES;
    loop {
        if !state.lock().unwrap().usb_current(session) {
            return Err(Error::Cancelled);
        }

        match open() {
            Err(Error::Denied) if retries > 0 => {
                retries -= 1;
                wait(SCAN);
            }
            result => return serve(result?, state, session),
        }
    }
}

fn serve(reader: impl Input, state: &Mutex<Playback>, session: &Session) -> Result<()> {
    stream(
        reader,
        || state.lock().unwrap().usb_current(session),
        |report, native| state.lock().unwrap().usb_report(session, report, native),
    )
}

#[cfg(test)]
mod tests;
