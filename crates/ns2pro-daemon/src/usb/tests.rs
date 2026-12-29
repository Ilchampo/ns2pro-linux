use super::*;
use ns2pro_dbus::{Availability, Button, ServiceError, Snapshot};
use std::{cell::RefCell, collections::VecDeque, fs, io, os::unix::fs::symlink, rc::Rc};

fn port(instance: &str) -> hidraw::Port {
    hidraw::Port {
        node: "/dev/hidraw7".into(),
        hid: instance.into(),
        bus: 1,
        address: 4,
    }
}

#[test]
fn class_walk_requires_exact_usb_identity_and_controller_interface() {
    let root = std::env::temp_dir().join(format!("ns2pro-sysfs-{}", std::process::id()));
    fs::create_dir(&root).unwrap();

    let class = root.join("class");
    let usb = root.join("1-3");
    let interface = usb.join("1-3:1.0");
    let hid = interface.join("0003:057E:2069.0001");
    fs::create_dir_all(&hid).unwrap();
    fs::create_dir_all(class.join("hidraw7")).unwrap();
    symlink(&hid, class.join("hidraw7/device")).unwrap();

    let fields = [
        (usb.join("idVendor"), "057e", "045e"),
        (usb.join("idProduct"), "2069", "2009"),
        (usb.join("busnum"), "1", "invalid"),
        (usb.join("devnum"), "4", "invalid"),
        (interface.join("bInterfaceNumber"), "00", "01"),
        (interface.join("bInterfaceClass"), "03", "ff"),
        (interface.join("bInterfaceSubClass"), "00", "01"),
        (interface.join("bInterfaceProtocol"), "00", "02"),
        (
            hid.join("uevent"),
            "HID_ID=0003:0000057E:00002069",
            "HID_ID=0006:0000057E:00002069",
        ),
    ];
    for (path, good, _) in &fields {
        fs::write(path, format!("{good}\n")).unwrap();
    }

    let scan = || hidraw::list_hidraw_class(&class).unwrap();
    assert_eq!(
        scan(),
        [port(hid.canonicalize().unwrap().to_str().unwrap())]
    );

    for (path, good, bad) in &fields {
        fs::write(path, bad).unwrap();
        assert!(scan().is_empty(), "{path:?}");
        fs::write(path, good).unwrap();
    }

    fs::remove_dir_all(&usb).unwrap();
    assert!(scan().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_the_vendor_interface_with_both_bulk_directions_qualifies() {
    use linux::bulk_pair;
    use rusb::Direction::*;

    let endpoints = [(Out, 3), (In, 0x85)];
    let vendor = (0xff, 0, 0);

    assert_eq!(bulk_pair(vendor, 0, endpoints.into_iter()), Some((0x85, 3)));
    assert_eq!(bulk_pair(vendor, 1, endpoints.into_iter()), None);

    for class in [(3, 0, 0), (0xff, 1, 0), (0xff, 0, 1)] {
        assert_eq!(bulk_pair(class, 0, endpoints.into_iter()), None);
    }

    for ep in endpoints {
        assert_eq!(bulk_pair(vendor, 0, [ep].into_iter()), None);
    }
}

#[derive(Default)]
struct Trace {
    removed: bool,
    native_probes: VecDeque<Result<NativeInput>>,
    claims: usize,
    writes: Vec<Vec<u8>>,
    released: bool,
    closed: bool,
}

type Log = Rc<RefCell<Trace>>;

struct Script {
    log: Log,
    native: Result<NativeInput>,
    native_after_read: Option<Result<NativeInput>>,
    reads: VecDeque<Result<Vec<u8>>>,
    claim_error: Option<Error>,
    reply_error: Option<Error>,
}

impl Script {
    fn new(log: &Log) -> Self {
        Self {
            log: log.clone(),
            native: Ok(NativeInput::Unavailable),
            native_after_read: None,
            reads: [Err(Error::Timeout)].into(),
            claim_error: None,
            reply_error: None,
        }
    }
}

fn open_once(script: Script) -> impl FnMut() -> Result<Script> {
    let mut reader = Some(script);
    move || Ok(reader.take().expect("unexpected HID reopen"))
}

fn unexpected_retry(_: Duration) {
    panic!("unexpected access retry");
}

fn run_script(
    script: Script,
    current: impl Fn() -> bool,
    publish: impl FnMut(Report, NativeInput) -> Result<()>,
) -> Result<()> {
    stream(open_once(script), current, |_| {}, publish)
}

impl Drop for Script {
    fn drop(&mut self) {
        self.log.borrow_mut().closed = true;
    }
}

struct Claim(Log, Option<Error>);

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.borrow_mut().released = true;
    }
}

