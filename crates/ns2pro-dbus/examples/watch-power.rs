//! Read-only battery test aid. Never print raw snapshots, labels, handles,
//! controls or error messages from the session bus.
use async_io::Timer;
use ns2pro_dbus::{ClientError, Snapshot, Source, Subscription};
use std::time::{Duration, Instant};

fn flag(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

fn summary(state: &Snapshot) -> String {
    let source = match state.source {
        Source::Live => "LIVE",
        Source::Replay => "DEMO",
    };
    let power = &state.input;
    let Some(active) = state.active.as_ref().filter(|a| a.connected) else {
        let status = match &state.active {
            Some(a) => format!("{:?} connecting", a.transport),
            None => "disconnected".to_owned(),
        };
        let stale = power.level.is_some()
            || power.voltage_mv.is_some()
            || power.external_power.is_some()
            || power.charging.is_some();
        return format!(
            "{source} {status} power=unavailable{}",
            if stale {
                " WARNING: stale power fields"
            } else {
                ""
            }
        );
    };
    let level = match power.level {
        Some((n, max)) if max > 0 && n <= max => format!("{n}/{max}"),
        Some(_) => "invalid".to_owned(),
        None => "unknown".to_owned(),
    };
    let voltage = power
        .voltage_mv
        .map_or_else(|| "unknown".to_owned(), |mv| mv.to_string());
    format!(
        "{source} {:?} level={level} mV={voltage} external={} charging={}",
        active.transport,
        flag(power.external_power),
        flag(power.charging)
    )
}

async fn watch(once: bool) {
    let start = Instant::now();
    let mut previous = String::new();
    let mut show = |line: String| {
        if line != previous {
            println!("+{:.1}s {line}", start.elapsed().as_secs_f64());
            previous = line;
        }
    };
    loop {
        // Subscription resolves an existing owner without starting the daemon.
        // A missed revision must break the sequence, even if power is unchanged.
        let observe = async {
            let bus = zbus::Connection::session().await?;
            let (mut subscription, initial) = Subscription::open(&bus).await?;
            show(summary(&initial));
            if once {
                return Ok::<(), ClientError>(());
            }
            loop {
                show(summary(&subscription.next_change().await?));
            }
        };
        match observe.await {
            Ok(()) => return,
            Err(ClientError::RevisionGap) => show("missed update power=unavailable".into()),
            Err(_) => show("service unavailable power=unavailable".into()),
        }
        if once {
            return;
        }
        Timer::after(Duration::from_secs(1)).await;
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let once = match args.next() {
        None => false,
        Some(arg) if arg == "--once" && args.next().is_none() => true,
        _ => {
            eprintln!("Usage: watch-power [--once]");
            std::process::exit(2);
        }
    };
    async_io::block_on(watch(once));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ns2pro_dbus::{Active, Button, Device, Transport};

    fn connected() -> Snapshot {
        Snapshot {
            active: Some(Active {
                transport: Transport::Usb,
                connected: true,
                device_id: Some(42),
            }),
            ..Snapshot::default()
        }
    }

    #[test]
    fn external_power_is_independent_of_charging() {
        let mut state = connected();
        state.input.level = Some((9, 9));
        state.input.external_power = Some(true);
        state.input.charging = Some(false);
        assert_eq!(
            summary(&state),
            "LIVE Usb level=9/9 mV=unknown external=yes charging=no"
        );
        state.input.external_power = Some(false);
        assert_eq!(
            summary(&state),
            "LIVE Usb level=9/9 mV=unknown external=no charging=no"
        );
        state.input.external_power = Some(true);
        state.input.level = Some((0, 9));
        state.input.charging = Some(true);
        assert_eq!(
            summary(&state),
            "LIVE Usb level=0/9 mV=unknown external=yes charging=yes"
        );
    }

    #[test]
    fn missing_data_does_not_become_zero_or_a_percentage() {
        let mut state = connected();
        state.active.as_mut().unwrap().transport = Transport::Bluetooth;
        state.input.voltage_mv = Some(3850);
        assert_eq!(
            summary(&state),
            "LIVE Bluetooth level=unknown mV=3850 external=unknown charging=unknown"
        );
        state.input.level = Some((1, 0));
        assert!(summary(&state).contains("level=invalid"));
    }

    #[test]
    fn connecting_and_disconnected_states_never_reuse_a_level() {
        let mut state = connected();
        state.input.level = Some((6, 9));
        state.active.as_mut().unwrap().connected = false;
        assert_eq!(
            summary(&state),
            "LIVE Usb connecting power=unavailable WARNING: stale power fields"
        );
        state.active = None;
        assert_eq!(
            summary(&state),
            "LIVE disconnected power=unavailable WARNING: stale power fields"
        );
        state.input.level = None;
        assert_eq!(summary(&state), "LIVE disconnected power=unavailable");
    }

    #[test]
    fn replay_is_labelled_and_private_data_never_enters_the_summary() {
        let mut state = connected();
        state.source = Source::Replay;
        state.devices.push(Device {
            id: 42,
            label: "private device name".into(),
            transport: Transport::Usb,
            saved: true,
        });
        state.input.pressed.push(Button::Home);
        state.input.left = (999, -777);
        assert_eq!(
            summary(&state),
            "DEMO Usb level=unknown mV=unknown external=unknown charging=unknown"
        );
    }
}
