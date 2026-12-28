# NS2Pro session D-Bus v1

The desktop client uses the **session bus**. Only the per-user service opens
devices, talks to BlueZ, manages pairing or produces game input. This crate
contains the client and contract. Run `cargo test --locked -p ns2pro-dbus`
with Debian's `dbus-daemon` installed to exercise a test service on a private bus.

| Endpoint | Value |
| --- | --- |
| Bus name | `io.github.Ilchampo.NS2Pro1` |
| Object | `/io/github/Ilchampo/NS2Pro1` |
| Interface | `io.github.Ilchampo.NS2Pro1.Controller` |
| Error prefix | `io.github.Ilchampo.NS2Pro1.Error` |

We chose the async [zbus proxy](https://docs.rs/zbus/5.13.2/zbus/attr.proxy.html)
for typed methods, errors and signals. The same library hosts the test service.
The locked 5.13.2 build works with Debian 13's Rust 1.85.1. Keep the lockfile
when building and check dependency updates on that compiler.

## Subscribe and recover

```no_run
use ns2pro_dbus::{ClientError, Snapshot, Subscription};

async fn watch(display: impl Fn(Snapshot)) -> Result<(), ClientError> {
    let bus = zbus::Connection::session().await?;
    let (mut subscription, initial) = Subscription::open(&bus).await?;
    display(initial);
    loop {
        display(subscription.next_change().await?);
    }
}
```

1. The service serializes changes. Each published state increments a per-owner
   revision by one. `GetSnapshot()` reads one complete state atomically.
   `StateChanged(Snapshot)` carries that same structure for each change.
   Publish a neutral disconnect before any reconnect, even during replay.
2. `Subscription::open` resolves the bus name, watches for loss of that owner,
   and subscribes to its signals **before** calling `GetSnapshot`. It rechecks
   ownership before returning. A change before the snapshot is reflected in
   the reply. A disconnect after capture but before the reply is queued.
3. Start with the returned snapshot. `next_change` skips revisions already
   covered by it and delivers newer ones in order. Use `commands()` on the
   same subscription for actions. Clone the proxy for concurrent commands.
4. On any subscription error, clear controls, power, device selection and
   handles immediately. Drop the subscription and any command proxies.
   `Unavailable` means no daemon owns the name. Wait for the service or retry
   with backoff. After `OwnerLost` or `RevisionGap`, open a fresh subscription
   and take its snapshot as authoritative. Reopen the bus if it closed.
   A replacement daemon can restart at revision zero. Never retry a mutating
   command automatically across owners.

## Methods and availability

Commands return an empty success reply when accepted. Wait for state changes
to confirm readiness. Only one controller can be active or connecting.
The service validates every request, even if the UI enabled it earlier.

| Method | USB | Bluetooth LE |
| --- | --- | --- |
| `GetSnapshot()` | Always available while the service runs | Same |
| `GetUsbIssue()` | Optional USB operation diagnostic | Independent of Bluetooth |
| `GetBluetoothIssue()` | Independent of USB | Optional adapter or connection diagnostic, described below |
| `StartDiscovery()`, `StopDiscovery()` | Hotplug is automatic. These calls only control Bluetooth. | Start with a ready adapter while idle. Stop during a scan. An empty list is valid. |
| `Connect(id: t)` | Select a present data device while idle. A charging cable alone is insufficient. | Select one result during discovery and end the scan. Call again with the selected handle to connect or retry. |
| `Disconnect()` | End or cancel the active live session. The cable can stay attached. | Cancel setup, pending retries or live input. Keep the selection in manual mode. |
| `Reconnect(id: t)` | Unsupported. Reattach or use Connect on a present device. | Reconnect a saved device while idle. |
| `Forget(id: t)` | Unsupported | Remove one local preference while idle, even offline. Invalidate its handle and leave BlueZ pairings unchanged. |
| `StartSimulation(transport: u)` | Replay USB while idle | Replay Bluetooth while idle |
| `StopSimulation()` | Stop replay and clear input | Same |

A detected USB controller can be selected before it produces input.
The daemon tries the first new attachment automatically. USB stays
`Unavailable` while connecting, becomes `Ready` after valid input and
output selection, and reports `PermissionDenied` on access errors.
A present handle permits a manual retry after disconnect or failure.
During a background USB probe, the active Bluetooth session continues to
supply input. Use `active.transport` for the current source. A successful
[handoff](../ns2pro-daemon#switching-between-bluetooth-and-usb) includes a
neutral snapshot before input from the replacement transport. Losing USB
can start a fresh Bluetooth connection to the previously active handle.

Bluetooth `Ready` means a powered adapter is available for discovery.
`StartDiscovery` temporarily shows only current scan results for Bluetooth.
A known address reuses its saved handle. Selecting a result, stopping or
timing out restores the saved list and discards unselected temporary entries.
USB handles remain valid.

Selection clears `discovering` and keeps `active` absent. A second `Connect`
starts GATT setup. Two valid notifications and successful gamepad output
establish readiness and mark the device saved. `Reconnect` accepts only a
saved Bluetooth handle. On loss, input and power clear. During a pending
[automatic retry](../ns2pro-daemon#reconnecting-and-forgetting), `active`
contains the saved handle with `connected` false. `Disconnect` cancels that
retry. Once retries end the device remains available for manual reconnection.
Read fresh handles from the new owner after every daemon restart.

The optional v1 methods `GetUsbIssue()` and `GetBluetoothIssue()` each return
an array of zero or one unsigned integer (`au`). An empty result means no
known issue. A client can fall back to snapshot availability when a method
or code is unknown. Neither method returns free-form device data.

USB codes cover denied hidraw reads (0), denied evdev checks (1), denied
configuration (2), denied uinput access (3), missing uinput (4), other output
failure (5), busy interface (6), missing interface (7), timeout (8), protocol
error (9) and I/O failure (10). Retry or removal clears the previous failure.

Bluetooth codes are
unavailable service or scan failure (0), missing adapter (1), disabled (2)
and permission denied (3). Connection failures identify the stage even
when the adapter stays ready. Codes cover connecting (4), service resolution
(5), characteristic discovery (6), subscription (7), initialization (8),
reports (9), gamepad output (10), denied native input checks (11), denied
uinput access (12) and missing uinput (13). A retry or new scan clears the
previous failure. A change of issue advances the snapshot revision.

On backend loss the service ends its scan or session.
Simulation requires no hardware or backend. It excludes live commands and
discovery, keeps `Source::Replay` through simulated disconnects, and returns
to neutral live state on stop or completion. By default replay
sends no input to games. Only a daemon started with the development flag
[`--replay-uinput`](../ns2pro-daemon#virtual-gamepad-test-in-an-isolated-vm)
can send replay input to Linux. Clients cannot enable this through D-Bus.

`ServiceError` variants below are the suffixes of the error prefix.
Use the variant for decisions. The accompanying text is diagnostic.

| Error | Meaning |
| --- | --- |
| `Unavailable` | Backend, adapter or device is offline |
| `PermissionDenied` | Access was refused |
| `Unsupported` | The transport cannot perform this operation |
| `UnknownDevice` | The handle is unknown or expired |
| `Busy` | Another operation, controller or simulation conflicts |
| `InvalidState` | No matching session, scan or saved pairing |
| `Failed` | Other service failure |

`ServiceError::Bus` wraps messaging failures and unrecognized remote errors.
It is local to the client. A missing daemon and an unavailable backend are
separate conditions.

## Snapshot encoding

The v1 signature is `(tuuuba(tsub)a(ubat)(auu(nn)(nn)a(yy)aqabab))`.
Fields below follow wire order. Each optional value uses an array of zero
or one item. An empty array means unknown or absent. Zero and false are valid
readings. Incompatible changes require a new interface version.

- Revision (`t`), source (`u`, live 0 or replay 1), USB and Bluetooth availability
  (each `u`, unavailable 0, ready 1 or permission denied 2), scanning (`b`).
- Devices (`a(tsub)`) contain an opaque owner-local handle, display label,
  transport (USB 0 or Bluetooth 1) and saved flag. Do not expose addresses,
  serial numbers, paths or pairing secrets. Handles cannot be reused by the
  same owner.
- Optional active session (`a(ubat)`) contains transport, connected flag and
  optional live device handle. Absent means disconnected. False means
  connecting while waiting for input and output readiness. Replay omits the handle.
- Input contains pressed physical buttons, D-pad, left and right signed
  (X, Y) axes, optional (remaining, capacity) battery units, millivolts,
  external power and charging. Each power field is independently optional.
  Connecting and disconnected states have neutral controls and no power data.
  Button and D-pad codes are fixed by the explicit values in `src/state.rs`.

## Power monitor

Use `Input::battery_level()` to check the optional v1 tuple. A missing
level gives `Ok(None)`. Zero capacity or a reading above capacity gives
`Err(InvalidBatteryLevel)`. A known empty battery such as `0/9` is valid.
Keep the original units. Voltage alone cannot establish a percentage.

Run the read-only monitor from the workspace in the daemon's desktop session.
It connects to an existing owner without starting the daemon. It prints
elapsed time and changes in source, connection and power, omitting device
identifiers and controls. On service loss or a missed update it reports
unavailable power and retries. Stop with Ctrl+C.

```sh
cargo run --locked -p ns2pro-dbus --example watch-power
```

For automation, build once and check the executable's exit status.

```sh
cargo build --locked -p ns2pro-dbus --example watch-power
target/debug/examples/watch-power --once
```

| Exit | Meaning |
| --- | --- |
| `0` | Connected `LIVE` controller with at least one reported power field and a valid level if present. A voltage-only reading can succeed with `level=unknown`. |
| `1` | No usable live reading. The service or bus is unavailable, the controller is connecting or disconnected, the source is `DEMO`, all power fields are absent, or the level is invalid. |
| `2` | Invalid arguments. Only `--once` or no arguments are supported. |

Single-read mode prints one summary and exits without retrying. Check the
specific field needed for each observation. For example, `external=yes`
and `charging=no` can occur together. A successful read alone cannot verify
the accuracy of the physical controller's battery gauge.

After building the example, exercise its exit codes against a private bus.

```sh
WATCH_POWER="$PWD/target/debug/examples/watch-power" \
  cargo test --locked -p ns2pro-dbus --test session -- --ignored
```
