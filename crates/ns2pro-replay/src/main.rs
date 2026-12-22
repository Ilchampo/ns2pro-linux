use std::process::ExitCode;

use ns2pro_core::{Button, Connection, Controller, Transport};
use ns2pro_replay::replay;

fn main() -> ExitCode {
    for (name, transport) in [
        ("USB", Transport::Usb),
        ("Bluetooth LE", Transport::Bluetooth),
    ] {
        println!("Simulated {name}");
        if let Err(error) = replay(transport, print_step) {
            eprintln!("{transport:?} replay failed at {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn print_step(step: &str, controller: &Controller) {
    let report = controller.report();
    let state = controller.connection();
    let status = match state {
        Connection::Connecting(_) => "connecting",
        Connection::Connected(_) => "connected",
        Connection::Disconnected => "disconnected",
    };
    let a = if report.buttons.contains(Button::A) {
        "down"
    } else {
        "up"
    };
    let stick = report.left_stick;
    let battery = report.power.level.map_or_else(
        || "unknown".to_owned(),
        |level| format!("{}/{}", level.remaining(), level.capacity()),
    );
    println!(
        "  {step} -> {status} A={a} left=({},{}) battery={battery}",
        stick.x, stick.y
    );
}
