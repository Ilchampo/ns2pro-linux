<h1 align="center">
  <img src="packaging/io.github.Ilchampo.NS2Pro.svg" alt="" width="56" align="absmiddle">
  NS2Pro Linux
</h1>

<p align="center">
  Your <strong>Nintendo Switch 2 Pro Controller</strong> on Linux.<br>
  Connect over USB or Bluetooth, check the battery level and test every button and stick.
</p>

<p align="center">
  <a href="packaging/README.md#install-and-try-the-demo"><strong>Install preview</strong></a> ·
  <a href="#try-the-demo">Try the demo</a> ·
  <a href="#troubleshooting">Get help</a> ·
  <a href="#build-and-test-on-debian-13">Build</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/input-tester-dark.png">
    <img src="docs/images/input-tester.png" width="660" alt="Input tester during a simulated Bluetooth session. A is held, the left stick points right and the battery reads 5/9.">
  </picture>
  <br>
  <strong>Debian 13 (amd64) preview</strong> · Simulated input shown. Physical controller testing is pending.
</p>

## Try the demo

Both demos run without a controller, Bluetooth adapter or Rust toolchain.

1. [Download, verify and install the preview](packaging/README.md#install-and-try-the-demo).
   Look for **debian-13-amd64-preview** in a successful GitHub Actions run on `main`.
2. Open **NS2Pro Linux** from the applications menu.
3. Choose **USB replay** or **Bluetooth replay** under **Demo**. The app
   opens **Input tester** and marks the connection **SIMULATED**.

Watch **A** light up, the left stick move right to **X 1024** and the battery
drop from **6/9** to **5/9**. When the simulated controller disconnects, the
stick centers, A releases and the battery reading clears.

The packaged demo sends no input to games. **Stop replay** stays within reach
on either tab and returns you to live mode. If a replay button is disabled,
the hint beside **Demo** explains what to do first.

## Connect a controller

**Experimental.** USB and Bluetooth input, battery accuracy and gameplay
still need testing with the official controller.

The app handles **one controller at a time**. Stop any replay and open
**Connections**. Run the app as your regular desktop user. You can close the
window and reopen it while the background service keeps running.

<details>
<summary>See the Connections screen with no controller attached</summary>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/connections-dark.png">
    <img src="docs/images/connections.png" width="620" alt="Connections with no USB controller or Bluetooth service available. Each row suggests a next step. Both demos are available.">
  </picture>
</p>

**Scan Bluetooth** becomes available when the service can use a Bluetooth
adapter. The two replay buttons work even when both live connections are
unavailable.

</details>

### USB

Connect the controller with a **USB-C data cable**. The service tries to
connect automatically at startup or when you plug it in. **Detected** means
the service found the controller. **Ready** means it also received valid
input and found a gamepad output. Choose **Disconnect**, then **Connect**
to retry without unplugging.

### Bluetooth LE

1. Disconnect USB and turn on a Bluetooth LE adapter. Debian’s `bluez`
   service must be running.
2. Hold the controller’s sync button until the lights flash. Choose
   **Scan Bluetooth**, pick the controller and press **Select** within 30 seconds.
   **Stop scan** clears the results.
3. Choose **Connect** and wait for **Connected**. After the first successful
   connection, the controller appears as **Saved**.

If you see **Reconnecting**, wake the controller. **Disconnect** cancels
automatic retries, even across service restarts. Choose **Reconnect** to
resume, or scan again if the controller’s address changed. **Forget…** asks
for confirmation and removes the app’s saved preference. BlueZ pairings stay
in place.

### Switch between Bluetooth and USB

A charge-only cable leaves Bluetooth active. With a
data cable, the service [switches to USB](crates/ns2pro-daemon/README.md#switching-between-bluetooth-and-usb)
after the first valid input report. Unplugging prompts it to try the previous
wireless connection again. **Disconnect** cancels that return.

## Read the input tester

| Indicator | What to look for |
| --- | --- |
| Buttons | The layout follows the physical Nintendo labels. **Last press** catches short taps. **L click** and **R click** are stick presses. |
| D-pad | Two arrows light up for a diagonal. |
| Sticks | The center is X 0, Y 0. Positive X points right and positive Y points up. |
| Battery | The meter appears only when the controller reports a valid level. The number uses the controller’s own scale. A full battery can show **External power** and **Not charging** together. |

For a read-only view in the terminal, see the [power monitor](crates/ns2pro-dbus/README.md#power-monitor).

<details>
<summary>Keyboard shortcuts</summary>

| Shortcut | Action |
| --- | --- |
| <kbd>Alt</kbd> + <kbd>I</kbd> / <kbd>Alt</kbd> + <kbd>N</kbd> | Open Input tester / Connections |
| <kbd>Alt</kbd> + <kbd>U</kbd> / <kbd>Alt</kbd> + <kbd>B</kbd> | Start USB replay / Bluetooth replay |
| <kbd>Alt</kbd> + <kbd>T</kbd> | Stop the replay |
| <kbd>Alt</kbd> + <kbd>S</kbd> | Start or stop a Bluetooth scan |
| <kbd>Tab</kbd> / <kbd>Shift</kbd> + <kbd>Tab</kbd> | Move forward / backward between controls |
| Arrow keys, then <kbd>Space</kbd> or <kbd>Enter</kbd> | Select a controller and activate a control |
| <kbd>Ctrl</kbd> + <kbd>Q</kbd> | Close the window and leave the service running |

Hold <kbd>Alt</kbd> to reveal shortcuts in the window.

</details>

## Troubleshooting

- **USB stays on Detected.** Try another data cable, close competing controller
  apps and [check device access](udev/README.md#access-by-operation).
- **Bluetooth is unavailable.** Check that the adapter is on and run
  `systemctl status bluetooth.service`. See the [Bluetooth guide](crates/ns2pro-daemon/README.md#live-bluetooth-le-preview).
- **The service is offline.** The window clears its readings and retries.
  Run `ns2pro-daemon --diagnostics` in the same desktop session and follow
  the [diagnostic guide](udev/README.md#collect-a-diagnostic-report). Review
  the report before sharing it. Keep raw logs and device addresses private.

[Upgrade or uninstall](packaging/README.md#upgrade-or-uninstall) ·
[USB setup](crates/ns2pro-daemon/README.md#live-usb-preview) ·
[Saved controllers](crates/ns2pro-daemon/README.md#reconnecting-and-forgetting) ·
[Optional virtual gamepad access](udev/README.md#optional-virtual-output)

## Build and test on Debian 13

To build a versioned `.deb`, follow the [package build instructions](packaging/README.md#build-from-a-clean-checkout).
To work on the Rust code, start with the development tools below.

<details>
<summary><strong>Install development tools, build and replay a session</strong></summary>

Run these commands as root on a clean Debian system, or prefix each with
`sudo` if your account has access.

```sh
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates git build-essential rustc cargo rustfmt rust-clippy dbus-daemon udev \
  pkg-config libdbus-1-dev libusb-1.0-0-dev libgtk-4-dev librsvg2-common adwaita-icon-theme fonts-cantarell xvfb xauth
```

The tests use private D-Bus sessions and a virtual display. They need no
controller, Bluetooth service or access to input devices. If Cargo cannot
find the linker, check that `build-essential` is installed and `cc --version` works.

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

The terminal replay checks both transports step by step, including a malformed
packet, a disconnect during a press, a timeout and reconnection. It prints a
trace and exits with a nonzero status on any mismatch. It sends no input to games.

### Run the desktop app from source

If the packaged daemon is already running, use it or stop it before starting
another instance. Run the following commands in separate terminals in the
same desktop session, starting with the [daemon](crates/ns2pro-daemon/README.md).

```sh
cargo run --locked -p ns2pro-daemon -- --replay-only
```

```sh
cargo run --locked -p ns2pro-ui
```

Omit `-- --replay-only` to enable live device access. See the optional
[systemd user unit](systemd/ns2pro-daemon.service) and the
[isolated VM gamepad test](crates/ns2pro-daemon/README.md#virtual-gamepad-test-in-an-isolated-vm).
For a diagnostic report from source, run
`cargo run --quiet --locked -p ns2pro-daemon -- --diagnostics`.

</details>

<details>
<summary><strong>Run the CI checks</strong></summary>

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

</details>

<details>
<summary><strong>Explore the Rust workspace</strong></summary>

| Crate | Responsibility |
| --- | --- |
| [`ns2pro-ui`](crates/ns2pro-ui) | GTK 4 connection manager and input tester |
| [`ns2pro-daemon`](crates/ns2pro-daemon) | USB and Bluetooth sessions, gamepad output and demo playback |
| [`ns2pro-dbus`](crates/ns2pro-dbus) | Session D-Bus API and asynchronous Rust client |
| [`ns2pro-replay`](crates/ns2pro-replay) | Scripted controller sessions for both transports |
| [`ns2pro-core`](crates/ns2pro-core) | Controller state and input reset on disconnect |
| [`ns2pro-protocol`](crates/ns2pro-protocol) | USB report and Bluetooth notification decoding |
| [`ns2pro-fixtures`](crates/ns2pro-fixtures) | Synthetic reports with independent expected values and errors |
| [`hid-descriptor`](crates/hid-descriptor) | HID descriptor parsing and validation |

Run `cargo test -p ns2pro-protocol --locked` to check the decoder against the
fixtures or `cargo test --locked -p ns2pro-daemon` to exercise the service
on a private bus.

</details>

## License

[GPL-3.0-or-later](LICENSE)
