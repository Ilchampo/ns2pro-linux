use super::{Adapter, Backend, COMPANY, Event, Issue};
use bluer::{
    AdapterEvent, DiscoveryFilter, DiscoveryTransport, ErrorKind, InternalErrorKind, Session,
};
use futures_lite::StreamExt;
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
