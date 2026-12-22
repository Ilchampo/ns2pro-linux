# NS2Pro per-user daemon

From the repository root, run `cargo run --locked -p ns2pro-daemon` as your
desktop user. The daemon claims one name on the session bus. A second copy
exits with an error. Press Ctrl+C to stop the foreground process.

This build supports replay only. Both live backends report unavailable.
It opens no physical controllers and stores no pairing information.
By default, replay sends no input to games. Clients can join and leave
without affecting playback.

## Try it with busctl

In another terminal in the same desktop session, define a shell helper for
the [controller interface](../ns2pro-dbus). Each call is a separate client.

```sh
controller_call() {
  busctl --user call io.github.Ilchampo.NS2Pro1 /io/github/Ilchampo/NS2Pro1 \
    io.github.Ilchampo.NS2Pro1.Controller "$@"
}
controller_call StartSimulation u 0
controller_call GetSnapshot
```

Use `0` for USB or `1` for Bluetooth LE. Run `controller_call StopSimulation`
during playback to cancel it. To see all the signals, start
`busctl --user monitor io.github.Ilchampo.NS2Pro1` before replay.

The service presents each verified [CLI replay](../ns2pro-replay) step for
250 ms. The rejected packet repeats the previous input. Disconnect and timeout
clear controls and battery while the source remains replay. After the final
disconnect or cancellation the service returns to idle live state.

Publishing uses a bounded queue of 32 snapshots. If delivery stalls, the
oldest queued snapshot is evicted so playback can continue. On a revision
gap, discard stale state and subscribe again as described in the interface
guide. SIGTERM and SIGINT stop playback and allow up to two seconds to send
pending state. Always clear the display on service loss.

## Linux gamepad mapping

The output slot prefers native gamepad input. A live backend must confirm
that the selected controller is connected and lacks usable native input
before the daemon creates a [uinput](https://docs.kernel.org/input/uinput.html)
fallback. An unknown result, native takeover or disconnection releases the
slot. Live detection will come with the USB and Bluetooth backends.

The GTK tester keeps the physical Nintendo labels. The virtual gamepad
uses [Linux button positions](https://docs.kernel.org/input/gamepad.html).
Each changed control produces one event. Simultaneous changes share a
`SYN_REPORT`. Repeated reports and battery changes produce no events.

| Nintendo control | Linux output |
| --- | --- |
| A, B, X, Y | `BTN_EAST`, `BTN_SOUTH`, `BTN_NORTH`, `BTN_WEST` |
| D-pad | `ABS_HAT0X`, `ABS_HAT0Y` from −1 to 1, left and up negative, diagonals use both axes |
| Left and right sticks | `ABS_X`, `ABS_Y` and `ABS_RX`, `ABS_RY`, centered at 0, advertised range ±2048, up negative |
| Stick clicks | `BTN_THUMBL`, `BTN_THUMBR` |
| L, R | `BTN_TL`, `BTN_TR` |
| ZL, ZR | Digital `BTN_TL2`, `BTN_TR2` |
| −, +, Home | `BTN_SELECT`, `BTN_START`, `BTN_MODE` |
| Capture, C, GL, GR | `BTN_TRIGGER_HAPPY1` through `BTN_TRIGGER_HAPPY4` in order. Games may need manual bindings. |

## Virtual gamepad test in an isolated VM

Use a disposable Debian 13 amd64 VM without input forwarding to the host.
The development flag allows **any client on the daemon's session bus** to
trigger scripted game input. Leave it out of the systemd unit. In the guest,
load the `uinput` module if needed and give only the test user read/write
access to `/dev/uinput`. Run the daemon as that user. If access is denied,
check the device permissions or restart without the flag for ordinary replay.

1. Install `evtest` in the guest. In a separate guest terminal with permission
   to read the test device, start this observer before each run.

   ```sh
   while :; do
     for node in /sys/class/input/event*; do
       [ "$(cat "$node/device/name" 2>/dev/null)" = "NS2Pro Virtual Gamepad" ] || continue
       evtest "/dev/input/${node##*/}"
     done
     sleep 0.02
   done
   ```

2. Start the ordinary daemon and use the `controller_call` helper above for
   each transport. The observer should remain silent. Stop the daemon.
3. Run `cargo run --locked -p ns2pro-daemon -- --replay-uinput` and repeat.
   Each replay should create one device. Expect five frames in order — A
   down, left X at 1024, A up with X centered on disconnect, A down again,
   then A up on timeout. The slot stays neutral between scripted attempts
   and disappears at the end. `evtest` may report “No such device” on removal.
4. Repeat and cancel with `StopSimulation` or terminate the daemon while A
   is down. Check for neutral controls and device removal. An output failure
   stops replay, attempts a full reset and closes the device even if the reset
   fails. Unit tests simulate failed writes without requiring input access.

## Optional systemd user unit

Stop the foreground process first. For a local development install with the
standard user paths, run the following from the repository root.

```sh
cargo build --release --locked -p ns2pro-daemon
install -Dm755 target/release/ns2pro-daemon "$HOME/.local/bin/ns2pro-daemon"
install -Dm644 systemd/ns2pro-daemon.service "$HOME/.config/systemd/user/ns2pro-daemon.service"
systemctl --user daemon-reload
systemctl --user enable --now ns2pro-daemon.service
systemctl --user status ns2pro-daemon.service
```

The unit starts with desktops that activate `graphical-session.target`.
Use `systemctl --user restart ns2pro-daemon.service` after updating the binary.
To stop it and disable autostart, run
`systemctl --user disable --now ns2pro-daemon.service`.

## Tests

`cargo test --locked -p ns2pro-daemon` runs a disposable session bus and real
daemon processes. It needs Debian's `dbus-daemon` package. It does not install
the unit or change the user's bus environment.
