# NS2Pro Linux

NS2Pro Linux is a Rust project for the Nintendo Switch 2 Pro Controller on
**Debian 13 (trixie) amd64**. The goal is a background service and desktop app
for USB and Bluetooth gameplay, connection management, battery status and live
input testing.

## Debian 13 amd64 preview

[Download, verify and install the preview](packaging/README.md) or build a
versioned `.deb` with `./packaging/build-deb` from a clean checkout.
Open **NS2Pro Linux** from the desktop and choose a replay under **Demo**.
No controller or build tools are required to run the packaged demo.
Physical controller validation is pending.

## What works today

- [`ns2pro-ui`](crates/ns2pro-ui) is a GTK 4 connection manager and input
  tester. It shows connection and power readings, physical buttons, D-pad
  directions and both sticks. You can run either simulation from either tab.
- [`ns2pro-daemon`](crates/ns2pro-daemon) detects the official Switch 2 Pro
  over [USB](crates/ns2pro-daemon#live-usb-preview) and supports
  [live Bluetooth LE input](crates/ns2pro-daemon#live-bluetooth-le-preview).
  It runs USB and Bluetooth simulations on the session bus. Replay sends no game input
  by default. Developers can [test a virtual gamepad in a VM](crates/ns2pro-daemon#virtual-gamepad-test-in-an-isolated-vm).
  A [systemd user unit](systemd/ns2pro-daemon.service) is available.
- [`ns2pro-dbus`](crates/ns2pro-dbus) defines the session D-Bus API and
  async Rust client. Its tests run a temporary service on a private bus.
- [`ns2pro-replay`](crates/ns2pro-replay) runs a complete simulated controller
  session over both USB and Bluetooth LE from the command line.
- [`ns2pro-protocol`](crates/ns2pro-protocol) decodes USB reports and Bluetooth
  LE notifications into button, D-pad, stick and battery readings. Its tests
  use synthetic inputs for both the common and Pro Controller layouts.
- [`ns2pro-core`](crates/ns2pro-core) tracks one USB or Bluetooth session
  from decoded input. It models buttons, the D-pad, sticks and battery state.
  Losing a connection releases held controls, clears power readings and
  prevents delayed events from changing a new session.
- [`ns2pro-fixtures`](crates/ns2pro-fixtures) provides synthetic USB reports
  and Bluetooth notifications paired with expected controller states or
  errors for hardware-free testing.
- [`hid-descriptor`](crates/hid-descriptor) parses short and long HID report
  descriptor items, interprets global and local state, and reports malformed input.

Live USB and Bluetooth input are previews tested with scripted I/O.
Physical controller validation is pending. The daemon remembers successful
Bluetooth connections and [retries after interruptions](crates/ns2pro-daemon#reconnecting-and-forgetting).
Run `cargo test -p ns2pro-protocol --locked` to check the decoder against
the fixtures without hardware.

## Build and test on Debian 13

### Install development tools

Run these commands as root on a clean Debian system, or prefix each with
`sudo` if your account has access.

```sh
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates git build-essential rustc cargo rustfmt rust-clippy dbus-daemon udev \
  pkg-config libdbus-1-dev libusb-1.0-0-dev libgtk-4-dev librsvg2-common adwaita-icon-theme fonts-cantarell xvfb xauth
```

`dbus-daemon` supplies private buses for the client and daemon tests.
The tests start and stop their own buses without using the desktop session.
`build-essential` provides the C toolchain Rust uses to link the test binaries.
If Cargo cannot find the linker, check that `cc --version` works.

These are development dependencies. The [preview package](packaging/README.md)
declares its own runtime dependencies.
The tests run without a controller, Bluetooth service or access to input devices.
`xvfb` and `xauth` provide the isolated display for the GTK test.

### Check a fresh checkout

Run the following as a regular user. The first build needs network access to
download the dependencies pinned in [Cargo.lock](Cargo.lock).

```sh
git clone https://github.com/Ilchampo/ns2pro-linux.git
cd ns2pro-linux
cargo build --workspace --locked
```

### Replay a controller session

From the repository root, run this as your regular user.

```sh
cargo run --locked -p ns2pro-replay
```

For each transport, the replay feeds synthetic packets through the decoder
and controller model. Watch A stay down as the left stick moves right and the
battery drops from 6/9 to 5/9. A malformed packet is rejected. Disconnecting
then releases A, centers the stick and clears the battery reading. The replay
reconnects, simulates a timeout during another press, and reconnects once more
before the final disconnect.

The command checks the full controller state after every step and exits with
a nonzero status on a mismatch. It prints a trace to the terminal, needs no
USB device, Bluetooth service or `/dev/uinput`, and sends no input to games.

### Device access and diagnostics

Use the [Debian 13 access guide](udev) for the controller rule, optional
virtual gamepad access and recovery steps. Keep the daemon and UI unprivileged.
Run `ns2pro-daemon --diagnostics` in the affected desktop session for a
redacted report. From a checkout use
`cargo run --quiet --locked -p ns2pro-daemon -- --diagnostics`.

### Run the per-user daemon

Run `cargo run --locked -p ns2pro-daemon` in a desktop terminal to watch for
USB controllers and check Bluetooth availability. Add `-- --replay-only` for simulation without hardware access.
In a second terminal, use the [daemon instructions](crates/ns2pro-daemon)
to start replay, inspect snapshots or install the optional user unit.

To test the full lifecycle without installing a service or using your
desktop bus, run `cargo test --locked -p ns2pro-daemon`.

### Open the GTK connection manager

With the daemon running, open another terminal in the same desktop session.

```sh
cargo run --locked -p ns2pro-ui
```

Choose **USB replay** or **Bluetooth replay** to watch the simulated connection,
battery change, disconnect and reconnect. Closing the window leaves the daemon
running. If the service stops, the window clears its readings and retries
automatically.

The battery display keeps the controller's native units and shows the power
source separately from charging. A full controller can stay on external
power after charging stops. For a read-only terminal view and automated
single readings, see [watch-power](crates/ns2pro-dbus#power-monitor).

For live USB, use a USB-C data cable. The daemon tries to connect on
startup or attachment. **Detected** means it found the controller.
**Ready** requires valid input and a working output path. Use **Disconnect**
to end the daemon session and **Connect** to retry with the cable attached.
Disconnect before starting a simulation.

For live Bluetooth, use Debian’s `bluez` service and a powered Bluetooth
LE adapter. Hold the controller’s sync button until its lights flash, choose
**Scan Bluetooth**, pick a result and press **Select** within 30 seconds.
**Stop scan** cancels and clears results. **Select** ends the scan and keeps
the choice in memory. Press **Connect** to start input. **Connected** means
the daemon received a stream of valid reports and selected a gamepad output.
After the first successful connection, the controller appears as **Saved**.
Wake it if the status shows **Reconnecting**. **Disconnect** cancels pending
attempts and prevents automatic reconnects across daemon restarts.
Choose **Reconnect** to resume or hold sync and scan again if the address
changed. **Forget** removes only this app’s preference for the selected controller.

If you plug in a data cable while playing wirelessly, the daemon
[switches to USB](crates/ns2pro-daemon#switching-between-bluetooth-and-usb)
when it receives valid input. Charging alone leaves Bluetooth active.
Unplug the data cable to resume the previous Bluetooth session.

Use Tab and Shift+Tab to move between controls, arrows to select a controller,
and Space or Enter to activate a button. Hold Alt to show keyboard shortcuts.

### Test controller input

Open **Input tester** with Alt+I and start **USB replay** (Alt+U) or
**Bluetooth replay** (Alt+B). Watch A light up and the left stick move
right to X 1024. Disconnect returns the indicators to neutral. Try closing
and reopening the app during replay to see the current session again.
Alt+N returns to **Connections**.

The tester follows Nintendo's physical button layout. **L click** and
**R click** indicate stick presses. A diagonal lights two D-pad arrows.
Raw stick coordinates are centered at zero, with positive X to the right and
positive Y up. Highlights clear on release. **Last press** records even a
tap shorter than a screen refresh and clears on disconnect or service loss.

### Run the CI checks

[Rust CI](.github/workflows/ci.yml) runs these checks in a Debian 13 amd64
container on pull requests and pushes to `main`. Documentation tests run
separately because `--all-targets` skips them. Clippy warnings fail the check.
CI also runs the replay above as the unprivileged `nobody` user.
A separate job builds the preview, checks the checksum and source revision,
installs it in a fresh Debian container and drives both demos through the
desktop launcher. It checks removal, reinstalls and repeats both demos,
then checks purge. The artifact includes the package and a separate
`watch-power` monitor built from the same revision, with a checksum for each.
CI checks the monitor against the installed daemon after both demos. The
[desktop VM checks](packaging/TESTING.md) also cover a real user session,
service recovery, upgrades and saved preferences.
The [Linux Mint validation plan](packaging/MINT.md) is separate. Mint
support remains unverified.

```sh
cargo fmt --all -- --check
cargo test --workspace --all-targets --all-features --locked
cargo build --locked -p ns2pro-dbus --example watch-power
WATCH_POWER="$PWD/target/debug/examples/watch-power" \
  cargo test --locked -p ns2pro-dbus --test session -- --ignored
dbus-run-session -- sh -ec '
  export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
  cargo test --locked -p ns2pro-daemon --bin ns2pro-daemon -- --ignored
'
dbus-run-session -- xvfb-run -a env GTK_A11Y=none GSK_RENDERER=cairo G_DEBUG=fatal-warnings \
  cargo test --locked -p ns2pro-ui -- --ignored
cargo run --locked -p ns2pro-replay
cargo test --workspace --doc --all-features --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

The tested Debian 13 amd64 packages provided Rust 1.85.1,
Cargo 1.85.1, rustfmt 1.8.0, Clippy 0.1.85 and GCC 14.2.0.

## License

[GPL-3.0-or-later](LICENSE)
