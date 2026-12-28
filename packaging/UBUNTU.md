# Ubuntu LTS amd64 validation

**Preparation only. Ubuntu support is unverified.** Rehearse on
[Ubuntu 26.04 LTS amd64](https://releases.ubuntu.com/26.04/). After the
Debian v1.0.0 release (ILC-26), confirm the target against the
[Ubuntu lifecycle](https://ubuntu.com/about/release-cycle) and repeat on
a clean Ubuntu Desktop installation with the published package. Record
each point release, build and environment separately. A container shares
its host kernel. A virtual display cannot establish GNOME or Wayland behavior.

## Verify the package

Use a disposable desktop snapshot, a fresh regular user, no development
unit or custom device rules and the standard Ubuntu repositories. Keep
previous versions in a different directory. Do not add Debian repositories
or force dependencies. Check the package before granting installation access.

Put one original amd64 package and its matching checksum in a directory
alongside [ubuntu-preflight](ubuntu-preflight) and [check-package](check-package).
Compare the version, full source revision and SHA-256 with the release
record in ILC-26. Stop on any mismatch.

```sh
sha256sum -c *.deb.sha256
dpkg-deb -f ./*.deb Package Version Architecture X-Source-Revision Depends
sudo apt update
bash ubuntu-preflight ./*.deb
```

The helper runs as the desktop user. It reports the environment and
simulates APT installation with removals disabled. It never installs
packages or starts the service. Review the local APT plan for conflicts
or downgrades. Note the actual desktop and session. With GNOME,
record `gnome-shell --version` and the session type from the helper.
Installed desktop packages alone cannot establish the active session.

## Fresh desktop and service

1. Save the clean snapshot. Run `sudo apt install --no-remove ./*.deb`,
   `sudo apt-get check` and `systemctl --user daemon-reload`. Repeat
   `bash ubuntu-preflight ./*.deb` to record the installed versions.
2. Open **NS2Pro Linux** from the application menu without manually
   starting the service. Expect **Disconnected**. Run
   `bash check-package running ./*.deb` and `ns2pro-daemon --diagnostics`.
   Look for one packaged daemon owning the session bus name.
3. Play both demos to completion. Confirm **SIMULATED**, responsive controls
   and changing battery readings, then neutral input and cleared readings.
   A demo supplies no gameplay evidence.
4. Compare `systemctl --user show ns2pro-daemon -p MainPID --value`
   before and after closing and reopening the UI. Expect the same process.
   Restart with `systemctl --user restart ns2pro-daemon` while the UI is
   open. Expect a new process and working controls in the existing window.
   Repeat the running check and demos after signing out and back in.

## Upgrade and cleanup

Restore the clean snapshot for the upgrade. Verify a lower build separately,
record both identities and confirm that the previous Debian version sorts
before the candidate using the version check in TESTING.md.
Follow the [upgrade and removal procedure](TESTING.md#upgrade-removal-and-reinstall)
in the disposable Ubuntu session. Use verified copies named `previous.deb`
and `current.deb` in a separate working directory. Keep the originals.
Install the older version, create the synthetic private preference and
verify that the older version launches before upgrading.

Close the UI, upgrade with APT, reload the user manager and run
`systemctl --user try-restart ns2pro-daemon`. Repeat the launch, demo
and running checks. Stop the service before removal. Check package files,
unit and D-Bus name after remove and purge, reinstalling between them.
Verify the synthetic preference survives byte-for-byte with private
permissions. Keep any failed first attempt separate from recovery.

## Physical controller session after ILC-26

Use a clean Ubuntu Desktop system with the same verified release. Record
the controller firmware if known, Bluetooth LE adapter model, data and
charge-only cables, SDL version, game, Steam version, installation method
and Steam Input setting. Keep device identifiers and raw input private.
Check native output first and note if optional uinput access is needed.
Use the [access guide](../udev/README.md) for diagnosis.

Use the four controller procedures from ILC-22 through ILC-25 on Ubuntu.
Keep their observations separate from the Debian evidence. Use the Ubuntu
package names and versions from this system. The SDL launchers expect
`libsdl2-tests`, `mawk` and `procps`. Check the client is available before
testing. If a tool is unavailable, record the gap and use a documented
independent input client. Keep unobserved results pending.

- **USB** — close Steam. Test both startup orders with a data cable.
  Compare every button, stick and D-pad direction in **Input tester** and
  the independent client. Unplug while holding A. Check release, neutral
  input and one working pad after reattachment.
- **Bluetooth** — unplug USB. Scan, select, connect, play, disconnect,
  reconnect, forget and reconnect again. Exercise sleep, adapter loss,
  suspend, restart and recovery. Record any manual wake actions.
- **Battery** — compare wireless discharge, active charging and full on
  power with an independent indication when available. Check the native
  level, power source, charging, missing readings, disconnect and refresh.
- **Reliability** — run ten reconnects and 30 continuous minutes of play
  per transport. Switch both ways with buttons held. Verify that charge-only
  power leaves Bluetooth active. Test UI closure and daemon restart.
- **Steam** — compare Steam exited and running on each transport. Record
  disconnected and connected SDL counts, then ten distinct taps and
  releases. Check each actual game action for misses or duplicates.
  Inspect any extra device and verify no stale input after disconnect.

## Results to copy into Linear

| Environment | Value |
| --- | --- |
| Date, Ubuntu point release, architecture, kernel | |
| Actual desktop and version, X11 or Wayland, physical or virtual | |
| BlueZ, GTK, systemd, udev, SDL | |
| Candidate version, source revision, SHA-256 | |
| Upgrade baseline version, source revision, SHA-256 | |
| Controller firmware, adapter, cables, native or virtual output | |
| Game, Steam version, installation method, Steam Input settings | |

| Observation | Result | Counts, evidence, first failure and recovery |
| --- | --- | --- |
| Clean dependency plan and installation | Pending | |
| Menu launch and single user service | Pending | |
| USB and Bluetooth demos | Pending | |
| UI reopen, live service restart and new login | Pending | |
| Upgrade and private preference preservation | Pending | |
| Remove, reinstall, purge and cleanup | Pending | |
| Wired play, tester and held-button unplug | Pending | |
| Wireless play, pairing, wake and recovery | Pending | |
| Battery and charging on both transports | Pending | |
| USB reconnects and continuous play | Pending | |
| Bluetooth reconnects and continuous play | Pending | |
| Handoffs and charge-only power | Pending | |
| USB with Steam closed and running | Pending | |
| Bluetooth with Steam closed and running | Pending | |

Record passes over attempts, uninterrupted play time, missed releases and
duplicate actions. File reproducible compatibility gaps in Linear with
versions, minimal steps, expected and observed behavior and a retest link.
Exclude addresses, serials, pairing data, account names and raw logs.
Only advertise the exact tested Ubuntu configuration after all required
checks pass on the published release.
