use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::{
    Mode,
    bluetooth::saved::Completion,
    gamepad::{Gamepad, NativeInput, OutputError},
    usb,
};
use async_channel::Sender;
use ns2pro_core::{Controller, Event, Report, Session};
use ns2pro_dbus::{Availability, Device, ServiceError, Snapshot, Source, Transport};

const STEP: Duration = Duration::from_millis(250);

// A hotplug probe owns a private session until a decoded USB report can
// replace wireless input. Only Playback::controller may publish to games.
struct Usb {
    id: u64,
    session: Session,
    probe: Option<Controller>,
    resume: Option<u64>,
}

pub struct Playback {
    pub current: Snapshot,
    pub bluetooth: crate::bluetooth::Discovery,
    pub(crate) gamepad: Gamepad,
    pub(crate) controller: Controller,
    usb: Option<Usb>,
    pub usb_issue: Option<ns2pro_dbus::UsbIssue>,
    pending: VecDeque<Snapshot>,
    updates: Sender<Snapshot>,
    ticks: Sender<(Instant, u64)>,
}

impl Playback {
    pub fn new(updates: Sender<Snapshot>, ticks: Sender<(Instant, u64)>, mode: Mode) -> Self {
        Self {
            current: Snapshot::default(),
            bluetooth: Default::default(),
            gamepad: Gamepad::new(mode),
            controller: Controller::default(),
            usb: None,
            usb_issue: None,
            pending: VecDeque::new(),
            updates,
            ticks,
        }
    }

    pub fn require_idle(&self) -> Result<(), ServiceError> {
        if self.stopping() {
            Err(ServiceError::Unavailable("service stopping".into()))
        } else if self.bluetooth.saving_preferences() {
            Err(ServiceError::Busy("saving Bluetooth preferences".into()))
        } else if self.current.source == Source::Replay {
            Err(ServiceError::Busy("simulation in progress".into()))
        } else if self.current.discovering {
            Err(ServiceError::Busy("Bluetooth discovery in progress".into()))
        } else if self.current.active.is_some() {
            Err(ServiceError::Busy("controller session in progress".into()))
        } else {
            Ok(())
        }
    }

    pub fn stopping(&self) -> bool {
        self.updates.is_closed()
    }

    pub fn usb_devices(&mut self, mut devices: Vec<Device>, attached: Option<u64>) {
        let no_usb = devices.is_empty();
        devices.extend(
            self.current
                .devices
                .iter()
                .filter(|d| d.transport == Transport::Bluetooth)
                .cloned(),
        );

        if self.current.devices == devices {
            return;
        }
        self.current.devices = devices;

        if let Some((id, session)) = self.usb_request() {
            if !self.current.devices.iter().any(|d| d.id == id) {
                self.usb_failed(&session, usb::Error::Removed);

                // The same scan may contain a replacement HID instance.
                if attached.is_none() {
                    return;
                }
            }
        }

        if no_usb {
            self.usb_issue = None;
            self.current.usb = Availability::Unavailable;
        }

        if let Some(id) = attached {
            if self.usb.is_none() && !self.stopping() {
                self.start_usb(id);
                return;
            }
        }

        self.notify();
    }

    pub fn connect(&mut self, id: u64) -> Result<(), ServiceError> {
        if self.current.discovering {
            return self.select_bluetooth(id);
        }

        self.require_idle()?;
        if self
            .current
            .devices
            .iter()
            .any(|d| d.id == id && d.transport == Transport::Bluetooth)
        {
            return self.connect_bluetooth(id);
        }

        if self.current.devices.is_empty() {
            return Err(ServiceError::Unavailable("no controller".into()));
        }
        if !self
            .current
            .devices
            .iter()
            .any(|d| d.id == id && d.transport == Transport::Usb)
        {
            return Err(ServiceError::UnknownDevice("expired device handle".into()));
        }

        self.start_usb(id);
        Ok(())
    }

    fn start_usb(&mut self, id: u64) {
        self.usb_issue = None;
        let mut probe =
            (self.current.discovering || self.current.active.is_some()).then(Controller::default);
        let session = probe
            .as_mut()
            .unwrap_or(&mut self.controller)
            .begin(ns2pro_core::Transport::Usb);

        if probe.is_none() {
            self.current.update_controller(&self.controller, Some(id));
        }

        self.usb = Some(Usb {
            id,
            session,
            probe,
            resume: None,
        });
        self.current.usb = Availability::Unavailable;
        self.notify();
    }

    pub fn usb_request(&self) -> Option<(u64, Session)> {
        self.usb.as_ref().map(|usb| (usb.id, usb.session.clone()))
    }

    pub fn usb_current(&self, session: &Session) -> bool {
        self.usb.as_ref().is_some_and(|usb| {
            usb.probe
                .as_ref()
                .unwrap_or(&self.controller)
                .is_current(session)
        })
    }

