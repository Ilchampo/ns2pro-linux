use super::*;
use ns2pro_dbus::{Active, Transport};
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<Vec<InputEvent>>>>;

impl Gamepad {
    fn install_writer(&mut self, write: Writer) {
        assert!(self.pad.is_none());
        self.pad = Some(Pad::new(write));
    }

    pub(crate) fn record_writes(&mut self) -> Log {
        let log = Log::default();
        self.install_writer(record(&log).unwrap());
        log
    }

    pub(crate) fn fail_writes(&mut self, kind: io::ErrorKind) {
        self.install_writer(Box::new(move |_| {
            Err(io::Error::new(kind, "private diagnostic"))
        }));
    }
}

fn record(log: &Log) -> io::Result<Writer> {
    let log = log.clone();
    Ok(Box::new(move |events| {
        log.lock().unwrap().push(events.to_vec());
        Ok(())
    }))
}

fn held() -> Snapshot {
    let mut state = Snapshot {
        active: Some(Active {
            transport: Transport::Usb,
            connected: true,
            device_id: Some(1),
        }),
        ..Snapshot::default()
    };
    state.input.pressed.push(Button::A);
    state.input.left = (1024, 0);
    state
}

#[test]
fn each_physical_button_has_one_distinct_linux_key() {
    let keys = [
        Key::BTN_EAST,
        Key::BTN_SOUTH,
        Key::BTN_NORTH,
        Key::BTN_WEST,
        Key::BTN_TL,
        Key::BTN_TR,
        Key::BTN_TL2,
        Key::BTN_TR2,
        Key::BTN_THUMBL,
        Key::BTN_THUMBR,
        Key::BTN_START,
        Key::BTN_SELECT,
        Key::BTN_MODE,
        Key::BTN_TRIGGER_HAPPY1,
        Key::BTN_TRIGGER_HAPPY2,
        Key::BTN_TRIGGER_HAPPY3,
        Key::BTN_TRIGGER_HAPPY4,
    ];
    assert_eq!(keys.len(), Button::ALL.len());
    for (&button, key) in Button::ALL.iter().zip(keys) {
        let mut input = Snapshot::default().input;
        input.pressed.push(button);
        let events = Frame::from_input(&input).events(Some(&Frame::default()));
        assert_eq!(events, [*KeyEvent::new(key, 1)], "{button:?}");
    }
}

#[test]
fn both_sticks_use_symmetric_linux_bounds_and_invert_y_after_clamping() {
    assert_eq!(
        AXES[..4],
        [
            (Axis::ABS_X, 2048),
            (Axis::ABS_Y, 2048),
            (Axis::ABS_RX, 2048),
            (Axis::ABS_RY, 2048),
        ]
    );
    for (left, right, expected) in [
        ((0, 0), (0, 0), [0, 0, 0, 0]),
        ((1, -1), (-1, 1), [1, 1, -1, -1]),
        ((-1757, 700), (391, -428), [-1757, -700, 391, 428]),
        ((-2048, 2047), (2047, -2048), [-2048, -2047, 2047, 2048]),
        ((2047, -2048), (-2048, 2047), [2047, 2048, -2048, -2047]),
        (
            (i16::MIN, i16::MAX),
            (i16::MAX, i16::MIN),
            [-2048, -2047, 2047, 2048],
        ),
        (
            (i16::MAX, i16::MIN),
            (i16::MIN, i16::MAX),
            [2047, 2048, -2048, -2047],
        ),
    ] {
        let mut input = Snapshot::default().input;
        input.left = left;
        input.right = right;
        assert_eq!(
            Frame::from_input(&input).axes[..4],
            expected,
            "{left:?} {right:?}"
        );
    }
}

