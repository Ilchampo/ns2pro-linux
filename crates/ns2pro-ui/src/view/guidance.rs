use std::cell::Cell;

use gtk::{Box, Label, Orientation::*, prelude::*};
use ns2pro_dbus::{Availability, BluetoothIssue, Snapshot, Transport, UsbIssue};

use super::{label, row, symbol};
use crate::model::{self, Action, Controls, transport_name};

struct Guide {
    title: Label,
    detail: Label,
}

impl Guide {
    fn new(parent: &Box, icon: &str) -> Self {
        let row = row();
        let image = symbol(icon);
        row.append(&image);
        row.set_vexpand(true);

        let words = Box::new(Vertical, 3);
        words.set_valign(gtk::Align::Center);
        let title = label("", "heading");
        let detail = label("", "subtle");
        words.append(&title);
        words.append(&detail);
        row.append(&words);
        parent.append(&row);

        Self { title, detail }
    }

    fn show(&self, transport: Transport, availability: Availability) {
        let status = match availability {
            Availability::Ready => "Ready",
            Availability::Unavailable => "Unavailable",
            Availability::PermissionDenied => "Permission denied",
        };

        self.title
            .set_text(&format!("{}  ·  {status}", transport_name(transport)));
        self.detail
            .set_text(model::guidance(transport, availability));
    }
}

pub struct Guidance {
    usb: Guide,
    bluetooth: Guide,
    pub usb_issue: Cell<Option<UsbIssue>>,
    pub bluetooth_issue: Cell<Option<BluetoothIssue>>,
}

impl Guidance {
    pub(super) fn new(group: &Box) -> Self {
        group.append(&gtk::Separator::new(Horizontal));
        let usb = Guide::new(group, "drive-harddisk-usb-symbolic");
        group.append(&gtk::Separator::new(Horizontal));
        let bluetooth = Guide::new(group, "bluetooth-symbolic");

        Self {
            usb,
            bluetooth,
            usb_issue: Cell::new(None),
            bluetooth_issue: Cell::new(None),
        }
    }

    #[cfg(test)]
    pub fn detail(&self, transport: Transport) -> gtk::glib::GString {
        match transport {
            Transport::Usb => self.usb.detail.text(),
            Transport::Bluetooth => self.bluetooth.detail.text(),
        }
    }

    pub(super) fn render(
        &self,
        state: &Snapshot,
        online: bool,
        controls: &Controls,
        bluetooth_hint: Option<&str>,
    ) {
        // A replay or missing daemon tells us nothing about the physical adapters.
        if controls.replaying || !online {
            self.usb.title.set_text("USB");
            self.usb
                .detail
                .set_text("Use a USB-C data cable for a wired connection.");
            self.bluetooth.title.set_text("Bluetooth");
            self.bluetooth
                .detail
                .set_text("Turn on Bluetooth and hold sync until the controller lights flash.");
            return;
        }

        self.render_usb(state);
        self.render_bluetooth(state, controls, bluetooth_hint);
    }

    fn render_usb(&self, state: &Snapshot) {
        self.usb.show(Transport::Usb, state.usb);

        if state.usb == Availability::Unavailable
            && state.devices.iter().any(|d| d.transport == Transport::Usb)
        {
            self.usb.title.set_text("USB  ·  Detected");
            self.usb
                .detail
                .set_text(match state.active.as_ref().map(|a| a.transport) {
                    Some(Transport::Usb) => "Waiting for controller input…",
                    Some(Transport::Bluetooth) => {
                        "Bluetooth stays active until USB supplies valid input."
                    }
                    None => {
                        "Choose Connect to retry. Check the daemon log if input stays unavailable."
                    }
                });
        }

        if let Some(issue) = self.usb_issue.get() {
            self.usb.detail.set_text(model::usb_recovery(issue));
        }
    }

    fn render_bluetooth(
        &self,
        state: &Snapshot,
        controls: &Controls,
        bluetooth_hint: Option<&str>,
    ) {
        self.bluetooth.show(Transport::Bluetooth, state.bluetooth);

        let hint = if state.discovering {
            if state
                .devices
                .iter()
                .any(|d| d.transport == Transport::Bluetooth)
            {
                "Choose a controller and press Select to stop scanning."
            } else {
                "Scanning for 30 seconds. Hold the sync button until the lights flash."
            }
        } else if let Some(hint) = bluetooth_hint {
            hint
        } else if let Some(issue) = self.bluetooth_issue.get() {
            model::bluetooth_recovery(issue)
        } else {
            let is_bluetooth = |id| {
                state
                    .devices
                    .iter()
                    .any(|d| d.id == id && d.transport == Transport::Bluetooth)
            };

            match controls.connection {
                Some(Action::Reconnect(_)) => {
                    "Wake the controller and choose Reconnect, or hold sync and scan again."
                }
                Some(Action::Connect(id)) if is_bluetooth(id) => {
                    "Controller selected. Choose Connect to start input."
                }
                _ => return,
            }
        };

        self.bluetooth.detail.set_text(hint);
    }
}
