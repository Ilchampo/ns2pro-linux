use gtk::{Align, Box, Button, DropDown, Image, Label, Orientation::*, ProgressBar, prelude::*};
use ns2pro_dbus::{Device, Snapshot, Source};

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

fn symbol(name: &str) -> Image {
    let icon = Image::from_icon_name(name);
    icon.set_pixel_size(20);
    icon.set_valign(Align::Center);
    icon.add_css_class("symbol");
    icon
}

fn header(pages: &gtk::Stack) -> gtk::HeaderBar {
    let bar = gtk::HeaderBar::new();
    let brand = Box::new(Horizontal, 6);
    let svg = include_bytes!("../../../packaging/io.github.Ilchampo.NS2Pro.svg");
    if let Ok(icon) = gtk::gdk_pixbuf::Pixbuf::from_read(&svg[..]) {
        let image = Image::from_pixbuf(Some(&icon));
        image.set_pixel_size(32);
        brand.append(&image);
    }
    brand.append(&label("NS2Pro", "brand"));
    bar.pack_start(&brand);

    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(pages));
    switcher.add_css_class("tabs");
    bar.set_title_widget(Some(&switcher));
    bar
}

fn controller() -> Option<gtk::Overlay> {
    let svg = include_bytes!("controller.svg");
    let pixels = gtk::gdk_pixbuf::Pixbuf::from_read(&svg[..]).ok()?;
    let art = gtk::Picture::for_pixbuf(&pixels);
    art.set_content_fit(gtk::ContentFit::Contain);
    art.set_alternative_text(Some("Switch 2 Pro Controller"));

    // Retain the high-resolution artwork without imposing its pixel size on the window.
    let frame = gtk::Overlay::new();
    frame.add_css_class("controller");
    frame.add_overlay(&art);
    Some(frame)
}

pub struct View {
    pub pages: gtk::Stack,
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
        window.add_css_class("ns2pro");
        let layout = Box::new(Vertical, 0);
        window.set_child(Some(&layout));

        let content = Box::new(Vertical, 16);
        content.add_css_class("content");
        content.set_margin_bottom(8);
        content.set_margin_start(24);
        content.set_margin_end(24);

        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(610)
            .vexpand(true)
            .child(&content)
            .build();
        layout.append(&scroll);

        // Use the available space above the pinned demo controls, including at large text sizes.
        let body = content.downgrade();
        scroll.vadjustment().connect_page_size_notify(move |area| {
            if let Some(body) = body.upgrade() {
                if area.page_size() < 560.0 {
                    body.add_css_class("compact");
                } else {
                    body.remove_css_class("compact");
                }
            }
        });

        let summary = Box::new(Horizontal, 12);
        summary.add_css_class("summary");
        let info = Box::new(Vertical, 6);
        info.set_valign(Align::Center);
        info.set_hexpand(true);

        let source = label("", "source");
        source.set_halign(Align::Start);
        let status = label("", "status");
        info.append(&source);
        info.append(&status);
        let power = Power::new(&info);
        summary.append(&info);

        if let Some(art) = controller() {
            summary.append(&art);
        }
        content.append(&summary);

        let notice = label("", "notice");
        content.append(&notice);

        let pages = gtk::Stack::new();
        pages.set_transition_type(gtk::StackTransitionType::Crossfade);
        pages.set_transition_duration(140);
        let connections = Box::new(Vertical, 10);
        let tester = Tester::new();
        pages
            .add_titled(&connections, Some("connections"), "Co_nnections")
            .set_use_underline(true);
        pages
            .add_titled(&tester.panel, Some("tester"), "_Input tester")
            .set_use_underline(true);

        window.set_titlebar(Some(&header(&pages)));
        content.append(&pages);

        let group = Box::new(Vertical, 0);
        group.add_css_class("group");
        group.set_vexpand(true);
        let actions = Actions::new(&connections, &group);
        let guidance = Guidance::new(&group);
        connections.append(&group);
        let replay = Replay::new(&layout);

        Self {
            pages,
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
        } else if let Some(transport) = transport {
            format!("Switch 2 Pro Controller  ·  {transport}")
        } else {
            "Switch 2 Pro Controller".to_owned()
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
    icon: Image,
    meter: ProgressBar,
}

impl Power {
    fn new(info: &Box) -> Self {
        let battery = label("", "battery");
        let meter = ProgressBar::new();
        meter.set_halign(Align::Start);
        meter.set_width_request(188);
        meter.update_property(&[gtk::accessible::Property::Label("Battery level")]);

        let line = Box::new(Horizontal, 7);
        let icon = Image::new();
        line.append(&icon);
        line.append(&battery);
        info.append(&line);
        info.append(&meter);
        Self {
            battery,
            icon,
            meter,
        }
    }

