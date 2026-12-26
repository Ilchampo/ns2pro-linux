use gtk::{Align, Box, Button, DropDown, Label, Orientation::*, ProgressBar, prelude::*};
use ns2pro_dbus::{Availability, Device, Snapshot, Source, Transport};

use crate::model::{self, Action, Controls, transport_name};
use crate::tester::Tester;

fn label(text: &str, style: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(style);
    label
}

fn row() -> Box {
    let row = Box::new(Horizontal, 14);
    row.add_css_class("row");
    row
}

struct Guide {
    title: Label,
    detail: Label,
}

impl Guide {
    fn new(parent: &Box, icon: &str) -> Self {
        let row = row();
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(24);
        row.append(&image);
        let words = Box::new(Vertical, 3);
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

pub struct View {
    pub tester: Tester,
    pub source: Label,
    pub status: Label,
    pub battery: Label,
    meter: ProgressBar,
    pub notice: Label,
    usb: Guide,
    bluetooth: Guide,
    pub usb_issue: std::cell::Cell<Option<ns2pro_dbus::UsbIssue>>,
    pub bluetooth_issue: std::cell::Cell<Option<ns2pro_dbus::BluetoothIssue>>,
    pub empty: Label,
    selection: Box,
    pub devices: DropDown,
    pub scan: Button,
    pub connection: Button,
    pub forget: Button,
    pub cancel: Button,
    pub play_usb: Button,
    pub play_ble: Button,
    pub stop: Button,
}

impl View {
    pub fn new(window: &gtk::ApplicationWindow) -> Self {
        let content = Box::new(Vertical, 16);
        content.set_margin_top(20);
        content.set_margin_bottom(20);
        content.set_margin_start(24);
        content.set_margin_end(24);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(710)
            .child(&content)
            .build();
        window.set_child(Some(&scroll));

        let summary = Box::new(Horizontal, 8);
        summary.add_css_class("summary");
        let info = Box::new(Vertical, 7);
        info.set_valign(Align::Center);
        info.set_hexpand(true);
        let source = label("", "source");
        let status = label("", "status");
        let battery = label("", "battery");
        let meter = ProgressBar::new();
        meter.set_halign(Align::Start);
        meter.set_width_request(166);
        info.append(&source);
        info.append(&status);
        info.append(&battery);
        info.append(&meter);
        summary.append(&info);
        if let Ok(image) = gtk::gdk_pixbuf::Pixbuf::from_read(&include_bytes!("controller.svg")[..])
        {
            let scaled = image.scale_simple(244, 153, gtk::gdk_pixbuf::InterpType::Bilinear);
            let art = gtk::Picture::for_pixbuf(scaled.as_ref().unwrap_or(&image));
            art.set_size_request(162, 128);
            art.set_halign(Align::End);
            art.set_content_fit(gtk::ContentFit::Contain);
            summary.append(&art);
        }
        content.append(&summary);
        let notice = label("", "notice");

        content.append(&notice);

        let pages = gtk::Stack::new();
        let connections = Box::new(Vertical, 16);
        let tester = Tester::new();
        pages
            .add_titled(&connections, Some("connections"), "Co_nnections")
            .set_use_underline(true);
        pages
            .add_titled(&tester.panel, Some("tester"), "_Input tester")
            .set_use_underline(true);
        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&pages));
        let bar = gtk::HeaderBar::new();
        bar.set_title_widget(Some(&switcher));
        window.set_titlebar(Some(&bar));
        content.append(&pages);

        let header = Box::new(Horizontal, 8);
        let heading = label("Controllers", "section-title");
        heading.set_hexpand(true);
        header.append(&heading);
        let scan = Button::with_mnemonic("_Scan Bluetooth");
        header.append(&scan);
        connections.append(&header);

        let group = Box::new(Vertical, 0);
        group.add_css_class("group");
        let empty = label("", "row");
        group.append(&empty);
        let selection = Box::new(Vertical, 10);
        selection.add_css_class("row");
        let actions = Box::new(Horizontal, 8);
        actions.set_halign(Align::End);
        let devices = DropDown::from_strings(&[]);
        devices.set_hexpand(true);
        devices.update_property(&[gtk::accessible::Property::Label("Controller")]);
        let connection = Button::with_mnemonic("_Connect");
        connection.add_css_class("suggested-action");
        let forget = Button::with_mnemonic("_Forget…");
        let cancel = Button::with_mnemonic("C_ancel");
        selection.append(&devices);
        actions.append(&cancel);
        actions.append(&forget);
        actions.append(&connection);
        selection.append(&actions);
        group.append(&selection);
        group.append(&gtk::Separator::new(Horizontal));
        let usb = Guide::new(&group, "drive-harddisk-usb-symbolic");
        group.append(&gtk::Separator::new(Horizontal));
        let bluetooth = Guide::new(&group, "bluetooth-symbolic");
        connections.append(&group);

        let replay = row();
        replay.add_css_class("group");
        let title = label("Demo", "heading");
        title.set_hexpand(true);
        replay.append(&title);
        let play_usb = Button::with_mnemonic("_USB replay");
        let play_ble = Button::with_mnemonic("_Bluetooth replay");
        let stop = Button::with_mnemonic("S_top replay");
        replay.append(&play_usb);
        replay.append(&play_ble);
        replay.append(&stop);
        content.append(&replay);

        Self {
            tester,
            source,
            status,
            battery,
            meter,
            notice,
            usb,
            bluetooth,
            usb_issue: Default::default(),
            bluetooth_issue: Default::default(),
            empty,
            selection,
            devices,
            scan,
            connection,
            forget,
            cancel,
            play_usb,
            play_ble,
            stop,
        }
    }

