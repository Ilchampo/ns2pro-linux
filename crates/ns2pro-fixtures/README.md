# Synthetic Switch 2 Pro Controller reports

Run `cargo test -p ns2pro-fixtures --locked` to check the fixtures. Each case
from `ns2pro_fixtures::synthetic()` contains two inputs for one expected result.
Use `case.usb` for a USB read and `(case.characteristic, case.notification)`
for a Bluetooth LE notification. Compare each result independently with
`case.expected`. A rejected packet must leave controller state unchanged.

## Source and framing

All cases are hand-authored from the [Switch 2 report layouts and GATT UUIDs](https://github.com/ndeadly/switch2_controller_research/blob/a3306b473acff0d6844fb1e288883a3940df0baf/hid_reports.md).
The [Linux input driver](https://github.com/torvalds/linux/blob/v7.4/drivers/hid/hid-nintendo.c#L3670-L3675)
also documents the packed stick axes. The fixture tables specify wire bytes
and expected controls separately, without calling an encoder or decoder.

Names follow `synthetic/<hex report ID>/<scenario>`. A valid USB input
starts with the ID and carries 63 payload bytes. Bluetooth identifies the
layout by UUID and starts directly with the counter. For example,
`synthetic/09/button-GL` starts with `09 42 18 00 00 08` over USB and
`42 18 00 00 08` in the notification. Each case is an independent snapshot.

| Cases | Expected result |
| --- | --- |
| `05` common and `09` Pro | Idle, each of the 17 buttons, all eight D-pad directions, one count either side of stick center, both extremes and an asymmetric position |
| `05` power | Zero voltage and no usable charge reading represent missing telemetry in these fixtures. All three power fields are unknown. |
| `09` power | Default 6/9 on battery, empty 0/9, charging 3/9 or full 9/9 on external power |
| `short-stick` | Reject either layout cut off inside the right stick |
| `07/wrong-device` | Reject a left Joy-Con 2 ID or UUID even with a full Pro payload |
| `09/motion-overflow` | Reject 41 declared motion bytes in a 40-byte field |

For uncalibrated stick tests, subtract the nominal center of 2048 from
each unsigned 12-bit axis. The expected range is −2048 through 2047, with
positive X right and positive Y up. The asymmetric case exercises both
halves of each shared byte.

These are synthetic conventions pending hardware validation. Keep future
sanitized captures in a separate dataset with their own provenance. Preserve
the original synthetic cases when adding regressions from actual devices.
