//! One writer serializes atomic replacements in playback decision order.

use super::{Playback, Saved, ServiceError};
use async_channel::Sender;
use std::{
    io,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};
use tokio::sync::oneshot;

type WriteResult = Result<(), ServiceError>;

#[derive(Default)]
pub(crate) struct Completion(Option<oneshot::Receiver<WriteResult>>);

impl Completion {
    pub(crate) async fn wait(self) -> WriteResult {
        match self.0 {
            Some(reply) => reply.await.map_err(|_| unavailable())?,
            None => Ok(()),
        }
    }
}

fn unavailable() -> ServiceError {
    ServiceError::Failed("Bluetooth preference writer unavailable".into())
}

enum Change {
    Automatic,
    Disconnect,
    Forget(u64),
}

struct Job {
    snapshot: Saved,
    change: Change,
    reply: oneshot::Sender<WriteResult>,
}

#[derive(Default)]
pub(in crate::bluetooth) struct Writer {
    queue: Option<Sender<Job>>,

    // Covers both an outstanding write and a failed replacement. Retry the
    // current selection on the next successful session, never an old job.
    pub(super) needs_save: bool,
    pub(in crate::bluetooth) command_pending: bool,

    #[cfg(test)]
    last_save: Completion,
}

impl Writer {
    pub(super) fn enabled(&self) -> bool {
        self.queue.is_some()
    }

    pub(super) fn save(&mut self, saved: &Saved) {
        if !self.enabled() {
            return;
        }

        let Ok(_completion) = self.submit(saved.clone(), Change::Automatic) else {
            eprintln!("ns2pro-daemon: could not queue Bluetooth preference");
            return;
        };

        #[cfg(test)]
        {
            self.last_save = _completion;
        }
    }

    pub(super) fn disconnect(&mut self, saved: &Saved) -> Result<Completion, ServiceError> {
        if !self.enabled() {
            return Ok(Completion::default());
        }

        self.submit(saved.clone(), Change::Disconnect)
    }

    pub(super) fn forget(&mut self, saved: Saved, id: u64) -> Result<Completion, ServiceError> {
        self.submit(saved, Change::Forget(id))
    }

    fn submit(&mut self, snapshot: Saved, change: Change) -> Result<Completion, ServiceError> {
        if self.command_pending {
            return Err(ServiceError::Busy("saving Bluetooth preferences".into()));
        }

        let command = !matches!(change, Change::Automatic);
        if !matches!(change, Change::Forget(_)) {
            self.needs_save = true;
        }

        // With two slots the latest automatic snapshot still precedes a
        // command. No later job can evict a command awaiting its reply.
        let queue = self.queue.as_ref().ok_or_else(unavailable)?;
        let (reply, result) = oneshot::channel();
        queue
            .force_send(Job {
                snapshot,
                change,
                reply,
            })
            .map_err(|_| unavailable())?;

        self.command_pending = command;
        Ok(Completion(Some(result)))
    }

    pub(in crate::bluetooth) fn close(&self) {
        if let Some(queue) = &self.queue {
            queue.close();
        }
    }
}

impl Playback {
    // Apply completion even when the D-Bus caller has gone away. Forget is
    // staged until success, while a failed Disconnect stays manual in memory.
    fn finish_write(
        &mut self,
        change: Change,
        snapshot: Saved,
        success: bool,
        queued: bool,
    ) -> WriteResult {
        let writer = &mut self.bluetooth.writer;
        if !matches!(change, Change::Automatic) {
            writer.command_pending = false;
        }

        if success {
            writer.needs_save = queued;
            if let Change::Forget(id) = change {
                self.finish_forget(id, snapshot);
            }
            return Ok(());
        }

        let message = match change {
            Change::Automatic => "could not save Bluetooth preference",
            Change::Disconnect => "could not save disconnect preference",
            Change::Forget(_) => "could not forget controller",
        };
        Err(ServiceError::Failed(message.into()))
    }
}

pub(in crate::bluetooth) fn start_writer(
    state: &Arc<Mutex<Playback>>,
    mut write: impl FnMut(&Saved) -> io::Result<()> + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let (queue, jobs) = async_channel::bounded::<Job>(2);

    // A startup failure can drop the service before explicit shutdown.
    // The worker must not keep its own queue sender alive via Playback.
    let playback = Arc::downgrade(state);

    let worker = thread::Builder::new()
        .name("bluetooth-preferences".into())
        .spawn(move || {
            while let Ok(job) = jobs.recv_blocking() {
                let success = write(&job.snapshot).is_ok();
                if !success && matches!(job.change, Change::Automatic) {
                    eprintln!("ns2pro-daemon: could not save Bluetooth preference");
                }

                let Some(state) = playback.upgrade() else {
                    break;
                };
                let result = state.lock().unwrap().finish_write(
                    job.change,
                    job.snapshot,
                    success,
                    !jobs.is_empty(),
                );
                let _ = job.reply.send(result);
            }
        })?;

    state.lock().unwrap().bluetooth.writer.queue = Some(queue);
    Ok(worker)
}

#[cfg(test)]
pub(in crate::bluetooth) async fn flush(state: &Mutex<Playback>) {
    let save = std::mem::take(&mut state.lock().unwrap().bluetooth.writer.last_save);
    let _ = save.wait().await;
}