#[test]
fn hats_include_diagonals_and_sticks_point_down_for_positive_y() {
    let mut input = Snapshot::default().input;
    input.left = (i16::MIN, i16::MAX);
    input.right = (123, -456);
    let hats = [
        (0, 0),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];
    assert_eq!(hats.len(), DPad::ALL.len());
    for (&direction, (x, y)) in DPad::ALL.iter().zip(hats) {
        input.dpad = direction;
        assert_eq!(
            Frame::from_input(&input).axes,
            [-2048, -2047, 123, 456, x, y]
        );
    }
}

#[test]
fn only_confirmed_missing_native_input_enables_live_output() {
    for native in [None, Some(true), Some(false)] {
        let mut state = held();
        let mut output = Gamepad::new(Mode::Live);
        let log = Log::default();
        for probe in [None, Some(true)] {
            output
                .update_with(&state, probe, || panic!("duplicate gamepad"))
                .unwrap();
        }
        output
            .update_with(&state, Some(false), || record(&log))
            .unwrap();
        state.input.charging = Some(true);
        output
            .update_with(&state, Some(false), || panic!("reopened"))
            .unwrap();
        // Native takeover, loss of certainty or unplug with stale held input.
        if native == Some(false) {
            state.active = None;
        }
        output
            .update_with(&state, native, || panic!("reopened"))
            .unwrap();
        assert_eq!(Arc::strong_count(&log), 1);
        let frames = log.lock().unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[1],
            [
                *KeyEvent::new(Key::BTN_EAST, 0),
                *AbsoluteAxisEvent::new(Axis::ABS_X, 0)
            ]
        );
    }
}

#[test]
fn replay_modes_never_create_a_gamepad_for_live_input() {
    for mode in [Mode::ReplayOnly, Mode::ReplayUinput] {
        Gamepad::new(mode)
            .update_with(&held(), Some(false), || panic!("unexpected live output"))
            .unwrap();
    }
}

#[test]
fn replay_is_opt_in_and_releases_once_on_disconnect_and_timeout() {
    for &transport in Transport::ALL {
        let log = Log::default();
        let mut silent = [Mode::Live, Mode::ReplayOnly].map(Gamepad::new);
        let mut output = Gamepad::new(Mode::ReplayUinput);
        let mut opens = 0;
        ns2pro_replay::replay(transport.into(), |_, controller| {
            let mut state = Snapshot {
                source: Source::Replay,
                ..Snapshot::default()
            };
            state.update_controller(controller, None);
            for gamepad in &mut silent {
                gamepad
                    .update_with(&state, Some(false), || {
                        panic!("ordinary replay opened uinput")
                    })
                    .unwrap();
            }
            output
                .update_with(&state, None, || {
                    opens += 1;
                    record(&log)
                })
                .unwrap();
        })
        .unwrap();
        output
            .update_with(&Snapshot::default(), None, || panic!("idle"))
            .unwrap();
        assert_eq!(opens, 1);
        assert_eq!(Arc::strong_count(&log), 1);
        let a = |v| *KeyEvent::new(Key::BTN_EAST, v);
        let x = |v| *AbsoluteAxisEvent::new(Axis::ABS_X, v);
        assert_eq!(
            *log.lock().unwrap(),
            [
                vec![a(1)],
                vec![x(1024)],
                vec![a(0), x(0)],
                vec![a(1)],
                vec![a(0)]
            ]
        );
    }
}

#[test]
fn drop_releases_even_if_shutdown_was_interrupted() {
    let log = Log::default();
    let mut output = Gamepad::new(Mode::Live);
    output
        .update_with(&held(), Some(false), || record(&log))
        .unwrap();
    drop(output);
    assert_eq!(Arc::strong_count(&log), 1);
    let frames = log.lock().unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].len(), 2);
    assert!(frames[1].iter().all(|e| e.value() == 0));
}

