use gtk::{Align, Box, Button, DropDown, Label, Orientation::*, ProgressBar, prelude::*};
use ns2pro_dbus::{Availability, Device, Snapshot, Source};

use crate::model::{self, Action, Controls, transport_name};
use crate::tester::Tester;

mod guidance;
pub use guidance::Guidance;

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

pub struct View {
    pub tester: Tester,
    pub source: Label,
    pub status: Label,
    pub power: Power,
    pub notice: Label,
    pub actions: Actions,
    pub guidance: Guidance,
    pub replay: Replay,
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
        info.append(&source);
        info.append(&status);
        let power = Power::new(&info);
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

        let group = Box::new(Vertical, 0);
        group.add_css_class("group");
        let actions = Actions::new(&connections, &group);
        let guidance = Guidance::new(&group);
        connections.append(&group);
        let replay = Replay::new(&content);

        Self {
            tester,
            source,
            status,
            power,
            notice,
            actions,
            guidance,
            replay,
        }
    }

    pub fn render_connection(&self, state: &Snapshot, online: bool, controls: &Controls) {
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

        let connection = model::connection(state);
        self.status.set_text(if online {
            connection.status
        } else {
            "Service offline"
        });
        self.guidance
            .render(state, online, controls, connection.bluetooth_hint);
    }
}

pub struct Power {
    pub battery: Label,
    meter: ProgressBar,
}

impl Power {
    fn new(info: &Box) -> Self {
        let battery = label("", "battery");
        let meter = ProgressBar::new();
        meter.set_halign(Align::Start);
        meter.set_width_request(166);

        info.append(&battery);
        info.append(&meter);
        Self { battery, meter }
    }

    pub fn render(&self, state: &Snapshot) {
        let (battery, fraction) = model::battery(state);
        self.battery.set_text(&battery);
        self.meter.set_fraction(fraction);
    }
}

pub struct Actions {
    pub empty: Label,
    selection: Box,
    pub devices: DropDown,
    pub scan: Button,
    pub connection: Button,
    pub forget: Button,
    pub cancel: Button,
}

impl Actions {
    fn new(connections: &Box, group: &Box) -> Self {
        let header = Box::new(Horizontal, 8);
        let heading = label("Controllers", "section-title");
        heading.set_hexpand(true);
        header.append(&heading);
        let scan = Button::with_mnemonic("_Scan Bluetooth");
        header.append(&scan);
        connections.append(&header);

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

        Self {
            empty,
            selection,
            devices,
            scan,
            connection,
            forget,
            cancel,
        }
    }

    pub fn selected<'a>(&self, devices: &'a [Device]) -> Option<&'a Device> {
        devices.get(self.devices.selected() as usize)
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
    }
}

pub struct Replay {
    pub play_usb: Button,
    pub play_ble: Button,
    pub stop: Button,
}

impl Replay {
    fn new(content: &Box) -> Self {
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
            play_usb,
            play_ble,
            stop,
        }
    }

    pub fn render(&self, controls: &Controls, pending: bool, confirming: bool) {
        for button in [&self.play_usb, &self.play_ble] {
            button.set_visible(!controls.replaying);
            button.set_sensitive(!pending && !confirming && controls.can_replay);
        }

        self.stop.set_visible(controls.replaying);
        self.stop.set_sensitive(!pending);
    }
}
