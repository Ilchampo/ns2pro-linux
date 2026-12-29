//! ATT Read By Group Type (primary services only) and Read By Type
//! (characteristic declarations only). Discover handles on every link.

use super::super::{
    INPUT_SERVICE,
    channels::{Candidates, ChannelPair},
};
use super::{Bearer, Fault, MTU, request};
use bluer::{Uuid, gatt::CharacteristicFlags};

const READ_GROUP: u8 = 0x10;
const READ_TYPE: u8 = 0x08;
const PRIMARY: u8 = 0x00;
const CHARACTERISTIC: u8 = 0x03;
const REPORT_MTU: u16 = 3 + 63;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Range {
    pub start: u16,
    pub end: u16,
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn uuid(bytes: &[u8]) -> Option<String> {
    // ATT transmits the entire UUID least significant byte first.
    let number = u128::from_le_bytes(bytes.try_into().ok()?);
    Some(Uuid::from_u128(number).to_string())
}

fn entries(response: &[u8], prefix: usize) -> Result<std::slice::ChunksExact<'_, u8>, Fault> {
    let [_, width, body @ ..] = response else {
        return Err(Fault::Malformed);
    };
    let size = *width as usize;
    if (size != prefix + 2 && size != prefix + 16) || body.is_empty() || body.len() % size != 0 {
        return Err(Fault::Malformed);
    }
    Ok(body.chunks_exact(size))
}

pub(super) async fn primary(io: &impl Bearer) -> Result<Range, Fault> {
    let [lo, hi] = (MTU as u16).to_le_bytes();
    let mtu = request(io, &[0x02, lo, hi]).await?;
    if mtu.len() != 3 || word(&mtu[1..]) < REPORT_MTU {
        return Err(Fault::Malformed);
    }

    eprintln!("ns2pro-daemon: Bluetooth ATT report MTU accepted");
    let mut next = 1u16;
    loop {
        let [lo, hi] = next.to_le_bytes();
        let response = request(io, &[READ_GROUP, lo, hi, 0xff, 0xff, PRIMARY, 0x28]).await?;
        for row in entries(&response, 4)? {
            let start = word(row);
            let end = word(&row[2..]);
            if start < next || end < start {
                return Err(Fault::Malformed);
            }
            if uuid(&row[4..]).as_deref() == Some(INPUT_SERVICE) {
                return Ok(Range { start, end });
            }
            next = end.checked_add(1).ok_or(Fault::Missing)?;
        }
    }
}

pub(super) async fn characteristics(
    io: &impl Bearer,
    service: Range,
) -> Result<ChannelPair<u16>, Fault> {
    let mut candidates = Candidates::new();
    let [end_lo, end_hi] = service.end.to_le_bytes();
    let mut previous = service.start;

    while previous < service.end {
        let [lo, hi] = (previous + 1).to_le_bytes();
        let query = [READ_TYPE, lo, hi, end_lo, end_hi, CHARACTERISTIC, 0x28];
        let response = match request(io, &query).await {
            Ok(page) => page,
            Err(Fault::Missing) => break, // Attribute Not Found ends enumeration.
            Err(error) => return Err(error),
        };

        for row in entries(&response, 5)? {
            let declaration = word(row);
            let value = word(&row[3..]);
            if declaration <= previous || value <= declaration || value > service.end {
                return Err(Fault::Malformed);
            }
            previous = value;

            if let Some(uuid) = uuid(&row[5..]) {
                let flags = CharacteristicFlags {
                    notify: row[2] & 0x10 != 0 && value < service.end,
                    write_without_response: row[2] & 0x04 != 0,
                    ..Default::default()
                };
                candidates.consider(&uuid, flags, value);
            }
        }

        // Some firmware ignores optional queries. Stop as soon as we
        // have the preferred input and command, even mid-service.
        if candidates.preferred_complete() {
            break;
        }
    }
    candidates.finish()
}
