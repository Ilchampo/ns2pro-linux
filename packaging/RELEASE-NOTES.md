# NS2Pro Linux v1.0.0 for Debian 13 amd64

**Unpublished draft. Hardware validation is pending.** Fill in every
bracketed item from the final build record and remove this paragraph before
publication. Retain only capabilities confirmed on the release package.

NS2Pro Linux includes a per-user Rust daemon and a GTK 4 desktop app for
one official Nintendo Switch 2 Pro Controller. The app manages USB and
Bluetooth LE connections and shows power status and live control input.

## Install or upgrade

Download `ns2pro-linux_1.0.0_amd64.deb` and its `.sha256` file from this
release. Compare the digest with `[accepted SHA-256]`. Close the app and
run the following from the download directory. Stop if verification fails.

```sh
sha256sum -c ns2pro-linux_1.0.0_amd64.deb.sha256
dpkg-deb -f ./ns2pro-linux_1.0.0_amd64.deb Version Architecture X-Source-Revision
sudo apt install ./ns2pro-linux_1.0.0_amd64.deb
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
```

Expect version `1.0.0`, architecture `amd64` and revision `[full commit]`.
Open **NS2Pro Linux** as your regular desktop user. Connect a USB data
cable or unplug USB, hold sync, choose **Scan Bluetooth**, **Select** and
**Connect**. Check **Input tester** before launching a game. Use
`ns2pro-daemon --diagnostics` for connection or permission issues.
See the [installation and troubleshooting guide](https://github.com/Ilchampo/ns2pro-linux/blob/v1.0.0/packaging/README.md)
for access rules and removal.

## Tested configuration and results

- Debian 13 amd64 [point release, kernel, desktop, BlueZ, GTK].
- Official controller [firmware if known], [adapter model and cable types].
- USB and Bluetooth [startup, reconnect counts, play durations, handoff and recovery results].
- Battery [verified units, precision and missing readings for each transport].
- Independent input and games [SDL, game and Steam versions, Steam Input settings and observations].
- Fixes and known limitations [verified fixes, remaining limitations and recovery steps].

Ubuntu and Linux Mint have separate validation plans. This release makes
no compatibility claim for them or for other architectures.
