//! Discover a complete pair for one GATT service. Partial results never leave discovery.

use super::{InputService, att};
use crate::bluetooth::gatt::{Channels, Fault, Notifications};
use bluer::gatt::{
    CharacteristicFlags,
    remote::{Characteristic, Service},
};
use ns2pro_protocol::{COMMON_UUID, PRO_UUID};

pub(super) const COMMAND: &str = "649d4ac9-8eb7-4e6c-af44-1ea54fe5f005";

pub(super) struct ChannelPair<T> {
    pub(super) input: T,
    pub(super) input_uuid: &'static str,
    pub(super) command: T,
}

enum Pair {
    Managed(ChannelPair<Characteristic>),
    Direct(att::Channels),
}

impl Channels for Pair {
    async fn subscribe(&self) -> Result<(&'static str, Notifications), Fault> {
        match self {
            Self::Managed(pair) => Ok((pair.input_uuid, Box::pin(pair.input.notify().await?))),
            Self::Direct(pair) => pair.subscribe().await,
        }
    }

    async fn write(&self, command: &[u8]) -> Result<(), Fault> {
        match self {
            Self::Managed(pair) => Ok(pair.command.write(command).await?),
            Self::Direct(pair) => pair.write(command).await,
        }
    }
}

pub(super) async fn discover(service: InputService) -> Result<impl Channels, Fault> {
    match service {
        InputService::Managed(service) => managed(service).await.map(Pair::Managed),
        InputService::Direct(service) => service.channels().await.map(Pair::Direct),
    }
}

async fn managed(service: Service) -> Result<ChannelPair<Characteristic>, Fault> {
    let mut candidates = Candidates::new();

    for handle in service.characteristics().await? {
        let uuid = handle.uuid().await?.to_string();
        // Skip unrelated characteristics without requesting their flags.
        if matches!(uuid.as_str(), PRO_UUID | COMMON_UUID | COMMAND) {
            candidates.consider(&uuid, handle.flags().await?, handle);
        }
    }

    candidates.finish()
}

pub(super) struct Candidates<T> {
    pro: Option<T>,
    common: Option<T>,
    command: Option<T>,
}

impl<T> Candidates<T> {
    pub(super) fn new() -> Self {
        Self {
            pro: None,
            common: None,
            command: None,
        }
    }

    pub(super) fn consider(&mut self, uuid: &str, flags: CharacteristicFlags, handle: T) {
        match uuid {
            PRO_UUID if flags.notify => self.pro = Some(handle),
            COMMON_UUID if flags.notify => self.common = Some(handle),
            COMMAND if flags.write_without_response => self.command = Some(handle),
            _ => (),
        }
    }

    pub(super) fn preferred_complete(&self) -> bool {
        self.pro.is_some() && self.command.is_some()
    }

    pub(super) fn finish(self) -> Result<ChannelPair<T>, Fault> {
        let (input, input_uuid) = match (self.pro, self.common) {
            (Some(pro), _) => (pro, PRO_UUID),
            (None, Some(common)) => (common, COMMON_UUID),
            (None, None) => return Err(Fault::Missing),
        };

        Ok(ChannelPair {
            input,
            input_uuid,
            command: self.command.ok_or(Fault::Missing)?,
        })
    }
}

#[cfg(test)]
mod tests;