impl Input for Script {
    type Claim = Claim;

    fn claim(&self) -> Result<Claim> {
        self.log.borrow_mut().claims += 1;
        if let Some(error) = self.claim_error {
            return Err(error);
        }

        Ok(Claim(self.log.clone(), self.reply_error))
    }

    fn present(&self) -> bool {
        !self.log.borrow().removed
    }

    fn native(&self) -> Result<NativeInput> {
        self.log
            .borrow_mut()
            .native_probes
            .pop_front()
            .unwrap_or(self.native)
    }

    fn read(&mut self, timeout: Duration, buf: &mut [u8]) -> Result<usize> {
        assert!(timeout <= TIMEOUT);
        let data = self.reads.pop_front().expect("unexpected read")?;
        if let Some(native) = self.native_after_read.take() {
            self.native = native;
        }

        buf[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }
}

impl Config for Claim {
    fn write(&mut self, packet: &[u8]) -> Result<usize> {
        self.0.borrow_mut().writes.push(packet.to_vec());
        Ok(packet.len())
    }

    fn reply(&mut self, buf: &mut [u8]) -> Result<usize> {
        let trace = self.0.borrow();
        let sent = trace.writes.last().unwrap();
        buf[..8].copy_from_slice(&[sent[0], 1, 0, sent[3], 0, 0xf8, 0, 0]);

        if trace.writes.len() == 2 {
            match self.1 {
                Some(Error::Protocol) => buf[1] = 4, // NACK
                Some(error) => return Err(error),
                None => {}
            }
        }

        Ok(8)
    }
}

fn held() -> ns2pro_fixtures::Case {
    ns2pro_fixtures::synthetic()
        .into_iter()
        .find(|case| {
            case.usb[0] == 9
                && case
                    .expected
                    .is_ok_and(|r| r.buttons.contains(ns2pro_core::Button::A))
        })
        .unwrap()
}

#[test]
fn first_report_uses_native_input_status_after_the_read() {
    for needs_configuration in [false, true] {
        for (initial, after_read) in [
            (NativeInput::Unavailable, Ok(NativeInput::Usable)),
            (NativeInput::Usable, Ok(NativeInput::Unavailable)),
            (NativeInput::Unavailable, Err(Error::NativeDenied)),
        ] {
            let log = Log::default();
            let mut script = Script::new(&log);
            script.native = Ok(initial);
            script.native_after_read = Some(after_read);

            if !needs_configuration {
                script.reads.clear(); // Already streaming, no initial timeout.
            }
            script.reads.extend([Ok(held().usb), Err(Error::Removed)]);

            let mut published = Vec::new();
            let result = run_script(
                script,
                || true,
                |_, native| {
                    published.push(native);
                    Ok(())
                },
            );

            assert_eq!(log.borrow().claims, usize::from(needs_configuration));
            match after_read {
                Ok(native) => {
                    assert_eq!(published, [native]);
                    assert_eq!(result, Err(Error::Removed));
                }
                Err(error) => {
                    assert!(published.is_empty());
                    assert_eq!(result, Err(error));
                }
            }
        }
    }
}

#[test]
fn silent_controller_configures_once_then_only_decoded_reports_reach_output() {
    let log = Log::default();
    let mut script = Script::new(&log);
    let case = held();
    script
        .reads
        .extend([Ok(vec![9; 63]), Ok(case.usb), Err(Error::Removed)]);

    let mut received = Vec::new();
    let result = run_script(
        script,
        || true,
        |report, native| {
            assert!(log.borrow().released);
            received.push((report, native));
            Ok(())
        },
    );

    assert_eq!(result, Err(Error::Removed));
    assert_eq!(
        received,
        [(case.expected.unwrap(), NativeInput::Unavailable)]
    );

    let trace = log.borrow();
    assert_eq!(trace.claims, 1);
    assert!(trace.closed);
    assert_eq!(
        trace.writes,
        [
            vec![12, 0x91, 0, 2, 0, 4, 0, 0, 3, 0, 0, 0],
            vec![12, 0x91, 0, 4, 0, 4, 0, 0, 3, 0, 0, 0],
            vec![3, 0x91, 0, 10, 0, 4, 0, 0, 9, 0, 0, 0],
            vec![
                3, 0x91, 0, 13, 0, 8, 0, 0, 1, 0, 255, 255, 255, 255, 255, 255
            ],
        ]
    );
}

#[test]
fn failures_release_every_acquired_resource_without_publishing() {
    for fault in [
        Error::Busy,
        Error::Missing,
        Error::Denied,
        Error::Removed,
        Error::Protocol,
        Error::Timeout,
        Error::Io,
    ] {
        let log = Log::default();
        let mut script = Script::new(&log);
        let claimed = match fault {
            Error::Busy | Error::Missing | Error::Denied => {
                script.claim_error = Some(fault);
                false
            }
            Error::Timeout => {
                script.reads.extend([Ok(vec![9; 65]), Err(Error::Timeout)]);
                true
            }
            _ => {
                script.reply_error = Some(fault);
                true
            }
        };

        assert_eq!(
            run_script(script, || true, |_, _| panic!("premature input")),
            Err(fault)
        );

        let trace = log.borrow();
        assert!(trace.closed);
        assert_eq!(trace.released, claimed);
        assert_eq!(
            trace.writes.len(),
            if !claimed {
                0
            } else if fault == Error::Timeout {
                4
            } else {
                2
            }
        );
    }
}

#[test]
fn unknown_native_access_and_cancellation_never_enable_fallback() {
    let log = Log::default();
    let mut script = Script::new(&log);
    script.native = Err(Error::Denied);

    assert_eq!(
        run_script(script, || true, |_, _| panic!()),
        Err(Error::Denied)
    );
    assert!(log.borrow().closed);
    assert_eq!(log.borrow().claims, 0);

    let log = Log::default();
    assert_eq!(
        run_script(
            Script::new(&log),
            || log.borrow().writes.is_empty(),
            |_, _| panic!()
        ),
        Err(Error::Cancelled)
    );

    let trace = log.borrow();
    assert!(trace.released && trace.closed);
    assert_eq!(trace.writes.len(), 1);
}

fn service() -> (Playback, async_channel::Receiver<Snapshot>) {
    let (updates, changes) = async_channel::bounded(32);
    let (ticks, _) = async_channel::bounded(1);
    (Playback::new(updates, ticks, crate::Mode::Live), changes)
}

#[test]
fn output_failure_retires_usb_even_when_only_native_availability_changed() {
    use io::ErrorKind;

    let report = ns2pro_protocol::decode_usb(&held().usb).unwrap();
    for (kind, error, issue, availability) in [
        (
            ErrorKind::PermissionDenied,
            Error::OutputDenied,
            UsbIssue::OutputDenied,
            Availability::PermissionDenied,
        ),
        (
            ErrorKind::NotFound,
            Error::OutputMissing,
            UsbIssue::OutputMissing,
            Availability::Unavailable,
        ),
        (
            ErrorKind::BrokenPipe,
            Error::Output,
            UsbIssue::Output,
            Availability::Unavailable,
        ),
    ] {
        let (mut s, changes) = service();
        Catalog::default().refresh(vec![port("first")], &mut s);
        let (id, session) = s.usb_request().unwrap();
        s.usb_report(&session, report, NativeInput::Usable).unwrap();
        assert_eq!(s.current.usb, Availability::Ready);
        assert!(s.current.input.pressed.contains(&Button::A));
        while changes.try_recv().is_ok() {}

        s.gamepad.fail_writes(kind);
        assert_eq!(
            s.usb_report(&session, report, NativeInput::Unavailable),
            Err(error)
        );
        assert_eq!(s.usb_issue, Some(issue));

        let idle = changes.try_recv().unwrap();
        assert_eq!(idle.usb, availability);
        assert!(idle.active.is_none());
        assert_eq!(idle.input, Snapshot::default().input);
        assert!(s.usb_request().is_none());

        s.connect(id).unwrap();
        assert_eq!(
            s.usb_report(&session, report, NativeInput::Unavailable),
            Err(Error::Cancelled)
        );
        assert!(s.usb_issue.is_none());
        assert_eq!(s.current.input, Snapshot::default().input);
    }
}

#[test]
fn cold_start_native_stream_timeout_and_replug_invalidate_old_handles() {
    let (mut service, changes) = service();
    let mut catalog = Catalog::default();

    catalog.refresh(vec![port("first")], &mut service);
    let (id, session) = service.usb_request().unwrap();
    let connecting = changes.try_recv().unwrap();
    assert!(!connecting.active.unwrap().connected);
    assert_eq!(connecting.usb, Availability::Unavailable);
    assert!(matches!(
        service.start(Transport::Usb),
        Err(ServiceError::Busy(_))
    ));

    let log = Log::default();
    let mut script = Script::new(&log);
    script.native = Ok(NativeInput::Usable);
    script.reads = [Ok(held().usb), Ok(vec![9]), Err(Error::Timeout)].into();
    let state = Mutex::new(service);
    let fault = connect(&state, &session, open_once(script), unexpected_retry).unwrap_err();
    assert_eq!(fault, Error::Timeout);
    assert_eq!(log.borrow().claims, 0);
    assert!(log.borrow().closed);

    let mut service = state.into_inner().unwrap();
    let ready = changes.try_recv().unwrap();
    assert_eq!(ready.usb, Availability::Ready);
    assert!(ready.active.unwrap().connected);
    assert!(ready.input.pressed.contains(&Button::A));

    service.usb_failed(&session, fault);
    let idle = changes.try_recv().unwrap();
    assert_eq!(idle.input, Snapshot::default().input);
    assert!(idle.active.is_none());

    catalog.refresh(vec![port("first")], &mut service);
    assert!(service.usb_request().is_none()); // no retry loop

    service.connect(id).unwrap();
    let (_, pending) = service.usb_request().unwrap();
    catalog.refresh(vec![], &mut service);
    assert!(!service.usb_current(&pending));
    assert!(service.current.devices.is_empty());

    catalog.refresh(vec![port("second")], &mut service);
    let (new_id, new_session) = service.usb_request().unwrap();
    assert_ne!(id, new_id);
    assert_eq!(
        service.usb_report(&pending, Report::default(), NativeInput::Usable),
        Err(Error::Cancelled)
    );
    service.usb_failed(&pending, Error::Removed);
    assert!(service.usb_current(&new_session));

    service.usb_failed(&new_session, Error::Denied);
    assert_eq!(service.current.usb, Availability::PermissionDenied);
    assert!(matches!(
        service.connect(id),
        Err(ServiceError::UnknownDevice(_))
    ));

    service.connect(new_id).unwrap();
    service.disconnect().unwrap();
    catalog.refresh(vec![port("second")], &mut service);
    assert!(service.usb_request().is_none());

    service.connect(new_id).unwrap();
    service.shutdown();
    assert!(service.stopping());
    assert!(service.current.active.is_none());
}

#[test]
fn one_scan_can_replace_a_pending_attempt_on_the_same_hidraw_node() {
    let (mut service, changes) = service();
    let mut catalog = Catalog::default();
    catalog.refresh(vec![], &mut service);
    assert!(changes.is_empty());

    catalog.refresh(vec![port("first")], &mut service);
    let (id, first) = service.usb_request().unwrap();
    changes.try_recv().unwrap();

    catalog.refresh(vec![port("replacement")], &mut service);
    assert!(changes.try_recv().unwrap().active.is_none());
    let next = changes.try_recv().unwrap().active.unwrap();
    assert!(!next.connected);
    assert_ne!(next.device_id, Some(id));
    assert!(!service.usb_current(&first));
}

#[test]
fn hotplug_initializes_then_unplug_clears_held_controls_and_power() {
    let (mut service, changes) = service();
    let mut catalog = Catalog::default();
    catalog.refresh(vec![], &mut service);
    catalog.refresh(vec![port("attached")], &mut service);
    let (_, session) = service.usb_request().unwrap();

    let log = Log::default();
    let mut script = Script::new(&log);
    script.native = Ok(NativeInput::Usable);
    script.reads.extend([Ok(held().usb), Err(Error::Removed)]);

    let state = Mutex::new(service);
    let fault = connect(&state, &session, open_once(script), unexpected_retry).unwrap_err();
    assert_eq!(fault, Error::Removed);
    state.lock().unwrap().usb_failed(&session, fault);
    assert!(log.borrow().released && log.borrow().closed);
    assert_eq!(changes.try_recv().unwrap().usb, Availability::Unavailable);

    let active = changes.try_recv().unwrap();
    assert_eq!(active.usb, Availability::Ready);
    assert!(active.input.level.is_some());
    assert!(active.input.pressed.contains(&Button::A));

    let removed = changes.try_recv().unwrap();
    assert_eq!(
        removed,
        Snapshot {
            revision: 3,
            ..Snapshot::default()
        }
    );
}

#[test]
fn permission_failures_identify_the_operation_and_clear_on_retry() {
    let (mut s, _changes) = service();
    let mut catalog = Catalog::default();
    catalog.refresh(vec![port("first")], &mut s);
    let (id, _) = s.usb_request().unwrap();

    for (error, issue) in [
        (
            Error::from(io::Error::from(io::ErrorKind::PermissionDenied)),
            UsbIssue::HidrawDenied,
        ),
        (Error::NativeDenied, UsbIssue::NativeDenied),
        (
            Error::from(rusb::Error::Access),
            UsbIssue::ConfigurationDenied,
        ),
        (Error::OutputDenied, UsbIssue::OutputDenied),
        (Error::OutputMissing, UsbIssue::OutputMissing),
    ] {
        let (_, session) = s.usb_request().unwrap();
        s.usb_failed(&session, error);
        assert_eq!(s.usb_issue, Some(issue));
        assert_eq!(s.current.input, Snapshot::default().input);

        let expected = if error == Error::OutputMissing {
            Availability::Unavailable
        } else {
            Availability::PermissionDenied
        };
        assert_eq!(s.current.usb, expected);

        s.connect(id).unwrap();
        assert!(s.usb_issue.is_none());
    }
}

#[test]
fn delayed_hid_access_starts_one_stream_without_replugging() {
    let (mut service, changes) = service();
    let mut catalog = Catalog::default();
    catalog.refresh(vec![port("attached")], &mut service);
    let (_, session) = service.usb_request().unwrap();
    let state = Mutex::new(service);
    let log = Log::default();
    let mut script = Script::new(&log);
    script.native = Ok(NativeInput::Usable);
    script.reads.extend([Ok(held().usb), Err(Error::Removed)]);

    let mut opens = [Err(Error::Denied), Err(Error::Denied), Ok(script)].into_iter();
    let mut waits = Vec::new();
    let result = connect(
        &state,
        &session,
        || opens.next().expect("stream must not restart"),
        |delay| {
            let service = state
                .try_lock()
                .expect("never sleep under the service lock");
            assert!(service.usb_current(&session));
            assert!(service.usb_issue.is_none());
            waits.push(delay);
        },
    );

    assert_eq!(result, Err(Error::Removed));
    assert_eq!(waits, [SCAN; 2]);
    assert_eq!(log.borrow().claims, 1);
    assert_eq!(changes.try_recv().unwrap().usb, Availability::Unavailable);
    let ready = changes.try_recv().unwrap();
    assert_eq!(ready.usb, Availability::Ready);
    assert!(ready.input.pressed.contains(&Button::A));
    assert!(changes.is_empty());
}

#[test]
fn permanent_hid_denial_stops_until_an_explicit_retry() {
    let (mut service, _changes) = service();
    let mut catalog = Catalog::default();
    catalog.refresh(vec![port("attached")], &mut service);
    let (id, session) = service.usb_request().unwrap();
    let state = Mutex::new(service);
    let mut elapsed = Duration::ZERO;
    let result = connect::<Script>(
        &state,
        &session,
        || Err(Error::Denied),
        |delay| {
            elapsed += delay;
            assert!(elapsed <= Duration::from_secs(1));
        },
    );

    assert_eq!(result, Err(Error::Denied));
    assert_eq!(elapsed, Duration::from_secs(1));
    let mut service = state.into_inner().unwrap();
    service.usb_failed(&session, result.unwrap_err());
    catalog.refresh(vec![port("attached")], &mut service);
    assert!(service.usb_request().is_none());
    assert_eq!(service.usb_issue, Some(UsbIssue::HidrawDenied));
    assert_eq!(service.current.usb, Availability::PermissionDenied);
    service.connect(id).unwrap();
    assert!(!service.usb_current(&session));
}

#[test]
fn cancelled_attempt_never_reopens_a_reused_node() {
    for disconnect in [true, false] {
        let (mut service, _changes) = service();
        let mut catalog = Catalog::default();
        catalog.refresh(vec![port("attached")], &mut service);
        let (id, session) = service.usb_request().unwrap();
        let state = Mutex::new(service);
        let mut attempts = 0;
        let result = connect::<Script>(
            &state,
            &session,
            || {
                attempts += 1;
                Err(Error::Denied)
            },
            |_| {
                let mut service = state.lock().unwrap();
                if disconnect {
                    service.disconnect().unwrap();
                    service.connect(id).unwrap();
                } else {
                    service.shutdown();
                }
            },
        );

        assert_eq!(attempts, 1);
        assert_eq!(result, Err(Error::Cancelled));
        let mut service = state.into_inner().unwrap();
        service.usb_failed(&session, Error::Cancelled);
        assert_eq!(service.usb_request().is_some(), disconnect);
    }
}

#[test]
fn removal_during_access_retry_returns_to_discovery() {
    for replacement in [false, true] {
        let (mut service, _changes) = service();
        let mut catalog = Catalog::default();
        catalog.refresh(vec![port("first")], &mut service);
        let (id, session) = service.usb_request().unwrap();
        let state = Mutex::new(service);
        let mut errors = [Error::Denied, Error::Removed].into_iter();
        let result = connect::<Script>(&state, &session, || Err(errors.next().unwrap()), |_| {});

        assert_eq!(result, Err(Error::Removed));
        let mut service = state.into_inner().unwrap();
        service.usb_failed(&session, Error::Removed);
        let ports = replacement
            .then(|| port("replacement"))
            .into_iter()
            .collect();
        catalog.refresh(ports, &mut service);
        assert!(service.usb_issue.is_none());
        assert!(!service.usb_current(&session));
        if replacement {
            assert_ne!(service.usb_request().unwrap().0, id);
        } else {
            assert!(service.usb_request().is_none());
        }
    }
}

#[test]
fn delayed_native_access_before_and_after_configuration_starts_once() {
    let (mut service, changes) = service();
    Catalog::default().refresh(vec![port("attached")], &mut service);
    let (_, session) = service.usb_request().unwrap();
    let output = service.gamepad.record_writes();
    let state = Mutex::new(service);
    let log = Log::default();
    log.borrow_mut().native_probes = [
        Err(Error::NativeDenied),
        Ok(NativeInput::Unavailable),
        Err(Error::NativeDenied),
        Ok(NativeInput::Unavailable),
    ]
    .into();
    let mut script = Script::new(&log);
    script.reads.extend([Ok(held().usb), Err(Error::Removed)]);
    let mut opens = [Err(Error::Denied), Ok(script)].into_iter();
    let mut waits = Vec::new();

    let result = connect(
        &state,
        &session,
        || opens.next().expect("must not reopen HID for evdev"),
        |delay| {
            let service = state.try_lock().unwrap();
            assert!(service.usb_current(&session));
            assert!(service.usb_issue.is_none());
            assert_eq!(service.current.input, Snapshot::default().input);
            assert!(output.lock().unwrap().is_empty());
            waits.push((delay, log.borrow().claims));
        },
    );

    assert_eq!(result, Err(Error::Removed));
    assert_eq!(waits, [(SCAN, 0), (SCAN, 0), (SCAN, 1)]);
    assert_eq!(log.borrow().writes.len(), 4);
    assert!(log.borrow().released && log.borrow().closed);
    assert_eq!(output.lock().unwrap().len(), 1);
    assert_eq!(changes.try_recv().unwrap().usb, Availability::Unavailable);
    let ready = changes.try_recv().unwrap();
    assert_eq!(ready.usb, Availability::Ready);
    assert!(ready.input.pressed.contains(&Button::A));
    assert!(changes.is_empty());
}

#[test]
fn native_denial_uses_only_the_remaining_startup_budget() {
    let (mut service, _changes) = service();
    Catalog::default().refresh(vec![port("attached")], &mut service);
    let (_, session) = service.usb_request().unwrap();
    let state = Mutex::new(service);
    let log = Log::default();
    let mut script = Script::new(&log);
    script.native = Err(Error::NativeDenied);
    let mut opens = [Err(Error::Denied), Ok(script)].into_iter();
    let mut elapsed = Duration::ZERO;
    let result = connect(
        &state,
        &session,
        || opens.next().unwrap(),
        |delay| {
            elapsed += delay;
            assert!(elapsed <= Duration::from_secs(1));
        },
    );

    assert_eq!(result, Err(Error::NativeDenied));
    assert_eq!(elapsed, Duration::from_secs(1));
    assert_eq!(log.borrow().claims, 0);
    let mut service = state.into_inner().unwrap();
    service.usb_failed(&session, result.unwrap_err());
    assert_eq!(service.usb_issue, Some(UsbIssue::NativeDenied));
    assert_eq!(service.current.usb, Availability::PermissionDenied);
    assert!(service.usb_request().is_none());
}

#[test]
fn cancellation_during_native_retry_discards_the_first_report() {
    let (mut service, changes) = service();
    Catalog::default().refresh(vec![port("attached")], &mut service);
    let (id, session) = service.usb_request().unwrap();
    let state = Mutex::new(service);
    let log = Log::default();
    let mut script = Script::new(&log);
    script.reads = [Ok(held().usb)].into();
    script.native_after_read = Some(Err(Error::NativeDenied));

    let result = connect(&state, &session, open_once(script), |_| {
        let mut service = state.lock().unwrap();
        service.disconnect().unwrap();
        service.connect(id).unwrap();
    });

    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(log.borrow().claims, 0);
    assert!(log.borrow().closed);
    while let Ok(snapshot) = changes.try_recv() {
        assert_ne!(snapshot.usb, Availability::Ready);
    }
    assert!(!state.lock().unwrap().usb_current(&session));
}

#[test]
fn replacement_during_native_retry_cannot_publish_a_buffered_report() {
    let log = Log::default();
    let mut script = Script::new(&log);
    script.reads = [Ok(held().usb)].into();
    log.borrow_mut().native_probes = [
        Ok(NativeInput::Unavailable),
        Err(Error::NativeDenied),
        Ok(NativeInput::Usable),
    ]
    .into();

    let result = stream(
        open_once(script),
        || true,
        |_| log.borrow_mut().removed = true,
        |_, _| panic!("stale input reached output"),
    );

    assert_eq!(result, Err(Error::Removed));
    assert!(log.borrow().closed);
    assert_eq!(log.borrow().claims, 0);
}