    fn promote_usb(&mut self) {
        let usb = self.usb.as_mut().unwrap();
        let Some(probe) = usb.probe.take() else {
            return;
        };

        usb.resume = self
            .current
            .active
            .as_ref()
            .filter(|a| a.transport == Transport::Bluetooth)
            .and_then(|a| a.device_id);

        // Under the service lock, invalidate both GATT callbacks and retry
        // timers before the new source can publish a single action.
        self.controller = probe;
        let id = usb.id;
        self.yield_bluetooth();
        self.gamepad.handoff();
        self.current.update_controller(&self.controller, Some(id));
        self.notify();
    }

    pub fn usb_report(
        &mut self,
        session: &Session,
        report: Report,
        native: NativeInput,
    ) -> Result<(), usb::Error> {
        if !self.usb_current(session) {
            return Err(usb::Error::Cancelled);
        }

        self.promote_usb();
        let previous = self.controller.report();
        if !self.controller.apply(session, Event::Report(report)) {
            return Err(usb::Error::Cancelled);
        }

        let changed = self.current.usb != Availability::Ready || previous != report;
        if changed {
            self.current
                .update_controller(&self.controller, self.usb.as_ref().map(|usb| usb.id));
        }

        if let Err(error) = self.gamepad.update(&self.current, native) {
            let fault = usb::Error::from(error);
            self.usb_failed(session, fault);
            return Err(fault);
        }

        if changed {
            self.current.usb = Availability::Ready;
            self.notify();
        }
        Ok(())
    }

    pub fn usb_failed(&mut self, session: &Session, error: usb::Error) {
        if !self.usb_current(session) {
            return;
        }

        let Usb {
            id, probe, resume, ..
        } = self.usb.take().unwrap();
        if error == usb::Error::Removed {
            self.current.devices.retain(|d| d.id != id);
        } else if error != usb::Error::Cancelled {
            eprintln!("ns2pro-daemon: {}", error.message());
        }

        self.usb_issue = error.issue();
        self.current.usb = if matches!(
            error,
            usb::Error::Denied
                | usb::Error::NativeDenied
                | usb::Error::ConfigurationDenied
                | usb::Error::OutputDenied
        ) {
            Availability::PermissionDenied
        } else {
            Availability::Unavailable
        };

        if probe.is_some() {
            // Setup failed. The visible session and its output never changed.
            self.notify();
            return;
        }

        let event = match error {
            usb::Error::Timeout => Event::TimedOut,
            usb::Error::Removed | usb::Error::Cancelled => Event::Disconnected,
            _ => Event::InitializationFailed,
        };
        self.controller.apply(session, event);
        self.current.update_controller(&self.controller, None);

        if let Some(id) = resume.filter(|_| error != usb::Error::Cancelled) {
            self.gamepad.handoff();
            self.notify();
            if self.connect_bluetooth(id).is_ok() {
                return;
            }

            // An absent adapter can still recover through the bounded retry
            // path. Do not leave an idle virtual device during that wait.
            let _ = self.gamepad.update(&self.current, NativeInput::Unknown);
            self.retry_saved(id);
            return;
        }

        let _ = self.gamepad.update(&self.current, NativeInput::Unknown);
        self.notify();
    }

    fn cancel_probe(&mut self) {
        if self.usb.as_ref().is_some_and(|usb| usb.probe.is_some()) {
            self.usb = None;
        }
    }

    pub fn disconnect(&mut self) -> Result<Completion, ServiceError> {
        self.cancel_probe();
        if let Some((_, session)) = self.usb_request() {
            let handed_off = self.usb.as_ref().unwrap().resume.is_some();
            self.usb_failed(&session, usb::Error::Cancelled);
            if !handed_off {
                return Ok(Completion::default());
            }
        } else if !self.disconnect_bluetooth() {
            self.require_idle()?;
            return Err(ServiceError::InvalidState("no live controller".into()));
        }

        self.bluetooth.disarm()
    }

    pub fn start(&mut self, transport: Transport) -> Result<(), ServiceError> {
        self.require_idle()?;

        // Validate the whole short scenario before making it visible.
        let mut frames = VecDeque::new();
        ns2pro_replay::replay(transport.into(), |_, controller| {
            let mut frame = Snapshot {
                source: Source::Replay,
                ..Snapshot::default()
            };
            frame.update_controller(controller, None);
            frames.push_back(frame);
        })
        .map_err(|_| ServiceError::Failed("invalid replay scenario".into()))?;

        self.cancel_probe();
        self.bluetooth.clear();
        self.usb_issue = None;
        self.pending = frames;
        self.advance()
    }

    pub fn stop(&mut self) -> Result<(), ServiceError> {
        if self.current.source != Source::Replay {
            return Err(ServiceError::InvalidState("no simulation running".into()));
        }

        self.pending.clear();
        self.advance()
    }

