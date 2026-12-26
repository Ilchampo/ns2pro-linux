use ns2pro_dbus::{
    Availability, ControllerProxy, Device, ServiceError, Snapshot, Source, Transport,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Discover,
    StopDiscovery,
    Select(u64),
    Connect(u64),
    Reconnect(u64),
    Disconnect,
    Forget(u64),
    Replay(Transport),
    StopReplay,
}

impl Action {
    pub async fn send(self, service: &ControllerProxy<'_>) -> Result<(), ServiceError> {
        match self {
            Self::Discover => service.start_discovery().await,
            Self::StopDiscovery => service.stop_discovery().await,
            Self::Select(id) | Self::Connect(id) => service.connect(id).await,
            Self::Reconnect(id) => service.reconnect(id).await,
            Self::Disconnect => service.disconnect().await,
            Self::Forget(id) => service.forget(id).await,
            Self::Replay(transport) => service.start_simulation(transport).await,
            Self::StopReplay => service.stop_simulation().await,
        }
    }
}

pub fn error_message(action: Action, error: ServiceError) -> &'static str {
    match error {
        ServiceError::PermissionDenied(_) if matches!(action, Action::Replay(_)) => {
            "Check daemon access to /dev/uinput in the test VM or restart the daemon without --replay-uinput."
        }
        ServiceError::Unavailable(_) if matches!(action, Action::Replay(_)) => {
            "Check that uinput is available in the test VM or restart the daemon without --replay-uinput."
        }

        ServiceError::PermissionDenied(_) => {
            "Permission denied. Check your account’s device permissions."
        }
        ServiceError::Unavailable(_) => "Device unavailable. Check the connection and try again.",
        ServiceError::Unsupported(_) => "This connection does not support that action.",
        ServiceError::UnknownDevice(_) => "Controller no longer available. Scan again.",
        ServiceError::Busy(_) => "Another operation is in progress. Try again shortly.",
        ServiceError::InvalidState(_) => {
            "The controller state changed. Check the current connection."
        }
        ServiceError::Failed(_) if matches!(action, Action::Forget(_) | Action::Disconnect) => {
            "Could not save the change. Check your NS2Pro state directory permissions."
        }
        ServiceError::Failed(_) | ServiceError::Bus(_) => {
            "The service could not complete the request."
        }
    }
}

