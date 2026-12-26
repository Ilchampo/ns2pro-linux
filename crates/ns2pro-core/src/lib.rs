//! State for one controller. The caller handles discovery, report decoding
//! and timers, and tags each event with the session that produced it.
//!
//! ```
//! use ns2pro_core::{Button, Controller, Event, Report, Transport};
//!
//! let mut controller = Controller::default();
//! let session = controller.begin(Transport::Usb);
//! let mut report = Report::default();
//! report.buttons.set(Button::A, true);
//! controller.apply(&session, Event::Report(report));
//! assert!(controller.report().buttons.contains(Button::A));
//!
//! controller.apply(&session, Event::Disconnected);
//! assert_eq!(controller.report(), Report::default());
//! ```

mod report;

pub use report::{BatteryLevel, Button, Buttons, DPad, Power, Report, Stick};

use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Usb,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Disconnected,
    Connecting(Transport),
    Connected(Transport),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Report(Report),
    Disconnected,
    TimedOut,
    InitializationFailed,
}

/// Opaque identity of one connection attempt. Clone it for each event source.
/// Allocation identity stays unique for as long as any old callback holds it.
#[derive(Debug, Clone)]
pub struct Session(Arc<()>);

#[derive(Debug)]
struct Active {
    session: Session,
    transport: Transport,
    report: Option<Report>,
}

/// Owns at most one session. Dropping that session also drops its last report.
#[derive(Debug, Default)]
pub struct Controller {
    active: Option<Active>,
}

impl Controller {
    /// Start a fresh attempt, immediately retiring any previous session.
    #[must_use]
    pub fn begin(&mut self, transport: Transport) -> Session {
        let session = Session(Arc::new(()));

        self.active = Some(Active {
            session: session.clone(),
            transport,
            report: None,
        });

        session
    }

    /// Check cancellation before starting another operation on this session.
    pub fn is_current(&self, session: &Session) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(&a.session.0, &session.0))
    }

    /// Accept complete reports only from the current attempt. The first valid
    /// report establishes readiness. Returns false for a stale event.
    pub fn apply(&mut self, session: &Session, event: Event) -> bool {
        let Some(active) = &mut self.active else {
            return false;
        };

        if !Arc::ptr_eq(&active.session.0, &session.0) {
            return false;
        }

        match event {
            Event::Report(report) => active.report = Some(report),
            Event::Disconnected | Event::TimedOut | Event::InitializationFailed => {
                self.active = None;
            }
        }

        true
    }

    pub fn connection(&self) -> Connection {
        match &self.active {
            None => Connection::Disconnected,
            Some(active) if active.report.is_none() => Connection::Connecting(active.transport),
            Some(active) => Connection::Connected(active.transport),
        }
    }

    /// Neutral while disconnected or waiting for the first valid report.
    pub fn report(&self) -> Report {
        self.active
            .as_ref()
            .and_then(|a| a.report)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
