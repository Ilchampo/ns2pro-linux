mod bluetooth;
mod cli;
mod diagnostics;
mod gamepad;
mod playback;
mod usb;
mod workers;

use std::{
    process::ExitCode,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_channel::Receiver;
use async_io::Timer;
use async_signal::{Signal, Signals};
use cli::{Command, Mode};
use futures_lite::{StreamExt, future};
use ns2pro_dbus::{PATH, SERVICE, ServiceError, Snapshot, Transport};
use playback::Playback;
use workers::Workers;
use zbus::{Connection, connection::Builder, fdo::DBusProxy, object_server::SignalEmitter};

struct Service(Arc<Mutex<Playback>>);

#[zbus::interface(name = "io.github.Ilchampo.NS2Pro1.Controller")]
impl Service {
    // The outer tuple is the D-Bus argument list. Keep Snapshot a single
    // struct on the wire, matching the introspected StateChanged payload.
    fn get_snapshot(&self) -> (Snapshot,) {
        (self.0.lock().unwrap().current.clone(),)
    }

    fn get_usb_issue(&self) -> Option<ns2pro_dbus::UsbIssue> {
        self.0.lock().unwrap().usb_issue
    }

    fn get_bluetooth_issue(&self) -> Option<ns2pro_dbus::BluetoothIssue> {
        self.0.lock().unwrap().bluetooth.issue()
    }

    fn start_discovery(&self) -> Result<(), ServiceError> {
        self.0.lock().unwrap().start_discovery()
    }

    fn stop_discovery(&self) -> Result<(), ServiceError> {
        self.0.lock().unwrap().stop_discovery()
    }

    fn connect(&self, id: u64) -> Result<(), ServiceError> {
        self.0.lock().unwrap().connect(id)
    }

    async fn disconnect(&self) -> Result<(), ServiceError> {
        let completion = self.0.lock().unwrap().disconnect()?;
        completion.wait().await
    }

    fn reconnect(&self, id: u64) -> Result<(), ServiceError> {
        self.0.lock().unwrap().reconnect(id)
    }

    async fn forget(&self, id: u64) -> Result<(), ServiceError> {
        let completion = self.0.lock().unwrap().forget(id)?;
        completion.wait().await
    }

    fn start_simulation(&self, transport: Transport) -> Result<(), ServiceError> {
        self.0.lock().unwrap().start(transport)
    }

    fn stop_simulation(&self) -> Result<(), ServiceError> {
        self.0.lock().unwrap().stop()
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, snapshot: &Snapshot) -> zbus::Result<()>;
}

fn main() -> ExitCode {
    let mode = match Command::parse(std::env::args_os().skip(1)) {
        Ok(Command::Run(mode)) => mode,
        Ok(Command::Diagnostics) => {
            diagnostics::print();
            return ExitCode::SUCCESS;
        }
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::FAILURE;
        }
    };

    match async_io::block_on(run(mode)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Never log bus addresses, method arguments or controller data.
            eprintln!("ns2pro-daemon: {message}");
            ExitCode::FAILURE
        }
    }
}

async fn run(mode: Mode) -> Result<(), &'static str> {
    let signals = Signals::new([Signal::Term, Signal::Int]).map_err(|_| "cannot watch signals")?;
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, timers) = async_channel::bounded(1);

    let mut workers = Workers::prepare(mode, updates, ticks)?;
    let bus = claim_service(workers.state.clone()).await?;
    let result = serve(&bus, &mut workers, signals, changes, timers).await;

    // Keep the name through cleanup, including partial device startup.
    workers.shutdown()?;
    result?;
    bus.close().await.map_err(|_| "cannot close session bus")
}

async fn claim_service(state: Arc<Mutex<Playback>>) -> Result<Connection, &'static str> {
    Builder::session()
        .map_err(|_| "no session bus")?
        .serve_at(PATH, Service(state))
        .map_err(|_| "cannot register controller")?
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .name(SERVICE)
        .map_err(|_| "invalid service name")?
        .build()
        .await
        .map_err(|err| match err {
            zbus::Error::NameTaken => "service already running",
            _ => "cannot start session service",
        })
}

async fn serve(
    bus: &Connection,
    workers: &mut Workers,
    mut signals: Signals,
    changes: Receiver<Snapshot>,
    timers: Receiver<(Instant, u64)>,
) -> Result<(), &'static str> {
    let emitter = SignalEmitter::new(bus, PATH).map_err(|_| "invalid service path")?;
    let dbus = DBusProxy::new(bus)
        .await
        .map_err(|_| "session bus unavailable")?;
    let mut lost = dbus
        .receive_name_lost_with_args(&[(0, SERVICE)])
        .await
        .map_err(|_| "cannot watch service ownership")?;

    workers.start_devices()?;

    // Keep all bus I/O outside the state lock. A pending signal write must
    // never prevent a timer from advancing the authoritative snapshot.
    let play = async {
        while let Ok((when, revision)) = timers.recv().await {
            Timer::at(when).await;
            workers.state.lock().unwrap().tick(revision);
        }
        Err("playback stopped unexpectedly")
    };

    let publish = async {
        while let Ok(snapshot) = changes.recv().await {
            Service::state_changed(&emitter, &snapshot)
                .await
                .map_err(|_| "cannot publish state")?;
        }
        Ok(())
    };

    let shutdown = async {
        signals
            .next()
            .await
            .ok_or("signal stream closed")?
            .map_err(|_| "signal error")?;
        workers.request_shutdown();

        // Closing the queue lets publish finish after the neutral snapshot.
        Timer::after(Duration::from_secs(2)).await;
        Err("timed out flushing state")
    };

    let disconnected = async {
        lost.next().await;
        Err("lost session bus ownership")
    };

    future::or(
        future::or(shutdown, disconnected),
        future::or(play, publish),
    )
    .await
}
