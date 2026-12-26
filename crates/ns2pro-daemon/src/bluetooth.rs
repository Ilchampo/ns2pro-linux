//! On-demand discovery. Only the worker sees BlueZ objects. A scan token
//! fences late callbacks, and private addresses never become public handles.

mod bluez;
mod gatt;
mod recovery;
pub(crate) mod saved;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::playback::Playback;
use ns2pro_dbus::{Availability, BluetoothIssue as Issue, Device, ServiceError, Source, Transport};
use tokio::{
    sync::Notify,
    time::{Instant, sleep, sleep_until, timeout},
};

const SCAN_TIME: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_secs(4);
const COMPANY: u16 = 0x0553;

type Address = [u8; 6];
type Adapter = Result<String, Issue>;

enum Event {
    Advertisement(Address, u16, Vec<u8>),
    Removed(Address),
}

// BlueZ separates the company ID from the little-endian VID/PID.
fn pro_controller(company: u16, payload: &[u8]) -> bool {
    company == COMPANY && payload.get(3..7) == Some(&[0x7e, 0x05, 0x69, 0x20])
}

trait Backend {
    async fn adapter(&mut self) -> Adapter;
    async fn scan(&self, adapter: &str, emit: impl FnMut(Event)) -> Result<(), Issue>;
}

#[derive(Clone)]
struct Scan {
    adapter: String,
    token: u64,
    deadline: Instant,
}

#[derive(Clone)]
struct Candidate {
    address: Address,
    id: u64,
}

pub struct Discovery {
    adapter: Adapter,
    scan: Option<Scan>,
    attempt: Option<gatt::Attempt>,
    saved: saved::Saved,
    writer: saved::Writer,
    retry: Option<recovery::Retry>,
    retries: usize,
    ready_since: Option<Instant>,
    sleeping: bool,
    failure: Option<Issue>,
    next: u64,
    candidates: Vec<Candidate>,
    wake: Arc<Notify>,
}

impl Default for Discovery {
    fn default() -> Self {
        Self {
            adapter: Err(Issue::Unavailable),
            scan: None,
            attempt: None,
            saved: Default::default(),
            writer: Default::default(),
            retry: None,
            retries: 0,
            ready_since: None,
            sleeping: false,
            failure: None,
            // USB allocates upward from one. Allocate downward independently.
            next: u64::MAX,
            candidates: Vec::new(),
            wake: Arc::default(),
        }
    }
}

impl Discovery {
    pub fn saving_preferences(&self) -> bool {
        self.writer.command_pending
    }

    pub fn close_writer(&self) {
        self.writer.close();
    }

    pub fn issue(&self) -> Option<Issue> {
        self.failure
            .or_else(|| self.adapter.as_ref().err().copied())
    }

    pub fn clear(&mut self) {
        self.adapter = Err(Issue::Unavailable);
        self.failure = None;
        self.scan = None;
        self.candidates.clear();
        self.wake.notify_one();
    }
}

impl Playback {
    // The caller replaces the controller and resets the output atomically.
    // Wake the worker to drop any subscription and cancel setup or backoff.
    pub(crate) fn yield_bluetooth(&mut self) {
        if self.current.discovering {
            self.clear_results();
            self.show_saved();
            self.current.discovering = false;
            self.bluetooth.scan = None;
        }

        self.bluetooth.attempt = None;
        self.bluetooth.retry = None;
        self.bluetooth.ready_since = None;
        self.bluetooth.failure = None;
        self.bluetooth.wake.notify_one();
    }

    pub(crate) fn retry_saved(&mut self, id: u64) {
        if self.bluetooth.saved.automatic == Some(id) {
            self.schedule_retry(id);
        }
    }

    fn clear_results(&mut self) {
        self.bluetooth.failure = None;
        self.current
            .devices
            .retain(|d| d.transport != Transport::Bluetooth);
        self.bluetooth.candidates.clear();
    }

    fn adapter_changed(&mut self, adapter: Adapter) {
        if self.stopping()
            || self.current.source == Source::Replay
            || self.current.discovering
            || self.bluetooth.attempt.is_some()
        {
            return;
        }

        if self.bluetooth.adapter != adapter {
            self.set_adapter(adapter);
            self.notify();
        }
    }

    fn set_adapter(&mut self, adapter: Adapter) {
        let availability = match adapter {
            Ok(_) => Availability::Ready,
            Err(Issue::Denied) => Availability::PermissionDenied,
            Err(_) => Availability::Unavailable,
        };

        if self.bluetooth.adapter != adapter || self.current.bluetooth != availability {
            self.clear_results();
            self.show_saved();
            self.bluetooth.adapter = adapter;
            self.current.bluetooth = availability;
        }
    }

    pub fn start_discovery(&mut self) -> Result<(), ServiceError> {
        self.require_idle()?;
        if self.bluetooth.sleeping {
            return Err(ServiceError::Unavailable("system sleeping".into()));
        }

        let adapter = self
            .bluetooth
            .adapter
            .clone()
            .map_err(|issue| match issue {
                Issue::Denied => ServiceError::PermissionDenied("Bluetooth access denied".into()),
                _ => ServiceError::Unavailable("Bluetooth LE adapter unavailable".into()),
            })?;

        self.clear_results();
        self.bluetooth.next -= 1;
        self.bluetooth.scan = Some(Scan {
            adapter,
            token: self.bluetooth.next,
            deadline: Instant::now() + SCAN_TIME,
        });
        self.current.discovering = true;

        self.notify();
        self.bluetooth.wake.notify_one();
        Ok(())
    }