    pub fn tick(&mut self, revision: u64) {
        // Stop or a subsequent start invalidates the previous timer.
        if revision == self.current.revision && self.current.source == Source::Replay {
            let _ = self.advance();
        }
    }

    fn advance(&mut self) -> Result<(), ServiceError> {
        let revision = self.current.revision;
        self.current = self.pending.pop_front().unwrap_or_default();

        // The daemon command line gates replay output independently of USB.
        let result = self
            .gamepad
            .update(&self.current, NativeInput::Unknown)
            .map_err(replay_output_error);
        if let Err(error) = &result {
            eprintln!("ns2pro-daemon: {error}");
            self.pending.clear();
            self.current = Snapshot::default();
        }

        if self.current.source == Source::Live {
            self.show_saved();
        }
        self.current.revision = revision;
        self.notify();

        if self.current.source == Source::Replay {
            let _ = self
                .ticks
                .force_send((Instant::now() + STEP, self.current.revision));
        } else {
            // Request a fresh adapter probe when returning to live mode.
            self.bluetooth.clear();
        }

        result
    }

    pub(crate) fn notify(&mut self) {
        self.current.revision += 1;
        // A full notification queue evicts the oldest entry. Subscribers
        // detect the revision gap and re-read the authoritative snapshot.
        let _ = self.updates.force_send(self.current.clone());
    }

    pub fn shutdown(&mut self) {
        if self.current.source == Source::Replay {
            let _ = self.stop();
        } else {
            // A daemon restart preserves the user's recovery preference.
            self.cancel_probe();
            if let Some((_, session)) = self.usb_request() {
                self.usb_failed(&session, usb::Error::Cancelled);
            }
            self.disconnect_bluetooth();
        }

        if self.current.discovering {
            let _ = self.stop_discovery();
        }

        self.bluetooth.close_writer();
        self.updates.close();
        self.bluetooth.clear();
    }
}

fn replay_output_error(error: OutputError) -> ServiceError {
    match error {
        OutputError::Denied => ServiceError::PermissionDenied(
            "allow the daemon user read/write access to /dev/uinput in the test VM or restart without --replay-uinput".into(),
        ),
        OutputError::Missing => ServiceError::Unavailable(
            "enable uinput in the test VM or restart without --replay-uinput".into(),
        ),
        OutputError::Failed => ServiceError::Failed("virtual gamepad output failed, replay stopped".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_errors_include_recovery_steps_and_hide_raw_diagnostics() {
        use std::io::{Error, ErrorKind};

        let replay_failure = |kind| {
            let error = replay_output_error(Error::new(kind, "private diagnostic").into());
            assert!(!error.to_string().contains("private"));
            error
        };

        let denied = replay_failure(ErrorKind::PermissionDenied);
        assert!(matches!(denied, ServiceError::PermissionDenied(ref message)
            if message.contains("/dev/uinput") && message.contains("--replay-uinput")));

        let absent = replay_failure(ErrorKind::NotFound);
        assert!(matches!(absent, ServiceError::Unavailable(ref message)
            if message.contains("enable uinput")));

        assert!(matches!(
            replay_failure(ErrorKind::BrokenPipe),
            ServiceError::Failed(_)
        ));
    }

    #[test]
    fn stalled_publisher_keeps_only_the_latest_state_when_full() {
        let (updates, changes) = async_channel::bounded(1);
        let (ticks, timers) = async_channel::bounded(1);
        let mut playback = Playback::new(updates, ticks, crate::Mode::Live);
        playback.start(Transport::Usb).unwrap();

        // Never drain changes while playback runs.
        for _ in 0..14 {
            let (_, revision) = timers.try_recv().unwrap();
            playback.tick(revision);
        }

        assert_eq!(
            playback.current,
            Snapshot {
                revision: 15,
                ..Snapshot::default()
            }
        );
        assert_eq!(changes.try_recv().unwrap(), playback.current);
        assert!(timers.is_empty());
    }

    #[test]
    fn stale_timer_cannot_advance_a_new_simulation() {
        let (updates, _changes) = async_channel::bounded(4);
        let (ticks, timers) = async_channel::bounded(1);
        let mut playback = Playback::new(updates, ticks, crate::Mode::Live);

        playback.start(Transport::Usb).unwrap();
        let (_, stale) = timers.try_recv().unwrap();
        playback.stop().unwrap();

        playback.start(Transport::Bluetooth).unwrap();
        let connecting = playback.current.clone();
        playback.tick(stale);
        assert_eq!(playback.current, connecting);

        playback.shutdown();
        assert_eq!(
            playback.current,
            Snapshot {
                revision: 4,
                ..Snapshot::default()
            }
        );
        assert!(playback.start(Transport::Usb).is_err());
    }
}
