<h1 align="center">
  <img src="docs/images/ns2pro-linux.webp" alt="NS2Pro Linux" width="100%">
</h1>

<p align="center">
  <strong>Bring your Nintendo Switch 2 Pro Controller to Debian.</strong><br>
  Switch between USB-C and Bluetooth, check your battery and test every button.
</p>

<p align="center">
  <a href="packaging/README.md#install-and-try-the-demo"><img src="docs/images/install.svg" alt="Install on Debian" width="148"></a>&nbsp;
  <a href="#try-the-demo"><img src="docs/images/demo.svg" alt="Try the demo" width="128"></a>
</p>

<p align="center">
  Debian 13 amd64 · <a href="#connect-a-controller">Setup</a> ·
  <a href="#troubleshooting">Help</a> · <a href="#build-and-test-on-debian-13">Build</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/input-tester-dark.png">
    <img src="docs/images/input-tester.png" width="610" alt="Input tester during a simulated Bluetooth session. A is held, the left stick points right and the battery reads 5/9.">
  </picture>
</p>

## Try the demo

**No controller handy?** Replay a short session over simulated USB or Bluetooth.
You don’t need a Bluetooth adapter, and the demo sends no input to games.

1. [Install the Debian package](packaging/README.md#install-and-try-the-demo).
   Look for **debian-13-amd64-preview** in a successful [build on main](https://github.com/Ilchampo/ns2pro-linux/actions/workflows/ci.yml?query=branch%3Amain).
2. Open **NS2Pro Linux** and choose **USB replay** or **Bluetooth replay** under **Demo**.
3. Look for **SIMULATED** when the [input tester](#test-your-controls) opens.
   Watch **A** light up, the left stick move right to **X 1024** and the
   battery drop from **6/9** to **5/9**.

When the controller disconnects mid-press, the stick centers, A releases and
the battery reading clears. Choose **Stop replay** on either tab to return
to live input. If a demo is unavailable, check the hint beside **Demo**.

## Connect a controller

![A braided USB-C data cable and the Bluetooth symbol](docs/images/usb-bluetooth.webp)

Open **Connections** as your regular desktop user and stop any replay.
NS2Pro manages **one controller at a time**. Once connected, you can close
the window and let the background service keep your session running.

### USB

Plug in a **USB-C data cable**. The service looks for your controller at
startup and when you plug it in. **Detected** means it found the controller.
**Ready** means it received valid input and found a gamepad output.
To retry without unplugging, choose **Disconnect**, then **Connect**.

### Bluetooth LE

1. Disconnect USB and turn on your Bluetooth LE adapter. Debian’s `bluez`
   service must be running.
2. Hold the sync button until the controller lights flash. Choose **Scan Bluetooth**,
   pick your controller and press **Select** within 30 seconds.
3. Choose **Connect**. Once you see **Connected**, the app remembers the
   controller and marks it **Saved**.

### Switch between Bluetooth and USB

**Want to charge and stay wireless?** Use a charge-only cable. With a data
cable, NS2Pro [switches to USB](crates/ns2pro-daemon/README.md#switching-between-bluetooth-and-usb)
after the first valid input report. Unplug it and the service tries to
restore the previous Bluetooth connection.

<details>
<summary><strong>Reconnect or forget a saved controller</strong></summary>

Wake your controller if the app shows **Reconnecting**. **Disconnect** cancels
automatic retries, including the return to Bluetooth after unplugging USB.
That choice survives a service restart. Choose **Reconnect** to resume.

If the controller’s address changes, hold sync and scan again. **Stop scan**
clears the results. **Forget…** asks for confirmation and removes the saved
preference from NS2Pro. BlueZ keeps its pairings.

</details>

<details>
<summary><strong>Find your connection options</strong></summary>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/connections-dark.png">
    <img src="docs/images/connections.png" width="610" alt="Connections with USB and Bluetooth unavailable. Each row suggests a next step. Both demos are available.">
  </picture>
</p>

**Scan Bluetooth** becomes available when the service can use a Bluetooth
adapter. Both replay buttons work even when USB and Bluetooth are unavailable.

</details>

## Test your controls

![Switch 2 Pro Controller with C at the bottom center of the front panel. In the rear view, GR is on the left and GL is on the right.](docs/images/controls.webp)

**Did that tap register?** Open **Input tester** and press a button.
**Last press** keeps the button name visible after you let go.

- **Move either stick.** The center is **X 0, Y 0**. Moving right increases X
  and moving up increases Y. Press the sticks to light up **L click** or **R click**.
- **Hold a diagonal.** Two D-pad arrows light up together.
- **Tap a button.** Its label lights up when the controller reports the press.
  Try **C** at the bottom center of the front panel. On the back, press **GL**
  with your left hand and **GR** with your right.
  [Nintendo’s diagram](https://en-americas-support.nintendo.com/app/answers/detail/a_id/68527) shows the full layout.

### Check the battery

The meter shows the controller’s own scale when it reports a valid level.
Power and charging are separate, so a full controller can show **External power**
and **Not charging** together. You can also [follow the battery in a terminal](crates/ns2pro-dbus/README.md#power-monitor).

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
