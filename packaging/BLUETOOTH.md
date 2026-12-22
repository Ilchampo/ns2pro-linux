# Wireless controller test on Debian 13 amd64

Use one official Switch 2 Pro Controller and a powered Bluetooth LE adapter.
**Leave the controller's USB cable unplugged and Steam closed throughout.**
Use the packaged app as a regular desktop user. Keep other gamepads and
both **Demo** replays out of this test.

## Prepare the session

Close any existing NS2Pro window. Use a directory containing one [verified preview](README.md#install-and-try-the-demo),
its checksum, [check-package](check-package), [watch-bluetooth](watch-bluetooth)
and [wired-sdl](wired-sdl). Verify the checksum and source revision against the
selected build before installing.

```sh
sha256sum -c *.deb.sha256
dpkg-deb -f ./*.deb Version Architecture X-Source-Revision
sudo apt install ./*.deb libsdl2-tests procps
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
dpkg-query -W ns2pro-linux bluez libsdl2-tests libsdl2-2.0-0
uname -rm
```

- Record the adapter model and firmware versions if known. Note whether the
  controller is already paired in the desktop Bluetooth settings or saved in
  NS2Pro. Prefer an unpaired first run when possible. Preserve existing bonds.
  If a saved controller connects automatically, disconnect it and use the
  **Forget** procedure below to clear only its local entry before discovery.
- Choose an unrelated Bluetooth peripheral, such as headphones, and verify it
  works. Check it during discovery, play, disconnect and forget, and again
  after each interruption. Record only the device class. Keep a built-in or
  wired keyboard and pointer available before interrupting the adapter.
  Leave this check pending if you have no second peripheral to test.
- Run `bash wired-sdl` with the controller asleep. This is the shared SDL
  launcher for both transports. Confirm zero controllers and zero joysticks,
  then press Escape. Resolve unexpected devices before continuing.
- Open **NS2Pro Linux**. Run `bash check-package running ./*.deb` and
  `ns2pro-daemon --diagnostics`. Check for a running BlueZ service and
  `bluetooth=Ready`. For access issues use the [access guide](../udev/README.md).

Leave `bash watch-bluetooth` running in a separate terminal. It displays
changes in redacted service and connection state with elapsed seconds.
It samples about once a second and can miss short transitions. Use Ctrl+C
to stop, or `bash watch-bluetooth --once` for one observation. It does
not scan, pair, change settings or start the daemon.

## First connection and play

1. With the controller awake, hold sync until the lights flash. Choose
   **Scan Bluetooth**, pick the test controller and press **Select** within
   30 seconds. Verify the scan stops. Press **Connect**.
2. Observe whether stock BlueZ prompts for pairing or connects directly.
   Record the prompt type, outcome and any necessary manual steps. Never
   record codes. Only approve a prompt for the known test controller.
   **Saved** is a local NS2Pro preference, separate from BlueZ pairing.
3. Expect **Connected**, `source=Live` and `active=Bluetooth connected`.
   Open **Input tester**. Launch `bash wired-sdl` again, keep SDL focused
   and compare the windows. Expect one controller and one joystick in SDL,
   two views of the same pad. Discard any run with a virtual SDL controller,
   USB or replay. Compare physical positions even when SDL uses other letters.
   Use only the physical controls. SDL can operate rumble and lights. Record
   firmware only if it belongs to the physical controller.
4. Press and release each button listed below. Test all eight D-pad directions,
   stick clicks, center, full range and return to neutral. Try holding a
   direction while pressing a face button. Check for missing, swapped,
   duplicate or stuck actions. Record extras without an SDL binding separately
   from missing input in NS2Pro.

## Disconnect, forget and recover

Start each interruption from working live Bluetooth input. Allow 30 seconds
of stable input between cases to restore the retry budget. Keep both windows
open. On loss, check for cleared controls and battery readings. On recovery,
verify neutral input, one response per press in both clients and one gamepad.
If SDL needs reopening, record that first, then relaunch it for fresh counts.

1. **Deliberate disconnect.** Press **Disconnect**. Wake the pad and wait
   at least 30 seconds without selecting it. Restart the service with
   `systemctl --user restart ns2pro-daemon.service` and repeat the wait.
   Expect no automatic connection in either case. Choose **Reconnect**
   explicitly and verify working input.
2. **Forget.** Disconnect again. Select the saved test controller, choose
   **Forget** and confirm. Check that the entry stays gone after a service
   restart and existing BlueZ pairings are unchanged. Repeat discovery,
   selection, connection and play.
3. **Controller sleep.** Let the pad sleep naturally. Observe link loss,
   then wake it. Record the button or other action needed and whether it
   resumed automatically, needed **Reconnect**, or needed another scan.
4. **Adapter interruption.** With local input available, briefly unplug
   and restore the test dongle or toggle the test adapter in desktop settings.
   Devices sharing the radio may drop while it is off. Verify they work
   again afterward without re-pairing. Record the interruption duration.
5. **Host suspend.** Save work, suspend from the desktop and resume locally.
   Observe recovery before intervening. Check the unrelated peripheral again.
6. **Live daemon restart.** Restart the user service while connected. Verify
   the open UI recovers and `bash check-package running ./*.deb` reports
   one packaged daemon. Check input again.
7. **Cancel a retry.** During a repeat interruption, choose **Disconnect**
   while **Reconnecting**. Restore the link and restart the service. Verify
   manual mode persists until an explicit **Reconnect**.

The [daemon](../crates/ns2pro-daemon/README.md#reconnecting-and-forgetting)
waits 1, 3 and 7 seconds before successive retries, plus setup time. Note
the first failure and any `issue=Some(...)` stage before manual recovery. Distinguish adapter
availability, discovery, connection, service resolution, subscription,
initialization, input reports and gamepad output failures.
After retries end, wake and choose **Reconnect**. Try sync and rescan if
needed. Keep the original failure visible in the results.

## Results to copy into Linear

Use **pass**, **fail** or **pending**. Include the first failed step,
approximate recovery time, manual wake actions and peripheral impact.
Exclude addresses, serial numbers, device names, pairing codes, raw input,
state files, captures and logs.

| Environment | Value |
| --- | --- |
| Date, Debian version, architecture, kernel, BlueZ | |
| Package version, source revision, SHA-256 | |
| Adapter model, adapter and controller firmware if known | |
| Prior pairing, prior saved entry, optional uinput access | |
| USB unplugged, Steam closed, SDL versions and baseline | |
| Unrelated peripheral class and baseline | |

| Check | NS2Pro | SDL or observed behavior | Wake steps, time, issue, recovery |
| --- | --- | --- | --- |
| Sync, scan, select, pairing and connect | Pending | | |
| A, B, X, Y and combined actions | Pending | | |
| L, R, ZL, ZR, −, +, Home and Capture | Pending | | |
| C, GL and GR | Pending | | |
| D-pad cardinals, diagonals and neutral | Pending | | |
| Both sticks, clicks, centers, extremes and return | Pending | | |
| Disconnect, wake, restart and stay disconnected | Pending | | |
| Explicit reconnect and play | Pending | | |
| Forget, restart, rediscover and play | Pending | | |
| Controller sleep and wake | Pending | | |
| Adapter interruption and return | Pending | | |
| Host suspend and resume | Pending | | |
| Restart while connected | Pending | | |
| Cancel a retry and verify manual mode | Pending | | |
| Unrelated peripheral during use and after recovery | Pending | | |

Attach the reviewed results to ILC-23. For each reproducible failure,
record expected and actual behavior, the smallest repeatable steps and
the recovery. Link the defect to ILC-23 and mark it as blocking the
Debian release issue ILC-26.
