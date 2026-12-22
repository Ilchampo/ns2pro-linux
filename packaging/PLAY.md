# Transport switching and sustained play on Debian 13 amd64

Use the official Switch 2 Pro Controller after confirming wired and wireless
input separately (ILC-22 and ILC-23). Bring a Bluetooth LE adapter, a known
USB data cable and a separately verified charge-only cable. Use one pad,
one regular desktop account and the same build throughout. Keep other pads,
remappers and NS2Pro demos out of the test.

## Set up

From the kit's `packaging` directory, check the single [package](README.md)
against the selected build before installing. Close the app during upgrades.

```sh
sha256sum -c *.deb.sha256
dpkg-deb -f ./*.deb Version Architecture X-Source-Revision
sudo apt install ./*.deb libsdl2-tests mawk procps
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
dpkg-query -W ns2pro-linux bluez libsdl2-tests libsdl2-2.0-0
uname -rm
```

Open **NS2Pro Linux**. Run `bash check-package running ./*.deb` and
`ns2pro-daemon --diagnostics`. Expect one packaged daemon and `source=Live`.
Check `active=Usb connected` or `active=Bluetooth connected` before and
after each exercise. During play, a second terminal can show
`watch -n 2 ns2pro-daemon --diagnostics`. Sampling can miss short transitions.
Use [the access guide](../udev/README.md) for permission issues.

## Compare one action at a time

1. Exit Steam completely. With the controller asleep and unplugged, run
   `bash play-sdl closed`. Expect zero controllers and zero joysticks.
   Press Escape to finish. Investigate unexpected devices before continuing.
2. Connect **only USB** after deliberately disconnecting Bluetooth in the
   app. For **only Bluetooth**, unplug USB and explicitly **Reconnect** the
   saved controller. Check both separately. Start a fresh SDL window after
   each connection. With Steam closed expect one mapped controller and one
   joystick, two views of the same pad. Check for leftover devices again
   after final loss.
3. Focus SDL. Tap physical A **ten times**, one at a time, releasing fully.
   Verify the matching position lights and clears once each time. Leave all
   other controls alone. Escape prints aggregate counts across all SDL pads.
   Expect ten presses and ten releases. Check each response visually as a
   missed press and a duplicate can cancel in the totals.
4. Close SDL. In a game, use a repeatable scene with one discrete action
   per press, such as a single inventory step with repeat disabled. Make
   ten isolated taps. Count actual game actions, misses and duplicates.
   Check that movement stops on stick release. Prefer the same game,
   binding and scene for both Steam states.
5. Start Steam normally. Record client version, launch method, per-game
   Steam Input setting and layout. Repeat the unplugged baseline, both
   transports and the same game exercise using `bash play-sdl running`
   for the independent SDL checks. Keep Steam running during this block.
   Record any extra or hidden gamepads and whether each can produce input.
   A Steam virtual pad can change enumeration. Verify the game's actual
   responses and check for devices left behind after disconnection.

[play-sdl](play-sdl) runs Debian's SDL2 test window. It checks for a
`steam` process at entry and exit. Confirm the client state yourself too.
SDL can operate rumble and lights. Use only physical controls, since SDL
can create its own test pad from the keyboard. Discard virtual test
runs, missing counts and client state changes. Counts cover SDL button
events only. Never infer game actions from the daemon, SDL totals or the
number of devices alone.

If a game requires Steam, use a standalone game for the closed comparison
and record the difference. Leave any unavailable comparison pending.

## Ten reconnects per transport

With Steam closed, keep SDL open across each interruption. Begin connected.
For each attempt verify one tap, disconnect, observe neutral input, then
reconnect without relaunching SDL. On at least the last attempt per transport
**hold A during disconnect**, releasing it only once disconnected.

- **USB** — keep wireless recovery disabled by intentional Bluetooth
  disconnect. Unplug and reattach the data cable.
- **Bluetooth** — keep USB unplugged. Choose **Disconnect**, wake if needed
  and use **Reconnect**. Deliberate disconnect disables automatic recovery.

Look for released controls, centered axes, cleared battery and no repeated
action. Check recovery before restarting any client. Verify one fresh tap,
then reopen SDL for fresh counts. Record first-attempt results, recovery
time and manual steps for each cycle. Do ten per transport. Keep retries
separate and record the original failure even if recovery succeeds.

## Handoffs and interruptions

