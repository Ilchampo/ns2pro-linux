use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use async_channel::Sender;
use ns2pro_dbus::{ServiceError, Snapshot, Source, Transport};

const STEP: Duration = Duration::from_millis(250);

pub struct Playback {
    pub current: Snapshot,
    pending: VecDeque<Snapshot>,
    updates: Sender<Snapshot>,
    ticks: Sender<(Instant, u64)>,
}

impl Playback {
    pub fn new(updates: Sender<Snapshot>, ticks: Sender<(Instant, u64)>) -> Self {
        Self {
            current: Snapshot::default(),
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
        self.advance();
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), ServiceError> {
        if self.current.source != Source::Replay {
            return Err(ServiceError::InvalidState("no simulation running".into()));
        }
        self.pending.clear();
        self.advance();
        Ok(())
    }

    pub fn tick(&mut self, revision: u64) {
        // Stop or a subsequent start invalidates the previous timer.
        if revision == self.current.revision && self.current.source == Source::Replay {
            self.advance();
        }
    }

    fn advance(&mut self) {
        let revision = self.current.revision + 1;
        self.current = self.pending.pop_front().unwrap_or_default();
        self.current.revision = revision;
        // A full notification queue evicts the oldest entry. Subscribers
        // detect the revision gap and re-read the authoritative snapshot.
        let _ = self.updates.force_send(self.current.clone());
        if self.current.source == Source::Replay {
            let _ = self.ticks.force_send((Instant::now() + STEP, revision));
        }
    }

    pub fn shutdown(&mut self) {
        if self.current.source == Source::Replay {
            self.stop().unwrap();
        }
        self.updates.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalled_publisher_keeps_only_the_latest_state_when_full() {
        let (updates, changes) = async_channel::bounded(1);
        let (ticks, timers) = async_channel::bounded(1);
        let mut playback = Playback::new(updates, ticks);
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
        let mut playback = Playback::new(updates, ticks);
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
