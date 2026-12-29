# NS2Pro per-user daemon

From the repository root, run `cargo run --locked -p ns2pro-daemon` as your
desktop user. The daemon claims one name on the session bus. A second copy
exits with an error. Press Ctrl+C to stop the foreground process.

For [Debian permissions and troubleshooting](../../udev), run
`cargo run --quiet --locked -p ns2pro-daemon -- --diagnostics` in the
affected desktop session. Only share the reviewed report.

Use at most one flag. For example, run
`cargo run --locked -p ns2pro-daemon -- --replay-only` for a hardware-free demo.

| Flag | Behavior |
| --- | --- |
| None | Load saved preferences, claim the session bus name, then monitor USB and check for a powered Bluetooth adapter. Scan for nearby devices only on request. |
| `--replay-only` | Run simulations without USB, BlueZ, saved preferences or game input. |
| `--replay-uinput` | Skip USB, BlueZ and saved preferences. Send simulated input to games through a virtual gamepad during replay. |
| `--diagnostics` | Print a read-only report and exit without starting the service. |

## Live USB preview

This backend targets the official Switch 2 Pro Controller (`057e:2069`) on
Debian 13 amd64. It has been tested with scripted I/O. The physical interface
layout, commands and behavior with games still need hardware verification.

- While idle, the worker scans `/sys/class/hidraw` every 250 ms, including
  at startup. It checks the USB parent, HID bus identity and HID interface
  zero. It automatically tries one newly attached controller. Replugging
  creates a fresh handle even if Linux reuses the device node.
- It opens hidraw read-only and checks the same HID instance's evdev nodes
  for a USB gamepad with face buttons, shoulders, triggers, sticks, D-pad and
  readable key and axis state. It waits 200 ms for a valid HID report before
  attempting configuration. A controller already streaming input needs no
  bulk transfers.
