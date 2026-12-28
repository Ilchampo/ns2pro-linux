# Debian desktop package checks

Start with a clean Debian 13 amd64 desktop VM snapshot and a throwaway
regular user. Use a systemd user session, no controller, no development
unit and no build tools. Leave the optional uinput rule disabled. Use
administrator access for APT only. Keep the VM separate from real saved
controllers, pairings and desktop settings.

For the separate [Ubuntu LTS rehearsal](UBUNTU.md), use a clean Ubuntu
snapshot and record results independently of Debian.

Copy [check-package](check-package) and two verified packages into a test
directory. Use `current.deb` for the candidate and `previous.deb` for a
lower version built locally on a separate machine. Verify each original
checksum before renaming. Record the full source revisions, versions and
SHA-256 values in Linear along with the OS, architecture, kernel, desktop,
BlueZ and results. Avoid raw state files, D-Bus snapshots and logs.

```sh
sha256sum previous.deb current.deb
dpkg-deb -f previous.deb Version Architecture X-Source-Revision
dpkg-deb -f current.deb Version Architecture X-Source-Revision
dpkg --compare-versions "$(dpkg-deb -f previous.deb Version)" lt "$(dpkg-deb -f current.deb Version)"
```

## Fresh install and recovery

1. Install with `sudo apt install ./current.deb`. Run `sudo apt-get check`
   and `systemctl --user daemon-reload`. Launch **NS2Pro Linux** from
   the application menu. Expect **Disconnected** and a **Demo** section.
2. Run both replays to completion. Check for **SIMULATED**, input changes
   and a return to disconnected live mode. Run
   `bash check-package running ./current.deb` while the app is open.
   This checks the build, user unit, running executable, single daemon
   process and D-Bus owner. It uses `pgrep` from `procps`.
3. Record `systemctl --user show ns2pro-daemon -p MainPID --value`.
   Close and reopen the window. Expect the same daemon PID and working
   replays. Restart with `systemctl --user restart ns2pro-daemon` while
   the window is open. Expect a new daemon PID and working controls in
   the existing window. Repeat the running check.
4. Sign out of the desktop and sign in again. Open the app and repeat
   the replays and running check.

## Upgrade, removal and reinstall

Restore the clean snapshot. Install `./previous.deb` with APT. In the new
test user's home, create one synthetic manual preference before launching.
The following commands assume the default state location and an unused
directory. Keep the comparison file private and discard the VM afterward.

```sh
(
  set -e
  umask 077
  mkdir -p "$HOME/.local/state"
  mkdir "$HOME/.local/state/ns2pro-linux"
  python3 -c 'import os; print("manual", os.urandom(6).hex(":").upper())' > "$HOME/.local/state/ns2pro-linux/bluetooth"
  cp "$HOME/.local/state/ns2pro-linux/bluetooth" "$HOME/expected"
)
```

1. Launch the previous build. Check the saved controller and run
   `bash check-package running ./previous.deb`. Close only the window.
2. Follow the [upgrade instructions](README.md#upgrade-or-uninstall) with
   `sudo apt install ./current.deb` in place of the wildcard. Check that
   APT reports an upgrade. Reopen, run both demos and verify the saved
   controller and `bash check-package running ./current.deb`.
3. Follow the uninstall instructions. Run
   `bash check-package removed ./current.deb`. This checks every package
   file, including broken symlinks. Expect `LoadState=not-found` from
   `systemctl --user show ns2pro-daemon -p LoadState` and no
   `io.github.Ilchampo.NS2Pro1` entry in `busctl --user list`.
4. Reinstall before testing purge. This local package leaves no conffiles
   and APT may no longer know its name immediately after removal. Purge
   the installed package and repeat the removal checks.
5. Install the candidate again, reload the user manager, launch the app
   and repeat the running, saved controller and demo checks.

After each transition check that the preference remains byte-for-byte
identical, owned by the test user and private.

```sh
file="$HOME/.local/state/ns2pro-linux/bluetooth"
cmp -s "$HOME/expected" "$file" && test "$(stat -c '%u:%a' "$file")" = "$(id -u):600"
```