    pub fn stop_discovery(&mut self) -> Result<(), ServiceError> {
        if !self.current.discovering {
            self.require_idle()?;
            return Err(ServiceError::InvalidState("no discovery running".into()));
        }

        self.clear_results();
        self.finish_scan();
        Ok(())
    }

    fn finish_scan(&mut self) {
        self.bluetooth.scan = None;
        self.current.discovering = false;
        self.show_saved();
        self.notify();
        self.bluetooth.wake.notify_one();
    }

    pub fn select_bluetooth(&mut self, id: u64) -> Result<(), ServiceError> {
        if self
            .bluetooth
            .scan
            .as_ref()
            .is_none_or(|scan| Instant::now() >= scan.deadline)
        {
            return Err(ServiceError::InvalidState("scan expired".into()));
        }
        if !self.bluetooth.candidates.iter().any(|c| c.id == id) {
            return Err(ServiceError::UnknownDevice("unknown scan result".into()));
        }

        // Retain just this adapter and address for the upcoming GATT step.
        self.bluetooth.candidates.retain(|c| c.id == id);
        self.current
            .devices
            .retain(|d| d.transport != Transport::Bluetooth || d.id == id);
        self.finish_scan();
        Ok(())
    }

    fn scanning(&self, token: u64) -> bool {
        self.bluetooth
            .scan
            .as_ref()
            .is_some_and(|s| s.token == token)
    }

    fn discovery_event(&mut self, token: u64, event: Event) {
        if !self.scanning(token) {
            return;
        }

        let candidates = &mut self.bluetooth.candidates;
        match event {
            Event::Advertisement(address, company, data) => {
                if !pro_controller(company, &data)
                    || candidates.iter().any(|c| c.address == address)
                {
                    return;
                }

                self.bluetooth.next -= 1;
                let saved = self
                    .bluetooth
                    .saved
                    .records
                    .iter()
                    .find(|r| r.address == address);
                let id = saved.map_or(self.bluetooth.next, |r| r.id);
                candidates.push(Candidate { address, id });

                let number = token - self.bluetooth.next;
                self.current.devices.push(Device {
                    id,
                    label: format!("Nintendo Switch 2 Pro Controller {number}"),
                    transport: Transport::Bluetooth,
                    saved: saved.is_some(),
                });
            }
            Event::Removed(address) => {
                let Some(index) = candidates.iter().position(|c| c.address == address) else {
                    return;
                };
                let removed = candidates.remove(index);
                self.current.devices.retain(|d| d.id != removed.id);
            }
        }

        self.notify();
    }
}

pub fn watch(state: Arc<Mutex<Playback>>, runtime: tokio::runtime::Runtime) {
    runtime.block_on(async {
        tokio::select! {
            _ = run(&state, bluez::Bluez::default()) => (),
            _ = recovery::watch_sleep(&state) => (),
        }
    });
    runtime.shutdown_timeout(Duration::from_millis(500));
}

async fn run(state: &Mutex<Playback>, backend: impl Backend) {
    worker(state, backend, bluez::Connection::default).await;
}

async fn worker<L: gatt::Link>(
    state: &Mutex<Playback>,
    mut backend: impl Backend,
    mut link: impl FnMut() -> L,
) {
    let wake = state.lock().unwrap().bluetooth.wake.clone();

    loop {
        let (scan, attempt, retry, sleeping) = {
            let service = state.lock().unwrap();
            if service.stopping() {
                return;
            }

            (
                service.bluetooth.scan.clone(),
                service.bluetooth.attempt.clone(),
                service.bluetooth.retry.clone(),
                service.bluetooth.sleeping,
            )
        };

        if sleeping {
            wake.notified().await;
            continue;
        }

        if let Some(retry) = retry {
            recovery::retry(state, &mut backend, retry).await;
            continue;
        }

        if let Some(attempt) = attempt {
            gatt::serve(state, &attempt, link()).await;
            continue;
        }

        if let Some(scan) = scan {
            // Dropping the scan future releases our discovery stream even
            // when setup or a device property read is still pending.
            let result = tokio::select! {
                biased;
                _ = wake.notified() => continue,
                _ = sleep_until(scan.deadline) => Ok(()),
                result = backend.scan(&scan.adapter, |event| {
                    state.lock().unwrap().discovery_event(scan.token, event);
                }) => result,
            };

            let mut service = state.lock().unwrap();
            if service.scanning(scan.token) {
                // Finish here without waking this worker again. Keep errors
                // visible until the next scheduled adapter probe.
                service.clear_results();
                service.show_saved();
                service.bluetooth.scan = None;
                service.current.discovering = false;

                match result {
                    Ok(()) => service.notify(),
                    Err(issue) => service.adapter_changed(Err(issue)),
                }
            }
        } else {
            tokio::select! {
                biased;
                _ = wake.notified() => continue,
                result = timeout(RETRY, backend.adapter()) => {
                    state.lock().unwrap().adapter_changed(result.unwrap_or(Err(Issue::Unavailable)));
                }
            }
        }

        tokio::select! {
            _ = wake.notified() => (),
            _ = sleep(RETRY) => (),
        }
    }
}

#[cfg(test)]
mod tests;
