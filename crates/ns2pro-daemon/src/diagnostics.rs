//! A one-shot, read-only report. Only project explicitly selected fields.
//! Never print snapshots, device handles, free-form errors, logs or bus names.

use async_io::Timer;
use futures_lite::future;
use ns2pro_dbus::{BluetoothIssue, ControllerProxy, SERVICE, Snapshot, UsbIssue};
use rustix::fs::{Access, access};
use std::{fs, future::Future, process::Command, time::Duration};
use zbus::{Connection, fdo::DBusProxy, names::WellKnownName};

// Reject unexpected local build suffixes instead of including arbitrary
// package metadata or machine-specific kernel labels in a shared report.
fn version(value: &str) -> &str {
    let value = value.trim();
    let safe = value.len() <= 64
        && value.starts_with(|c: char| c.is_ascii_digit())
        && value.contains('.')
        && value
            .split(|c: char| c.is_ascii_digit() || ".-+~".contains(c))
            .all(|s| matches!(s, "" | "deb" | "amd" | "rc" | "u" | "preview" | "b"));

    if safe { value } else { "unrecognized" }
}

fn package(name: &str) -> String {
    let result = Command::new("/usr/bin/dpkg-query")
        .args(["-W", "-f=${db:Status-Status} ${Version}", name])
        .output();

    match result {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .strip_prefix("installed ")
            .map(version)
            .unwrap_or("not installed")
            .to_owned(),
        Ok(_) => "not installed".into(),
        Err(_) => "unknown".into(),
    }
}

fn transport(state: &Snapshot, usb: Option<UsbIssue>, bluetooth: Option<BluetoothIssue>) -> String {
    let active = match &state.active {
        None => "disconnected".to_owned(),
        Some(a) => format!(
            "{:?} {}",
            a.transport,
            if a.connected {
                "connected"
            } else {
                "connecting"
            }
        ),
    };

    format!(
        "source={:?}\nactive={active}\nusb={:?} issue={usb:?}\nbluetooth={:?} scanning={} issue={bluetooth:?}",
        state.source, state.usb, state.bluetooth, state.discovering
    )
}

async fn daemon() -> Option<String> {
    let bus = Connection::session().await.ok()?;
    let dbus = DBusProxy::new(&bus).await.ok()?;
    let name = WellKnownName::from_static_str_unchecked(SERVICE);

    // Pin the running owner. Do not activate a daemon just to inspect it.
    let owner = dbus.get_name_owner(name.into()).await.ok()?;
    let proxy = ControllerProxy::builder(&bus)
        .destination(owner)
        .ok()?
        .build()
        .await
        .ok()?;

    let snapshot = proxy.get_snapshot().await.ok()?;
    let usb = proxy.get_usb_issue().await.ok().flatten();
    let bluetooth = proxy.get_bluetooth_issue().await.ok().flatten();
    Some(transport(&snapshot, usb, bluetooth))
}

async fn bluez() -> Option<&'static str> {
    let bus = Connection::system().await.ok()?;
    let dbus = DBusProxy::new(&bus).await.ok()?;
    let name = WellKnownName::from_static_str_unchecked("org.bluez");

    Some(if dbus.name_has_owner(name.into()).await.ok()? {
        "running"
    } else {
        "absent"
    })
}

async fn bounded<T>(probe: impl Future<Output = Option<T>>) -> Option<T> {
    future::or(probe, async {
        Timer::after(Duration::from_secs(2)).await;
        None
    })
    .await
}

pub fn print() {
    println!("ns2pro-daemon={}", env!("CARGO_PKG_VERSION"));
    println!("ns2pro-linux={}", package("ns2pro-linux"));
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    println!("kernel={}", version(&kernel));
    println!("bluez={}", package("bluez"));

    let (service, state) = async_io::block_on(future::zip(bounded(bluez()), bounded(daemon())));
    println!("bluez-service={}", service.unwrap_or("unreachable"));

    let output = match access("/dev/uinput", Access::READ_OK | Access::WRITE_OK) {
        Ok(()) => "read-write",
        Err(rustix::io::Errno::NOENT) => "missing",
        Err(rustix::io::Errno::ACCESS) => "denied",
        Err(_) => "unknown",
    };
    println!("uinput-access={output}");

    match state {
        Some(summary) => println!("daemon=running\n{summary}"),
        None => println!("daemon=unreachable\nactive=unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ns2pro_dbus::{Active, Button, Device, Transport};

    #[test]
    fn diagnostics_exclude_free_text_identity_and_input() {
        let mut state = Snapshot {
            devices: vec![Device {
                id: 123456789,
                label: "private serial XX-123 01:02:03:04:05:06 pairing material".into(),
                transport: Transport::Bluetooth,
                saved: true,
            }],
            active: Some(Active {
                device_id: Some(123456789),
                transport: Transport::Bluetooth,
                connected: true,
            }),
            ..Snapshot::default()
        };
        state.input.pressed.push(Button::Capture);
        state.input.left = (-1234, 567);
        state.input.voltage_mv = Some(3612);

        assert_eq!(
            transport(&state, Some(UsbIssue::HidrawDenied), None),
            "source=Live\nactive=Bluetooth connected\nusb=Unavailable issue=Some(HidrawDenied)\nbluetooth=Unavailable scanning=false issue=None"
        );

        for safe in ["6.12.122+deb13-amd64", "5.82-1.1", "0.1.0~preview1-1"] {
            assert_eq!(version(safe), safe);
        }

        for private in ["6.12-private", "1.2\nserial", "11:22:33:44:55:66"] {
            assert_eq!(version(private), "unrecognized");
        }
    }
}