#[test]
fn failed_output_creation_allows_a_later_native_fallback() {
    let mut output = Gamepad::new(Mode::Live);
    let state = held();
    let missing = || {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "private device path",
        ))
    };
    assert_eq!(
        output.update_with(&state, Some(false), missing),
        Err(OutputError::Missing)
    );
    let log = Log::default();
    output
        .update_with(&state, Some(false), || record(&log))
        .unwrap();
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn partial_write_attempts_full_reset_and_closes_even_if_reset_fails() {
    let mut output = Gamepad::new(Mode::Live);
    let log = Log::default();
    let error = output
        .update_with(&held(), Some(false), || {
            let mut write = record(&log)?;
            Ok(Box::new(move |events| {
                write(events)?;
                Err(io::ErrorKind::BrokenPipe.into())
            }))
        })
        .unwrap_err();
    assert_eq!(error, OutputError::Failed);
    assert_eq!(Arc::strong_count(&log), 1);
    let frames = log.lock().unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].len(), BUTTONS.len() + AXES.len());
    assert!(frames[1].iter().all(|e| e.value() == 0));
}

#[test]
fn handoff_reuses_the_pad_and_requires_release_before_a_second_press() {
    let mut output = Gamepad::new(Mode::Live);
    let log = Log::default();
    let mut state = held();
    state.input.dpad = DPad::Up;
    output
        .update_with(&state, Some(false), || record(&log))
        .unwrap();
    output.handoff();
    state.active.as_mut().unwrap().transport = Transport::Bluetooth;
    state.input.left = (0, 0);
    let mut send = |state: &Snapshot| {
        output
            .update_with(state, Some(false), || panic!("second pad"))
            .unwrap()
    };
    send(&state);
    send(&state);
    assert_eq!(log.lock().unwrap().len(), 2);
    state.input.pressed.clear();
    state.input.dpad = DPad::Neutral;
    send(&state);
    state.input.pressed.push(Button::A);
    state.input.dpad = DPad::Up;
    send(&state);
    let frames = log.lock().unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(
        frames[1],
        [
            *KeyEvent::new(Key::BTN_EAST, 0),
            *AbsoluteAxisEvent::new(Axis::ABS_X, 0),
            *AbsoluteAxisEvent::new(Axis::ABS_HAT0Y, 0)
        ]
    );
    assert_eq!(
        frames[2],
        [
            *KeyEvent::new(Key::BTN_EAST, 1),
            *AbsoluteAxisEvent::new(Axis::ABS_HAT0Y, -1)
        ]
    );
}

#[test]
fn held_press_survives_round_trip_without_retriggering_or_leaking_a_pad() {
    for &start in Transport::ALL {
        let other = match start {
            Transport::Usb => Transport::Bluetooth,
            Transport::Bluetooth => Transport::Usb,
        };
        let mut output = Gamepad::new(false);
        let mut state = held();
        state.active.as_mut().unwrap().transport = start;
        state.input.left = (0, 0);
        let down = [*KeyEvent::new(Key::BTN_EAST, 1)];
        let up = [*KeyEvent::new(Key::BTN_EAST, 0)];
        for _ in 0..10 {
            let log = Log::default();
            state.input.pressed.clear();
            output
                .update_with(&state, Some(false), || record(&log))
                .unwrap();
            let send = |output: &mut Gamepad, state: &Snapshot| {
                output
                    .update_with(state, Some(false), || panic!("second pad"))
                    .unwrap()
            };
            state.input.pressed.push(Button::A);
            send(&mut output, &state);
            // Switch back before the user releases A. The second handoff
            // must preserve the suppression even though output is neutral.
            for transport in [other, start] {
                output.handoff();
                state.active.as_mut().unwrap().transport = transport;
                send(&mut output, &state);
                send(&mut output, &state);
                assert_eq!(*log.lock().unwrap(), [down, up]);
            }
            state.input.pressed.clear();
            send(&mut output, &state);
            state.input.pressed.push(Button::A);
            send(&mut output, &state);
            send(&mut output, &Snapshot::default());
            assert_eq!(*log.lock().unwrap(), [down, up, down, up]);
            assert_eq!(Arc::strong_count(&log), 1);
        }
    }
}
