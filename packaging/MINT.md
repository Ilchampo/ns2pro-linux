# Linux Mint Cinnamon validation

**Ubuntu-based Linux Mint 22.3 Cinnamon amd64 is a rehearsal target.**
Support is unverified. After ILC-26, confirm the target is still on
[Mint's supported release list](https://linuxmint.com/download_all.php)
and repeat with the published Debian package. Keep separate records for
each build, desktop, kernel and edition. LMDE, MATE and Xfce need their
own checks.

## Prepare a clean system

Use a disposable snapshot for package testing, then a real Mint desktop
for the controller session. Start with an ordinary user, stock repositories,
no development unit, custom controller rules or optional uinput grants.
Record the point release and update level. A live image can have different
packages and session behavior from an installed system.

Keep the original amd64 package and matching checksum together. Record the
expected version, full source revision and package SHA-256 from ILC-26.
In a directory with one package pair, [mint-preflight](mint-preflight) and
[check-package](check-package), set `digest` to the independently recorded
64-character SHA-256. Stop on any mismatch.

```sh
sha256sum -c *.deb.sha256
sudo apt-get update
bash mint-preflight ./*.deb "$digest"
dpkg-deb -f ./*.deb Package Version Architecture X-Source-Revision Depends
apt-get -s --no-remove install ./*.deb
```

The helper checks the package digest, Mint version, Ubuntu base, architecture
and source metadata. It reports package versions and simulates installation
without starting the service. Confirm the desktop actually in use with
`cinnamon --version` and the session type. Inspect the local APT plan.
Keep repository URLs and local paths out of the report. Record dependency
conflicts or unexpected removals before trying fixes. Never add Debian
repositories or force dependencies to make the test pass.

## Cinnamon desktop and service

1. Save the clean snapshot. Install with `sudo apt-get --no-remove install ./*.deb`.
   Run `sudo apt-get check`, `systemctl --user daemon-reload` and
   `bash mint-preflight ./*.deb "$digest"` again to record installed versions.
2. Open the Cinnamon menu, search for **NS2Pro Linux** and launch it as
   the desktop user. Leave the service stopped until first launch. Check
   **Disconnected** and run `bash check-package running ./*.deb`. Expect
   exactly one packaged daemon owning the session bus name. Check
   `ns2pro-daemon --diagnostics` for the live source and transport status.
3. Play the USB and Bluetooth demos. Look for **SIMULATED**, tester changes,
   power readings and a return to neutral input with cleared battery data.
4. Compare `systemctl --user show ns2pro-daemon -p MainPID --value` before
   and after closing and reopening the app. Expect the same process. Restart
   it separately with `systemctl --user restart ns2pro-daemon` while the app
   is open. Expect a new PID, recovery in the existing window and both demos
   working. Sign out and back in. Repeat launch and ownership checks.
5. Restore the clean snapshot for upgrade testing. Verify an older package
   separately. Follow the [upgrade and removal steps](TESTING.md#upgrade-removal-and-reinstall)
   on Mint with verified copies named `previous.deb` and `current.deb`.
   Record both identities and confirm the older build works first. Preserve
   the synthetic private preference through upgrade, remove, reinstall and
   purge. Verify package files, service and D-Bus name disappear after each
   uninstall. Never use a real saved address for this check.

## Official controller after the Debian release

Use the published build throughout. Follow the detailed controller plans
from ILC-22 through ILC-25, recording all Mint evidence in ILC-28. Note the
adapter, firmware if known, USB data cable, charge-only cable and any manual
wake steps. Check native input first. For permissions consult the
[access guide](../udev/README.md). Document any fallback output requirement.

Use an independent client such as the SDL2 game controller test. Check
availability of `libsdl2-tests`, `mawk` and `procps` before using the test
launchers. Record the SDL client and library versions and verify that the
launcher recognizes the local output format. An unavailable client or
missing count leaves that observation pending.

| Case | What to check |
| --- | --- |
| Wired | Close Steam and isolate USB. Test both startup orders. Compare buttons, D-pad and both sticks in the tester and independent client. Unplug while holding A and verify release and a single fresh press after reconnect. |
| Wireless | Unplug USB. Scan, select, connect, play, disconnect, reconnect and forget. Repeat after sleep, adapter loss, suspend and service restart. Record any pairing prompts without codes. |
| Battery | Compare wireless discharge, charging and full on power against an independent indicator when available. Record native units, external power, unknown fields and clearing on disconnect. Check refresh after reconnect. |
| Reliability | Run ten reconnects and 30 uninterrupted minutes per transport. Close the UI during play and restart the service separately. Switch both ways with held controls. A charge-only connection should leave Bluetooth active. |
| Steam | Compare Steam exited and running on both transports. Record game, client version, installation method, Steam Input layout and settings. Count devices before, during and after use. Compare ten isolated taps and releases with actual game actions. Check for missing, duplicate or stuck input. |

## Results to copy into Linear

Keep preview rehearsals separate from release acceptance. Record the
initial failure before recovery. Link each reproducible Mint gap to ILC-28
with minimal steps, affected build, expected behavior, observation and
retest result. Exclude addresses, serials, pairing data and raw logs.

| Environment | Value |
| --- | --- |
| Date, Mint point release and edition, Ubuntu base, architecture | |
| Installed, live or virtual system, Cinnamon version, session type | |
| Kernel, BlueZ, GTK, systemd, udev | |
| Candidate version, revision, SHA-256 | |
| Upgrade baseline version, revision, SHA-256 | |
| Controller and adapter firmware, cables, native or virtual output | |
| SDL, game, Steam version, installation method and input settings | |

| Check | Result | Evidence, counts, first failure and recovery |
| --- | --- | --- |
| Clean dependency plan and installation | Pending | |
| Cinnamon menu launch and service ownership | Pending | |
| Both demos and disconnect clearing | Pending | |
| UI reopen, daemon restart and login recovery | Pending | |
| Upgrade with preserved preferences | Pending | |
| Removal, reinstall, purge and cleanup | Pending | |
| USB gameplay, live input and held-button unplug | Pending | |
| Bluetooth gameplay, reconnection and wake | Pending | |
| Battery and charging over both transports | Pending | |
| USB reconnects and continuous play | Pending | |
| Bluetooth reconnects and continuous play | Pending | |
| Handoffs and charge-only cable | Pending | |
| USB with Steam exited and running | Pending | |
| Bluetooth with Steam exited and running | Pending | |

Record passes over attempts, uninterrupted play time and actual device and
action counts. Publish compatibility only for a configuration with passing
package and hardware results on the released build.
