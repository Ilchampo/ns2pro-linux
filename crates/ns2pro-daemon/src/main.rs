mod bluetooth;
mod diagnostics;
mod gamepad;
mod playback;
mod usb;

use std::{
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_io::Timer;
use async_signal::{Signal, Signals};
use futures_lite::{StreamExt, future};
use ns2pro_dbus::{PATH, SERVICE, ServiceError, Snapshot, Transport};
use playback::Playback;
use zbus::{connection::Builder, fdo::DBusProxy, object_server::SignalEmitter};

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
    let mut args = std::env::args_os().skip(1);
    let (live, replay_uinput) = match args.next() {
        None => (true, false),
        Some(arg) if arg == "--diagnostics" && args.next().is_none() => {
            diagnostics::print();
            return ExitCode::SUCCESS;
        }
        Some(arg) if arg == "--replay-only" && args.next().is_none() => (false, false),
        Some(arg) if arg == "--replay-uinput" && args.next().is_none() => (false, true),
        _ => {
            eprintln!("Usage: ns2pro-daemon [--replay-only | --replay-uinput | --diagnostics]");
            return ExitCode::FAILURE;
        }
    };
    match async_io::block_on(run(live, replay_uinput)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Never log bus addresses, method arguments or controller data.
            eprintln!("ns2pro-daemon: {message}");
            ExitCode::FAILURE
        }
    }
}

async fn run(live: bool, replay_uinput: bool) -> Result<(), &'static str> {
    let mut signals =
        Signals::new([Signal::Term, Signal::Int]).map_err(|_| "cannot watch signals")?;
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, timers) = async_channel::bounded(1);
    let mut playback = Playback::new(updates, ticks, replay_uinput);
    if live {
        playback.restore_bluetooth(bluetooth::saved::directory());
    }
    let state = Arc::new(Mutex::new(playback));
    let preferences =
        bluetooth::saved::start(&state).map_err(|_| "cannot start Bluetooth preference writer")?;
    let bus = Builder::session()
        .map_err(|_| "no session bus")?
        .serve_at(PATH, Service(state.clone()))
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
        })?;
    let emitter = SignalEmitter::new(&bus, PATH).map_err(|_| "invalid service path")?;
    let dbus = DBusProxy::new(&bus)
        .await
        .map_err(|_| "session bus unavailable")?;
    let mut lost = dbus
        .receive_name_lost_with_args(&[(0, SERVICE)])
        .await
        .map_err(|_| "cannot watch service ownership")?;

    // Start hardware access only after exclusive service ownership.
    let workers = if live {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "cannot start Bluetooth runtime")?;
        let bt = state.clone();
        let bluetooth = std::thread::Builder::new()
            .name("bluetooth".into())
            .spawn(move || bluetooth::watch(bt, runtime))
            .map_err(|_| "cannot start Bluetooth worker")?;
        let usb = state.clone();
        let usb = std::thread::Builder::new()
            .name("usb".into())
            .spawn(move || usb::watch(usb));
        let Ok(usb) = usb else {
            state.lock().unwrap().shutdown();
            join_workers([bluetooth].into_iter().chain(preferences))?;
            return Err("cannot start USB worker");
        };
        vec![usb, bluetooth]
    } else {
        vec![]
    };

    // Keep all bus I/O outside the state lock. A pending signal write must
    // never prevent a timer from advancing the authoritative snapshot.
    let play = async {
        while let Ok((when, revision)) = timers.recv().await {
            Timer::at(when).await;
            state.lock().unwrap().tick(revision);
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
        state.lock().unwrap().shutdown();
        // Closing the queue lets publish finish after the neutral snapshot.
        Timer::after(Duration::from_secs(2)).await;
        Err("timed out flushing state")
    };
    let disconnected = async {
        lost.next().await;
        Err("lost session bus ownership")
    };
    let result = future::or(
        future::or(shutdown, disconnected),
        future::or(play, publish),
    )
    .await;
    // Bus loss or a failed signal write can bypass signal-driven shutdown.
    state.lock().unwrap().shutdown();
    join_workers(workers.into_iter().chain(preferences))?;
    result?;
    bus.close().await.map_err(|_| "cannot close session bus")
}

// A failed device thread must not skip draining the preference writer.
fn join_workers(
    workers: impl Iterator<Item = std::thread::JoinHandle<()>>,
) -> Result<(), &'static str> {
    let mut result = Ok(());
    for worker in workers {
        if worker.join().is_err() {
            result = Err("daemon worker failed");
        }
    }
    result
}
