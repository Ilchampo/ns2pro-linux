//! One cancellable GATT connection. All operations run outside the service
//! lock. The core session fences a late notification after disconnect.

use super::{Address, Candidate, Issue};
use crate::{
    gamepad::{NativeInput, OutputError},
    playback::Playback,
};
use futures_lite::{Stream, StreamExt};
use ns2pro_core::{Event, Report, Session};
use ns2pro_dbus::ServiceError;
use std::{future::Future, pin::Pin, sync::Mutex, time::Duration};
use tokio::time::{Instant, timeout};

const CONNECT: Duration = Duration::from_secs(10);
// BlueZ can take several seconds to release a link after setup fails.
// Neutral input is published before this wait. The unit stops after 5 s.
const CLOSE: Duration = Duration::from_secs(4);
const SETUP: Duration = Duration::from_secs(5);
const NATIVE_PROBE: Duration = Duration::from_millis(250);
const SILENCE: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(super) struct Attempt {
    pub adapter: String,
    pub address: Address,
    id: u64,
    session: Session,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    Denied,
    Missing,
    Lost,
    Timeout,
    Malformed,
    Failed,
}

// A controlled vocabulary keeps BlueZ error messages and device details
// out of the journal and the session bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Failure(Issue, Fault);

impl From<OutputError> for Failure {
    fn from(error: OutputError) -> Self {
        match error {
            OutputError::Denied => Self(Issue::OutputDenied, Fault::Denied),
            OutputError::Missing => Self(Issue::OutputMissing, Fault::Missing),
            OutputError::Failed => Self(Issue::Output, Fault::Failed),
        }
    }
}

pub(super) type Lost = Pin<Box<dyn Future<Output = ()>>>;
pub(super) type Notifications = Pin<Box<dyn Stream<Item = Vec<u8>>>>;

pub(super) trait Link {
    type Service;

    async fn open(&mut self, attempt: &Attempt) -> Result<Lost, Fault>;
    async fn connect(&mut self) -> Result<(), Fault>;
    async fn resolve(&self) -> Result<Self::Service, Fault>;
    async fn channels(&self, service: Self::Service) -> Result<impl Channels, Fault>;
    fn native(&self) -> Result<NativeInput, Fault>;
    async fn close(&mut self) -> Result<(), Fault>;
}

/// Only a complete input and command pair can start a stream.
pub(super) trait Channels {
    async fn subscribe(&self) -> Result<(&'static str, Notifications), Fault>;
    async fn write(&self, command: &[u8]) -> Result<(), Fault>;
}

impl Playback {
    pub fn connect_bluetooth(&mut self, id: u64) -> Result<(), ServiceError> {
        self.bluetooth.retries = 0;
        self.begin_bluetooth(id)
    }

    pub(super) fn begin_bluetooth(&mut self, id: u64) -> Result<(), ServiceError> {
        if self.bluetooth.sleeping {
            return Err(ServiceError::Unavailable("system sleeping".into()));
        }

        let adapter = self
            .bluetooth
            .adapter
            .clone()
            .map_err(|_| ServiceError::Unavailable("Bluetooth adapter unavailable".into()))?;

        let candidate = self
            .bluetooth
            .candidates
            .iter()
            .chain(&self.bluetooth.saved.records)
            .find(|c| c.id == id)
            .ok_or_else(|| ServiceError::UnknownDevice("selection expired".into()))?;

        let session = self.controller.begin(ns2pro_core::Transport::Bluetooth);
        self.bluetooth.attempt = Some(Attempt {
            adapter,
            address: candidate.address,
            id,
            session,
        });
        self.bluetooth.failure = None;

        self.current.update_controller(&self.controller, Some(id));
        self.notify();
        self.bluetooth.wake.notify_one();
        Ok(())
    }

    pub fn disconnect_bluetooth(&mut self) -> bool {
        let Some(attempt) = self.bluetooth.attempt.clone() else {
            return self.cancel_retry();
        };

        self.end_bluetooth(&attempt, None);
        self.bluetooth.wake.notify_one();
        true
    }

    pub(super) fn suspend_bluetooth(&mut self) {
        if let Some(attempt) = self.bluetooth.attempt.clone() {
            self.end_bluetooth(&attempt, Some(Failure(Issue::Reports, Fault::Lost)));
        }
    }

    fn end_bluetooth(&mut self, attempt: &Attempt, failure: Option<Failure>) {
        if !self.controller.apply(&attempt.session, Event::Disconnected) {
            return;
        }

        self.bluetooth.attempt = None;
        let ready = self.bluetooth.ready_since.take();
        // Briefly flapping links must not refill the retry budget.
        if ready.is_some_and(|since| since.elapsed() >= Duration::from_secs(30)) {
            self.bluetooth.retries = 0;
        }

        let recover = self.bluetooth.saved.automatic == Some(attempt.id)
            && matches!(failure, Some(Failure(stage, Fault::Lost | Fault::Timeout | Fault::Missing | Fault::Failed))
                if !matches!(stage, Issue::Output | Issue::OutputMissing));
        let failed = failure.is_some();
        self.bluetooth.failure = failure.map(|Failure(stage, fault)| {
            eprintln!("ns2pro-daemon: Bluetooth {stage:?} failed ({fault:?})");
            stage
        });

        self.current.update_controller(&self.controller, None);
        let _ = self.gamepad.update(&self.current, NativeInput::Unknown);
        self.notify();

        if recover {
            self.schedule_retry(attempt.id);
        } else if failed && self.bluetooth.saved.automatic == Some(attempt.id) {
            self.disable_recovery();
        }
    }

