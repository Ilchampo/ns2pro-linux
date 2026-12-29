# Debian 13 device access and diagnostics

Run the desktop app and daemon as the same **ordinary desktop user**.
The GTK window talks to the daemon over the session bus. It needs no device
permissions. Ordinary replay also works without devices, BlueZ or a system
bus. No setuid program, Linux capabilities or privileged daemon are required.

## Access by operation

| Operation | Daemon access | How to recover |
| --- | --- | --- |
| USB discovery | Read the hidraw class and its HID, interface and device attributes under `/sys`. | Use a USB data cable and check that the kernel exposes hidraw. A charger alone is insufficient. |
| USB input | Open the matching `/dev/hidrawN` read-only. Require USB `057e:2069` and HID interface 00, class/subclass/protocol `03/00/00`. | Install the controller rule, sign in locally and reconnect the cable. |
| USB initialization | If the device is silent, libusb needs read/write access to that controller’s `/dev/bus/usb/BBB/DDD` node. The daemon claims only the vendor interface with bulk input and output. | Check the USB device rule. If busy, close competing controller software. |
| Native gamepad check | Read the matching sysfs input attributes and open the controller’s `/dev/input/eventN` read-only for capability and state queries. | Check the active desktop seat and controller rule. If the check fails the daemon stops that attempt to prevent duplicate input. |
| Bluetooth LE | System bus access to `org.bluez` for object and property queries, adapter discovery, device connection, service resolution, characteristic notifications and command writes. | Install Debian’s `bluez` package, check `systemctl is-active bluetooth.service` and turn on the adapter. If access is denied, have the administrator check local system bus policy. |
| Sleep recovery | Subscribe to logind’s `PrepareForSleep` signal on the system bus when available. | Without logind the daemon relies on link loss and report timeouts. |
| Virtual gamepad | Read/write access to `/dev/uinput` only for fallback or development replay with `--replay-uinput`. | Prefer a working native gamepad. For fallback see the optional setup below. |
| Saved controllers | A private, writable [state directory](../crates/ns2pro-daemon#reconnecting-and-forgetting) owned by the desktop user. | Check the user’s state directory permissions if preferences disappear after restart. |

The daemon has no need for raw Bluetooth sockets, BlueZ keys, the system
Bluetooth database, or membership in the `input` group. Leave Debian’s
system bus policies and Bluetooth pairing settings unchanged.

## Controller rule

On Debian 13, logind applies the `uaccess` tag to the active local seat.
The stock joystick rule already covers classified gamepads.
[70-ns2pro.rules](70-ns2pro.rules) targets only the Pro Controller model.
It also covers matching native evdev nodes when joystick classification is
absent, excluding keyboards and mice. The HID interface and USB device are
matched in separate steps because [udev parent matches](https://manpages.debian.org/trixie/udev/udev.7.en.html)
on one line must refer to the same ancestor. IDs select a model and cannot
authenticate hardware.

The seat ACL can grant read/write access even when the daemon opens a node
read-only. USB configuration access is device-wide at the filesystem level.
Install the rule only on a system where the active user should have that
access. Remote and headless sessions may lack a seat ACL.

From the repository root, an administrator can install the controller rule
once. Inspect any existing local rule of the same name before replacing it.

```sh
sudo install -m 0644 udev/70-ns2pro.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
```

Replug the controller or reconnect Bluetooth. As the desktop user check
`loginctl show-session self -p Active -p Remote -p Seat`. Inspect the effective
ACL of the **specific** affected node locally with `getfacl` from the `acl`
package. Do not share this output. To undo a manual install, remove only
the file you installed, reload the rules and reconnect the controller.

## Partial USB joystick

On the tested Debian 13 kernel, `hid-generic` exposes a USB joystick with
axis mask `2b` (X, Y, RX and RZ). SDL 2.32.4 mapped neither the D-pad nor
the right stick. The daemon already rejects that mapping for gameplay.
[71-ns2pro-joystick.rules](71-ns2pro-joystick.rules) removes the joystick
classification from just those USB event and js nodes for `057e:2069`.
An explicit legacy class keeps [SDL 2](https://github.com/libsdl-org/SDL/blob/release-2.32.4/src/core/linux/SDL_udev.c#L421-L435)
from guessing the same incomplete mapping. Access tags, raw device nodes,
Bluetooth and full native mappings remain unchanged.

The package installs this rule for all users. It applies even when the
daemon is stopped. **Games using udev need the daemon and working virtual
output on this mapping.** Clients that bypass udev may still see both
devices. For a manual install, copy this rule alongside the controller
rule above and reload the rules before replugging.

To keep the generic mapping instead, an administrator can mask the
packaged rule with a symlink to `/dev/null` at
`/etc/udev/rules.d/71-ns2pro-joystick.rules` if that path is unused.
Remove only that symlink to restore the packaged behavior. After either
change reload the rules, reconnect the pad and restart the game.

## Optional virtual output

**Grant this only to a trusted account.** Linux [uinput](https://docs.kernel.org/input/uinput.html)
also permits creating keyboards and other input devices. Any process running
as a group member can inject input, even outside the active desktop session.
The daemon creates a gamepad, but the kernel permission cannot enforce this
restriction. Skip this grant for native gamepads and ordinary replay.

The [optional rule](optional/71-ns2pro-uinput.rules) is separate so an
administrator can explicitly approve fallback. It sets mode `0660` on the
single misc device `uinput`. It gives no access to other devices. From the
repository root, replace `DESKTOP_USER` with the approved login. Create the
dedicated group only if absent and check its existing members before use.

```sh
sudo groupadd --system ns2pro-uinput
sudo usermod -aG ns2pro-uinput DESKTOP_USER
sudo install -m 0644 udev/optional/71-ns2pro-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo modprobe uinput
sudo udevadm trigger --action=change /sys/class/misc/uinput
```

Sign out fully and sign back in to refresh the user service’s group list.
If the module is missing after reboot, the administrator can load it again
or enable it at boot via `modules-load.d`. Verify access using the diagnostic
command below. Never grant world access to input devices.

To revoke the grant, stop the daemon, remove the account from this group
with `sudo gpasswd -d DESKTOP_USER ns2pro-uinput` and end its sessions.
If no longer needed, remove the manually installed optional rule, reload
the rules and reboot to recreate the node with the distribution defaults.
Removing a group does not revoke open descriptors in existing processes.

## Collect a diagnostic report

1. Reproduce the problem. Leave the window and daemon in that state. Avoid
   starting another connection, as it clears the previous error.
2. In the same desktop session run the installed command below. For a source
   build use `cargo run --quiet --locked -p ns2pro-daemon -- --diagnostics`.
   This runs a separate read-only probe. It does not start a controller
   session, open input devices, scan, pair or change permissions.

   ```sh
   ns2pro-daemon --diagnostics
   ```

3. Review the output before sharing. It includes the reporting binary and
   installed `ns2pro-linux` and `bluez` package versions, kernel release,
   BlueZ bus ownership, the calling user’s uinput access, daemon reachability,
   live or replay source, active transport, scanning, availability and
   [operation codes](../crates/ns2pro-dbus#methods-and-availability).
   Service state and transport details are sampled separately. A missing
   service or unrecognized local version is reported without raw errors.
4. If the daemon is unreachable, check the session bus and start
   `ns2pro-daemon` as the desktop user. With the user unit installed use
   `systemctl --user restart ns2pro-daemon.service`. Repeat the report after
   recovery. If BlueZ is absent, ask the administrator to check the system
   service. If uinput is denied, check whether fallback is needed first.

Share only the reviewed diagnostic output and a short description of the
operation. It omits names, handles, serial numbers, device addresses, saved
preferences, pairing data, input values and input history. Keep raw journals,
D-Bus traces, Bluetooth captures, snapshots and udev dumps private.
