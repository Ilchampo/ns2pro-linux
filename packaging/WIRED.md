# Wired controller test on Debian 13 amd64

Use one official Switch 2 Pro Controller and a known USB data cable. Run
the packaged app and the SDL client as the same regular desktop user.
Keep Steam closed, disconnect other gamepads and prevent this controller
from reconnecting over Bluetooth. Leave both **Demo** buttons alone.

See the [first wired session](ILC-22-RESULTS.md) for the Debian 13
results and open issues.

## Prepare the desktop

Start with the [verified preview](README.md#install-and-try-the-demo). In a
directory with one package, its checksum, [check-package](check-package),
[wired-sdl](wired-sdl) and [pad-events.awk](pad-events.awk), run the following
commands. Check the checksum and source revision against your chosen build
before installing.

```sh
sha256sum -c *.deb.sha256
dpkg-deb -f ./*.deb Version Architecture X-Source-Revision
sudo apt install ./*.deb libsdl2-tests procps mawk
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
dpkg-query -W ns2pro-linux libsdl2-tests libsdl2-2.0-0
uname -rm
```

Record the build, versions and cable in the results table. With the pad
unplugged, run `bash wired-sdl` once. Expect zero controllers and zero
joysticks. Close with Escape. Investigate a nonzero baseline before testing.

## Watch device count at startup

For each startup order, begin with the pad unplugged and the zero-device
baseline confirmed. In a second terminal in `packaging/`, run this before
attachment. Leave it running through the first valid input, then stop
with Ctrl+C. For the second order, start it before plugging the pad in.

```sh
stdbuf -oL udevadm monitor --udev --subsystem-match=input --property | mawk -W interactive -f pad-events.awk
```

The filter counts added and removed joystick event nodes without printing
identifiers. Record the peak and the count at first input. Investigate any
second pad, even if temporary. Keep this observation pending if events are
missing or the starting count was uncertain. Check gameplay with SDL below.

## Check both startup orders

Keep SDL closed until the daemon has initialized the controller in each
sequence. A manual **Connect**, a replay or another program initializing
the pad would invalidate that startup result.

1. **Daemon first.** Start with the controller asleep and unplugged. Open
   **NS2Pro Linux** from the desktop. Confirm **Disconnected**. Plug in
   the data cable. Expect **USB**, **Connected** and a responsive
   **Input tester**. Press and release A. Run the verification commands below,
   then check that SDL sees the same action.
2. **Controller first.** Close SDL and the app, unplug the pad and run
   `systemctl --user stop ns2pro-daemon.service`. Let the controller sleep.
   Plug it in while the service is stopped. Run
   `systemctl --user start ns2pro-daemon.service`, then open the app.
   Repeat the same checks. Leave this session running for the full sweep.

```sh
bash check-package running ./*.deb
ns2pro-daemon --diagnostics
bash wired-sdl
```

Expect one packaged daemon, `source=Live`, `active=Usb connected` and
`usb=Ready issue=None`. If USB fails, record the step and the short issue
code before retrying. Check the [access guide](../udev/README.md) for
recovery. Record whether optional uinput access was needed. Keep a failed
first attempt separate from any later successful retry.

## Compare the tester and SDL

Keep the windows side by side with SDL focused. The launcher runs Debian's
[SDL game controller test](https://github.com/libsdl-org/SDL/blob/release-2.32.4/test/testgamecontroller.c)
and filters its terminal output. Use only the physical controls. The
client has its own keyboard-operated virtual controller and may operate
rumble or lights. Discard a virtual run. Record controller firmware only
if known for the physical device. Treat an SDL version from the NS2Pro
virtual gamepad as **unknown** for controller firmware.

Expect one controller and one joystick at launch. These counts describe
the same pad through two SDL interfaces. A joystick with zero mapped
controllers does not establish standard gameplay. Record any discrepancy.
Compare physical positions, since the SDL diagram can use different
face-button letters. Use Nintendo labels in the NS2Pro tester.

- Press, hold and release each button in the table. Look for exactly one
  action per press and a clean release. Check **Last press** for short taps.
- Sweep the D-pad around all eight directions. Verify both adjacent
  indicators for each diagonal and neutral on release.
- Move each stick separately to the four extremes, sweep the rim, release
  and click. Look for swapped axes, drift, clipping or unintended motion.
- Note extra controls that work in the tester but lack a binding in SDL.
  A missing input in the tester itself is a separate finding.

## Disconnect under load

Keep SDL open and hold physical A until both clients show it. Pull the USB
cable while still holding A. Confirm SDL loses the controller and NS2Pro
shows **Disconnected**, **Released**, neutral sticks and D-pad, and no
stale battery reading. Release A while unplugged. Reconnect the data cable
without restarting either program. Check that no action repeats before a
new press. Press and release A once and verify a single response in both
clients. Close and reopen SDL to get fresh device counts. Expect one
working gamepad and no stale second pad. Repeat the daemon checks above.
If an app fails to recover until restarted, record that failure first.

## Results to copy into Linear

Use **pass**, **fail** or **pending** for each observation. Note unsupported
extras explicitly. Keep serials, addresses, device paths, raw input,
screenshots with identifiers and unfiltered logs out of the report.

| Environment | Value |
| --- | --- |
| Date, Debian version, architecture, kernel | |
| Package version, source revision, SHA-256 | |
| Official controller, firmware, data cable | |
| Steam closed, Bluetooth disconnected, optional uinput access | |
| SDL client and library versions, unplugged baseline counts | |

| Check | NS2Pro | SDL / notes |
| --- | --- | --- |
| Daemon first, automatic connection | Pending | Pending |
| Controller first, automatic connection | Pending | Pending |
| Daemon first, peak count and count at first input | Pending | Pending |
| Controller first, peak count and count at first input | Pending | Pending |
| A, B, X, Y | Pending | Pending |
| L, R, ZL, ZR | Pending | Pending |
| −, +, Home, Capture | Pending | Pending |
| C, GL, GR | Pending | Pending |
| D-pad cardinals, diagonals and neutral | Pending | Pending |
| Left stick center, range, return and click | Pending | Pending |
| Right stick center, range, return and click | Pending | Pending |
| Held A unplug and neutral state | Pending | Pending |
| Reconnect, one action, final device counts | Pending | Pending |

For a failure, record the first failing step, expected and observed
behavior, a short issue code if available and a link to the release
blocker. Keep incomplete observations pending.