    fn bluetooth_report(
        &mut self,
        attempt: &Attempt,
        report: Report,
        native: NativeInput,
    ) -> Result<(), Failure> {
        let changed = self.controller.report() != report
            || !self.current.active.as_ref().is_some_and(|a| a.connected);
        if !self
            .controller
            .apply(&attempt.session, Event::Report(report))
        {
            return Err(Failure(Issue::Reports, Fault::Lost));
        }

        if changed {
            self.current
                .update_controller(&self.controller, Some(attempt.id));
        }

        if let Err(error) = self.gamepad.update(&self.current, native) {
            let failure = Failure::from(error);
            self.end_bluetooth(attempt, Some(failure));
            return Err(failure);
        }

        if self.bluetooth.ready_since.is_none() {
            self.bluetooth.ready_since = Some(Instant::now());
            self.bluetooth.remember(Candidate {
                id: attempt.id,
                address: attempt.address,
            });
            self.show_saved();
        }

        if changed {
            self.notify();
        }
        Ok(())
    }
}

async fn step<T>(
    lost: &mut Lost,
    stage: Issue,
    limit: Duration,
    operation: impl Future<Output = Result<T, Fault>>,
) -> Result<T, Failure> {
    tokio::select! {
        biased;
        _ = lost => Err(Failure(stage, Fault::Lost)),
        result = timeout(limit, operation) => result.unwrap_or(Err(Fault::Timeout))
            .map_err(|fault| Failure(stage, fault)),
    }
}

async fn stream(
    state: &Mutex<Playback>,
    attempt: &Attempt,
    link: &mut impl Link,
) -> Result<(), Failure> {
    let mut lost = timeout(SETUP, link.open(attempt))
        .await
        .unwrap_or(Err(Fault::Timeout))
        .map_err(|fault| Failure(Issue::Connect, fault))?;

    step(&mut lost, Issue::Connect, CONNECT, link.connect()).await?;

    let service = step(&mut lost, Issue::Services, SETUP, link.resolve()).await?;
    let channels = step(
        &mut lost,
        Issue::Characteristics,
        SETUP,
        link.channels(service),
    )
    .await?;

    let (uuid, mut input) = step(&mut lost, Issue::Subscribe, SETUP, channels.subscribe()).await?;

    // Basic BLE command characteristic, write without response. Set and
    // confirm the Pro feature mask. No pairing, flash or rumble commands.
    for sub in [2, 4] {
        let command = [0x0c, 0x91, 1, sub, 0, 4, 0, 0, 0x2f, 0, 0, 0];
        step(
            &mut lost,
            Issue::Initialize,
            SETUP,
            channels.write(&command),
        )
        .await?;
    }

    let mut first = true;
    let mut checked = None;
    let mut native = NativeInput::Unknown;

    loop {
        let bytes = step(&mut lost, Issue::Reports, SILENCE, async {
            input.next().await.ok_or(Fault::Lost)
        })
        .await?;
        let report = ns2pro_protocol::decode_ble(uuid, &bytes)
            .map_err(|_| Failure(Issue::Reports, Fault::Malformed))?;

        // A single cached value cannot establish a live stream.
        if first {
            first = false;
            continue;
        }

        if checked.is_none_or(|at: Instant| at.elapsed() >= NATIVE_PROBE) {
            native = link.native().map_err(|fault| match fault {
                Fault::Denied => Failure(Issue::NativeDenied, fault),
                _ => Failure(Issue::Output, fault),
            })?;
            checked = Some(Instant::now());
        }

        state
            .lock()
            .unwrap()
            .bluetooth_report(attempt, report, native)?;
    }
}

pub(super) async fn serve(state: &Mutex<Playback>, attempt: &Attempt, mut link: impl Link) {
    let wake = state.lock().unwrap().bluetooth.wake.clone();
    let cancelled = async {
        while state
            .lock()
            .unwrap()
            .controller
            .is_current(&attempt.session)
        {
            wake.notified().await;
        }
    };

    let failure = tokio::select! {
        biased;
        _ = cancelled => None,
        result = stream(state, attempt, &mut link) => result.err(),
    };

    // Dropping the stream releases the notification lease before disconnect.
    // Neutralize immediately, even if BlueZ stalls during teardown.
    state.lock().unwrap().end_bluetooth(attempt, failure);

    if !matches!(timeout(CLOSE, link.close()).await, Ok(Ok(()))) {
        eprintln!("ns2pro-daemon: Bluetooth disconnect failed");
    }
}

#[cfg(test)]
mod tests;
