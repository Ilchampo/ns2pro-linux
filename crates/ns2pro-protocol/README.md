# Switch 2 Pro input decoding

Pass a complete HID read to `decode_usb`, including the leading report ID.
For Bluetooth LE, pass the GATT characteristic UUID and notification value
to `decode_ble`. Both entry points return `Result<Report, DecodeError>`.
Apply only a successful snapshot to the current controller session.

| Layout | USB ID | BLE UUID constant | Power data |
| --- | --- | --- | --- |
| Common | `0x05` | `COMMON_UUID` | Nonzero battery voltage in millivolts and recognized charging states |
| Pro Controller | `0x09` | `PRO_UUID` | Native 0–9 battery level, external power and charging flags |

Both layouts use a 63-byte payload. The common report has no explicit level
or external power flag. These stay unknown even over USB. We interpret
`0x34` as charging and `0x20` as no longer charging. Other codes are unknown.
The Pro report preserves zero as empty. Neither layout yields a percentage.

The [report layouts](https://github.com/ndeadly/switch2_controller_research/blob/a3306b473acff0d6844fb1e288883a3940df0baf/hid_reports.md)
use different button positions and packed 12-bit stick axes. We keep Nintendo
labels and subtract 2048 from each raw axis, with positive Y up. The nominal
center, fixed lengths and common charge codes still need hardware validation.

Invalid framing, conflicting D-pad directions, levels above nine and motion
lengths exceeding the 40-byte field return errors before any state changes.
Run `cargo test -p ns2pro-protocol --locked` for both transports.

## Why the decoder is local

We evaluated [ns2pro-proto 0.4.1](https://docs.rs/ns2pro-proto/0.4.1/ns2pro_proto/)
in a separate Rust 1.100.1 build. Its minimum Rust version is 1.88, above
Debian 13's packaged 1.85.1. Its common BLE parser also accepts the equivalent
USB payload after removing the ID. It does not decode the Pro `0x09` layout.

We passed the [common fixtures](../ns2pro-fixtures) to `parse_common_report`
with default calibration, matched physical button labels and centered both
sticks. All 29 valid cases matched on controls and the short input was rejected.
All 29 missing power readings became full batteries on external power. The
local decoder keeps those fields unknown and handles both layouts on the
existing Debian toolchain.
