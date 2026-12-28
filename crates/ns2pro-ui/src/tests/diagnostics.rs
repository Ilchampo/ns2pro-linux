use super::*;
use async_channel::{Receiver, Sender};
use ns2pro_dbus::{BluetoothIssue, Button, UsbIssue};
use zbus::{Connection, object_server::ResponseDispatchNotifier};

type Reply = Sender<ResponseDispatchNotifier<Option<UsbIssue>>>;

struct DelayedService {
    initial: Snapshot,
    requests: Sender<Reply>,
}

#[zbus::interface(name = "io.github.Ilchampo.NS2Pro1.Controller")]
impl DelayedService {
    fn get_snapshot(&self) -> (Snapshot,) {
        (self.initial.clone(),)
    }

    async fn get_usb_issue(&self) -> ResponseDispatchNotifier<Option<UsbIssue>> {
        let (reply, response) = async_channel::bounded(1);
        self.requests.send(reply).await.unwrap();
        response.recv().await.unwrap()
    }

    fn get_bluetooth_issue(&self) -> Option<BluetoothIssue> {
        Some(BluetoothIssue::Denied)
    }
}

async fn serve(initial: &Snapshot) -> (Connection, Receiver<Reply>) {
    let (requests, pending) = async_channel::unbounded();
    let service = DelayedService {
        initial: initial.clone(),
        requests,
    };

    let bus = zbus::connection::Builder::session()
        .unwrap()
        .serve_at(PATH, service)
        .unwrap()
        .name(SERVICE)
        .unwrap()
        .build()
        .await
        .unwrap();

    (bus, pending)
}

async fn reply(request: Reply, issue: UsbIssue) {
    let (response, dispatched) = ResponseDispatchNotifier::new(Some(issue));
    request.send(response).await.unwrap();
    dispatched.await;
}

#[gtk::test]
#[ignore = "requires a private session bus and display, see README"]
async fn delayed_diagnostics_never_block_input_or_cross_owners() {
    glib::future_with_timeout(Duration::from_secs(10), exercise_delayed_replies())
        .await
        .unwrap();
}

async fn exercise_delayed_replies() {
    let connected = Snapshot {
        active: Some(Active {
            transport: Transport::Bluetooth,
            connected: true,
            device_id: Some(8),
        }),
        bluetooth: Availability::Ready,
        usb: Availability::PermissionDenied,
        devices: vec![
            Device {
                id: 4,
                label: "USB".into(),
                transport: Transport::Usb,
                saved: false,
            },
            saved(),
        ],
        ..Snapshot::default()
    };

    let (first, requests) = serve(&connected).await;
    let window = gtk::ApplicationWindow::builder().build();
    let manager = Manager::new(&window);
    // Keep requests pending beyond the test deadline, including the reconnect delay.
    manager.watch(&window, Duration::from_secs(30));
    window.present();

    let view = &manager.view;
    let first_probe = requests.recv().await.unwrap();
    let mut state = connected.clone();

    // Mark unrelated widgets so even a redundant render of the same value is detectable.
    assert!(view.actions.connection.grab_focus());
    view.actions.connection.set_label("action marker");
    view.power.battery.set_text("power marker");
    view.status.set_text("status marker");

    state.input.pressed.push(Button::A);
    emit_change(&first, &mut state).await;
    state.input.pressed.clear();
    publish(&first, &mut state, &manager).await;
    assert_eq!(view.tester.held.text(), "Released");
    assert_eq!(view.tester.last.text(), "Last press   A");

    state.input.left = (1024, 0);
    publish(&first, &mut state, &manager).await;
    assert_eq!(view.tester.left_axes(), (1024, 0));
    assert_eq!(view.power.battery.text(), "power marker");

    state.input.level = Some((5, 9));
    publish(&first, &mut state, &manager).await;
    assert!(view.power.battery.text().starts_with("Battery 5/9"));
    assert_eq!(view.tester.last.text(), "Last press   A");

    state.input.left = (-100, 100);
    state.input.charging = Some(true);
    publish(&first, &mut state, &manager).await;
    assert_eq!(view.tester.left_axes(), (-100, 100));
    assert!(view.power.battery.text().ends_with("Charging"));

    assert_eq!(view.status.text(), "status marker");
    assert_eq!(view.actions.connection.label().unwrap(), "action marker");
    assert!(view.actions.connection.is_focus());
    assert_eq!(view.actions.devices.selected(), 1);
    assert!(requests.is_empty());

    // A revision-only background failure supersedes the first lookup.
    publish(&first, &mut state, &manager).await;
    let second_probe = requests.recv().await.unwrap();
    reply(first_probe, UsbIssue::HidrawDenied).await;

    state.input.pressed.push(Button::B);
    publish(&first, &mut state, &manager).await;
    assert_eq!(view.tester.held.text(), "B");
    assert_eq!(
        view.guidance.detail(Transport::Usb),
        model::guidance(Transport::Usb, Availability::PermissionDenied)
    );

    state.active = None;
    // Disconnect must clear the previous readings even if the payload is stale.
    publish(&first, &mut state, &manager).await;
    assert_eq!(view.status.text(), "Disconnected");
    assert_eq!(view.tester.held.text(), "Released");
    assert_eq!(view.tester.last.text(), "Last press  —");
    assert_eq!(view.tester.left_axes(), (0, 0));
    assert_eq!(view.power.battery.text(), "Battery unavailable");

    let disconnected_probe = requests.recv().await.unwrap();
    until(|| {
        view.guidance.detail(Transport::Bluetooth)
            == model::bluetooth_recovery(BluetoothIssue::Denied)
    })
    .await;
    assert!(requests.is_empty());

    // Release only the name so the old service can still send its late replies.
    first.release_name(SERVICE).await.unwrap();
    until(|| manager.proxy.borrow().is_none()).await;
    assert_eq!(view.status.text(), "Service offline");
    assert_eq!(view.guidance.bluetooth_issue.get(), None);
    assert_eq!(*manager.state.borrow(), Snapshot::default());

    let (replacement, requests) = serve(&connected).await;
    let current = requests.recv().await.unwrap();
    reply(current, UsbIssue::ConfigurationDenied).await;
    let current_guidance = model::usb_recovery(UsbIssue::ConfigurationDenied);
    until(|| view.guidance.detail(Transport::Usb) == current_guidance).await;

    reply(second_probe, UsbIssue::OutputMissing).await;
    reply(disconnected_probe, UsbIssue::Busy).await;

    let mut state = connected;
    state.input.pressed.push(Button::A);
    publish(&replacement, &mut state, &manager).await;
    assert_eq!(view.tester.held.text(), "A");
    assert_eq!(view.guidance.detail(Transport::Usb), current_guidance);
    assert!(requests.is_empty());

    publish(&replacement, &mut state, &manager).await;
    let closing = requests.recv().await.unwrap();
    let weak = Rc::downgrade(&manager);
    window.close();
    drop(manager);
    until(|| weak.upgrade().is_none()).await;
    reply(closing, UsbIssue::Busy).await;
    assert!(!window.is_visible());
    replacement.release_name(SERVICE).await.unwrap();
}
