//! Local reconnect preferences only. BlueZ owns bonds and trust settings.

mod writer;

use super::{Candidate, Device, Discovery, Playback, ServiceError, Transport};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

pub(crate) use writer::Completion;
#[cfg(test)]
pub(super) use writer::flush;
pub(super) use writer::{Writer, start_writer};

pub(crate) fn directory() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".local/state"))
        })
        .map(|p| p.join("ns2pro-linux"))
}

#[derive(Default, Clone)]
pub(super) struct Saved {
    pub records: Vec<Candidate>,
    pub automatic: Option<u64>,
    directory: Option<PathBuf>,
}

const FILE: &str = "bluetooth";

impl Saved {
    // Each line contains a mode and one BlueZ address. Reallocate opaque
    // handles on startup. Reject a partial or ambiguous file as a whole.
    fn load(directory: PathBuf, next: &mut u64) -> io::Result<Self> {
        let path = directory.join(FILE);
        let mut saved = Self {
            directory: Some(directory),
            ..Self::default()
        };

        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(saved),
            result => result?,
        };
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 || meta.len() > 65536 {
            return Err(invalid());
        }

        for line in fs::read_to_string(path)?.lines() {
            let (mode, address) = line.split_once(' ').ok_or_else(invalid)?;
            let address = address.parse::<bluer::Address>().map_err(|_| invalid())?.0;
            if saved.records.iter().any(|r| r.address == address) {
                return Err(invalid());
            }

            *next -= 1;
            match mode {
                "manual" => (),
                "auto" if saved.automatic.is_none() => saved.automatic = Some(*next),
                _ => return Err(invalid()),
            }
            saved.records.push(Candidate { address, id: *next });
        }

        Ok(saved)
    }

    fn write_atomic(&self) -> io::Result<()> {
        let Some(dir) = &self.directory else {
            return Ok(());
        };

        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;

        let temp = dir.join(format!(".bluetooth-{}", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;

        let result = (|| {
            for r in &self.records {
                let mode = if self.automatic == Some(r.id) {
                    "auto"
                } else {
                    "manual"
                };
                writeln!(file, "{mode} {}", bluer::Address(r.address))?;
            }

            file.sync_all()?;
            fs::rename(&temp, dir.join(FILE))
        })();

        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

// Restoration runs before the service becomes available. Only live daemons
// with usable storage need a writer.
pub(crate) fn start(state: &Arc<Mutex<Playback>>) -> io::Result<Option<JoinHandle<()>>> {
    if state.lock().unwrap().bluetooth.saved.directory.is_none() {
        return Ok(None);
    }

    start_writer(state, Saved::write_atomic).map(Some)
}

impl Discovery {
    pub(super) fn remember(&mut self, candidate: Candidate) {
        if self.saved.automatic == Some(candidate.id) && !self.writer.needs_save {
            return;
        }

        self.saved.automatic = Some(candidate.id);
        if !self.saved.records.iter().any(|r| r.id == candidate.id) {
            self.saved.records.push(candidate);
        }
        self.writer.save(&self.saved);
    }

    fn set_manual(&mut self) -> bool {
        self.saved.automatic.take().is_some() || self.writer.needs_save
    }

    pub fn disarm(&mut self) -> Result<Completion, ServiceError> {
        if self.set_manual() {
            self.writer.disconnect(&self.saved)
        } else {
            Ok(Completion::default())
        }
    }
}

impl Playback {
    pub(super) fn disable_recovery(&mut self) {
        if self.bluetooth.set_manual() {
            self.bluetooth.writer.save(&self.bluetooth.saved);
        }
    }

    pub(crate) fn restore_bluetooth(&mut self, path: Option<PathBuf>) {
        let Some(dir) = path else { return };

        match Saved::load(dir, &mut self.bluetooth.next) {
            Ok(saved) => self.bluetooth.saved = saved,
            Err(_) => {
                eprintln!("ns2pro-daemon: Bluetooth preferences unavailable, using memory only");
                return;
            }
        }

        self.show_saved();
        if let Some(id) = self.bluetooth.saved.automatic {
            self.schedule_retry(id);
        }
    }

    pub(crate) fn show_saved(&mut self) {
        for (index, record) in self.bluetooth.saved.records.iter().enumerate() {
            let label = format!("Nintendo Switch 2 Pro Controller {}", index + 1);
            if let Some(device) = self.current.devices.iter_mut().find(|d| d.id == record.id) {
                device.saved = true;
                device.label = label;
            } else {
                self.current.devices.push(Device {
                    id: record.id,
                    label,
                    transport: Transport::Bluetooth,
                    saved: true,
                });
            }
        }
    }

    fn require_saved(&self, id: u64) -> Result<(), ServiceError> {
        self.require_idle()?;

        match self.current.devices.iter().find(|d| d.id == id) {
            Some(d) if d.transport == Transport::Usb => {
                Err(ServiceError::Unsupported("USB device".into()))
            }
            Some(d) if d.saved => Ok(()),
            _ => Err(ServiceError::UnknownDevice(
                "unknown saved controller".into(),
            )),
        }
    }

    pub(crate) fn reconnect(&mut self, id: u64) -> Result<(), ServiceError> {
        self.require_saved(id)?;
        self.connect_bluetooth(id)
    }

    pub(crate) fn forget(&mut self, id: u64) -> Result<Completion, ServiceError> {
        self.require_saved(id)?;

        let mut saved = self.bluetooth.saved.clone();
        saved.records.retain(|r| r.id != id);
        if saved.automatic == Some(id) {
            saved.automatic = None;
        }

        if self.bluetooth.writer.enabled() {
            return self.bluetooth.writer.forget(saved, id);
        }

        self.finish_forget(id, saved);
        Ok(Completion::default())
    }

    fn finish_forget(&mut self, id: u64, saved: Saved) {
        self.bluetooth.saved = saved;
        self.bluetooth.candidates.retain(|c| c.id != id);
        self.current.devices.retain(|d| d.id != id);
        self.bluetooth.failure = None;
        self.notify();
    }
}
