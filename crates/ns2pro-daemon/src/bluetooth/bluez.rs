use super::{
    Adapter, Backend, COMPANY, Event, Issue,
    gatt::{Attempt, Fault, Link, Lost, Notifications},
};
use crate::gamepad::NativeInput;
use bluer::{
    AdapterEvent, DeviceEvent, DeviceProperty, DiscoveryFilter, DiscoveryTransport, ErrorKind,
    InternalErrorKind, Session,
    gatt::remote::{Characteristic, Service},
};
use futures_lite::StreamExt;
use ns2pro_protocol::{COMMON_UUID, PRO_UUID};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Bluez {
    session: Option<Session>,
}

fn problem(error: bluer::Error) -> Issue {
    match error.kind {
        ErrorKind::NotAuthorized | ErrorKind::NotPermitted => Issue::Denied,
        ErrorKind::Internal(InternalErrorKind::DBus(name))
            if name == "org.freedesktop.DBus.Error.AccessDenied" =>
        {
            Issue::Denied
        }
        ErrorKind::NotReady => Issue::Disabled,
        ErrorKind::NotFound => Issue::Missing,
        _ => Issue::Unavailable,
    }
}

// A device can disappear between DeviceAdded and the property query.
// Ignore that race, but report a denied read instead of an empty scan.
fn property<T>(result: bluer::Result<Option<T>>) -> Result<Option<T>, Issue> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match problem(error) {
            Issue::Denied => Err(Issue::Denied),
            _ => Ok(None),
        },
    }
}

impl Backend for Bluez {
    async fn adapter(&mut self) -> Adapter {
        if self.session.is_none() {
            self.session = Some(Session::new().await.map_err(problem)?);
        }

        let session = self.session.as_ref().unwrap();
        let mut names = match session.adapter_names().await {
            Ok(names) => names,
            Err(e) => {
                self.session = None;
                return Err(problem(e));
            }
        };
        if names.is_empty() {
            return Err(Issue::Missing);
        }

        names.sort();
        let mut issue = Issue::Disabled;
        for name in names {
            let adapter = session.adapter(&name).map_err(problem)?;
            match adapter.is_powered().await {
                Ok(true) => return Ok(name),
                Ok(false) => (),
                Err(e) => issue = problem(e),
            }
        }

        Err(issue)
    }

    async fn scan(&self, name: &str, mut emit: impl FnMut(Event)) -> Result<(), Issue> {
        // Keep this scan on its own system bus connection. Even cancellation
        // during StartDiscovery cannot strand a filter on the probe session.
        let session = Session::new().await.map_err(problem)?;
        let adapter = session.adapter(name).map_err(problem)?;
        adapter
            .set_discovery_filter(DiscoveryFilter {
                transport: DiscoveryTransport::Le,
                duplicate_data: true,
                ..Default::default()
            })
            .await
            .map_err(problem)?;

        let mut events = adapter
            .discover_devices_with_changes()
            .await
            .map_err(problem)?;
        let mut health = tokio::time::interval(Duration::from_secs(2));

        loop {
            tokio::select! {
                _ = health.tick() => {
                    if !adapter.is_powered().await.map_err(problem)? {
                        return Err(Issue::Disabled);
                    }
                }
                event = events.next() => match event {
                    Some(AdapterEvent::DeviceAdded(address)) => {
                        let device = adapter.device(address).map_err(problem)?;

                        // BlueR includes cached devices and repeats DeviceAdded
                        // when properties arrive later. Require a current RSSI.
                        if property(device.rssi().await)?.is_none() {
                            continue;
                        }

                        if let Some(mut data) = property(device.manufacturer_data().await)? {
                            if let Some(payload) = data.remove(&COMPANY) {
                                emit(Event::Advertisement(address.0, COMPANY, payload));
                            }
                        }
                    }
                    Some(AdapterEvent::DeviceRemoved(address)) => emit(Event::Removed(address.0)),
                    Some(AdapterEvent::PropertyChanged(_)) => (),
                    None => return Err(Issue::Unavailable),
                }
            }
        }
    }
}

const INPUT_SERVICE: &str = "ab7de9be-89fe-49ad-828f-118f09df7fd0";
const COMMAND: &str = "649d4ac9-8eb7-4e6c-af44-1ea54fe5f005";

impl From<bluer::Error> for Fault {
    fn from(error: bluer::Error) -> Self {
        match error.kind {
            ErrorKind::ServicesUnresolved | ErrorKind::NotFound => Self::Missing,
            ErrorKind::DoesNotExist | ErrorKind::NotificationSessionStopped => Self::Lost,
            ErrorKind::AuthenticationRejected | ErrorKind::AuthenticationFailed => Self::Denied,
            _ if problem(error) == Issue::Denied => Self::Denied,
            _ => Self::Failed,
        }
    }
}

#[derive(Default)]
pub(super) struct Connection {
    device: Option<bluer::Device>,
    owned: bool,
    service: Option<Service>,
    input: Option<Characteristic>,
    command: Option<Characteristic>,
}

