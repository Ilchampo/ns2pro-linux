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

// Listen on the system bus only. logind is optional and its loss must
// never strand a pending retry or block BlueZ discovery.
async fn listen(state: &Mutex<Playback>) -> zbus::Result<()> {
    let bus = zbus::Connection::system().await?;
    let manager = zbus::Proxy::new(
        &bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let mut changes = manager.receive_signal("PrepareForSleep").await?;
    while let Some(change) = changes.next().await {
        if let Ok(sleeping) = change.body().deserialize::<bool>() {
            state.lock().unwrap().prepare_for_sleep(sleeping);
        }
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
