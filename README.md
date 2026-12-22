# NS2Pro Linux

NS2Pro Linux is a Rust project for the Nintendo Switch 2 Pro Controller on
**Debian 13 (trixie) amd64**. The goal is a background service and desktop app
for USB and Bluetooth gameplay, connection management, battery status and live
input testing.

## What works today

The workspace contains one library, [`hid-descriptor`](crates/hid-descriptor).
It parses short and long HID report descriptor items, interprets global and
local state, and reports malformed input. The daemon, desktop app and live
controller support are still planned.

## Build and test on Debian 13

### Install development tools

Run these commands as root on a clean Debian system, or prefix each with
`sudo` if your account has access.

```sh
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates git build-essential rustc cargo rustfmt rust-clippy
```

`build-essential` provides the C toolchain Rust uses to link the test binaries.
If Cargo cannot find the linker, check that `cc --version` works.

These are development dependencies. There is no runtime package yet.
The tests run without a controller, Bluetooth service or access to input devices.

### Check a fresh checkout

Run the following as a regular user. The first build needs network access to
download the dependencies pinned in [Cargo.lock](Cargo.lock).

```sh
git clone https://github.com/Ilchampo/ns2pro-linux.git
cd ns2pro-linux
cargo build --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked
```

In a clean Debian 13 amd64 container, all nine parser tests passed and
Clippy reported no warnings. The tested Debian packages provided Rust 1.85.1,
Cargo 1.85.1, rustfmt 1.8.0, Clippy 0.1.85 and GCC 14.2.0.

## License

[GPL-3.0-or-later](LICENSE)
