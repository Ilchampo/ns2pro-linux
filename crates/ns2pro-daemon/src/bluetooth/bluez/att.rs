//! Primary-only GATT discovery for an unpaired Switch 2 Pro Controller.
//! Some controllers leave BlueZ waiting for optional secondary services.
//! Use the kernel's per-device LE ATT bearer, never an exclusive adapter.

mod discovery;

use super::{Fault, channels::ChannelPair};
use crate::bluetooth::gatt::{self, Notifications};
use bluer::{
    Adapter, Address, AddressType, Device,
    l2cap::{SeqPacket, Socket, SocketAddr},
};
use std::{io, rc::Rc};

const ATT_CID: u16 = 4;
const MTU: usize = 247;
const NOTIFICATION: u8 = 0x1b;
const WRITE_REQUEST: u8 = 0x12;
const WRITE_COMMAND: u8 = 0x52;

fn endpoint(addr: Address, addr_type: AddressType) -> SocketAddr {
    SocketAddr {
        addr,
        addr_type,
        psm: 0,
        cid: ATT_CID,
    }
}

fn socket_error(error: io::Error) -> Fault {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Fault::Denied,
        io::ErrorKind::TimedOut => Fault::Timeout,
        io::ErrorKind::NotConnected
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::BrokenPipe => Fault::Lost,
        _ => Fault::Failed,
    }
}

pub(super) struct Link {
    local: SocketAddr,
    peer: SocketAddr,
    socket: Option<Rc<SeqPacket>>,
}

impl Link {
    pub(super) async fn new(adapter: &Adapter, device: &Device) -> Result<Self, Fault> {
        Ok(Self {
            local: endpoint(adapter.address().await?, adapter.address_type().await?),
            peer: endpoint(device.address(), device.address_type().await?),
            socket: None,
        })
    }

    pub(super) async fn connect(&mut self) -> Result<(), Fault> {
        let socket = Socket::new_seq_packet().map_err(socket_error)?;
        socket.bind(self.local).map_err(socket_error)?;
        let connected = socket.connect(self.peer).await.map_err(socket_error)?;
        eprintln!("ns2pro-daemon: Bluetooth ATT connected");
        self.socket = Some(Rc::new(connected));
        Ok(())
    }

    pub(super) async fn resolve(&self) -> Result<Service, Fault> {
        let socket = self.socket.as_ref().ok_or(Fault::Lost)?;
        let range = discovery::primary(socket.as_ref()).await?;
        Ok(Service {
            socket: socket.clone(),
            range,
        })
    }
}

pub(in crate::bluetooth) struct Service {
    socket: Rc<SeqPacket>,
    range: discovery::Range,
}

impl Service {
    pub(super) async fn channels(self) -> Result<Channels, Fault> {
        let handles = discovery::characteristics(self.socket.as_ref(), self.range).await?;
        eprintln!("ns2pro-daemon: Bluetooth ATT channels ready");
        Ok(Channels {
            socket: self.socket,
            handles,
        })
    }
}

pub(super) struct Channels {
    socket: Rc<SeqPacket>,
    handles: ChannelPair<u16>,
}

impl gatt::Channels for Channels {
    async fn subscribe(&self) -> Result<(&'static str, Notifications), Fault> {
        // The controller's configuration descriptor immediately follows the
        // input value. Verify its type before enabling notifications.
        let input = self.handles.input;
        enable_notifications(self.socket.as_ref(), input).await?;

        let stream = futures_lite::stream::unfold(self.socket.clone(), move |socket| async move {
            let value = notification(socket.as_ref(), input).await.ok()?;
            Some((value, socket))
        });
        Ok((self.handles.input_uuid, Box::pin(stream)))
    }

    async fn write(&self, command: &[u8]) -> Result<(), Fault> {
        let [lo, hi] = self.handles.command.to_le_bytes();
        let mut packet = vec![WRITE_COMMAND, lo, hi];
        packet.extend_from_slice(command);
        self.socket.as_ref().send_packet(&packet).await
    }
}

async fn enable_notifications(io: &impl Bearer, input: u16) -> Result<(), Fault> {
    let [lo, hi] = input.checked_add(1).ok_or(Fault::Malformed)?.to_le_bytes();
    let descriptor = request(io, &[0x04, lo, hi, lo, hi]).await?;
    if descriptor != [0x05, 1, lo, hi, 0x02, 0x29] {
        return Err(Fault::Missing);
    }

    let response = request(io, &[WRITE_REQUEST, lo, hi, 1, 0]).await?;
    if response != [0x13] {
        return Err(Fault::Malformed);
    }
    Ok(())
}

async fn notification(io: &impl Bearer, input: u16) -> Result<Vec<u8>, Fault> {
    loop {
        let packet = io.receive().await?;
        let [NOTIFICATION, lo, hi, data @ ..] = packet.as_slice() else {
            return Err(Fault::Malformed);
        };
        if u16::from_le_bytes([*lo, *hi]) == input {
            return Ok(data.to_vec());
        }
    }
}

// There is one outstanding ATT request at a time. The enclosing GATT step
// bounds the entire operation, including interleaved notifications.
async fn request(io: &impl Bearer, packet: &[u8]) -> Result<Vec<u8>, Fault> {
    io.send_packet(packet).await?;
    loop {
        let response = io.receive().await?;
        match response.as_slice() {
            [NOTIFICATION, _, _, ..] => continue,
            [0x01, op, _, _, code] if *op == packet[0] => {
                return Err(match code {
                    0x0a => Fault::Missing,
                    0x02 | 0x03 | 0x05 | 0x08 | 0x0f => Fault::Denied,
                    _ => Fault::Failed,
                });
            }
            [op, ..] if *op == packet[0] + 1 => return Ok(response),
            _ => return Err(Fault::Malformed),
        }
    }
}

trait Bearer {
    async fn send_packet(&self, packet: &[u8]) -> Result<(), Fault>;
    async fn receive(&self) -> Result<Vec<u8>, Fault>;
}

impl Bearer for SeqPacket {
    async fn send_packet(&self, packet: &[u8]) -> Result<(), Fault> {
        match self.send(packet).await.map_err(socket_error)? {
            n if n == packet.len() => Ok(()),
            _ => Err(Fault::Lost),
        }
    }

    async fn receive(&self) -> Result<Vec<u8>, Fault> {
        let mut bytes = vec![0; MTU + 1];
        match self.recv(&mut bytes).await.map_err(socket_error)? {
            0 => Err(Fault::Lost),
            n if n > MTU => Err(Fault::Malformed),
            n => {
                bytes.truncate(n);
                Ok(bytes)
            }
        }
    }
}

#[cfg(test)]
mod tests;
