//! Read-only display of the same snapshots used by the connection manager.

use std::{cell::Cell, f64::consts::TAU, rc::Rc};

use gtk::{Align, Box, DrawingArea, Grid, Label, Orientation::*, cairo, prelude::*};
use ns2pro_dbus::{Button, DPad, Input, Snapshot};

fn button_name(button: Button) -> &'static str {
    use Button::*;

    match button {
        A => "A",
        B => "B",
        X => "X",
        Y => "Y",
        L => "L",
        R => "R",
        ZL => "ZL",
        ZR => "ZR",
        GL => "GL",
        GR => "GR",
        LeftStick => "L click",
        RightStick => "R click",
        Plus => "+",
        Minus => "−",
        Home => "Home",
        Capture => "Capture",
        C => "C",
    }
}

// The four indicators are ordered clockwise from the top.
fn direction(dpad: DPad) -> (&'static str, [bool; 4]) {
    use DPad::*;

    match dpad {
        Neutral => ("Neutral", [false, false, false, false]),
        Up => ("Up", [true, false, false, false]),
        UpRight => ("Up-right", [true, true, false, false]),
        Right => ("Right", [false, true, false, false]),
        DownRight => ("Down-right", [false, true, true, false]),
        Down => ("Down", [false, false, true, false]),
        DownLeft => ("Down-left", [false, false, true, true]),
        Left => ("Left", [false, false, false, true]),
        UpLeft => ("Up-left", [true, false, false, true]),
    }
}

fn cap(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.add_css_class("cap");
    label
}

fn highlight(label: &Label, pressed: bool) {
    if pressed {
        label.add_css_class("pressed");
    } else {
        label.remove_css_class("pressed");
    }
}

fn column(parent: &Box, name: &str) -> Box {
    let column = Box::new(Vertical, 8);
    let title = Label::new(Some(name));
    title.add_css_class("heading");
    column.append(&title);
    parent.append(&column);
    column
}

fn diamond(parent: &Box, keys: &[Label; 4]) {
    let grid = Grid::builder()
        .column_spacing(3)
        .row_spacing(3)
        .column_homogeneous(true)
        .row_homogeneous(true)
        .halign(Align::Center)
        .valign(Align::Center)
        .vexpand(true)
        .build();

    for (key, (x, y)) in keys.iter().zip([(1, 0), (2, 1), (1, 2), (0, 1)]) {
        grid.attach(key, x, y, 1, 1);
    }
    parent.append(&grid);
}

// Scale both directions equally. Screen Y increases downward.
fn position((x, y): (i16, i16)) -> (f64, f64) {
    let scale = f64::from(ns2pro_core::Stick::RAW_CENTER);
    let axis = |v: i16| (f64::from(v) / scale).clamp(-1.0, 1.0);
    (axis(x), -axis(y))
}

fn draw_dial(cr: &cairo::Context, radius: f64) -> Result<(), cairo::Error> {
    let well = cairo::RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, radius);
    well.add_color_stop_rgb(0.0, 0.18, 0.26, 0.39);
    well.add_color_stop_rgb(1.0, 0.07, 0.11, 0.20);
    cr.set_source(&well)?;
    cr.arc(0.0, 0.0, radius, 0.0, TAU);
    cr.fill()?;

    cr.set_source_rgba(0.65, 0.79, 1.0, 0.35);
    cr.set_line_width(1.0);
    cr.arc(0.0, 0.0, radius * 0.5, 0.0, TAU);
    cr.move_to(-radius, 0.0);
    cr.line_to(radius, 0.0);
    cr.move_to(0.0, -radius);
    cr.line_to(0.0, radius);
    cr.stroke()?;

    cr.set_source_rgba(0.75, 0.85, 1.0, 0.65);
    for tick in 0..32 {
        let (sin, cos) = (f64::from(tick) * TAU / 32.0).sin_cos();
        let outer = radius - 3.0;
        let inner = outer - if tick % 4 == 0 { 5.0 } else { 2.0 };
        cr.move_to(inner * cos, inner * sin);
        cr.line_to(outer * cos, outer * sin);
    }
    cr.stroke()
}

fn draw_stick(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    axes: (i16, i16),
) -> Result<(), cairo::Error> {
    let radius = f64::from(width.min(height)) / 2.0 - 8.0;
    if radius <= 0.0 {
        return Ok(());
    }

    cr.translate(f64::from(width) / 2.0, f64::from(height) / 2.0);
    draw_dial(cr, radius)?;

    let (x, y) = position(axes);
    let (x, y) = (x * radius, y * radius);
    cr.move_to(0.0, 0.0);
    cr.line_to(x, y);
    cr.set_source_rgb(0.32, 0.84, 1.0);
    cr.set_line_width(3.0);
    cr.stroke()?;

    cr.arc(x, y, 7.0, 0.0, TAU);
    cr.fill_preserve()?;
    cr.set_source_rgb(0.10, 0.36, 0.92);
    cr.set_line_width(2.0);
    cr.stroke()
}

fn stick_draw_func(
    axes: Rc<Cell<(i16, i16)>>,
) -> impl FnMut(&DrawingArea, &cairo::Context, i32, i32) {
    let mut reported = false;

    move |_, cr, width, height| {
        // Only this frame is lost. GTK supplies a fresh context on the next draw.
        if let Err(error) = draw_stick(cr, width, height, axes.get()) {
            if !reported {
                gtk::glib::g_debug!("ns2pro-ui", "Failed to draw stick plot ({})", error);
                reported = true;
            }
        }
    }
}

