mod model;
mod tester;
#[cfg(test)]
mod tests;
mod view;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use futures_lite::future;
use gtk::{glib, prelude::*};
use model::{Action, Controls};
use ns2pro_dbus::{ClientError, ControllerProxy, ServiceError, Snapshot, Subscription, Transport};
use view::View;

const DIAGNOSTIC_TIMEOUT: Duration = Duration::from_millis(500);

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("io.github.Ilchampo.NS2Pro")
        .build();
    app.set_accels_for_action("window.close", &["<Control>q"]);

    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }

        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("NS2Pro Linux")
            .default_width(760)
            .build();

        let manager = Manager::new(&window);
        manager.watch(&window, DIAGNOSTIC_TIMEOUT);
        window.present();
    });

    app.run()
}

struct Manager {
    view: View,
    state: RefCell<Snapshot>,
    proxy: RefCell<Option<ControllerProxy<'static>>>,
    generation: Cell<u64>,
    pending: Cell<bool>,
    confirming: Cell<bool>,
    error: Cell<Option<&'static str>>,
}

impl Manager {
    fn new(window: &gtk::ApplicationWindow) -> Rc<Self> {
        let css = gtk::CssProvider::new();
        css.load_from_data(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(window),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let manager = Rc::new(Self {
            view: View::new(window),
            state: RefCell::default(),
            proxy: RefCell::default(),
            generation: Cell::new(0),
            pending: Cell::new(false),
            confirming: Cell::new(false),
            error: Cell::new(None),
        });

        let view = &manager.view;
        let actions = &view.actions;
        manager.bind(&actions.scan, |c| c.discovery);
        manager.bind(&actions.connection, |c| c.connection);
        manager.bind(&actions.forget, |c| c.forget);

        manager.bind(&view.replay.play_usb, |c| {
            c.can_replay.then_some(Action::Replay(Transport::Usb))
        });
        manager.bind(&view.replay.play_ble, |c| {
            c.can_replay.then_some(Action::Replay(Transport::Bluetooth))
        });
        manager.bind(&view.replay.stop, |c| {
            c.replaying.then_some(Action::StopReplay)
        });

        let weak = Rc::downgrade(&manager);
        actions.cancel.connect_clicked(move |_| {
            if let Some(manager) = weak.upgrade() {
                manager.confirming.set(false);
                manager.render_controls();
            }
        });

        let weak = Rc::downgrade(&manager);
        actions.devices.connect_selected_notify(move |_| {
            if let Some(manager) = weak.upgrade() {
                manager.confirming.set(false);
                manager.error.set(None);
                manager.render_controls();
            }
        });

        manager.update_devices(Snapshot::default());
        manager
    }

    fn controls(&self) -> Controls {
        if self.proxy.borrow().is_none() {
            return Controls::default();
        }

        let state = self.state.borrow();
        model::controls(&state, self.view.actions.selected(&state.devices))
    }

    fn render_controls(&self) {
        let online = self.proxy.borrow().is_some();
        let controls = self.controls();
        if controls.forget.is_none() {
            self.confirming.set(false);
        }

        let confirming = self.confirming.get();
        let pending = self.pending.get();
        let state = self.state.borrow();
        self.view.render_connection(&state, online, &controls);
        self.view
            .actions
            .render(&state, online, &controls, pending, confirming);
        self.view
            .replay
            .render(&controls, online, pending, confirming);

        let message = if confirming {
            Some("Forget this controller in NS2Pro? Bluetooth pairings will stay unchanged.")
        } else {
            self.error.get()
        };
        self.view.notice.set_text(message.unwrap_or_default());
        self.view.notice.set_visible(message.is_some());
    }

    fn update_devices(&self, snapshot: Snapshot) {
        self.view.guidance.usb_issue.set(None);
        self.view.guidance.bluetooth_issue.set(None);

        let previous = self.state.replace(snapshot);
        let state = self.state.borrow();
        self.view.tester.update(&previous, &state);
        self.view.power.render(&state);

        if previous.devices != state.devices || previous.active != state.active {
            let selected = self.view.actions.selected(&previous.devices).map(|d| d.id);
            let active = state.active.as_ref().and_then(|a| a.device_id);
            self.confirming.set(false);
            self.view
                .actions
                .set_devices(&state.devices, active.or(selected));
        }

        self.render_controls();
    }

    fn update_input(&self, snapshot: Snapshot, changes: model::InputChanges) {
        let previous = self.state.replace(snapshot);
        let state = self.state.borrow();

        if changes.tester {
            self.view.tester.update(&previous, &state);
        }
        if changes.power {
            self.view.power.render(&state);
        }
    }

    async fn lookup<T>(
        &self,
        enabled: bool,
        request: impl Future<Output = Result<Option<T>, ServiceError>>,
        target: &Cell<Option<T>>,
    ) {
        if !enabled {
            return;
        }

        if let Ok(Some(issue)) = request.await {
            target.set(Some(issue));
            self.view
                .render_connection(&self.state.borrow(), true, &self.controls());
        }
    }

    async fn next_device_state(
        &self,
        subscription: &mut Subscription,
    ) -> Result<Snapshot, ClientError> {
        loop {
            let snapshot = subscription.next_change().await?;
            let Some(changes) = model::input_changes(&self.state.borrow(), &snapshot) else {
                return Ok(snapshot);
            };

            self.update_input(snapshot, changes);
        }
    }

    async fn observe(
        &self,
        snapshot: Snapshot,
        subscription: &mut Subscription,
        diagnostic_timeout: Duration,
    ) -> Result<Snapshot, ClientError> {
        let live = snapshot.source == ns2pro_dbus::Source::Live;
        let active = snapshot.active.as_ref().map(|a| a.transport);
        let detected = |transport| snapshot.devices.iter().any(|d| d.transport == transport);

        let query_usb = live
            && active != Some(Transport::Usb)
            && snapshot.usb != ns2pro_dbus::Availability::Ready
            && detected(Transport::Usb);
        let query_bluetooth = live
            && active != Some(Transport::Bluetooth)
            && !snapshot.discovering
            && (snapshot.bluetooth != ns2pro_dbus::Availability::Ready
                || detected(Transport::Bluetooth));

        self.update_devices(snapshot);

        let proxy = subscription.commands().clone();
        let diagnostics = async {
            let requests = future::zip(
                self.lookup(
                    query_usb,
                    proxy.get_usb_issue(),
                    &self.view.guidance.usb_issue,
                ),
                self.lookup(
                    query_bluetooth,
                    proxy.get_bluetooth_issue(),
                    &self.view.guidance.bluetooth_issue,
                ),
            );
            let _ = glib::future_with_timeout(diagnostic_timeout, requests).await;

            // Finishing diagnostics must never interrupt the subscription.
            future::pending().await
        };

        // Poll changes first. A new device state, owner loss or window close
        // drops both lookups before their replies can affect another session.
        future::or(self.next_device_state(subscription), diagnostics).await
    }

    fn watch(self: &Rc<Self>, window: &gtk::ApplicationWindow, diagnostic_timeout: Duration) {
        let task = glib::spawn_future_local(self.clone().subscribe(diagnostic_timeout));
        // An aborted GLib handle still owns its source until the handle drops.
        let task = Cell::new(Some(task));

        window.connect_close_request(move |_| {
            if let Some(task) = task.take() {
                task.abort();
            }
            glib::Propagation::Proceed
        });
    }

    async fn subscribe(self: Rc<Self>, diagnostic_timeout: Duration) {
        let mut first_open = true;

        loop {
            let open = async {
                let bus = zbus::Connection::session().await?;

                // Only the window requests activation. Respect an explicit stop
                // during this session and keep source builds usable without a
                // D-Bus service file.
                if first_open {
                    first_open = false;
                    let dbus = zbus::fdo::DBusProxy::new(&bus).await?;
                    let name =
                        zbus::names::WellKnownName::from_static_str_unchecked(ns2pro_dbus::SERVICE);
                    let _ = dbus.start_service_by_name(name, 0).await;
                }

                Subscription::open(&bus).await
            };

            if let Ok(Ok((mut subscription, initial))) =
                glib::future_with_timeout(Duration::from_secs(5), open).await
            {
                self.proxy.replace(Some(subscription.commands().clone()));
                let mut state = initial;
                while let Ok(next) = self
                    .observe(state, &mut subscription, diagnostic_timeout)
                    .await
                {
                    state = next;
                }

                // Invalidate commands and device handles before trying another owner.
                self.generation.set(self.generation.get() + 1);
                self.proxy.replace(None);
                self.pending.set(false);
                self.error.set(None);
                self.update_devices(Snapshot::default());
            }

            glib::timeout_future(Duration::from_secs(2)).await;
        }
    }

    fn bind(self: &Rc<Self>, button: &gtk::Button, select: fn(Controls) -> Option<Action>) {
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            let Some(manager) = weak.upgrade() else {
                return;
            };
            let Some(action) = select(manager.controls()) else {
                return;
            };
            let Some(proxy) = manager.proxy.borrow().clone() else {
                return;
            };
            if manager.pending.get() {
                return;
            }

            if matches!(action, Action::Forget(_)) && !manager.confirming.get() {
                manager.confirming.set(true);
                manager.render_controls();
                return;
            }

            manager.confirming.set(false);
            manager.pending.set(true);
            manager.error.set(None);
            manager.render_controls();

            let generation = manager.generation.get();
            glib::spawn_future_local(async move {
                let result =
                    glib::future_with_timeout(Duration::from_secs(10), action.send(&proxy)).await;
                if generation != manager.generation.get() {
                    return;
                }

                manager.pending.set(false);
                manager.error.set(match result {
                    Ok(Ok(())) => {
                        if matches!(action, Action::Replay(_)) {
                            manager.view.pages.set_visible_child_name("tester");
                        }
                        None
                    }
                    Ok(Err(error)) => Some(model::error_message(action, error)),
                    Err(_) => Some("The service did not respond. Check the connection."),
                });
                manager.render_controls();
            });
        });
    }
}
