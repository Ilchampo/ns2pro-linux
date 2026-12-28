use super::*;
use crate::{Service, bluetooth::saved::start_writer, usb::Error};
use futures_lite::future::poll_once;
use ns2pro_dbus::{Availability, Device};
use std::{
    pin::pin,
    sync::{Arc, mpsc},
};

fn attach(s: &mut Playback, id: u64) -> Session {
    s.usb_devices(
        vec![Device {
            id,
            label: "USB".into(),
            transport: Transport::Usb,
            saved: false,
        }],
        Some(id),
    );
    s.usb_request().unwrap().1
}

fn wireless(name: &str) -> Report {
    ns2pro_protocol::decode_ble(PRO_UUID, &packet(PRO_UUID, name)).unwrap()
}

fn assert_active(s: &Playback, transport: Transport, connected: bool) {
    let active = s.current.active.as_ref().unwrap();
    assert_eq!(active.transport, transport);
    assert_eq!(active.connected, connected);
    if !connected {
        assert_eq!(s.current.input, Snapshot::default().input);
    }
}

#[tokio::test]
async fn slow_preference_writes_allow_input_and_usb_but_commands_wait_for_completion() {
    let (state, bt, changes) = connecting();
    let state = Arc::new(state);
    let service = Service(state.clone());
    let (link, send, _) = script(Scenario::Stream);

    // Block each write until the test has observed its effects on live state.
    let (started, writes) = async_channel::bounded(1);
    let (release, gate) = mpsc::channel();
    let writer = start_writer(&state, move |snapshot| {
        started
            .try_send((snapshot.automatic, snapshot.records.len()))
            .unwrap();
        gate.recv_timeout(Duration::from_secs(5)).unwrap();
        Ok(())
    })
    .unwrap();

    let exercise = async {
        for name in ["idle", "button-A"] {
            send.try_send(packet(PRO_UUID, name)).unwrap();
        }
        assert_eq!(writes.recv().await.unwrap(), (Some(bt.id), 1));
        assert_eq!(changes.recv().await.unwrap().input.pressed, [Button::A]);

        send.try_send(packet(PRO_UUID, "idle")).unwrap();
        let released = changes.recv().await.unwrap();
        assert!(released.input.pressed.is_empty());
        assert!(released.active.unwrap().connected);

        {
            let mut s = state.lock().unwrap();
            let usb = attach(&mut s, 1);
            s.usb_report(&usb, wireless("button-B"), NativeInput::Usable)
                .unwrap();
        }
        let (snapshot,) = service.get_snapshot();
        assert_eq!(snapshot.active.unwrap().transport, Transport::Usb);
        assert_eq!(snapshot.input.pressed, [Button::B]);

        // Disconnect must wait for its own manual write, even after the older save finishes.
        let mut disconnect = pin!(service.disconnect());
        assert!(poll_once(&mut disconnect).await.is_none());
        assert!(service.get_snapshot().0.active.is_none());

        release.send(()).unwrap();
        assert_eq!(writes.recv().await.unwrap(), (None, 1));
        assert!(poll_once(&mut disconnect).await.is_none());
        release.send(()).unwrap();
        disconnect.await.unwrap();

        let mut forget = pin!(service.forget(bt.id));
        assert!(poll_once(&mut forget).await.is_none());
        assert_eq!(writes.recv().await.unwrap(), (None, 0));

        let controller = || {
            service
                .get_snapshot()
                .0
                .devices
                .into_iter()
                .find(|d| d.id == bt.id)
        };
        assert!(controller().unwrap().saved);
        assert!(matches!(
            service.reconnect(bt.id),
            Err(ServiceError::Busy(_))
        ));

        state.lock().unwrap().shutdown();
        assert!(poll_once(&mut forget).await.is_none());
        release.send(()).unwrap();
        forget.await.unwrap();
        assert!(controller().is_none());
        assert!(writes.recv().await.is_err());
    };

    timeout(Duration::from_secs(10), async {
        tokio::join!(serve(&state, &bt, link), exercise);
    })
    .await
    .unwrap();
    writer.join().unwrap();
}

