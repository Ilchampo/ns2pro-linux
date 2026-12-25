//! A pending retry is a neutral connecting session. It can be cancelled
//! through the same Disconnect action as GATT setup or a live stream.
use super::{Adapter, Backend, Issue, Playback, RETRY, sleep, sleep_until, timeout};
use futures_lite::StreamExt;
use ns2pro_core::{Event, Session, Transport};
use std::{sync::Mutex, time::Duration};
use tokio::time::Instant;

const DELAYS: [u64; 3] = [1, 3, 7];

#[derive(Clone)]
pub(super) struct Retry {
    id: u64,
    session: Session,
    due: Instant,
}

impl Playback {
    pub(super) fn schedule_retry(&mut self, id: u64) {
        let Some(&seconds) = DELAYS.get(self.bluetooth.retries) else {
            self.disable_recovery();
            return;
        };
        self.bluetooth.retries += 1;
        let session = self.controller.begin(Transport::Bluetooth);
        self.bluetooth.retry = Some(Retry {
            id,
            session,
            due: Instant::now() + Duration::from_secs(seconds),
        });
        self.current.update_controller(&self.controller, Some(id));
        self.notify();
        self.bluetooth.wake.notify_one();
    }

    pub(super) fn disable_recovery(&mut self) {
        if self.bluetooth.saved.disarm().is_err() {
            eprintln!("ns2pro-daemon: could not persist manual Bluetooth mode");
        }
    }

    pub(super) fn cancel_retry(&mut self) -> bool {
        let Some(retry) = self.bluetooth.retry.take() else {
            return false;
        };
        self.controller.apply(&retry.session, Event::Disconnected);
        self.bluetooth.failure = None;
        self.current.update_controller(&self.controller, None);
        self.notify();
        self.bluetooth.wake.notify_one();
        true
    }

    fn retry_after_probe(&mut self, retry: &Retry, adapter: Adapter) {
        if !self.controller.is_current(&retry.session) || self.bluetooth.sleeping {
            return;
        }
        self.bluetooth.retry = None;
        self.controller.apply(&retry.session, Event::Disconnected);
        self.current.update_controller(&self.controller, None);
        self.set_adapter(adapter.clone());
        match adapter {
            Ok(_) => {
                if self.begin_bluetooth(retry.id).is_err() {
                    self.disable_recovery();
                    self.notify();
                }
            }
            Err(Issue::Denied) => {
                self.disable_recovery();
                self.notify();
            }
            Err(_) => {
                self.notify();
                self.schedule_retry(retry.id);
            }
        }
    }

    pub(super) fn prepare_for_sleep(&mut self, sleeping: bool) {
        if self.bluetooth.sleeping == sleeping {
            return;
        }
        self.bluetooth.sleeping = sleeping;
        if sleeping {
            if self.current.discovering {
                let _ = self.stop_discovery();
            }
            self.suspend_bluetooth();
        }
        self.bluetooth.wake.notify_one();
    }
}

pub(super) async fn retry(state: &Mutex<Playback>, backend: &mut impl Backend, retry: Retry) {
    let wake = state.lock().unwrap().bluetooth.wake.clone();
    tokio::select! {
        biased;
        _ = wake.notified() => (),
        adapter = async {
            sleep_until(retry.due).await;
            timeout(RETRY, backend.adapter()).await.unwrap_or(Err(Issue::Unavailable))
        } => state.lock().unwrap().retry_after_probe(&retry, adapter),
    }
}

const LOGIN_SERVICE: &str = "org.freedesktop.login1";
const SLEEP_QUERY_TIMEOUT: Duration = Duration::from_millis(500);

async fn listen(state: &Mutex<Playback>) -> zbus::Result<()> {
    let bus = zbus::Connection::system().await?;
    let dbus = zbus::fdo::DBusProxy::new(&bus).await?;
    let name = zbus::names::WellKnownName::try_from(LOGIN_SERVICE)?;
    // Subscribe before resolving the owner so a concurrent restart is visible.
    let mut owners = dbus
        .receive_name_owner_changed_with_args(&[(0, LOGIN_SERVICE)])
        .await?;
    loop {
        let owner = match dbus.get_name_owner(name.clone().into()).await {
            Ok(owner) => owner,
            Err(zbus::fdo::Error::NameHasNoOwner(_)) => {
                // Without logind, rely on BlueZ and the report timeout.
                state.lock().unwrap().prepare_for_sleep(false);
                if owners.next().await.is_none() {
                    return Ok(());
                }
                continue;
            }
            Err(error) => return Err(error.into()),
        };

        // Cancel the old subscription and any pending property read together.
        tokio::select! {
            biased;
            change = owners.next() => {
                if change.is_none() {
                    return Ok(());
                }
            }
            result = follow_owner(state, &bus, owner) => return result,
        }
    }
}

async fn follow_owner(
    state: &Mutex<Playback>,
    bus: &zbus::Connection,
    owner: zbus::names::OwnedUniqueName,
) -> zbus::Result<()> {
    let manager = zbus::Proxy::new(
        bus,
        owner,
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let mut changes = manager
        .receive_signal("PrepareForSleep")
        .await?
        .filter_map(|change| change.body().deserialize::<bool>().ok());

    // A replacement can already be suspending. A live signal takes priority
    // over the initial property read, even when the property call stalls.
    let mut next = tokio::select! {
        biased;
        signal = changes.next() => signal,
        result = timeout(SLEEP_QUERY_TIMEOUT, manager.get_property::<bool>("PreparingForSleep")) => {
            Some(matches!(result, Ok(Ok(true))))
        }
    };
    while let Some(sleeping) = next {
        state.lock().unwrap().prepare_for_sleep(sleeping);
        next = changes.next().await;
    }
    Ok(())
}

pub(super) async fn watch_sleep(state: &Mutex<Playback>) {
    loop {
        let _ = listen(state).await;
        state.lock().unwrap().prepare_for_sleep(false);
        sleep(Duration::from_secs(30)).await;
    }
}
