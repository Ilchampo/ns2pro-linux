use super::*;
use crate::usb::Error;
use ns2pro_dbus::{Availability, Device};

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

#[tokio::test(start_paused = true)]
async fn charger_and_failed_usb_setup_do_not_interrupt_wireless_input() {
    let (state, bt, _changes) = connecting();
    let mut s = state.lock().unwrap();
    // No data interface on the charger. External power is telemetry only.
    s.bluetooth_report(&bt, wireless("charging"), true).unwrap();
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
        s.bluetooth_report(&bt, wireless("button-A"), true).unwrap();
        let held = s.current.input.clone();
        s.usb_failed(&usb, error);
        assert_active(&s, Transport::Bluetooth, true);
        assert_eq!(s.current.input, held);
        assert_eq!(
            s.usb_report(&usb, Report::default(), true),
            Err(Error::Cancelled)
        );
        s.bluetooth_report(&bt, Report::default(), true).unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn switching_both_ways_retires_callbacks_and_publishes_neutral_before_input() {
    let (state, mut bt, changes) = connecting();
    let mut s = state.lock().unwrap();
    for id in 1..=10 {
        s.bluetooth_report(&bt, wireless("button-A"), true).unwrap();
        let usb = attach(&mut s, id);
        assert_active(&s, Transport::Bluetooth, true);
        assert_eq!(s.current.input.pressed, [Button::A]);
        while changes.try_recv().is_ok() {}
        s.usb_report(&usb, wireless("button-B"), true).unwrap();
        let neutral = changes.try_recv().unwrap();
        assert_eq!(neutral.input, Snapshot::default().input);
        assert!(!neutral.active.unwrap().connected);
        assert_eq!(changes.try_recv().unwrap().input.pressed, [Button::B]);
        assert!(s.bluetooth_report(&bt, Report::default(), true).is_err());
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
            s.usb_report(&usb, Report::default(), true),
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
        s.usb_report(&usb, Report::default(), true).unwrap();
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
        s.bluetooth_report(&bt, wireless("button-A"), true).unwrap();
        let usb = attach(&mut s, 1);
        if wireless_first {
            s.end_bluetooth(&bt, Some(Failure(Issue::Reports, Fault::Lost)));
            assert!(s.bluetooth.retry.is_some());
        }
        s.usb_report(&usb, wireless("button-B"), true).unwrap();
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
        s.bluetooth_report(&bt, wireless("button-A"), true).unwrap();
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