pub fn transport_name(transport: Transport) -> &'static str {
    match transport {
        Transport::Usb => "USB",
        Transport::Bluetooth => "Bluetooth",
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Controls {
    pub discovery: Option<Action>,
    pub connection: Option<Action>,
    pub forget: Option<Action>,
    pub can_replay: bool,
    pub replaying: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InputChanges {
    pub tester: bool,
    pub power: bool,
}

/// Only reports within the same device state can keep pending diagnostics.
/// A revision alone can signal a failed background probe.
pub fn input_changes(previous: &Snapshot, next: &Snapshot) -> Option<InputChanges> {
    if previous.source != next.source
        || previous.active != next.active
        || previous.usb != next.usb
        || previous.bluetooth != next.bluetooth
        || previous.devices != next.devices
        || previous.discovering != next.discovering
    {
        return None;
    }

    let old = &previous.input;
    let new = &next.input;

    let tester = old.pressed != new.pressed
        || old.dpad != new.dpad
        || old.left != new.left
        || old.right != new.right;

    let power = old.level != new.level
        || old.voltage_mv != new.voltage_mv
        || old.external_power != new.external_power
        || old.charging != new.charging;

    (tester || power).then_some(InputChanges { tester, power })
}

pub fn controls(state: &Snapshot, selected: Option<&Device>) -> Controls {
    let mut controls = Controls::default();

    if state.source == Source::Replay {
        controls.replaying = true;
    } else if state.active.is_some() {
        controls.connection = Some(Action::Disconnect);
    } else if state.discovering {
        controls.discovery = Some(Action::StopDiscovery);
        if let Some(device) = selected.filter(|d| d.transport == Transport::Bluetooth) {
            controls.connection = Some(Action::Select(device.id));
        }
    } else {
        controls.can_replay = true;
        if state.bluetooth == Availability::Ready {
            controls.discovery = Some(Action::Discover);
        }

        if let Some(device) = selected {
            match device.transport {
                // A present USB controller can be retried before its first good report.
                Transport::Usb => {
                    controls.connection = Some(Action::Connect(device.id));
                }
                Transport::Bluetooth if state.bluetooth == Availability::Ready && !device.saved => {
                    controls.connection = Some(Action::Connect(device.id));
                }
                Transport::Bluetooth if device.saved => {
                    if state.bluetooth == Availability::Ready {
                        controls.connection = Some(Action::Reconnect(device.id));
                    }
                    controls.forget = Some(Action::Forget(device.id));
                }
                _ => {}
            }
        }
    }

    controls
}

pub struct Connection {
    pub status: &'static str,
    pub bluetooth_hint: Option<&'static str>,
}

pub fn connection(state: &Snapshot) -> Connection {
    let Some(active) = &state.active else {
        return Connection {
            status: "Disconnected",
            bluetooth_hint: None,
        };
    };

    let (status, hint) = if active.connected {
        ("Connected", "Receiving controller input over Bluetooth.")
    } else if state
        .devices
        .iter()
        .any(|d| Some(d.id) == active.device_id && d.saved)
    {
        (
            "Reconnecting…",
            "Wake the controller and check Bluetooth. Choose Disconnect to cancel.",
        )
    } else {
        (
            "Connecting…",
            "Connecting and waiting for controller input…",
        )
    };

    Connection {
        status,
        bluetooth_hint: (active.transport == Transport::Bluetooth && state.source == Source::Live)
            .then_some(hint),
    }
}

pub fn battery(state: &Snapshot) -> (String, f64) {
    if !state.active.as_ref().is_some_and(|a| a.connected) {
        return ("Battery unavailable".into(), 0.0);
    }

    let input = &state.input;
    let power = match input.external_power {
        Some(true) => "External power",
        Some(false) => "On battery",
        None => "Power source unknown",
    };

    let charging = match input.charging {
        Some(true) => "Charging",
        Some(false) => "Not charging",
        None => "Charging unknown",
    };

    let (level, fraction) = match input.battery_level() {
        Ok(Some(level)) => (
            level.to_string(),
            f64::from(level.remaining()) / f64::from(level.capacity()),
        ),
        Ok(None) => ("unknown".into(), 0.0),
        Err(_) => ("invalid".into(), 0.0),
    };

    (
        format!("Battery {level}  ·  {power}  ·  {charging}"),
        fraction,
    )
}

pub fn guidance(transport: Transport, availability: Availability) -> &'static str {
    match (transport, availability) {
        (Transport::Usb, Availability::Ready) => "Receiving controller input over USB.",
        (Transport::Usb, Availability::PermissionDenied) => {
            "Check USB and gamepad permissions, then choose Connect to retry."
        }
        (Transport::Usb, Availability::Unavailable) => {
            "Use a USB-C data cable. A charge-only cable won’t work."
        }

        (Transport::Bluetooth, Availability::Ready) => {
            "Hold the sync button until the lights flash, then scan."
        }
        (Transport::Bluetooth, Availability::PermissionDenied) => {
            "Access denied. Check Bluetooth permissions for your account."
        }
        (Transport::Bluetooth, Availability::Unavailable) => {
            "Turn on Bluetooth and check that your adapter and BlueZ are running."
        }
    }
}

const NATIVE_DENIED: &str =
    "Cannot read the controller’s evdev capabilities. Check its seat permissions and reconnect.";
const OUTPUT_DENIED: &str = "Cannot open /dev/uinput. Ask an administrator about optional ns2pro-uinput access, then sign in again.";
const OUTPUT_MISSING: &str =
    "Virtual gamepad unavailable. Ask an administrator to load the uinput module, then retry.";
const OUTPUT_FAILED: &str =
    "Gamepad output failed. Check native input and /dev/uinput access, then retry.";

pub fn usb_recovery(issue: ns2pro_dbus::UsbIssue) -> &'static str {
    use ns2pro_dbus::UsbIssue::*;

    match issue {
        HidrawDenied => {
            "Cannot read USB hidraw reports. Check the NS2Pro udev rule and reconnect the data cable."
        }
        NativeDenied => NATIVE_DENIED,
        ConfigurationDenied => {
            "USB configuration denied. Check the NS2Pro udev rule for the USB device and replug the controller."
        }

        OutputDenied => OUTPUT_DENIED,
        OutputMissing => OUTPUT_MISSING,
        Output => OUTPUT_FAILED,

        Busy => "USB configuration is busy. Close other controller software and retry.",
        Missing => {
            "USB configuration interface missing. Check the controller and data cable, then reconnect."
        }
        Timeout => "USB input timed out. Reconnect with a data cable and retry.",
        Protocol => "Unexpected USB initialization reply. Reconnect the controller and retry.",
        Io => "USB transfer failed. Check the data cable and reconnect.",
    }
}

pub fn bluetooth_recovery(issue: ns2pro_dbus::BluetoothIssue) -> &'static str {
    use ns2pro_dbus::BluetoothIssue::*;

    match issue {
        Missing => "Connect a Bluetooth LE adapter and wait for it to appear.",
        Disabled => "Turn on Bluetooth in your desktop settings, then scan again.",
        Unavailable => {
            "Cannot reach BlueZ or scan. Check bluetooth.service and the system bus, then retry."
        }
        Denied => {
            "Bluetooth access denied. Check BlueZ system bus permissions for your desktop account and retry."
        }

        Connect => {
            "Bluetooth connection failed. Check BlueZ access, wake the controller and scan again."
        }
        Services => {
            "Bluetooth services did not resolve. Check BlueZ access, wake the controller and retry."
        }
        Characteristics => {
            "Required Bluetooth controls are unavailable. Scan for the Pro Controller again."
        }
        Subscribe => "Could not subscribe to Bluetooth input. Check access and retry.",
        Initialize => {
            "Bluetooth initialization failed. Check GATT write access and close other controller software."
        }
        Reports => "Bluetooth input stopped or was invalid. Wake the controller and reconnect.",

        Output => OUTPUT_FAILED,
        NativeDenied => NATIVE_DENIED,
        OutputDenied => OUTPUT_DENIED,
        OutputMissing => OUTPUT_MISSING,
    }
}