    #[cfg(test)]
    pub(super) fn guidance(&self, transport: Transport) -> gtk::glib::GString {
        match transport {
            Transport::Usb => self.usb.detail.text(),
            Transport::Bluetooth => self.bluetooth.detail.text(),
        }
    }

    pub fn set_devices(&self, devices: &[Device], selected: Option<u64>) {
        let names = gtk::StringList::new(&[]);
        for device in devices {
            let saved = if device.saved { " · Saved" } else { "" };
            names.append(&format!(
                "{} · {}{saved}",
                device.label,
                transport_name(device.transport)
            ));
        }
        self.devices.set_model(Some(&names));
        if let Some(index) = devices.iter().position(|d| Some(d.id) == selected) {
            self.devices.set_selected(index as u32);
        }
    }

    pub fn render(
        &self,
        state: &Snapshot,
        online: bool,
        controls: &Controls,
        pending: bool,
        confirming: bool,
    ) {
        let transport = state.active.as_ref().map(|a| transport_name(a.transport));
        let title = if controls.replaying {
            format!("SIMULATED  ·  {}", transport.unwrap_or("Replay"))
        } else {
            transport.unwrap_or("Switch 2 Pro Controller").to_owned()
        };
        self.source.set_text(&title);
        if state.source == Source::Replay {
            self.source.add_css_class("simulated");
        } else {
            self.source.remove_css_class("simulated");
        }
        self.status.set_text(if online {
            model::status(state)
        } else {
            "Service offline"
        });
        let (battery, fraction) = model::battery(state);
        self.battery.set_text(&battery);
        self.meter.set_fraction(fraction);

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
        if let Some(issue) = self.usb_issue.get().filter(|_| online) {
            self.usb.detail.set_text(model::usb_recovery(issue));
        }
        self.bluetooth.show(Transport::Bluetooth, state.bluetooth);
        let has_result = state
            .devices
            .iter()
            .any(|d| d.transport == Transport::Bluetooth);
        if state.discovering {
            self.bluetooth.detail.set_text(if has_result {
                "Choose a controller and press Select to stop scanning."
            } else {
                "Scanning for 30 seconds. Hold the sync button until the lights flash."
            });
        } else if let Some(active) = state
            .active
            .as_ref()
            .filter(|a| a.transport == Transport::Bluetooth && state.source == Source::Live)
        {
            self.bluetooth.detail.set_text(if active.connected {
                "Receiving controller input over Bluetooth."
            } else if state
                .devices
                .iter()
                .any(|d| d.saved && Some(d.id) == active.device_id)
            {
                "Wake the controller and check Bluetooth. Choose Disconnect to cancel."
            } else {
                "Connecting and waiting for controller input…"
            });
        } else if online {
            if let Some(issue) = self.bluetooth_issue.get() {
                self.bluetooth
                    .detail
                    .set_text(model::bluetooth_recovery(issue));
            } else if matches!(controls.connection, Some(Action::Reconnect(_))) {
                self.bluetooth.detail.set_text(
                    "Wake the controller and choose Reconnect, or hold sync and scan again.",
                );
            } else if has_result
                && matches!(controls.connection, Some(Action::Connect(id)) if state.devices.iter().any(|d| d.id == id && d.transport == Transport::Bluetooth))
            {
                self.bluetooth
                    .detail
                    .set_text("Controller selected. Choose Connect to start input.");
            }
        }
        self.scan.set_label(if state.discovering {
            "_Stop scan"
        } else {
            "_Scan Bluetooth"
        });
        self.scan
            .set_sensitive(!pending && !confirming && controls.discovery.is_some());
        let live = !controls.replaying && (state.active.is_some() || !state.devices.is_empty());
        self.selection.set_visible(live);
        self.empty.set_visible(!live);
        self.empty.set_text(if controls.replaying {
            "Simulation running. Live controls are paused."
        } else if !online {
            "Start ns2pro-daemon in your desktop session. This window will reconnect automatically."
        } else if state.discovering {
            "Scanning… No controllers found yet."
        } else if state.usb == Availability::Unavailable
            && state.bluetooth == Availability::Unavailable
        {
            "Live input is unavailable. Try the demo below."
        } else {
            "No controllers found. Connect by USB, scan for Bluetooth or try the demo."
        });
        self.devices.set_visible(!state.devices.is_empty());
        self.devices
            .set_sensitive(!pending && !confirming && state.active.is_none());
        self.connection.set_label(match controls.connection {
            Some(Action::Select(_)) => "_Select",
            Some(Action::Disconnect) => "_Disconnect",
            Some(Action::Reconnect(_)) => "_Reconnect",
            _ => "_Connect",
        });
        self.connection
            .set_sensitive(!pending && controls.connection.is_some());
        self.connection.set_visible(!confirming);
        self.forget.set_visible(controls.forget.is_some());
        self.forget.set_sensitive(!pending);
        if confirming {
            self.forget.add_css_class("destructive-action");
        } else {
            self.forget.remove_css_class("destructive-action");
        }
        self.forget.set_label(if confirming {
            "_Confirm forget"
        } else {
            "_Forget…"
        });
        self.cancel.set_visible(confirming);
        for button in [&self.play_usb, &self.play_ble] {
            button.set_visible(!controls.replaying);
            button.set_sensitive(!pending && !confirming && controls.can_replay);
        }
        self.stop.set_visible(controls.replaying);
        self.stop.set_sensitive(!pending);
    }
}
