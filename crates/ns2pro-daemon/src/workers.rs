//! Own every started thread until it has drained and joined.

use crate::{Mode, Playback, bluetooth, usb};
use async_channel::Sender;
use ns2pro_dbus::Snapshot;
use std::{
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Instant,
};

pub(super) struct Workers {
    pub state: Arc<Mutex<Playback>>,
    mode: Mode,
    handles: Vec<JoinHandle<()>>,
}

impl Workers {
    // A command can arrive as soon as the bus name is published. Restore
    // preferences and have the writer ready before exposing the service.
    pub fn prepare(
        mode: Mode,
        updates: Sender<Snapshot>,
        ticks: Sender<(Instant, u64)>,
    ) -> Result<Self, &'static str> {
        let mut playback = Playback::new(updates, ticks, mode);
        if mode == Mode::Live {
            playback.restore_bluetooth(bluetooth::saved::directory());
        }

        let state = Arc::new(Mutex::new(playback));
        let mut handles = Vec::new();
        if mode == Mode::Live {
            handles.extend(
                bluetooth::saved::start(&state)
                    .map_err(|_| "cannot start Bluetooth preference writer")?,
            );
        }

        Ok(Self {
            state,
            mode,
            handles,
        })
    }

    // Called only after acquiring the exclusive service name and subscribing
    // to ownership loss.
    pub fn start_devices(&mut self) -> Result<(), &'static str> {
        if self.mode != Mode::Live {
            return Ok(());
        }

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "cannot start Bluetooth runtime")?;

        self.spawn("bluetooth", move |state| bluetooth::watch(state, runtime))
            .map_err(|_| "cannot start Bluetooth worker")?;
        self.spawn("usb", usb::watch)
            .map_err(|_| "cannot start USB worker")
    }

    fn spawn(
        &mut self,
        name: &str,
        run: impl FnOnce(Arc<Mutex<Playback>>) + Send + 'static,
    ) -> std::io::Result<()> {
        let state = self.state.clone();
        let handle = thread::Builder::new()
            .name(name.into())
            .spawn(move || run(state))?;
        self.handles.push(handle);
        Ok(())
    }

    pub fn request_shutdown(&self) {
        // During teardown, wake the remaining workers even if a panic
        // poisoned the playback lock.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .shutdown();
    }

    pub fn shutdown(&mut self) -> Result<(), &'static str> {
        self.request_shutdown();

        // Join outside the lock and drain every handle, even after a failure.
        let mut result = Ok(());
        for worker in self.handles.drain(..) {
            if worker.join().is_err() {
                result = Err("daemon worker failed");
            }
        }

        result
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // Early startup errors can leave just the preferences writer running.
        if !self.handles.is_empty() {
            let _ = self.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_channel::Receiver;
    use std::sync::mpsc;

    fn prepare(mode: Mode) -> (Workers, Receiver<Snapshot>) {
        let (updates, changes) = async_channel::bounded(1);
        let (ticks, _) = async_channel::bounded(1);
        (Workers::prepare(mode, updates, ticks).unwrap(), changes)
    }

    #[test]
    fn replay_starts_no_preference_or_device_threads() {
        for mode in [Mode::ReplayOnly, Mode::ReplayUinput] {
            let (mut workers, _changes) = prepare(mode);
            workers.start_devices().unwrap();
            assert!(workers.handles.is_empty());
            workers.shutdown().unwrap();
        }
    }

    #[test]
    fn early_return_stops_and_joins_started_workers() {
        let (finished, exits) = mpsc::channel();

        {
            // Use a mock thread and no real devices or preference files.
            let (mut workers, changes) = prepare(Mode::ReplayOnly);
            workers
                .spawn("probe", move |state| {
                    assert!(changes.recv_blocking().is_err());
                    assert!(state.lock().unwrap().stopping());
                    finished.send(()).unwrap();
                })
                .unwrap();
            // Leave scope as on a failed name claim or second spawn.
        }

        assert_eq!(exits.try_recv(), Ok(()));
    }

    #[test]
    fn worker_failure_still_joins_the_other_threads() {
        let (mut workers, changes) = prepare(Mode::ReplayOnly);
        let (locked, ready) = mpsc::channel();
        let (finished, exit) = mpsc::channel();

        workers
            .spawn("failed", move |state| {
                let _guard = state.lock().unwrap();
                locked.send(()).unwrap();
                panic!("simulated worker failure");
            })
            .unwrap();

        workers
            .spawn("remaining", move |_| {
                assert!(changes.recv_blocking().is_err());
                finished.send(()).unwrap();
            })
            .unwrap();

        ready.recv().unwrap();
        assert_eq!(workers.shutdown(), Err("daemon worker failed"));
        assert_eq!(exit.try_recv(), Ok(()));
    }
}
