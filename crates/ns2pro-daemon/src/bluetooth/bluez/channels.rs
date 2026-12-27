//! Discover a complete pair for one GATT service. Partial results never leave discovery.

use crate::bluetooth::gatt::{Channels, Fault, Notifications};
use bluer::gatt::{
    CharacteristicFlags,
    remote::{Characteristic, Service},
};
use ns2pro_protocol::{COMMON_UUID, PRO_UUID};

const COMMAND: &str = "649d4ac9-8eb7-4e6c-af44-1ea54fe5f005";

struct ChannelPair<T> {
    input: T,
    input_uuid: &'static str,
    command: T,
}

impl Channels for ChannelPair<Characteristic> {
    async fn subscribe(&self) -> Result<(&'static str, Notifications), Fault> {
        let stream = self.input.notify().await?;
        Ok((self.input_uuid, Box::pin(stream)))
    }

    async fn write(&self, command: &[u8]) -> Result<(), Fault> {
        self.command.write(command).await?;
        Ok(())
    }
}

pub(super) async fn discover(service: Service) -> Result<impl Channels, Fault> {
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

struct Candidates<T> {
    pro: Option<T>,
    common: Option<T>,
    command: Option<T>,
}

impl<T> Candidates<T> {
    fn new() -> Self {
        Self {
            pro: None,
            common: None,
            command: None,
        }
    }

    fn consider(&mut self, uuid: &str, flags: CharacteristicFlags, handle: T) {
        match uuid {
            PRO_UUID if flags.notify => self.pro = Some(handle),
            COMMON_UUID if flags.notify => self.common = Some(handle),
            COMMAND if flags.write_without_response => self.command = Some(handle),
            _ => (),
        }
    }

    fn finish(self) -> Result<ChannelPair<T>, Fault> {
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