struct Stick {
    plot: DrawingArea,
    axes: Rc<Cell<(i16, i16)>>,
    values: Label,
}

impl Stick {
    fn new(parent: &Box, name: &str) -> Self {
        let column = column(parent, name);
        let plot = DrawingArea::builder()
            .content_width(104)
            .content_height(114)
            .vexpand(true)
            .build();
        let axes = Rc::new(Cell::new((0, 0)));
        plot.set_draw_func(stick_draw_func(axes.clone()));
        column.append(&plot);

        let values = Label::new(Some("X 0   Y 0"));
        values.add_css_class("axes");
        column.append(&values);

        Self { plot, axes, values }
    }

    fn set(&self, axes: (i16, i16)) {
        if self.axes.replace(axes) != axes {
            self.values
                .set_text(&format!("X {}   Y {}", axes.0, axes.1));
            self.plot.queue_draw();
        }
    }
}

pub struct Tester {
    pub panel: Box,
    buttons: Vec<(Button, Label)>,
    arrows: [Label; 4],
    direction: Label,
    left: Stick,
    right: Stick,
    pub(super) held: Label,
    pub(super) last: Label,
}

impl Tester {
    pub fn new() -> Self {
        use Button::*;

        let panel = Box::new(Vertical, 12);
        panel.add_css_class("group");
        panel.add_css_class("tester");
        let top = Box::new(Horizontal, 4);
        top.set_homogeneous(true);
        panel.append(&top);

        let left = Stick::new(&top, "Left stick");
        let pad = column(&top, "D-pad");
        let arrows = ["↑", "→", "↓", "←"].map(cap);
        diamond(&pad, &arrows);
        let direction = Label::new(Some("Neutral"));
        direction.add_css_class("readout");
        pad.append(&direction);
        let right = Stick::new(&top, "Right stick");

        let face = column(&top, "Face buttons");
        let layout = [X, A, B, Y];
        let keys = layout.map(|b| cap(button_name(b)));
        for key in &keys {
            key.add_css_class("face");
        }
        diamond(&face, &keys);
        let held = Label::new(Some("Released"));
        held.add_css_class("readout");
        face.append(&held);

        let mut buttons: Vec<_> = layout.into_iter().zip(keys).collect();
        for row in [
            &[ZL, L, GL, LeftStick, RightStick, GR, R, ZR][..],
            &[Minus, Capture, Home, C, Plus],
        ] {
            let group = Box::new(Horizontal, 6);
            group.set_homogeneous(true);
            for &button in row {
                let key = cap(button_name(button));
                group.append(&key);
                buttons.push((button, key));
            }
            panel.append(&group);
        }

        panel.append(&gtk::Separator::new(Horizontal));
        let last = Label::new(Some("Last press  —"));
        last.add_css_class("last");
        last.set_wrap(true);
        panel.append(&last);

        Self {
            panel,
            buttons,
            arrows,
            direction,
            left,
            right,
            held,
            last,
        }
    }

    #[cfg(test)]
    pub fn left_axes(&self) -> (i16, i16) {
        self.left.axes.get()
    }

    pub fn update(&self, previous: &Snapshot, state: &Snapshot) {
        let input = connected(state);
        let same_session = state.active == previous.active && state.source == previous.source;
        let old = connected(previous).filter(|_| same_session);
        self.left.set(input.map_or((0, 0), |i| i.left));
        self.right.set(input.map_or((0, 0), |i| i.right));

        // Stick motion alone should not rebuild the button labels.
        if same_session && input.map(digital) == old.map(digital) {
            return;
        }

        let pressed = input.map_or(&[][..], |i| i.pressed.as_slice());
        let mut face = Vec::new();
        let mut recent = Vec::new();
        for (button, key) in &self.buttons {
            let down = pressed.contains(button);
            highlight(key, down);
            if down && matches!(button, Button::A | Button::B | Button::X | Button::Y) {
                face.push(button_name(*button));
            }
            if down && !old.is_some_and(|i| i.pressed.contains(button)) {
                recent.push(button_name(*button));
            }
        }

        self.held.set_text(&if face.is_empty() {
            "Released".into()
        } else {
            face.join(" + ")
        });
        highlight(&self.held, !face.is_empty());

        let pad = input.map_or(DPad::Neutral, |i| i.dpad);
        let (name, arrows) = direction(pad);
        self.direction.set_text(name);
        highlight(&self.direction, pad != DPad::Neutral);
        for (key, down) in self.arrows.iter().zip(arrows) {
            highlight(key, down);
        }
        if pad != DPad::Neutral && old.is_none_or(|i| i.dpad != pad) {
            recent.push(name);
        }

        // Keep taps observable even when press and release arrive in one GTK frame.
        if !recent.is_empty() {
            self.last
                .set_text(&format!("Last press   {}", recent.join(" + ")));
        } else if !same_session || input.is_none() {
            self.last.set_text("Last press  —");
        }
    }
}

fn digital(input: &Input) -> (&[Button], DPad) {
    (&input.pressed, input.dpad)
}

fn connected(snapshot: &Snapshot) -> Option<&Input> {
    snapshot
        .active
        .as_ref()
        .filter(|a| a.connected)
        .map(|_| &snapshot.input)
}

#[cfg(test)]
mod tests;