Repeat these checks with Steam closed and running. Try each switch first
in SDL and then in the game. Keep the observing client open through the
transition. Check the [handoff behavior](../crates/ns2pro-daemon/README.md#switching-between-bluetooth-and-usb)
and look for stuck input, duplicate actions, missed releases and stale pads.

1. Start from working Bluetooth. Hold A and attach the data cable. Expect
   USB once valid reports arrive. Keep holding through the transition.
   No second action should fire. Release and tap once for one fresh action.
2. Hold B on USB and unplug without pressing **Disconnect**. Watch for the
   previous wireless session to resume. Record any wake or manual recovery.
   Check the held action, release and tap again. Repeat a round trip while
   holding the same button throughout. Use a non-repeating binding.
3. On Bluetooth attach and remove the charge-only cable. Confirm power
   independently if possible. Bluetooth should keep responding throughout
   with no USB takeover. Repeat the ten-tap check. A failed data connection
   alone cannot establish a charge-only cable.
4. On each transport close only the UI while playing. Check uninterrupted
   control. Reopen and verify the same PID using
   `systemctl --user show ns2pro-daemon -p MainPID --value` before and after.
   Separately run `systemctl --user restart ns2pro-daemon.service` with the UI
   open. Check for a new PID, recovery in the existing window, one daemon
   with `bash check-package running ./*.deb`, neutral controls and one
   action on the next tap. Record downtime and any client restart needed.

The tester shows physical input. The daemon's virtual pad should release
held buttons at handoff and suppress reactivation until release. Native
kernel devices can remain visible independently. Record whether the game
had a second working input path. Check fresh SDL counts after each case.

## Sustained play

Play continuously for **30 minutes on USB and 30 minutes on Bluetooth**,
separate from interruption tests. Record Steam state and keep it fixed per
session. Use the same game and state for both where possible. Start a timer
with live input. Check transport, controls and single actions at 0, 10,
20 and 30 minutes. Record unexpected drops, lag, drift, stuck buttons or
duplicates with elapsed time. Keep interrupted attempts and time a fresh
continuous session after recovery. At the end disconnect, check the
baseline again and verify no stale pad can control the game.

## Results to copy into Linear

Use pass, fail or pending. Keep missing hardware and unrun comparisons
pending. Preserve individual failures and report passes over attempts.

| Environment | Value |
| --- | --- |
| Date, Debian version, architecture, kernel, BlueZ | |
| Package version, source revision, SHA-256 | |
| Controller firmware, adapter, data and charge-only cable checks | |
| SDL client and library versions, optional uinput access | |
| Steam version, Steam Input setting and layout | |
| Game versions, launch methods, scene and binding | |

| Ten taps | SDL controllers / joysticks | SDL down / up | Game actions / misses / duplicates | Result |
| --- | --- | --- | --- | --- |
| Steam closed, USB | | | | Pending |
| Steam closed, Bluetooth | | | | Pending |
| Steam running, USB | | | | Pending |
| Steam running, Bluetooth | | | | Pending |

| Reconnects | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | Passed / attempted |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| USB | | | | | | | | | | | Pending |
| Bluetooth | | | | | | | | | | | Pending |

Each blank cycle is pending. Enter the result and recovery seconds. Mark
held-button cases and record any manual steps separately.

| Check | Steam closed | Steam running | Transport, device counts, game response and recovery |
| --- | --- | --- | --- |
| Disconnected baseline before and after | Pending | Pending | |
| Bluetooth to USB data | Pending | Pending | |
| USB back to Bluetooth | Pending | Pending | |
| Held button across round trip | Pending | Pending | |
| Charge-only attach and remove | Pending | Pending | |
| USB close and reopen UI | Pending | Pending | |
| Bluetooth close and reopen UI | Pending | Pending | |
| USB daemon restart | Pending | Pending | |
| Bluetooth daemon restart | Pending | Pending | |

| Play | Steam state | 0 min | 10 min | 20 min | 30 min | Drops, recovery, total uninterrupted time | Result |
| --- | --- | --- | --- | --- | --- | --- | --- |
| USB | | | | | | | Pending |
| Bluetooth | | | | | | | Pending |

For each reproducible failure file a blocker of ILC-26. Link the case in
ILC-25 with build, client, Steam state, transport sequence, first failing
step, expected and actual counts, elapsed time, reproduction rate and
recovery. Repeat the failed case on the fixed build and append the revision
and result. Keep addresses, account names, serials, pairing data, raw
events and logs private. Recheck on the release candidate if it changes.
