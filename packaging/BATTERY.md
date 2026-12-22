# Battery and charging test on Debian 13 amd64

Use an official Switch 2 Pro Controller, a known USB data cable, Bluetooth LE
and the same packaged preview for both transports. Start with a partially
charged controller. First establish working wired and wireless input using
ILC-22 and ILC-23. Leave blocked observations pending.

## Set up

Verify the [preview](README.md#install-and-try-the-demo) and its checksum
against the selected build. Close the app before changing versions. From
the kit's `packaging` directory, use one package and the supplied checksums.

```sh
sha256sum -c *.sha256
dpkg-deb -f ./*.deb Version Architecture X-Source-Revision
sudo apt install ./*.deb procps
systemctl --user daemon-reload
systemctl --user try-restart ns2pro-daemon.service
```

Open **NS2Pro Linux** as your desktop user, then run these commands in
the same session. The monitor runs until Ctrl+C. Use `./watch-power --once`
for an additional reading when the value has not changed. If the archive
extractor dropped the executable bit, use `chmod u+x watch-power` first.

```sh
bash check-package running ./*.deb
ns2pro-daemon --diagnostics
./watch-power
```

The [Rust monitor](../crates/ns2pro-dbus/examples/watch-power.rs) is a
separate test utility. It reads the running daemon's session bus and shows
only changes in connection and power information, with elapsed seconds.
It does not start the daemon, select a transport or write files. From a
source checkout, build it with `cargo build --locked --release -p ns2pro-dbus
--example watch-power` and run `target/release/examples/watch-power`.

## Read the indicators

- Use only **LIVE** readings. **DEMO** marks replay. Record the active
  transport on each line, even when a cable is present.
- Compare the app label and meter with the monitor. They share the same
  daemon. For an independent comparison, use a controller charge indication
  or console battery display if available. Note its resolution and any delay.
  A cable alone cannot establish whether the controller is charging.
- Keep `external` and `charging` separate. A full battery on power can show
  `external=yes charging=no`. Record each unknown as **unknown**.
- The current [decoder](../crates/ns2pro-protocol/README.md) reads a 0–9
  scale and both flags from Pro reports. Common reports can supply voltage
  in mV and charging status while level and external power remain unknown.
  These are decoder assumptions awaiting physical validation. Preserve the
  original scale. Do not infer percentages, accuracy or charge from voltage.
- **Known display gap in preview 2b091c0.** In a synthetic check, the GTK
  label stayed at **Battery 9/9 · Not charging** when only the external
  flag changed. Record the on-screen result separately. The monitor alone
  cannot pass the UI requirement.

## Physical sequence

1. **Wireless discharge.** With USB unplugged, connect over Bluetooth.
   Check for working input and `LIVE Bluetooth`. Record a starting sample,
   use the controller normally, then sample again. Note elapsed time, any
   change in level and the independent indication. A short unchanged interval
   cannot establish precision.
2. **USB charging.** Connect the data cable while below full. Verify
   `LIVE Usb` and working input. Record the transition, the independent
   indication of charging and a later sample. If Bluetooth remains active,
   record that separately and check the data connection before retrying.
3. **Full on external power.** Leave power connected until there is
   independent evidence of full charge or charging completion. Record the
   last charging sample and the first stable powered sample after completion.
   Check whether the UI distinguishes both flags. Mark full charge unverified
   if there is no independent indication.
4. **Return to battery.** Unplug the cable and resume Bluetooth. Compare
   the first fresh reading with the powered state. Check whether external
   power changes even when the level stays fixed. If available, repeat on
   Bluetooth with a charge-only cable and record the actual transport.
5. **Clear and refresh, once per transport.** Isolate one connection so
   the other cannot take over. Use **Disconnect**. Expect **Battery
   unavailable**, an empty meter and `power=unavailable`. Reconnect and
   verify that the UI stays clear while connecting, then reflects the new
   reading. Repeat for the other transport. Also try
   `systemctl --user restart ns2pro-daemon.service` with the UI open.
   A missed update or service loss breaks continuity. Repeat any transition
   that was missed.
6. **Incomplete data.** Whenever a live field is absent, look for **Battery
   unknown** or **Charging unknown** as appropriate. A real zero must remain
   distinct from missing data. Watch for stale values, fabricated precision
   or contradictory flags. If no such report occurs, keep that physical
   check pending. There is no need to drain the controller to zero.

## Results to copy into Linear

| Environment | Value |
| --- | --- |
| Date, Debian version, architecture, kernel, BlueZ | |
| Package version, source revision, SHA-256 | |
| Controller firmware if known, cable types | |
| Independent indicator, scale and comparison delay | |

Enter elapsed time and actual transport, the original level and mV, and
each flag independently. Use pass, fail or pending. Record absent fields
as unknown and disconnected readings as unavailable.

| Observation | Time / link | Level / mV | External / charging | UI label and meter | Independent evidence | Result |
| --- | --- | --- | --- | --- | --- | --- |
| Bluetooth discharge, initial | | | | | | Pending |
| Bluetooth discharge, later | | | | | | Pending |
| USB charging begins | | | | | | Pending |
| USB charging, later | | | | | | Pending |
| Full with power connected | | | | | | Pending |
| Return to battery on Bluetooth | | | | | | Pending |
| Bluetooth with charge-only cable, if available | | | | | | Pending |
| USB disconnect and reconnect | | | | | | Pending |
| Bluetooth disconnect and reconnect | | | | | | Pending |
| Daemon restart and fresh reading | | | | | | Pending |
| Missing level or charging data | | | | | | Pending |

### Unexpected reading

For each discrepancy, record the build, active transport, preceding and
following power fields, expected behavior, observed UI, independent evidence
and reproduction steps. Keep identifiers, device names, pairing information,
button history, raw packets, snapshots and journals out of the record.

Attach reviewed observations to ILC-24. Preserve a minimal sanitized case
with its provenance separately from synthetic examples. Reproduce confirmed
decoder errors with synthetic power bytes in the [decoder tests](../crates/ns2pro-protocol/tests/decode.rs)
or use a sanitized snapshot for a display regression. Never infer a raw
packet from the monitor. Link missing or misleading reporting as a blocker
of ILC-26. Update user documentation with verified transport-specific limits
after testing and repeat failures on a fixed build.
