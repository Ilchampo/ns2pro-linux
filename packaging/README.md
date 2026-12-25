# Debian 13 amd64 preview

**Physical controller validation is pending.** The desktop app and demo
are available for testing. USB and Bluetooth gameplay remain experimental.

## Install and try the demo

Download the **debian-13-amd64-preview** artifact from a successful
[main workflow run](https://github.com/Ilchampo/ns2pro-linux/actions/workflows/ci.yml?query=branch%3Amain).
Extract the ZIP into an empty directory and open a terminal there. Check
that the source revision matches the full commit of that run. The SHA-256
file checks the package bytes for corruption. Obtain both from a trusted run.

```sh
sha256sum -c *.deb.sha256
dpkg-deb --field ./*.deb Version X-Source-Revision Depends
sudo apt install ./*.deb
```

Stop if verification fails. APT installs the declared dependencies. No
compiler, Rust installation or checkout is needed on the destination.
Use a local desktop account. If you installed a development copy in
`~/.config/systemd/user/`, disable it and move that unit aside first, as
it overrides the packaged unit. After installation, sign out and back in
or run `systemctl --user daemon-reload` as the desktop user.

Open **NS2Pro Linux** in the applications menu. The window asks the session
bus to start `ns2pro-daemon.service` on demand. No login autostart is needed.
Without a controller, select **USB replay** or **Bluetooth replay** under
**Demo**. Look for **SIMULATED** and open **Input tester** to see the
buttons and sticks. The demo creates no virtual device. **Stop replay**
returns to live mode. Closing the window leaves the daemon running.

Run `ns2pro-daemon --diagnostics` in the same session to check the package,
kernel, BlueZ and transport status. The installed source revision is in
`/usr/share/doc/ns2pro-linux/BUILD-INFO`.

## Connect and check input

Use the official Switch 2 Pro Controller. Stop any replay first. This
preview targets one active pad per desktop session on Debian 13 amd64.
Ubuntu, Linux Mint and other architectures have not been validated.

- **USB** — connect a USB-C data cable. Wait for **Connected** and
  **USB**. A charge-only cable supplies no USB input. If the pad is
  detected but idle, try **Connect**.
- **Bluetooth** — unplug USB. Enable a Bluetooth LE adapter and hold sync
  until the lights flash. Choose **Scan Bluetooth**, select the controller
  within 30 seconds and press **Select**, then **Connect**. Wake a saved
  controller and use **Reconnect**. **Disconnect** cancels automatic
  retries. **Forget** clears the app's saved entry. BlueZ bonds are separate.
- **Check input** — open **Input tester**, tap A, move both sticks and
  release them. Verify that controls return to neutral. Test a game with
  Steam closed first. For duplicate actions, check other input software
  and compare with Steam running. Record the Steam Input setting.
- **Power** — the app reports the controller's native level when available.
  **External power** and **On battery** describe the power source. Charging
  is separate. A powered controller can show **Not charging**. Missing
  fields are unknown. Disconnect clears readings. The level scale and
  precision await hardware validation. Never convert the fraction to a
  percentage without evidence.

## Troubleshooting

Run `ns2pro-daemon --diagnostics` as your desktop user. Check for
`source=Live`, a connected active transport and any USB or Bluetooth issue.
A replay only drives the UI. If the service is unavailable, check
`systemctl --user status ns2pro-daemon.service` and restart it with
`systemctl --user restart ns2pro-daemon.service`. A restart interrupts input.

For USB, retry with a known data cable and reconnect after rule changes.
For Bluetooth, check adapter power and `systemctl status bluetooth.service`.
Wake the pad, reconnect or scan again. For permission or output failures,
see [runtime and access](#runtime-and-access). If the tester works but the
game does not, check gamepad detection in an independent client and try
reopening the game. Report the package version, kernel, BlueZ, active
transport, client and first failed step. Exclude addresses, serials,
pairing information and raw logs.

## Upgrade or uninstall

Close the window before upgrading. In the directory containing the newer
verified package, run the following commands. APT replaces the files on
disk. Restart the running user service to pick up the new binary.

```sh
sudo apt install ./*.deb
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
```

Open **NS2Pro Linux** again. A service that was stopped starts on demand.
If multiple users run the app, each should close their window and restart
their service or sign out and back in.

To uninstall, close the window and stop the daemon in each active session.
Run the user commands without sudo. Use `sudo apt purge ns2pro-linux`
instead of the remove command if you want to purge package configuration.

```sh
systemctl --user stop ns2pro-daemon.service
sudo apt remove ns2pro-linux
systemctl --user daemon-reload
```

The preview has no package configuration files. Both operations remove
the binaries, launcher, icon, D-Bus activation file, user unit, controller
rule and packaged documentation. Neither deletes user preferences in
`$XDG_STATE_HOME/ns2pro-linux/bluetooth` (normally
`~/.local/state/ns2pro-linux/bluetooth`). These contain private controller
addresses. Use **Forget** before uninstalling if you want to clear a saved
controller. BlueZ pairings are separate.

Local development units, manually installed rules under `/etc/udev/rules.d/`
and optional group grants also remain. Follow the [access guide](https://github.com/Ilchampo/ns2pro-linux/blob/main/udev/README.md)
to undo manual grants. To reinstall, repeat the installation steps above.

## Runtime and access

This package targets Debian 13 amd64 with a systemd user session. It uses
GTK 4, libusb, D-Bus and the libraries listed by `dpkg-deb` above. BlueZ,
udev, dbus-user-session, systemd, the Adwaita icon theme and the SVG loader
are explicit dependencies. Demo playback needs neither a Bluetooth adapter
nor a running BlueZ service.

The package installs the model-specific controller rule. Reconnect the
controller after installation. No user is added to a group. Native input
needs no virtual output access. If fallback is required, read the
[access guide](https://github.com/Ilchampo/ns2pro-linux/blob/main/udev/README.md)
before granting input injection. The optional rule is an inactive example
in `/usr/share/doc/ns2pro-linux/examples/`. Use that path in place of the
repository copy. Never run the desktop app or daemon as root.

## Build from a clean checkout

On a Debian 13 amd64 build system, install the build dependencies, then run
the builder as your ordinary user. The first build downloads locked crates.

```sh
sudo apt update
sudo apt install --no-install-recommends ca-certificates git build-essential \
  cargo rustc pkg-config libdbus-1-dev libgtk-4-dev libusb-1.0-0-dev \
  desktop-file-utils udev
git clone https://github.com/Ilchampo/ns2pro-linux.git
cd ns2pro-linux
./packaging/build-deb
```

The script packages a Git archive of HEAD, builds both release binaries
with `Cargo.lock`, checks the desktop entry and rules, and uses
`dpkg-shlibdeps` to determine library requirements. The preview version in
`packaging/debian/changelog` is followed by the commit timestamp in seconds.
Find the versioned package and matching checksum in `target/preview/`.
Use the matching pair from the intended revision if that directory contains
multiple builds. The install commands above assume a single pair.
