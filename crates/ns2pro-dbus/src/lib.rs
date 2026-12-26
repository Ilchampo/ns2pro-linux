#![doc = include_str!("../README.md")]

mod state;
pub use state::*;

use futures_lite::{StreamExt, future};
use zbus::{Connection, fdo};

pub const SERVICE: &str = "io.github.Ilchampo.NS2Pro1";
pub const PATH: &str = "/io/github/Ilchampo/NS2Pro1";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.Ilchampo.NS2Pro1.Error", impl_display = true)]
pub enum ServiceError {
    Unavailable(String),
    PermissionDenied(String),
    Unsupported(String),
    UnknownDevice(String),
    Busy(String),
    InvalidState(String),
    Failed(String),

    #[zbus(error)]
    Bus(zbus::Error),
}

#[zbus::proxy(
    interface = "io.github.Ilchampo.NS2Pro1.Controller",
    default_service = "io.github.Ilchampo.NS2Pro1",
    default_path = "/io/github/Ilchampo/NS2Pro1"
)]
pub trait Controller {
    fn get_snapshot(&self) -> Result<Snapshot, ServiceError>;
    fn get_usb_issue(&self) -> Result<Option<UsbIssue>, ServiceError>;
    fn get_bluetooth_issue(&self) -> Result<Option<BluetoothIssue>, ServiceError>;

    fn start_discovery(&self) -> Result<(), ServiceError>;
    fn stop_discovery(&self) -> Result<(), ServiceError>;

    fn connect(&self, id: u64) -> Result<(), ServiceError>;
    fn disconnect(&self) -> Result<(), ServiceError>;
    fn reconnect(&self, id: u64) -> Result<(), ServiceError>;
    fn forget(&self, id: u64) -> Result<(), ServiceError>;

    fn start_simulation(&self, transport: Transport) -> Result<(), ServiceError>;
    fn stop_simulation(&self) -> Result<(), ServiceError>;

    #[zbus(signal)]
    fn state_changed(&self, snapshot: Snapshot) -> zbus::Result<()>;
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("the NS2Pro service is not running")]
    Unavailable,

    #[error("the service owner changed or the bus closed")]
    OwnerLost,

    #[error("missed a controller update")]
    RevisionGap,

    #[error(transparent)]
    Service(#[from] ServiceError),

    #[error(transparent)]
    Bus(#[from] zbus::Error),
}

/// A subscription and command proxy bound to one daemon instance.
pub struct Subscription {
    proxy: ControllerProxy<'static>,
    changes: StateChangedStream,
    owner_lost: fdo::NameOwnerChangedStream,
    revision: u64,
}

impl Subscription {
    /// Install both matches before reading state. Old handles and revisions
    /// must never cross a daemon restart.
    pub async fn open(bus: &Connection) -> Result<(Self, Snapshot), ClientError> {
        let dbus = fdo::DBusProxy::new(bus).await?;
        let name = zbus::names::WellKnownName::from_static_str_unchecked(SERVICE);
        let owner = match dbus.get_name_owner(name.clone().into()).await {
            Ok(owner) => owner,
            Err(fdo::Error::NameHasNoOwner(_)) => return Err(ClientError::Unavailable),
            Err(e) => return Err(zbus::Error::from(e).into()),
        };

        let owner_lost = dbus
            .receive_name_owner_changed_with_args(&[(0, SERVICE), (1, owner.as_str())])
            .await?;

        let proxy = ControllerProxy::builder(bus)
            .destination(owner.clone())?
            .build()
            .await?;
        let changes = proxy.receive_state_changed().await?;
        let snapshot = proxy.get_snapshot().await?;

        // The first owner lookup and installing the match are not atomic.
        if dbus.get_name_owner(name.into()).await.as_ref().ok() != Some(&owner) {
            return Err(ClientError::OwnerLost);
        }

        let revision = snapshot.revision;
        Ok((
            Self {
                proxy,
                changes,
                owner_lost,
                revision,
            },
            snapshot,
        ))
    }

    pub fn commands(&self) -> &ControllerProxy<'static> {
        &self.proxy
    }

    /// On error, discard this subscription, clear the display and open a new one.
    pub async fn next_change(&mut self) -> Result<Snapshot, ClientError> {
        loop {
            let signal = future::or(
                async {
                    self.owner_lost.next().await;
                    Err(ClientError::OwnerLost)
                },
                async { self.changes.next().await.ok_or(ClientError::OwnerLost) },
            )
            .await?;

            let snapshot = signal.args()?.snapshot;
            if snapshot.revision <= self.revision {
                continue;
            }
            if snapshot.revision != self.revision + 1 {
                return Err(ClientError::RevisionGap);
            }

            self.revision = snapshot.revision;
            return Ok(snapshot);
        }
    }
}
