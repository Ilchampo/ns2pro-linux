use super::*;
use cairo::{Context, Error, Format, ImageSurface};
use ns2pro_dbus::{Active, Source, Transport};

fn connected_state(transport: Transport) -> Snapshot {
    Snapshot {
        source: Source::Replay,
        active: Some(Active {
            transport,
            connected: true,
            device_id: None,
        }),
        ..Snapshot::default()
    }
}

#[test]
fn stick_position_preserves_the_asymmetric_range_and_points_up_for_positive_y() {
    assert_eq!(position((0, 0)), (0.0, 0.0));
    assert_eq!(position((1024, 512)), (0.5, -0.25));
    assert_eq!(position((-2048, 2047)), (-1.0, -2047.0 / 2048.0));
    assert_eq!(position((2047, -2048)), (2047.0 / 2048.0, 1.0));
}

#[test]
fn out_of_range_stick_values_stop_at_the_plot_bounds() {
    assert_eq!(position((2048, 2048)), (1.0, -1.0));
    assert_eq!(position((i16::MIN, i16::MAX)), (-1.0, -1.0));
    assert_eq!(position((i16::MAX, i16::MIN)), (1.0, 1.0));
}

fn finished_context() -> Context {
    let surface = ImageSurface::create(Format::ARgb32, 104, 104).unwrap();
    let cr = Context::new(&surface).unwrap();
    surface.finish();
    cr
}

#[test]
fn drawing_propagates_a_finished_surface_error() {
    let cr = finished_context();
    assert_eq!(
        draw_stick(&cr, 104, 104, (0, 0)),
        Err(Error::SurfaceFinished)
    );
}

#[test]
fn a_plot_too_small_for_the_marker_skips_the_frame() {
    let surface = ImageSurface::create(Format::ARgb32, 16, 12).unwrap();
    let cr = Context::new(&surface).unwrap();
    draw_stick(&cr, 16, 12, (0, 0)).unwrap();

    surface
        .with_data(|pixels| assert!(pixels.iter().all(|&byte| byte == 0)))
        .unwrap();
}

fn assert_marker(surface: &ImageSurface, x: i32, y: i32) {
    // Sample inside the bright marker on both axes so the thin line alone cannot pass.
    surface
        .with_data(|data| {
            for (px, py) in [(x - 3, y), (x + 3, y), (x, y - 3), (x, y + 3)] {
                let offset = (py * surface.stride() + px * 4) as usize;
                let argb = u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap());
                let green = (argb >> 8) & 0xff;
                assert!(green > 200, "missing stick marker at ({x}, {y})");
            }
        })
        .unwrap();
}

#[gtk::test]
#[ignore = "requires a display, see README"]
fn failed_stick_frames_leave_input_and_later_draws_working() {
    let tester = Tester::new();
    let left = &tester.left;
    let mut draw = stick_draw_func(left.axes.clone());

    for _ in 0..2 {
        let cr = finished_context();
        draw(&left.plot, &cr, 104, 104);
        assert_eq!(cr.status(), Err(Error::SurfaceFinished));
    }

    let idle = connected_state(Transport::Usb);
    let mut active = idle.clone();
    active.input.left = (1024, 1024);
    active.input.right = (-2048, 0);
    active.input.pressed.push(Button::A);

    tester.update(&idle, &active);
    assert_eq!(left.values.text(), "X 1024   Y 1024");
    assert_eq!(tester.right.values.text(), "X -2048   Y 0");
    assert_eq!(tester.held.text(), "A");

    let surface = ImageSurface::create(Format::ARgb32, 104, 104).unwrap();
    let cr = Context::new(&surface).unwrap();
    draw(&left.plot, &cr, 104, 104);
    cr.status().unwrap();
    assert_marker(&surface, 74, 30);

    tester.update(&active, &idle);
    assert_eq!(tester.held.text(), "Released");
    assert_eq!(tester.last.text(), "Last press   A");
}