    pub fn render(&self, state: &Snapshot) {
        let (battery, fraction) = model::battery(state);
        self.battery.set_text(&battery);
        self.meter.set_visible(fraction.is_some());
        if let Some(fraction) = fraction {
            self.meter.set_fraction(fraction);
            // Adwaita ships icons in ten-percent steps. Keep the exact units in the label.
            let level = (fraction * 10.0).round() as u8 * 10;
            self.icon
                .set_icon_name(Some(&format!("battery-level-{level}-symbolic")));
        } else {
            self.icon.set_icon_name(Some("battery-missing-symbolic"));
        }
    }
}

pub struct Actions {
    pub empty: Label,
    scanning: gtk::Spinner,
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
        let heading = label("Connection options", "section-title");
        heading.set_hexpand(true);
        header.append(&heading);
        let scan = Button::with_mnemonic("_Scan Bluetooth");
        scan.add_css_class("suggested-action");
        let scanning = gtk::Spinner::new();
        header.append(&scanning);
        header.append(&scan);
        connections.append(&header);

        let empty = label("", "row");
        empty.add_css_class("empty");
        empty.set_vexpand(true);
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
            scanning,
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
        self.scan
            .set_visible(online && !controls.replaying && state.active.is_none());
        self.scanning.set_visible(state.discovering);
        self.scanning.set_spinning(state.discovering);

        let live = !controls.replaying && (state.active.is_some() || !state.devices.is_empty());
        self.selection.set_visible(live);
        self.empty.set_visible(!live);
        self.empty.set_text(if controls.replaying {
            "Stop replay to connect a controller."
        } else if !online {
            "Start ns2pro-daemon in your desktop session. This window will reconnect automatically."
        } else if state.discovering {
            "No controllers found yet. Keep your controller nearby."
        } else if controls.discovery == Some(Action::Discover) {
            "Connect with a USB cable or scan for a nearby controller."
        } else {
            "Connect one controller at a time. USB takes over when input starts."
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
    detail: Label,
    icon: Image,
    pub play_usb: Button,
    pub play_ble: Button,
    pub stop: Button,
}

impl Replay {
    fn new(layout: &Box) -> Self {
        let replay = row();
        replay.set_margin_top(8);
        replay.set_margin_start(24);
        replay.set_margin_end(24);
        replay.set_margin_bottom(20);
        replay.add_css_class("group");
        let icon = symbol("media-playback-start-symbolic");
        icon.add_css_class("demo");
        replay.append(&icon);

        let words = Box::new(Vertical, 3);
        words.set_hexpand(true);
        words.set_valign(Align::Center);
        let detail = label("", "subtle");
        words.append(&label("Demo", "heading"));
        words.append(&detail);
        replay.append(&words);

        let play_usb = Button::with_mnemonic("_USB replay");
        let play_ble = Button::with_mnemonic("_Bluetooth replay");
        let stop = Button::with_mnemonic("S_top replay");
        stop.set_valign(Align::Center);
        play_usb.set_valign(Align::Center);
        play_ble.set_valign(Align::Center);
        replay.append(&play_usb);
        replay.append(&play_ble);
        replay.append(&stop);
        layout.append(&replay);

        Self {
            detail,
            icon,
            play_usb,
            play_ble,
            stop,
        }
    }

    pub fn render(&self, controls: &Controls, online: bool, pending: bool, confirming: bool) {
        self.detail.set_text(if controls.replaying {
            "Playing simulated input."
        } else if !online {
            "Waiting for the background service."
        } else if confirming {
            "Finish or cancel your change first."
        } else if controls.discovery == Some(Action::StopDiscovery) {
            "Stop scanning to try a demo."
        } else if !controls.can_replay {
            "Disconnect the controller to try a demo."
        } else {
            "Test inputs without a controller."
        });
        self.icon.set_icon_name(Some(if controls.replaying {
            "media-playlist-repeat-symbolic"
        } else {
            "media-playback-start-symbolic"
        }));

        for button in [&self.play_usb, &self.play_ble] {
            button.set_visible(!controls.replaying);
            button.set_sensitive(!pending && !confirming && controls.can_replay);
        }

        self.stop.set_visible(controls.replaying);
        self.stop.set_sensitive(!pending);
    }
}
