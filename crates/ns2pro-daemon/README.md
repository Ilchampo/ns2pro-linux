# NS2Pro per-user daemon

From the repository root, run `cargo run --locked -p ns2pro-daemon` as your
desktop user. The daemon claims one name on the session bus. A second copy
exits with an error. Press Ctrl+C to stop the foreground process.

This build supports replay only. Both live backends report unavailable.
It opens no controller devices, sends no game input and stores no pairing
information. Clients can join and leave without affecting playback.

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
