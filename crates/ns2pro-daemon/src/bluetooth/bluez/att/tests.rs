use super::super::{INPUT_SERVICE, channels::COMMAND};
use super::*;
use bluer::Uuid;
use ns2pro_protocol::{COMMON_UUID, PRO_UUID};
use std::{cell::RefCell, collections::VecDeque};

struct Script {
    sent: RefCell<Vec<Vec<u8>>>,
    replies: RefCell<VecDeque<Vec<u8>>>,
}

impl Script {
    fn new(replies: impl IntoIterator<Item = Vec<u8>>) -> Self {
        Self {
            sent: RefCell::default(),
            replies: RefCell::new(replies.into_iter().collect()),
        }
    }
}

impl Bearer for Script {
    async fn send_packet(&self, packet: &[u8]) -> Result<(), Fault> {
        self.sent.borrow_mut().push(packet.to_vec());
        Ok(())
    }

    async fn receive(&self) -> Result<Vec<u8>, Fault> {
        self.replies.borrow_mut().pop_front().ok_or(Fault::Lost)
    }
}

fn append_uuid(packet: &mut Vec<u8>, uuid: &str) {
    packet.extend(Uuid::parse_str(uuid).unwrap().as_bytes().iter().rev());
}

fn declaration(handle: u8, flags: u8, uuid: &str) -> Vec<u8> {
    let mut row = vec![handle, 0, flags, handle + 1, 0];
    append_uuid(&mut row, uuid);
    row
}

#[tokio::test]
async fn discovers_only_primary_services_and_uses_the_selected_value_handles() {
    let mut primary = vec![0x11, 20, 8, 0, 42, 0];
    append_uuid(&mut primary, INPUT_SERVICE);

    let mut inputs = vec![0x09, 21];
    inputs.extend(declaration(9, 0x10, COMMON_UUID));
    inputs.extend(declaration(21, 0x10, PRO_UUID));

    let mut command = vec![0x09, 21];
    command.extend(declaration(30, 0x04, COMMAND));

    let io = Script::new([
        vec![0x03, 0xf7, 0],
        vec![0x11, 6, 1, 0, 7, 0, 0x00, 0x18],
        primary,
        inputs,
        command,
        vec![5, 1, 23, 0, 2, 0x29],
        vec![0x1b, 22, 0, 0], // Early input cannot acknowledge a write.
        vec![0x13],
        vec![0x1b, 10, 0, 1],
        vec![0x1b, 22, 0, 2],
    ]);

    let service = discovery::primary(&io).await.unwrap();
    let pair = discovery::characteristics(&io, service).await.unwrap();
    assert_eq!(pair.input_uuid, PRO_UUID);
    assert_eq!((pair.input, pair.command), (22, 31));
    enable_notifications(&io, pair.input).await.unwrap();
    assert_eq!(notification(&io, pair.input).await.unwrap(), [2]);

    assert_eq!(
        *io.sent.borrow(),
        [
            vec![2, 247, 0],
            vec![0x10, 1, 0, 255, 255, 0, 0x28],
            vec![0x10, 8, 0, 255, 255, 0, 0x28],
            vec![8, 9, 0, 42, 0, 3, 0x28],
            vec![8, 23, 0, 42, 0, 3, 0x28],
            vec![4, 23, 0, 23, 0],
            vec![0x12, 23, 0, 1, 0],
        ]
    );
}

#[tokio::test]
async fn missing_service_invalid_ranges_and_loss_fail_before_subscribing() {
    for (page, expected) in [
        (vec![1, 0x10, 1, 0, 0x0a], Fault::Missing),
        (vec![1, 0x10, 1, 0, 5], Fault::Denied),
        (vec![0x11, 0], Fault::Malformed),
        (vec![0x11, 20, 1], Fault::Malformed),
        (vec![0x11, 6, 8, 0, 7, 0, 0, 0x18], Fault::Malformed),
        (vec![0x11, 6, 1, 0, 7, 0, 0, 0x18], Fault::Lost),
    ] {
        let io = Script::new([vec![3, 66, 0], page]);
        assert_eq!(discovery::primary(&io).await, Err(expected));
    }

    let io = Script::new([vec![3, 65, 0]]);
    assert_eq!(discovery::primary(&io).await, Err(Fault::Malformed));
    assert_eq!(io.sent.borrow().len(), 1);
}

#[tokio::test]
async fn never_writes_to_an_unverified_descriptor_or_incomplete_service() {
    let io = Script::new([vec![5, 1, 15, 0, 1, 0x29]]);
    assert_eq!(enable_notifications(&io, 14).await, Err(Fault::Missing));
    assert_eq!(io.sent.borrow().len(), 1);

    for (handle, expected) in [
        (9, Fault::Missing),
        (8, Fault::Malformed),
        (20, Fault::Malformed),
    ] {
        let mut page = vec![9, 21];
        page.extend(declaration(handle, 0x10, PRO_UUID));
        let io = Script::new([page, vec![1, 8, 11, 0, 0x0a]]);
        let range = discovery::Range { start: 8, end: 20 };
        assert_eq!(
            discovery::characteristics(&io, range).await.err(),
            Some(expected)
        );
        assert!(io.sent.borrow().iter().all(|packet| packet[0] == 8));
    }
}
