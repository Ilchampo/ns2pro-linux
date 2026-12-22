use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::{gamepad::Gamepad, usb};
use async_channel::Sender;
use ns2pro_core::{Controller, Event, Report, Session};
use ns2pro_dbus::{Availability, Device, ServiceError, Snapshot, Source, Transport};

const STEP: Duration = Duration::from_millis(250);

pub struct Playback {
    pub current: Snapshot,
    pub bluetooth: crate::bluetooth::Discovery,
    pub(crate) gamepad: Gamepad,
    pub(crate) controller: Controller,
    usb: Option<(u64, Session)>,
    pending: VecDeque<Snapshot>,
    updates: Sender<Snapshot>,
    ticks: Sender<(Instant, u64)>,
}

impl Playback {
    pub fn new(
        updates: Sender<Snapshot>,
        ticks: Sender<(Instant, u64)>,
        replay_uinput: bool,
    ) -> Self {
        Self {
            current: Snapshot::default(),
            bluetooth: Default::default(),
            gamepad: Gamepad::new(replay_uinput),
            controller: Controller::default(),
            usb: None,
            pending: VecDeque::new(),
            updates,
            ticks,
        }
    }

    pub fn require_idle(&self) -> Result<(), ServiceError> {
        if self.stopping() {
            Err(ServiceError::Unavailable("service stopping".into()))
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
        if let Some((id, session)) = self.usb.clone() {
            if !self.current.devices.iter().any(|d| d.id == id) {
                self.usb_failed(&session, usb::Error::Removed);
                // A rapid unplug/replug can replace the HID instance within
                // one scan. Publish the neutral state before the new attempt.
                if let Some(id) = attached {
                    let _ = self.connect(id);
                }
                return;
            }
        }
        if no_usb {
            self.current.usb = Availability::Unavailable;
        }
        if let Some(id) = attached {
            if !self.current.discovering && self.connect(id).is_ok() {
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
        self.usb = Some((id, self.controller.begin(ns2pro_core::Transport::Usb)));
        self.current.usb = Availability::Unavailable;
        self.current.update_controller(&self.controller, Some(id));
        self.notify();
        Ok(())
    }

    pub fn usb_request(&self) -> Option<(u64, Session)> {
        self.usb.clone()
    }

    pub fn usb_current(&self, session: &Session) -> bool {
        self.controller.is_current(session)
    }

    pub fn usb_report(
        &mut self,
        session: &Session,
        report: Report,
        native: bool,
    ) -> Result<(), usb::Error> {
        let previous = self.controller.report();
        if !self.controller.apply(session, Event::Report(report)) {
            return Err(usb::Error::Cancelled);
        }
        let changed = self.current.usb != Availability::Ready || previous != report;
        if changed {
            self.current
                .update_controller(&self.controller, self.usb.as_ref().map(|(id, _)| *id));
        }
        if let Err(error) = self.gamepad.update(&self.current, Some(native)) {
            let fault = if error.kind() == std::io::ErrorKind::PermissionDenied {
                usb::Error::OutputDenied
            } else {
                usb::Error::Output
            };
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
        let event = match error {
            usb::Error::Timeout => Event::TimedOut,
            usb::Error::Removed | usb::Error::Cancelled => Event::Disconnected,
            _ => Event::InitializationFailed,
        };
        if !self.controller.apply(session, event) {
            return;
        }
        let (id, _) = self.usb.take().unwrap();
        if error == usb::Error::Removed {
            self.current.devices.retain(|d| d.id != id);
        } else if error != usb::Error::Cancelled {
            eprintln!("ns2pro-daemon: {}", error.message());
        }
        self.current.usb = if matches!(error, usb::Error::Denied | usb::Error::OutputDenied) {
            Availability::PermissionDenied
        } else {
            Availability::Unavailable
        };
        self.current.update_controller(&self.controller, None);
        let _ = self.gamepad.update(&self.current, None);
        self.notify();
    }

    pub fn disconnect(&mut self) -> Result<(), ServiceError> {
        if let Some((_, session)) = self.usb_request() {
            self.usb_failed(&session, usb::Error::Cancelled);
            Ok(())
        } else if self.disconnect_bluetooth() {
            self.bluetooth
                .disarm()
                .map_err(|_| ServiceError::Failed("could not save disconnect preference".into()))
        } else {
            self.require_idle()?;
            Err(ServiceError::InvalidState("no live controller".into()))
        }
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
        self.bluetooth.clear();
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
            .update(&self.current, None)
            .map_err(output_error);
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
        } else if self.usb.is_some() {
            let _ = self.disconnect();
        } else {
            // A daemon restart preserves the user's recovery preference.
            self.disconnect_bluetooth();
        }
        if self.current.discovering {
            let _ = self.stop_discovery();
        }
        self.updates.close();
        self.bluetooth.clear();
    }
}

fn output_error(error: std::io::Error) -> ServiceError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => ServiceError::PermissionDenied(
            "allow the daemon user read/write access to /dev/uinput in the test VM or restart without --replay-uinput".into(),
        ),
        std::io::ErrorKind::NotFound => ServiceError::Unavailable(
            "enable uinput in the test VM or restart without --replay-uinput".into(),
        ),
        _ => ServiceError::Failed("virtual gamepad output failed, replay stopped".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_errors_include_recovery_steps_and_hide_raw_diagnostics() {
        use std::io::{Error, ErrorKind};
        let denied = output_error(ErrorKind::PermissionDenied.into());
        assert!(matches!(denied, ServiceError::PermissionDenied(ref message)
            if message.contains("/dev/uinput") && message.contains("--replay-uinput")));
        let absent = output_error(ErrorKind::NotFound.into());
        assert!(matches!(absent, ServiceError::Unavailable(ref message)
            if message.contains("enable uinput")));
        let error = output_error(Error::other("private diagnostic"));
        assert!(matches!(error, ServiceError::Failed(ref message)
            if !message.contains("private")));
    }

    #[test]
    fn stalled_publisher_keeps_only_the_latest_state_when_full() {
        let (updates, changes) = async_channel::bounded(1);
        let (ticks, timers) = async_channel::bounded(1);
        let mut playback = Playback::new(updates, ticks, false);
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
        let mut playback = Playback::new(updates, ticks, false);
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
