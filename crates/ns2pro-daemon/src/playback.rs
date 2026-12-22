use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::gamepad::Gamepad;
use async_channel::Sender;
use ns2pro_dbus::{ServiceError, Snapshot, Source, Transport};

const STEP: Duration = Duration::from_millis(250);

pub struct Playback {
    pub current: Snapshot,
    gamepad: Gamepad,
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
            gamepad: Gamepad::new(replay_uinput),
            pending: VecDeque::new(),
            updates,
            ticks,
        }
    }

    pub fn require_idle(&self) -> Result<(), ServiceError> {
        if self.updates.is_closed() {
            Err(ServiceError::Unavailable("service stopping".into()))
        } else if self.current.source == Source::Replay {
            Err(ServiceError::Busy("simulation in progress".into()))
        } else {
            Ok(())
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
        let revision = self.current.revision + 1;
        self.current = self.pending.pop_front().unwrap_or_default();
        // No live backend has verified native input yet. Replay is gated
        // separately by the daemon command line, never by a D-Bus client.
        let result = self
            .gamepad
            .update(&self.current, None)
            .map_err(output_error);
        if let Err(error) = &result {
            eprintln!("ns2pro-daemon: {error}");
            self.pending.clear();
            self.current = Snapshot::default();
        }
        self.current.revision = revision;
        // A full notification queue evicts the oldest entry. Subscribers
        // detect the revision gap and re-read the authoritative snapshot.
        let _ = self.updates.force_send(self.current.clone());
        if self.current.source == Source::Replay {
            let _ = self.ticks.force_send((Instant::now() + STEP, revision));
        }
        result
    }

    pub fn shutdown(&mut self) {
        if self.current.source == Source::Replay {
            let _ = self.stop();
        }
        self.updates.close();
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
