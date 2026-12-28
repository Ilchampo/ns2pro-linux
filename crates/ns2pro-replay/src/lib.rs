//! Shared, hardware-free scenario for the CLI and per-user service.

use ns2pro_core::{Connection, Controller, Event, Report, Transport};
use ns2pro_fixtures::{Rejection, replay_frames};
use ns2pro_protocol::{DecodeError, decode_ble, decode_usb};

/// Visit each verified state in order. The caller controls the display timing.
pub fn replay(
    transport: Transport,
    mut observe: impl FnMut(&str, &Controller),
) -> Result<(), String> {
    let mut controller = Controller::default();
    let frames = replay_frames();

    let mut check = |step: &str, controller: &Controller, connection, expected| {
        let report = controller.report();
        let state = controller.connection();

        if state != connection || report != expected {
            return Err(format!(
                "{step} expected {connection:?} {expected:?}, got {state:?} {report:?}"
            ));
        }

        observe(step, controller);
        Ok::<_, String>(())
    };

    // Reuse the same controller across attempts so leaked state is visible.
    for (start, packets, end) in [
        ("connect", &frames[..], Event::Disconnected),
        ("reconnect", &frames[..2], Event::TimedOut),
        ("reconnect", &frames[..1], Event::Disconnected),
    ] {
        let session = controller.begin(transport);
        let mut expected = Report::default();

        check(
            start,
            &controller,
            Connection::Connecting(transport),
            expected,
        )?;

        for packet in packets {
            let decoded = match transport {
                Transport::Usb => decode_usb(&packet.usb),
                Transport::Bluetooth => decode_ble(packet.characteristic, &packet.notification),
            };

            let name = &packet.name;
            let step = match (decoded, packet.expected) {
                (Ok(report), Ok(want)) => {
                    if !controller.apply(&session, Event::Report(report)) {
                        return Err(format!("{name} was ignored"));
                    }

                    expected = want;
                    name.as_str()
                }
                // A rejected packet must leave the last valid state intact.
                (Err(DecodeError::InvalidMotionLength(41)), Err(Rejection::Malformed)) => {
                    "reject malformed packet"
                }
                (result, want) => return Err(format!("{name} expected {want:?}, got {result:?}")),
            };

            check(
                step,
                &controller,
                Connection::Connected(transport),
                expected,
            )?;
        }

        if !controller.apply(&session, end) {
            return Err(format!("{end:?} was ignored"));
        }

        check(
            if end == Event::TimedOut {
                "timeout"
            } else {
                "disconnect"
            },
            &controller,
            Connection::Disconnected,
            Report::default(),
        )?;
    }

    Ok(())
}
