use super::*;
use alloc::{rc::Rc, vec};
use core::{cell::RefCell, convert::Infallible};

struct Adapter {
    inbox: Rc<RefCell<Inbox>>,
    peer: u32,
}

impl Transport for Adapter {
    type Error = Infallible;
    fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
        Ok(self.inbox.borrow_mut().dispatch(Some(7), self.peer, Connection::Ready, request, output).unwrap())
    }
}

#[test]
fn watch_negotiation_preserves_unsupported_and_rejects_malformed_replies() {
    struct WatchReply { status: i32, op: u8, body: &'static [u8] }
    impl Transport for WatchReply {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            assert_eq!(request, &[VERSION, WATCH]);
            Ok(document_wire::encode_response(output, self.op, self.status, self.body).unwrap())
        }
    }

    assert!(Client::new(WatchReply { status: 0, op: WATCH, body: &[] }).watch().is_ok());
    for status in [-34, INVALID] {
        assert!(matches!(
            Client::new(WatchReply { status, op: WATCH, body: &[] }).watch(),
            Err(ClientError::Remote(code)) if code == status
        ));
    }
    for (op, body) in [(STATUS, &[][..]), (WATCH, &[1][..])] {
        assert!(matches!(
            Client::new(WatchReply { status: 0, op, body }).watch(),
            Err(ClientError::Protocol)
        ));
    }
}

#[test]
fn bounded_chunks_acknowledgements_and_owner_checks() {
    let inbox = Rc::new(RefCell::new(Inbox::default()));
    inbox.borrow_mut().push(vec![b'x'; MAX_MESSAGE_BYTES]).unwrap();
    assert_eq!(inbox.borrow_mut().push(b"another".to_vec()), Err(-35));
    let mut client = Client::new(Adapter { inbox: inbox.clone(), peer: 7 });
    let status = client.status().unwrap();
    assert_eq!(status.connection, Connection::Ready);
    let (id, length) = status.message.unwrap();
    assert_eq!(length as usize, MAX_MESSAGE_BYTES);
    let mut total = 0;
    let mut chunk = [0; MAX_CHUNK];
    while total < length {
        let (reported, count) = client.read(id, total, &mut chunk).unwrap();
        assert_eq!(reported, length);
        assert!(count > 0 && chunk[..count].iter().all(|byte| *byte == b'x'));
        total += count as u32;
    }
    assert_eq!(client.read(id, 0, &mut chunk).unwrap().1, MAX_CHUNK);
    assert!(matches!(client.read(id, length + 1, &mut chunk), Err(ClientError::Remote(INVALID))));
    let mut other = Client::new(Adapter { inbox: inbox.clone(), peer: 8 });
    assert!(matches!(other.status(), Err(ClientError::Remote(NO_PEER))));
    assert!(matches!(other.ack(id), Err(ClientError::Remote(NO_PEER))));
    client.ack(id).unwrap();
    client.ack(id).unwrap();
    assert_eq!(client.status().unwrap().message, None);
    inbox.borrow_mut().push(b"next".to_vec()).unwrap();
    let next = client.status().unwrap().message.unwrap().0;
    assert_ne!(id, next);
    client.ack(id).unwrap();
    assert_eq!(client.status().unwrap().message.unwrap().0, next);
    let epoch = client.status().unwrap().epoch;
    inbox.borrow_mut().clear().unwrap();
    inbox.borrow_mut().push(b"fresh".to_vec()).unwrap();
    let status = client.status().unwrap();
    assert_eq!(status.epoch, epoch + 1);
    assert_ne!(next, status.message.unwrap().0);
    assert!(matches!(client.ack(next), Err(ClientError::Remote(NO_PEER))));
}

#[test]
fn rejects_invalid_messages_and_short_outputs_without_acknowledging() {
    let mut inbox = Inbox::default();
    assert_eq!(inbox.push(vec![]), Err(INVALID));
    assert_eq!(inbox.push(vec![0xff]), Err(INVALID));
    assert_eq!(inbox.push(vec![b'a'; MAX_MESSAGE_BYTES + 1]), Err(INVALID));
    inbox.push(b"message".to_vec()).unwrap();
    let id = inbox.pending.as_ref().unwrap().0;
    let mut request = [VERSION, ACK, 0, 0, 0, 0];
    request[2..].copy_from_slice(&id.to_le_bytes());
    assert_eq!(inbox.dispatch(Some(7), 7, Connection::Ready, &request, &mut [0; 6]), None);
    assert!(inbox.pending.is_some());
    let mut output = [0; MAX_FRAME];
    let length = inbox.dispatch(Some(7), 7, Connection::Ready, &[2, STATUS], &mut output).unwrap();
    assert_eq!(document_wire::decode_response(&output[..length], STATUS).unwrap().0, INVALID);
    inbox.epoch = u64::MAX;
    assert_eq!(inbox.clear(), Err(-30));
    assert!(inbox.pending.is_some());
}

#[test]
fn external_message_is_read_in_chunks_and_acknowledged_only_after_success() {
    struct External { fail_ack: bool, acknowledgements: usize }
    impl ExternalMessage for External {
        fn read(&mut self, _: u32, output: &mut [u8]) -> Result<usize, i32> {
            output.fill(b'x');
            Ok(output.len())
        }
        fn acknowledge(&mut self) -> Result<(), i32> {
            if self.fail_ack { return Err(-9); }
            self.acknowledgements += 1;
            Ok(())
        }
    }
    struct ExternalAdapter { inbox: Rc<RefCell<Inbox>>, external: Rc<RefCell<External>> }
    impl Transport for ExternalAdapter {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            Ok(self.inbox.borrow_mut().dispatch_external(
                Some(7), 7, Connection::Ready, request, output, &mut *self.external.borrow_mut(),
            ).unwrap())
        }
    }

    let inbox = Rc::new(RefCell::new(Inbox::default()));
    let external = Rc::new(RefCell::new(External { fail_ack: true, acknowledgements: 0 }));
    let max = crate::gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES;
    inbox.borrow_mut().push_external(max as u32).unwrap();
    let mut client = Client::with_codes(
        ExternalAdapter { inbox: inbox.clone(), external: external.clone() }, [STATUS, READ, ACK], max,
    );
    let (id, length) = client.status().unwrap().message.unwrap();
    assert_eq!(length as usize, max);
    let mut chunk = [0; 8];
    assert_eq!(client.read(id, length - 3, &mut chunk).unwrap(), (length, 3));
    assert_eq!(&chunk[..3], b"xxx");
    assert_eq!(client.read(id, length, &mut chunk).unwrap(), (length, 0));
    assert!(matches!(client.ack(id), Err(ClientError::Remote(-9))));
    assert!(inbox.borrow().has_external());
    external.borrow_mut().fail_ack = false;
    client.ack(id).unwrap();
    client.ack(id).unwrap();
    assert_eq!(external.borrow().acknowledgements, 1);
    assert!(inbox.borrow().is_empty());
}