#[tokio::test(start_paused = true)]
async fn output_failure_never_saves_a_new_controller_or_retries_a_saved_one() {
    use std::io::ErrorKind;

    let report = wireless("button-A");
    for (kind, failure) in [
        (
            ErrorKind::PermissionDenied,
            Failure(Issue::OutputDenied, Fault::Denied),
        ),
        (
            ErrorKind::NotFound,
            Failure(Issue::OutputMissing, Fault::Missing),
        ),
        (ErrorKind::BrokenPipe, Failure(Issue::Output, Fault::Failed)),
    ] {
        for was_ready in [false, true] {
            let (state, bt, changes) = connecting();
            let mut s = state.lock().unwrap();
            if was_ready {
                s.bluetooth_report(&bt, report, NativeInput::Usable)
                    .unwrap();
                assert_eq!(changes.try_recv().unwrap().input.pressed, [Button::A]);
                assert_eq!(s.bluetooth.saved.automatic, Some(bt.id));
            }

            s.gamepad.fail_writes(kind);
            assert_eq!(
                s.bluetooth_report(&bt, report, NativeInput::Unavailable),
                Err(failure)
            );
            assert_eq!(s.bluetooth.issue(), Some(failure.0));
            assert!(s.bluetooth.ready_since.is_none());
            assert!(s.bluetooth.retry.is_none());
            assert!(s.bluetooth.saved.automatic.is_none());

            let idle = changes.try_recv().unwrap();
            assert!(idle.active.is_none());
            assert_eq!(idle.input, Snapshot::default().input);
            assert_eq!(idle.devices[0].saved, was_ready);

            assert_eq!(
                s.bluetooth_report(&bt, report, NativeInput::Unavailable),
                Err(Failure(Issue::Reports, Fault::Lost))
            );
            assert!(changes.is_empty());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn held_button_crosses_usb_and_back_without_a_second_key_down() {
    use evdev::{KeyCode, KeyEvent};

    let (state, bt, _changes) = connecting();
    let mut s = state.lock().unwrap();
    let frames = s.gamepad.record_writes();
    let held = wireless("button-A");
    let press = [*KeyEvent::new(KeyCode::BTN_EAST, 1)];
    let release = [*KeyEvent::new(KeyCode::BTN_EAST, 0)];

    s.bluetooth_report(&bt, held, NativeInput::Unavailable)
        .unwrap();
    assert_eq!(*frames.lock().unwrap(), [press]);

    let usb = attach(&mut s, 1);
    s.usb_report(&usb, held, NativeInput::Unavailable).unwrap();
    assert_eq!(*frames.lock().unwrap(), [press, release]);

    s.usb_failed(&usb, Error::Removed);
    let resumed = s.bluetooth.attempt.clone().unwrap();
    s.bluetooth_report(&resumed, held, NativeInput::Unavailable)
        .unwrap();
    assert_eq!(s.current.input.pressed, [Button::A]);
    s.bluetooth_report(&resumed, wireless("idle"), NativeInput::Unavailable)
        .unwrap();
    assert_eq!(*frames.lock().unwrap(), [press, release]);

    s.bluetooth_report(&resumed, held, NativeInput::Unavailable)
        .unwrap();
    s.disconnect().unwrap();
    assert_eq!(*frames.lock().unwrap(), [press, release, press, release]);
    assert_eq!(Arc::strong_count(&frames), 1);
}

#[tokio::test(start_paused = true)]
async fn charger_and_failed_usb_setup_do_not_interrupt_wireless_input() {
    let (state, bt, _changes) = connecting();
    let mut s = state.lock().unwrap();

    // No data interface on the charger. External power is telemetry only.
    s.bluetooth_report(&bt, wireless("charging"), NativeInput::Usable)
        .unwrap();
    s.usb_devices(vec![], None);
    assert_eq!(s.current.input.external_power, Some(true));
    assert!(s.usb_request().is_none());

    for (id, error) in [
        Error::Denied,
        Error::NativeDenied,
        Error::Timeout,
        Error::Protocol,
        Error::Removed,
    ]
    .into_iter()
    .enumerate()
    {
        let usb = attach(&mut s, id as u64 + 1);
        s.bluetooth_report(&bt, wireless("button-A"), NativeInput::Usable)
            .unwrap();
        let held = s.current.input.clone();

        s.usb_failed(&usb, error);
        assert_active(&s, Transport::Bluetooth, true);
        assert_eq!(s.current.input, held);
        assert_eq!(
            s.usb_report(&usb, Report::default(), NativeInput::Usable),
            Err(Error::Cancelled)
        );
        s.bluetooth_report(&bt, Report::default(), NativeInput::Usable)
            .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn switching_both_ways_retires_callbacks_and_publishes_neutral_before_input() {
    let (state, mut bt, changes) = connecting();
    let mut s = state.lock().unwrap();

    for id in 1..=10 {
        s.bluetooth_report(&bt, wireless("button-A"), NativeInput::Usable)
            .unwrap();
        let usb = attach(&mut s, id);
        assert_active(&s, Transport::Bluetooth, true);
        assert_eq!(s.current.input.pressed, [Button::A]);
        while changes.try_recv().is_ok() {}

        s.usb_report(&usb, wireless("button-B"), NativeInput::Usable)
            .unwrap();
        let neutral = changes.try_recv().unwrap();
        assert_eq!(neutral.input, Snapshot::default().input);
        assert!(!neutral.active.unwrap().connected);
        assert_eq!(changes.try_recv().unwrap().input.pressed, [Button::B]);

        assert!(
            s.bluetooth_report(&bt, Report::default(), NativeInput::Usable)
                .is_err()
        );
        s.end_bluetooth(&bt, Some(Failure(Issue::Reports, Fault::Lost)));
        assert_active(&s, Transport::Usb, true);
        assert_eq!(s.current.usb, Availability::Ready);
        assert_eq!(s.current.input.pressed, [Button::B]);
        assert!(s.bluetooth.retry.is_none());
        assert!(changes.is_empty());

        s.usb_failed(&usb, Error::Removed);
        assert_active(&s, Transport::Bluetooth, false);
        assert_eq!(s.current.active.as_ref().unwrap().device_id, Some(bt.id));
        assert_eq!(
            s.usb_report(&usb, Report::default(), NativeInput::Usable),
            Err(Error::Cancelled)
        );
        s.usb_failed(&usb, Error::Removed);
        bt = s.bluetooth.attempt.clone().unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn usb_during_gatt_setup_cancels_the_lease_and_can_return_to_the_selection() {
    let (state, bt, _changes) = connecting();
    let (link, _send, log) = script(Scenario::Stream);

    let insert = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(log.borrow().subscribed);

        let mut s = state.lock().unwrap();
        let usb = attach(&mut s, 1);
        assert_active(&s, Transport::Bluetooth, false);
        s.usb_report(&usb, Report::default(), NativeInput::Usable)
            .unwrap();
        assert_active(&s, Transport::Usb, true);
        usb
    };

    let (_, usb) = tokio::join!(serve(&state, &bt, link), insert);
    assert!(log.borrow().released && log.borrow().closed);

    let mut s = state.lock().unwrap();
    s.usb_failed(&usb, Error::Removed);
    assert_active(&s, Transport::Bluetooth, false);
    assert!(!s.controller.is_current(&bt.session));

    let pending = attach(&mut s, 2);
    s.disconnect().unwrap();
    assert!(!s.usb_current(&pending));
    assert!(s.current.active.is_none());
}

#[tokio::test(start_paused = true)]
async fn concurrent_losses_and_pending_retry_cannot_steal_usb_or_restart_after_disconnect() {
    for wireless_first in [true, false] {
        let (state, bt, _changes) = connecting();
        let mut s = state.lock().unwrap();
        s.bluetooth_report(&bt, wireless("button-A"), NativeInput::Usable)
            .unwrap();
        let usb = attach(&mut s, 1);

        if wireless_first {
            s.end_bluetooth(&bt, Some(Failure(Issue::Reports, Fault::Lost)));
            assert!(s.bluetooth.retry.is_some());
        }

        s.usb_report(&usb, wireless("button-B"), NativeInput::Usable)
            .unwrap();
        assert!(s.bluetooth.retry.is_none());
        assert_active(&s, Transport::Usb, true);

        s.disconnect().unwrap();
        s.usb_failed(&usb, Error::Removed);
        s.end_bluetooth(&bt, Some(Failure(Issue::Reports, Fault::Lost)));
        assert!(s.current.active.is_none());
        assert_eq!(s.current.input, Snapshot::default().input);
        assert!(s.bluetooth.retry.is_none());
        assert!(s.bluetooth.saved.automatic.is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn losing_both_transports_in_either_order_leaves_one_neutral_retry() {
    for wireless_first in [true, false] {
        let (state, bt, _changes) = connecting();
        let mut s = state.lock().unwrap();
        s.bluetooth_report(&bt, wireless("button-A"), NativeInput::Usable)
            .unwrap();
        let usb = attach(&mut s, 1);
        let lost =
            |s: &mut Playback| s.end_bluetooth(&bt, Some(Failure(Issue::Reports, Fault::Lost)));

        if wireless_first {
            lost(&mut s);
            s.usb_failed(&usb, Error::Removed);
        } else {
            s.usb_failed(&usb, Error::Removed);
            lost(&mut s);
        }

        assert_active(&s, Transport::Bluetooth, false);
        assert!(s.bluetooth.retry.is_some());
        assert_eq!(s.bluetooth.retries, 1);
        assert!(s.usb_request().is_none());
        assert!(!s.controller.is_current(&bt.session));

        s.disconnect().unwrap();
        assert!(s.current.active.is_none());
        assert!(s.bluetooth.retry.is_none());
    }
}