#[gtk::test]
#[ignore = "requires a display, see README"]
fn stick_marker_tracks_axes_and_resizes_with_the_drawing_area() {
    let tester = Tester::new();
    let window = gtk::Window::builder().child(&tester.panel).build();
    window.present();
    let plot = &tester.left.plot;
    let parent = plot.parent().unwrap();

    for (axes, width, height, x, y) in [
        ((0, 0), 104, 104, 52, 52),
        ((-2048, 0), 104, 104, 8, 52),
        ((2047, 0), 104, 104, 96, 52),
        ((0, 2047), 104, 104, 52, 8),
        ((0, -2048), 104, 104, 52, 96),
        ((-2048, 2047), 104, 104, 8, 8),
        ((2047, -2048), 104, 104, 96, 96),
        ((1024, 1024), 160, 112, 104, 32),
        ((1024, 1024), 112, 160, 80, 56),
    ] {
        tester.left.set(axes);
        plot.allocate(width, height, -1, None);
        let snapshot = gtk::Snapshot::new();
        parent.snapshot_child(plot, &snapshot);

        let surface = ImageSurface::create(Format::ARgb32, width, height).unwrap();
        let cr = Context::new(&surface).unwrap();
        snapshot.to_node().unwrap().draw(&cr);
        cr.status().unwrap();
        assert_marker(&surface, x, y);
    }

    window.close();
}

#[test]
fn pad_lights_the_two_adjacent_arrows_for_each_diagonal() {
    for (pad, arrows) in [
        (DPad::Neutral, ""),
        (DPad::Up, "↑"),
        (DPad::UpRight, "↑→"),
        (DPad::Right, "→"),
        (DPad::DownRight, "→↓"),
        (DPad::Down, "↓"),
        (DPad::DownLeft, "↓←"),
        (DPad::Left, "←"),
        (DPad::UpLeft, "↑←"),
    ] {
        let lit: String = "↑→↓←"
            .chars()
            .zip(direction(pad).1)
            .filter_map(|(arrow, on)| on.then_some(arrow))
            .collect();
        assert_eq!(lit, arrows, "{pad:?}");
    }
}

#[gtk::test]
#[ignore = "requires a display, see README"]
fn even_a_press_and_release_in_one_frame_leaves_a_record() {
    let tester = Tester::new();
    let idle = connected_state(Transport::Usb);
    assert_eq!(tester.buttons.len(), Button::ALL.len());

    for &button in Button::ALL {
        let mut pressed = idle.clone();
        pressed.input.pressed.push(button);
        tester.update(&idle, &pressed);
        for (b, key) in &tester.buttons {
            assert_eq!(key.has_css_class("pressed"), *b == button);
        }

        tester.update(&pressed, &idle);
        assert!(
            tester
                .buttons
                .iter()
                .all(|(_, key)| !key.has_css_class("pressed"))
        );
        assert_eq!(
            tester.last.text(),
            format!("Last press   {}", button_name(button))
        );
    }
}

#[gtk::test]
#[ignore = "requires a display, see README"]
fn restored_snapshot_and_disconnect_reset_every_control() {
    for &transport in Transport::ALL {
        let tester = Tester::new();
        let mut active = connected_state(transport);
        active.input.pressed = Button::ALL.to_vec();
        active.input.dpad = DPad::DownLeft;
        active.input.left = (-2048, 2047);
        active.input.right = (2047, -2048);

        tester.update(&Snapshot::default(), &active);
        assert!(
            tester
                .buttons
                .iter()
                .all(|(_, key)| key.has_css_class("pressed"))
        );
        assert_eq!(tester.held.text(), "X + A + B + Y");
        assert_eq!(tester.direction.text(), "Down-left");

        assert_eq!(tester.left.axes.get(), active.input.left);
        assert_eq!(tester.right.axes.get(), active.input.right);
        assert_eq!(tester.left.values.text(), "X -2048   Y 2047");
        assert_eq!(tester.right.values.text(), "X 2047   Y -2048");

        // An inactive snapshot must be neutral even if stale fields are supplied.
        let mut disconnected = active.clone();
        disconnected.active = None;
        tester.update(&active, &disconnected);
        assert!(
            tester
                .buttons
                .iter()
                .all(|(_, key)| !key.has_css_class("pressed"))
        );
        assert!(
            tester
                .arrows
                .iter()
                .all(|key| !key.has_css_class("pressed"))
        );

        assert_eq!(tester.direction.text(), "Neutral");
        assert_eq!(tester.held.text(), "Released");
        assert_eq!(tester.last.text(), "Last press  —");
        assert_eq!(tester.left.axes.get(), (0, 0));
        assert_eq!(tester.right.axes.get(), (0, 0));
    }
}
