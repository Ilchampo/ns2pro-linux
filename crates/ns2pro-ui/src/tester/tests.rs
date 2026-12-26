use super::*;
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
