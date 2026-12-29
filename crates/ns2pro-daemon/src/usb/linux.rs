use super::{Config, Error, Input, Result, hidraw::Port};
use crate::gamepad::NativeInput;
use evdev::BusType;
use rusb::{Context, DeviceHandle, Direction, TransferType, UsbContext};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{Mode, OFlags, open},
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
    time::Duration,
};

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::NotFound => Self::Removed,
            io::ErrorKind::TimedOut => Self::Timeout,
            _ => Self::Io,
        }
    }
}

impl From<rusb::Error> for Error {
    fn from(error: rusb::Error) -> Self {
        match error {
            rusb::Error::Access => Self::ConfigurationDenied,
            rusb::Error::Busy => Self::Busy,
            rusb::Error::NoDevice => Self::Removed,
            rusb::Error::NotFound => Self::Missing,
            rusb::Error::Timeout => Self::Timeout,
            _ => Self::Io,
        }
    }
}

pub(super) struct Reader<'a> {
    port: &'a Port,
    hid: File,
}

impl<'a> Reader<'a> {
    pub fn open(port: &'a Port) -> Result<Self> {
        let fd = open(
            &port.node,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io::Error::from);

        // A reused node belongs to a new attempt, even if access was denied.
        if !port.present() {
            return Err(Error::Removed);
        }

        Ok(Self {
            port,
            hid: fd?.into(),
        })
    }

    fn native_input(&self) -> Result<NativeInput> {
        // Only inspect children of this HID instance. Never match by name
        // across /dev/input or count our own virtual output.
        let inputs = match fs::read_dir(self.port.hid.join("input")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && self.port.present() => {
                return Ok(NativeInput::Unavailable);
            }
            other => other?,
        };

        for input in inputs {
            for entry in fs::read_dir(input?.path())? {
                let name = entry?.file_name();
                if name.as_encoded_bytes().starts_with(b"event")
                    && crate::gamepad::native(
                        &Path::new("/dev/input").join(name),
                        BusType::BUS_USB,
                    )?
                {
                    return Ok(NativeInput::Usable);
                }
            }
        }

        Ok(NativeInput::Unavailable)
    }
}

impl Input for Reader<'_> {
    type Claim = Bulk;

    fn present(&self) -> bool {
        self.port.present()
    }

    fn native(&self) -> Result<NativeInput> {
        self.native_input().map_err(|error| match error {
            Error::Denied => Error::NativeDenied,
            other => other,
        })
    }

    fn read(&mut self, timeout: Duration, buffer: &mut [u8]) -> Result<usize> {
        let mut fds = [PollFd::new(&self.hid, PollFlags::IN)];
        let limit = timeout.try_into().map_err(|_| Error::Io)?;

        if poll(&mut fds, Some(&limit)).map_err(io::Error::from)? == 0 {
            return Err(Error::Timeout);
        }
        if fds[0]
            .revents()
            .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
        {
            return Err(Error::Removed);
        }

        match self.hid.read(buffer)? {
            0 => Err(Error::Removed),
            len => Ok(len),
        }
    }

    fn claim(&self) -> Result<Bulk> {
        let device = Context::new()?
            .devices()?
            .iter()
            .find(|d| d.bus_number() == self.port.bus && d.address() == self.port.address)
            .ok_or(Error::Removed)?;

        let desc = device.device_descriptor()?;
        if (desc.vendor_id(), desc.product_id()) != (0x057e, 0x2069) {
            return Err(Error::Removed);
        }

        let config = device.active_config_descriptor()?;
        for interface in config.interfaces() {
            for alt in interface.descriptors() {
                let class = (alt.class_code(), alt.sub_class_code(), alt.protocol_code());
                let endpoints = alt
                    .endpoint_descriptors()
                    .filter(|e| e.transfer_type() == TransferType::Bulk)
                    .map(|e| (e.direction(), e.address()));

                if let Some((rx, tx)) = bulk_pair(class, alt.setting_number(), endpoints) {
                    let handle = device.open()?;
                    if !self.port.present() {
                        return Err(Error::Removed);
                    }

                    // Never detach drivers or change the active configuration.
                    // rusb releases the claim on handle drop, including errors.
                    handle.claim_interface(alt.interface_number())?;
                    return Ok(Bulk { handle, rx, tx });
                }
            }
        }

        Err(Error::Missing)
    }
}

pub(super) fn bulk_pair(
    class: (u8, u8, u8),
    alt: u8,
    endpoints: impl Iterator<Item = (Direction, u8)>,
) -> Option<(u8, u8)> {
    if class != (0xff, 0, 0) || alt != 0 {
        return None;
    }

    let (mut rx, mut tx) = (None, None);
    for (direction, address) in endpoints {
        match direction {
            Direction::In => rx = Some(address),
            Direction::Out => tx = Some(address),
        }
    }

    Some((rx?, tx?))
}

pub(super) struct Bulk {
    handle: DeviceHandle<Context>,
    rx: u8,
    tx: u8,
}

const TRANSFER: Duration = Duration::from_millis(250);

impl Config for Bulk {
    fn write(&mut self, packet: &[u8]) -> Result<usize> {
        Ok(self.handle.write_bulk(self.tx, packet, TRANSFER)?)
    }

    fn reply(&mut self, buffer: &mut [u8]) -> Result<usize> {
        Ok(self.handle.read_bulk(self.rx, buffer, TRANSFER)?)
    }
}
