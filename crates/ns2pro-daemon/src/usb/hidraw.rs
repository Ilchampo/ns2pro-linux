//! Sorted hidraw class discovery, moved from the descriptor utility. Keep
//! paths local to this worker. No serial numbers or device names are needed.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Port {
    pub node: PathBuf,
    pub hid: PathBuf,
    pub bus: u8,
    pub address: u8,
}

fn attribute(dir: &Path, name: &str) -> Option<String> {
    Some(fs::read_to_string(dir.join(name)).ok()?.trim().to_owned())
}

fn inspect(class: &Path) -> Option<Port> {
    let name = class.file_name()?.to_str()?;
    name.strip_prefix("hidraw")?.parse::<u32>().ok()?;

    let hid = class.join("device").canonicalize().ok()?;
    let interface = hid.parent()?;
    let usb = interface.parent()?;

    // Require the physical USB HID interface and the matching HID bus ID.
    // Neither uinput nor a Bluetooth HID with the same VID/PID qualifies.
    if attribute(usb, "idVendor")? != "057e"
        || attribute(usb, "idProduct")? != "2069"
        || attribute(interface, "bInterfaceNumber")? != "00"
        || attribute(interface, "bInterfaceClass")? != "03"
        || attribute(interface, "bInterfaceSubClass")? != "00"
        || attribute(interface, "bInterfaceProtocol")? != "00"
        || !attribute(&hid, "uevent")?
            .lines()
            .any(|line| line.eq_ignore_ascii_case("HID_ID=0003:0000057E:00002069"))
    {
        return None;
    }

    Some(Port {
        node: Path::new("/dev").join(name),
        bus: attribute(usb, "busnum")?.parse().ok()?,
        address: attribute(usb, "devnum")?.parse().ok()?,
        hid,
    })
}

impl Port {
    pub fn present(&self) -> bool {
        let class = Path::new("/sys/class/hidraw").join(self.node.file_name().unwrap());
        inspect(&class).as_ref() == Some(self)
    }
}

pub(super) fn list_hidraw_class(path: &Path) -> io::Result<Vec<Port>> {
    let mut ports: Vec<_> = fs::read_dir(path)?
        .filter_map(|entry| inspect(&entry.ok()?.path()))
        .collect();

    ports.sort_by(|a, b| a.node.cmp(&b.node));
    Ok(ports)
}

pub(super) fn discover() -> Vec<Port> {
    list_hidraw_class(Path::new("/sys/class/hidraw")).unwrap_or_default()
}