impl Link for Connection {
    async fn open(&mut self, attempt: &Attempt) -> Result<Lost, Fault> {
        // A separate session scopes even a partially started subscription to
        // this attempt. Never use a cached GATT handle from an earlier link.
        let adapter = Session::new().await?.adapter(&attempt.adapter)?;
        let device = adapter.device(bluer::Address(attempt.address))?;
        let mut events = device.events().await?;
        self.device = Some(device);

        Ok(Box::pin(async move {
            while let Some(DeviceEvent::PropertyChanged(change)) = events.next().await {
                if matches!(
                    change,
                    DeviceProperty::Connected(false) | DeviceProperty::ServicesResolved(false)
                ) {
                    break;
                }
            }
        }))
    }

    async fn connect(&mut self) -> Result<(), Fault> {
        let device = self.device.as_ref().ok_or(Fault::Lost)?;
        if !device.is_connected().await? {
            // Disconnect also cancels a pending BlueZ Connect on timeout.
            self.owned = true;
            if let Err(error) = device.connect().await {
                self.owned = false;
                return Err(error.into());
            }
        }

        Ok(())
    }

    async fn resolve(&mut self) -> Result<(), Fault> {
        // BlueR waits for ServicesResolved before listing services.
        for service in self.device.as_ref().ok_or(Fault::Lost)?.services().await? {
            if service.uuid().await?.to_string() == INPUT_SERVICE {
                self.service = Some(service);
                return Ok(());
            }
        }

        Err(Fault::Missing)
    }

    async fn channels(&mut self) -> Result<&'static str, Fault> {
        let mut common = None;
        let mut pro = None;
        let service = self.service.as_ref().ok_or(Fault::Missing)?;

        for characteristic in service.characteristics().await? {
            match characteristic.uuid().await?.to_string().as_str() {
                COMMAND if characteristic.flags().await?.write_without_response => {
                    self.command = Some(characteristic)
                }
                PRO_UUID if characteristic.flags().await?.notify => pro = Some(characteristic),
                COMMON_UUID if characteristic.flags().await?.notify => {
                    common = Some(characteristic)
                }
                _ => (),
            }
        }

        self.command.as_ref().ok_or(Fault::Missing)?;
        let uuid = if pro.is_some() { PRO_UUID } else { COMMON_UUID };
        self.input = Some(pro.or(common).ok_or(Fault::Missing)?);
        Ok(uuid)
    }

    async fn subscribe(&self) -> Result<Notifications, Fault> {
        let input = self.input.as_ref().ok_or(Fault::Missing)?;
        Ok(Box::pin(input.notify().await?))
    }

    async fn write(&self, command: &[u8]) -> Result<(), Fault> {
        self.command
            .as_ref()
            .ok_or(Fault::Missing)?
            .write(command)
            .await?;
        Ok(())
    }

    fn native(&self) -> Result<NativeInput, Fault> {
        let address = self.device.as_ref().ok_or(Fault::Lost)?.address();

        native_gamepad(&address.to_string()).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Fault::Denied
            } else {
                Fault::Failed
            }
        })
    }

    async fn close(&mut self) -> Result<(), Fault> {
        // BlueR schedules StopNotify when the stream drops. Give that task
        // a turn to send it before requesting a device disconnect.
        tokio::task::yield_now().await;

        if self.owned {
            self.device
                .as_ref()
                .ok_or(Fault::Lost)?
                .disconnect()
                .await?;
        }

        Ok(())
    }
}

// Only inspect evdev nodes identified by sysfs as this Bluetooth model.
// A missing unique ID cannot distinguish two such controllers. Prefer a
// working native device in that case rather than duplicating its events.
fn native_gamepad(address: &str) -> std::io::Result<NativeInput> {
    use std::{fs, path::Path};

    for entry in fs::read_dir("/sys/class/input")? {
        let entry = entry?;
        if !entry.file_name().as_encoded_bytes().starts_with(b"event") {
            continue;
        }

        let device = entry.path().join("device");
        let identity = || -> std::io::Result<Option<String>> {
            if fs::read_to_string(device.join("id/bustype"))?.trim() != "0005"
                || fs::read_to_string(device.join("id/vendor"))?.trim() != "057e"
                || fs::read_to_string(device.join("id/product"))?.trim() != "2069"
            {
                return Ok(None);
            }

            fs::read_to_string(device.join("uniq")).map(Some)
        };

        let unique = match identity() {
            Ok(Some(unique)) => unique,
            Ok(None) => continue,
            // Unrelated input nodes can disappear while walking sysfs.
            Err(_) if !device.try_exists()? => continue,
            Err(error) => return Err(error),
        };
        if !unique.trim().is_empty() && !unique.trim().eq_ignore_ascii_case(address) {
            continue;
        }

        let node = Path::new("/dev/input").join(entry.file_name());
        if crate::gamepad::native(&node, evdev::BusType::BUS_BLUETOOTH)? {
            return Ok(NativeInput::Usable);
        }
    }

    Ok(NativeInput::Unavailable)
}
