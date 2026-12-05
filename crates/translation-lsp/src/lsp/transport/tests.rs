use std::{mem::take, thread::spawn};

use crossbeam_channel::unbounded;
use lsp_server::{Notification, Request};
use serde_json::{Value, json};

use super::*;

#[derive(Default)]
struct Frames {
    pending: Vec<u8>,
    flushed: Vec<Vec<u8>>,
}

impl Write for Frames {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.pending.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushed.push(take(&mut self.pending));
        Ok(())
    }
}

#[test]
fn stdio_writes_and_flushes_all_messages_in_order() {
    let (sender, outgoing) = bounded(0);
    let (discard, discarded) = unbounded();
    let (_, receiver) = bounded(0);
    let transport = Transport {
        receiver,
        outbox: Outbox(Output::Stdio(sender)),
        discard: Some(discard.clone()),
    };
    let writer = spawn(move || {
        let mut frames = Frames::default();
        write_messages(&mut frames, outgoing, discard).unwrap();
        frames
    });

    let ui = transport.outbox();
    ui.send(Notification::new("before".into(), ()).into())
        .unwrap();
    transport
        .send_code_lenses("日本語".to_owned().into(), Vec::new())
        .unwrap();
    ui.send(Request::new(7.into(), "request".into(), ()).into())
        .unwrap();
    transport
        .send(Response::new_ok(5.into(), ()).into())
        .unwrap();
    drop(ui);
    drop(transport);

    let frames = writer.join().unwrap();
    assert!(frames.pending.is_empty());
    let payloads: Vec<Value> = frames
        .flushed
        .iter()
        .map(|frame| {
            let header_end = frame
                .windows(4)
                .position(|bytes| bytes == b"\r\n\r\n")
                .unwrap()
                + 4;
            let (header, body) = frame.split_at(header_end);
            assert_eq!(
                header,
                format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes()
            );
            from_slice(body).unwrap()
        })
        .collect();
    assert_eq!(
        payloads,
        [
            json!({"jsonrpc": "2.0", "method": "before"}),
            json!({"jsonrpc": "2.0", "id": "日本語", "result": []}),
            json!({"jsonrpc": "2.0", "id": 7, "method": "request"}),
            json!({"jsonrpc": "2.0", "id": 5, "result": null}),
        ]
    );
    assert_eq!(discarded.into_iter().count(), 4);
}

#[test]
fn read_stops_after_delivering_exit() {
    let (incoming, receiver) = unbounded();
    let mut bytes = Vec::new();
    Message::from(Notification::new("exit".into(), ()))
        .write(&mut bytes)
        .unwrap();
    let trailing = b"not a valid frame\r\n";
    bytes.extend_from_slice(trailing);

    let mut input = bytes.as_slice();
    read_messages(&mut input, incoming).unwrap();
    assert_eq!(input, trailing);
    let messages: Vec<_> = receiver.into_iter().collect();
    assert!(matches!(messages.as_slice(), [Message::Notification(note)] if note.method == "exit"));
}

#[test]
fn read_distinguishes_eof_truncation_and_invalid_data_without_echoing_the_payload() {
    let (incoming, receiver) = unbounded();
    read_messages(&mut &b""[..], incoming.clone()).unwrap();
    assert!(receiver.is_empty());

    let error =
        read_messages(&mut &b"Content-Length: 12\r\n\r\n{}"[..], incoming.clone()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);

    let error = read_messages(
        &mut &b"Content-Length: 14\r\n\r\nTEST-DOCUMENT!"[..],
        incoming,
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "invalid LSP message");
    assert!(receiver.is_empty());
}

#[test]
fn write_failure_releases_the_response_and_disconnects_the_writer() {
    struct BrokenPipe;

    impl Write for BrokenPipe {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            unreachable!("writing the header failed");
        }
    }

    let (sender, outgoing) = unbounded();
    let (discard, discarded) = unbounded();
    let (_, receiver) = bounded(0);
    let transport = Transport {
        receiver,
        outbox: Outbox(Output::Stdio(sender)),
        discard: Some(discard.clone()),
    };
    transport.send_code_lenses(1.into(), Vec::new()).unwrap();
    transport
        .send(Response::new_ok(2.into(), ()).into())
        .unwrap();
    let error = write_messages(&mut BrokenPipe, outgoing, discard).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(transport.send_code_lenses(3.into(), Vec::new()).is_err());
    drop(transport);

    let ids: Vec<_> = discarded
        .into_iter()
        .map(|message| match message {
            Outgoing::CodeLenses { id, .. } => id,
            Outgoing::Message(_) => panic!("the writer continued after the I/O error"),
        })
        .collect();
    assert_eq!(ids, [RequestId::from(1), RequestId::from(3)]);
}