- For a silent controller the worker uses libusb to claim only a vendor
  interface (`ff/00/00`) with bulk IN and OUT on the same USB device. It
  never detaches kernel drivers. It sets the feature mask, enables buttons
  and sticks, selects report `0x09` and starts USB reports. Each transfer
  has a 250 ms timeout. The claim is released after the replies or on error.
  See the upstream [USB driver](https://github.com/torvalds/linux/blob/v7.4/drivers/hid/hid-nintendo-switch2-usb.c),
  [command format](https://github.com/torvalds/linux/blob/v7.4/drivers/hid/hid-nintendo.h)
  and [initialization steps](https://github.com/torvalds/linux/blob/v7.4/drivers/hid/hid-nintendo.c).
- After the first valid [decoded report](../ns2pro-protocol), the daemon
  checks for a native gamepad again before selecting output, even if the
  controller was already streaming. Successful output selection establishes
  readiness. The daemon repeats the check every 250 ms as reports arrive.
  Unplug, cancellation or a second without valid input clears
  controls and battery and ends USB input. During a handoff the fallback
  stays open in a neutral state.
  **Disconnect** ends daemon processing. A native kernel gamepad can remain
  available independently.

If the interface is busy, close competing controller software and retry
**Connect**. For access errors check the user's permissions on the matching
hidraw and evdev nodes, the USB device for configuration, and `/dev/uinput`
when fallback is needed. The [controller and optional uinput rules](../../udev)
are installed separately by an administrator. A charge-only cable will not expose the USB device.

## Live Bluetooth LE preview

Use Debian’s stock `bluez` service and a powered Bluetooth LE adapter.
The daemon checks availability every four seconds while idle. It uses
[BlueR](https://docs.rs/bluer/0.17.4/bluer/struct.Adapter.html#method.discover_devices_with_changes)
on the system bus and requests an LE scan on the first powered adapter
in name order. The UI talks only to the daemon on the session bus.

1. Disconnect an active USB session and stop any simulation.
2. Hold the sync button until the lights flash. Choose **Scan Bluetooth**.
3. Pick a controller and press **Select**. The daemon stops its scan and
   keeps the selected result alongside any saved controllers. Until the first
   successful connection, the new choice lasts only until another scan,
   replay, adapter change or daemon exit.
   **Stop scan** and the 30-second scan timeout discard all results.
   Other applications can keep their own
   [BlueZ discovery sessions](https://bluez.readthedocs.io/en/latest/adapter-api/).
4. Press **Connect**. Wait for **Connected**, then check buttons, sticks and
   available battery readings in the tester. Use **Disconnect** to cancel
   setup or end input. Use **Reconnect** for a saved controller or **Connect**
   to retry an unsaved one.

The worker requires a signal strength reading to exclude cached entries
without one. It checks company ID `0x0553` and the little-endian Nintendo
vendor and Pro product IDs (`057e:2069`) at offsets 3 and 5 in the
[manufacturer payload](https://github.com/rixhal/switch2-bt/blob/master/SMP_RESEARCH.md#switch-2-advertising-format).
Repeated advertisements from one address share a handle within a scan.
The UI receives a numbered label and an opaque handle. Device names,
addresses and advertisement bytes stay out of snapshots and logs.
These identifiers filter candidates and cannot authenticate hardware.
Check discovery and address stability with a physical controller in sync mode.

For a missing adapter, attach a Bluetooth LE adapter. If disabled, enable
Bluetooth in desktop settings. If the service is unavailable, check
`systemctl status bluetooth.service`. Check system bus permissions for
access errors. The daemon never changes adapter power, discoverability,
pairing or trust settings.

### Reconnecting and forgetting

After valid input and successful gamepad output, the daemon remembers the
controller locally. Only the last working controller is eligible for automatic
reconnection. A live daemon restart, unexpected link loss or two seconds of
silence starts recovery. On systems with logind, the daemon also watches
[PrepareForSleep](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html)
on the system bus. It clears held controls, battery data and the virtual pad
on suspend, then waits for resume before retrying. On startup and whenever
logind changes owners, the daemon reads `PreparingForSleep` from the current
owner. If logind disappears, the daemon drops the old sleep state and relies
on BlueZ link events and the report timeout until logind returns.

- During **Reconnecting**, wake the controller and check the adapter.
  The daemon probes for a powered adapter before each of up to three
  attempts, waiting 1, 3 and 7 seconds. Setup time is additional. A missing
  adapter costs one attempt. Thirty seconds of continuous input restores
  the full retry budget. Access denial, malformed input and gamepad output
  errors require manual action.
- **Disconnect** cancels setup, live input or a pending retry. It also turns
  off automatic recovery across restarts. After cancellation or exhaustion,
  wake the controller and choose **Reconnect**. If BlueZ no longer knows the
  address or it changed, hold sync and **Scan Bluetooth** again.
- While idle, select **Forget** and confirm to remove one local preference,
  even if the adapter is offline. This leaves other controllers, BlueZ bonds
  and trust settings alone. Disconnect first if recovery is still running.

The state file is `$XDG_STATE_HOME/ns2pro-linux/bluetooth`, defaulting to
`~/.local/state/ns2pro-linux/bluetooth`. It contains private Bluetooth
addresses and a manual or automatic flag. The daemon writes it with mode
`0600` and never sends addresses over the controller interface. Keep it out
of logs and bug reports. If the daemon cannot locate or load preferences at
startup, it uses memory only. Replay-only processes skip this file.

One background thread writes preferences in order. While it writes, the
daemon can still process input, switch to USB and answer snapshot requests.
The queue holds at most two additional snapshots. When full, it replaces the
oldest automatic save with the newer decision. Shutdown drains the queue.

**Disconnect** stops input immediately. **Forget** keeps the controller
visible until the write succeeds. Both commands wait for their own result.
While either save is pending, the daemon reports Busy for conflicting actions
such as reconnecting or forgetting another controller.

If a write fails, the last valid file stays intact. The daemon keeps the
selection in memory and retries once the next Bluetooth session delivers
valid input and gamepad output. **Disconnect** still stops recovery in memory
and reports a save error if the change cannot be persisted. **Forget** reports
an error and keeps the entry until removal succeeds. After fixing storage,
reconnect and disconnect again to save manual mode, or retry **Forget**.
Until a write succeeds, a restart restores the previous file.

### Test logind replacement

To exercise logind replacement without suspending the machine, run the daemon
test with both bus addresses pointing at the same private bus.

```sh
dbus-run-session -- sh -ec '
  export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
  cargo test --locked -p ns2pro-daemon --bin ns2pro-daemon -- --ignored
'
```

### Connection and hardware checks

The daemon allows 10 seconds for a new connection and 5 seconds per setup
step. BlueZ handles scanning and device selection. For a disconnected,
unpaired controller with a matching manufacturer advertisement, the daemon
opens a Linux LE ATT socket on the selected adapter. It negotiates an MTU
large enough for a complete report, discovers primary services and reads
characteristic declarations within the Nintendo service. Before enabling
notifications it verifies the configuration descriptor after the input value.
Closing the last socket reference releases the connection.

This path avoids the optional secondary service query implicated in
[upstream BlueZ timeout reports](https://www.spinics.net/lists/linux-bluetooth/msg127006.html).
The exact cause of the timeout on Debian 13 remains unconfirmed. For paired
or already connected controllers the daemon continues to use BlueZ GATT.
It respects blocked devices and does not pair, change trust, claim an entire
adapter or change Bluetooth configuration. A BlueZ disconnect has a separate
four-second limit after controls have been cleared.

Both paths look up the service and characteristics by [GATT UUID](https://github.com/ndeadly/switch2_controller_research/blob/master/bluetooth_interface.md#gatt-attributes).
It prefers the Pro input characteristic (report `0x09`) and uses the common
one (`0x05`) if Pro notifications are unavailable during discovery.
After [subscribing](https://docs.rs/bluer/0.17.4/bluer/gatt/remote/struct.Characteristic.html#method.notify),
it writes command `0x0c` with subcommands `0x02`, `0x04` and feature
mask `0x2f` without response. This minimal sequence is based on the
[Switch2BTLink implementation](https://github.com/KumuIi/Switch2BTLink/blob/main/switch2pro_core.py).

The first valid report alone could be cached. A second valid report plus a
working gamepad output establishes readiness. A malformed notification,
link loss or two seconds without input ends the session. The daemon clears
controls and power, releases its notification subscription and disconnects
only links it initiated. Diagnostics identify the failing step and a short
reason in the journal. They omit device addresses, packets and pairing data.

Verify these assumptions with an official controller on Debian 13 amd64.

- Check whether stock BlueZ resolves services in sync mode without explicit
  pairing and permits notification and command access as a desktop user.
- Confirm the UUIDs, flags, feature mask and write order. Check that the
  negotiated MTU delivers complete 63-byte values without a USB report ID.
  Verify continuous input at rest and whether the Pro characteristic streams
  when both characteristics are present.
- Compare buttons, both sticks and available charging and battery data with
  USB. Check for a single gamepad with native input or the uinput fallback.
- Try controller sleep, adapter removal and return, host suspend and resume,
  and a daemon restart. Check wake steps and address stability. Cancel during
  backoff and restart again to verify manual mode. Check for stuck controls,
  leftover subscriptions and duplicate input after each recovery.

## Try it with busctl

In another terminal in the same desktop session, define a shell helper for
the [controller interface](../ns2pro-dbus). Each call is a separate client.

```sh
controller_call() {
  busctl --user call io.github.Ilchampo.NS2Pro1 /io/github/Ilchampo/NS2Pro1 \
    io.github.Ilchampo.NS2Pro1.Controller "$@"
}
controller_call StartSimulation u 0
controller_call GetSnapshot
```

For live USB, use `controller_call GetSnapshot` to find the current device
handle. Use `controller_call Disconnect` to stop or cancel, then
`controller_call Connect t "$id"` with that handle to retry.

For Bluetooth discovery, run `controller_call StartDiscovery`, then
`controller_call GetSnapshot`. During the scan use `controller_call Connect t "$id"`
with a Bluetooth result handle to select it, or `controller_call StopDiscovery`
to cancel. After selection run `controller_call Connect t "$id"` again to start
input. Use `controller_call Disconnect` to stop or cancel. For a saved device
use `controller_call Reconnect t "$id"` or `controller_call Forget t "$id"`.
Read a new snapshot for handles after each daemon restart. Check
`controller_call GetBluetoothIssue` for adapter or connection diagnostics.
Use `controller_call GetUsbIssue` for the most recent USB failure.

Start simulation only when idle. Use `0` for USB or `1` for Bluetooth LE. Run `controller_call StopSimulation`
during playback to cancel it. To see all the signals, start
`busctl --user monitor io.github.Ilchampo.NS2Pro1` before replay.

The service presents each verified [CLI replay](../ns2pro-replay) step for
250 ms. The rejected packet repeats the previous input. Disconnect and timeout
clear controls and battery while the source remains replay. After the final
disconnect or cancellation the service returns to idle live state.

Publishing uses a bounded queue of 32 snapshots. If delivery stalls, the
oldest queued snapshot is evicted so playback can continue. On a revision
gap, discard stale state and subscribe again as described in the interface
guide. SIGTERM and SIGINT stop playback and allow up to two seconds to send
pending state. Always clear the display on service loss.

## Switching between Bluetooth and USB

The daemon manages one controller at a time. While Bluetooth is scanning,
connecting, retrying or streaming, a newly detected USB interface gets a
separate input probe. A charger produces no USB data interface. External
power readings, invalid packets and failed initialization leave the wireless
session alone. Use the active transport shown above the battery reading to
see which connection is supplying input.

The first valid USB report retires the wireless session and cancels pending
scans and retries. The daemon publishes neutral controls and clears power
before publishing the USB report. If USB input then disappears, the daemon
tries the previous Bluetooth connection with a fresh session. Explicit
**Disconnect** cancels the handoff and suppresses automatic return. If only a
scan was running there is no selected connection to resume.

When both sources use the virtual gamepad, the same event device stays
open through the switch. The daemon centers the axes and releases held keys.
A button or D-pad direction held across the switch must be released before
it can trigger a new action. The GTK tester continues to show physical input.
Native gamepads remain under kernel control. The daemon never grabs or hides
another device and never uses its own virtual gamepad as an input source.

### Verify the handoff

In an isolated VM, start the daemon and GTK window as a regular user with
access to uinput. Supply Bluetooth notifications from a private BlueZ mock
and USB reports from a synthetic hidraw interface. Keep an independent
evdev client open on the virtual pad throughout the following steps.

1. Connect over Bluetooth, hold A and attach USB while reporting A down on
   both transports. Check that GTK switches to USB and evdev sees one
   release with no second press. Confirm one gamepad is present.
2. Release A, hold B over USB and remove the USB interface while the
   Bluetooth mock reports B down. Check for a single release, neutral key
   state and Bluetooth in GTK. Send a release followed by a fresh press.
3. Repeat both directions on the same event descriptor. Disconnect and
   check that the virtual gamepad disappears.

Repeat on an official controller with a data cable and a charge-only cable.
Check independent native input and Steam separately on the physical system.

## Linux gamepad mapping

The output slot prefers native gamepad input. A live backend must confirm
that the selected controller is connected and lacks usable native input
before the daemon creates a [uinput](https://docs.kernel.org/input/uinput.html)
fallback. An unknown result, native takeover or disconnection releases the
slot. USB access failures stop the attempt to avoid duplicate input.

The GTK tester keeps the physical Nintendo labels. The virtual gamepad
uses [Linux button positions](https://docs.kernel.org/input/gamepad.html).
Each changed control produces one event. Simultaneous changes share a
`SYN_REPORT`. Repeated reports and battery changes produce no events.

| Nintendo control | Linux output |
| --- | --- |
| A, B, X, Y | `BTN_EAST`, `BTN_SOUTH`, `BTN_NORTH`, `BTN_WEST` |
| D-pad | `ABS_HAT0X`, `ABS_HAT0Y` from −1 to 1, left and up negative, diagonals use both axes |
| Left and right sticks | `ABS_X`, `ABS_Y` and `ABS_RX`, `ABS_RY`, centered at 0, advertised range ±2048, up negative |
| Stick clicks | `BTN_THUMBL`, `BTN_THUMBR` |
| L, R | `BTN_TL`, `BTN_TR` |
| ZL, ZR | Digital `BTN_TL2`, `BTN_TR2` |
| −, +, Home | `BTN_SELECT`, `BTN_START`, `BTN_MODE` |
| Capture, C, GL, GR | `BTN_TRIGGER_HAPPY1` through `BTN_TRIGGER_HAPPY4` in order. Games may need manual bindings. |

## Virtual gamepad test in an isolated VM

Use a disposable Debian 13 amd64 VM without input forwarding to the host.
The development flag allows **any client on the daemon's session bus** to
trigger scripted game input. Leave it out of the systemd unit. In the guest,
load the `uinput` module if needed and give only the test user read/write
access to `/dev/uinput`. Run the daemon as that user. If access is denied,
check the device permissions or restart without the flag for ordinary replay.

1. Install `evtest` in the guest. In a separate guest terminal with permission
   to read the test device, start this observer before each run.

   ```sh
   while :; do
     for node in /sys/class/input/event*; do
       [ "$(cat "$node/device/name" 2>/dev/null)" = "NS2Pro Virtual Gamepad" ] || continue
       evtest "/dev/input/${node##*/}"
     done
     sleep 0.02
   done
   ```

2. Start the ordinary daemon and use the `controller_call` helper above for
   each transport. The observer should remain silent. Stop the daemon.
3. Run `cargo run --locked -p ns2pro-daemon -- --replay-uinput` and repeat.
   Each replay should create one device. Expect five frames in order — A
   down, left X at 1024, A up with X centered on disconnect, A down again,
   then A up on timeout. The slot stays neutral between scripted attempts
   and disappears at the end. `evtest` may report “No such device” on removal.
4. Repeat and cancel with `StopSimulation` or terminate the daemon while A
   is down. Check for neutral controls and device removal. An output failure
   stops replay, attempts a full reset and closes the device even if the reset
   fails. Unit tests simulate failed writes without requiring input access.

## Optional systemd user unit

The [Debian preview](../../packaging/README.md) installs a user unit that runs
`/usr/bin/ns2pro-daemon`. Opening the app requests activation on the session
bus. Skip the local installation below when using the package.

Stop the foreground process first. For a local development install with the
standard user paths, run the following from the repository root.

```sh
cargo build --release --locked -p ns2pro-daemon
install -Dm755 target/release/ns2pro-daemon "$HOME/.local/bin/ns2pro-daemon"
install -Dm644 systemd/ns2pro-daemon.service "$HOME/.config/systemd/user/ns2pro-daemon.service"
systemctl --user daemon-reload
systemctl --user enable --now ns2pro-daemon.service
systemctl --user status ns2pro-daemon.service
```

The unit starts with desktops that activate `graphical-session.target`.
Use `systemctl --user restart ns2pro-daemon.service` after updating the binary.
To stop it and disable autostart, run
`systemctl --user disable --now ns2pro-daemon.service`.

## Tests

`cargo test --locked -p ns2pro-daemon` runs a disposable session bus and real
daemon processes. It needs Debian's `dbus-daemon` package. It does not install
the unit or change the user's bus environment. Scripted USB tests use a
temporary sysfs tree, simulated transfer results and shared report fixtures.
They require no controller, input access or root privileges.
