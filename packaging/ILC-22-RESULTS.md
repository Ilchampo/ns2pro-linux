# Wired USB results · December 28, 2026

**Partial result.** Physical A pressed and released correctly in both the
NS2Pro input tester and the independent SDL test after a manual connection.
Automatic startup failed, and SDL counted two controllers for one physical pad.

## Environment

| Item | Observed |
| --- | --- |
| Controller | Official Switch 2 Pro Controller over a USB data cable. Firmware unknown. |
| Desktop | Debian 13.8 amd64, kernel `6.12.122+deb13-amd64`, Steam closed, no Bluetooth controller connection detected |
| Package | `0.1.0~preview1+1798378575` from [ILC-87](https://github.com/Ilchampo/ns2pro-linux/commit/79a8df3f3f879c2a11d4a1d692414aa710063448) |
| Package SHA-256 | `c73e13f73be012700195ce7f728425e34b388fe01478aea2fdbfea796b28ecef` |
| SDL client and library | Debian `2.32.4+dfsg-1` |
| Service | One packaged daemon in live mode under the desktop account |

## Daemon running before attachment

| Step | Result | Observation |
| --- | --- | --- |
| Unplugged baseline | Pass | SDL reported zero controllers and zero joysticks before each attempt. |
| First attachment | Fail | The daemon decoded a USB report but could not create the virtual gamepad. It reported `OutputDenied` and returned to disconnected with neutral controls and cleared power. The joystick count peaked at one. |
| Second attachment | Fail | With temporary virtual input access, the daemon reported `HidrawDenied`. A did not register. The HID device was readable when checked shortly afterward. |
| Manual retry on the same cable | Connected | One Connect request reached USB Ready without another permission change. |
| Single gamepad | Fail | The joystick count peaked at two. Linux exposed a physical and a virtual joystick. SDL reported two mapped controllers and two joysticks. |
| Physical A after manual retry | Pass | Both windows showed the press and release. This observation does not establish how many devices delivered the action. |

Track automatic startup in [ILC-89](https://linear.app/ilchampo/issue/ILC-89)
and duplicate gamepads in [ILC-88](https://linear.app/ilchampo/issue/ILC-88).
The native device advertised three of the six axis codes the daemon checks.
The cause of the transient access failure remains unconfirmed.

## Remaining checks

Resume the [wired procedure](WIRED.md) with the controller attached before
the daemon starts. Check the device count through the first usable input.
Complete the remaining buttons, D-pad and stick tests, then unplug while
holding A and verify recovery after reconnecting. Repeat both startup orders
after the fixes.
