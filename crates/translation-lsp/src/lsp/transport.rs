//! The stdio transport and the ordered queue of messages to the editor.

use std::{
    io::{self, BufRead, Write, stdin, stdout},
    panic::panic_any,
    thread::{Builder, JoinHandle},
};

use crossbeam_channel::{Receiver, SendError, Sender, bounded};
#[cfg(test)]
use lsp_server::Connection;
use lsp_server::{ErrorCode, Message, RequestId, Response};
use lsp_types::notification::{Exit, Notification};
use serde::Serialize;
#[cfg(test)]
use serde_json::from_slice;
use serde_json::{Result as JsonResult, to_vec};

use super::server::LensItem;

/// The server's receiving channel and its handle for sending responses.
pub(crate) struct Transport {
    pub(super) receiver: Receiver<Message>,
    outbox: Outbox,
    discard: Option<Sender<Outgoing>>,
}

/// A handle for sending requests and notifications from the UI.
#[derive(Clone)]
pub(crate) struct Outbox(Output);

#[derive(Clone)]
enum Output {
    Stdio(Sender<Outgoing>),
    #[cfg(test)]
    Memory(Sender<Message>),
}

/// A message in the order in which it was handed to the writer.
enum Outgoing {
    Message(Message),
    CodeLenses { id: RequestId, items: Vec<LensItem> },
}

impl Transport {
    /// Returns a sender that the UI can share with its tasks.
    pub(super) fn outbox(&self) -> Outbox {
        self.outbox.clone()
    }

    pub(super) fn send(&self, message: Message) -> Result<(), SendError<()>> {
        self.send_outgoing(Outgoing::Message(message))
    }

    /// Hands CodeLenses to the writer before serializing them.
    pub(super) fn send_code_lenses(
        &self,
        id: RequestId,
        items: Vec<LensItem>,
    ) -> Result<(), SendError<()>> {
        self.send_outgoing(Outgoing::CodeLenses { id, items })
    }

    fn send_outgoing(&self, outgoing: Outgoing) -> Result<(), SendError<()>> {
        self.outbox
            .send_outgoing(outgoing)
            .map_err(|SendError(outgoing)| {
                // The writer may already have gone away. Drop even a rejected
                // response off the request loop while the transport is alive.
                if let Some(discard) = &self.discard {
                    let _ = discard.send(outgoing);
                }
                SendError(())
            })
    }

    /// Gives server tests the same in-memory client they use for other messages.
    #[cfg(test)]
    pub(super) fn memory() -> (Self, Connection) {
        let (server, client) = Connection::memory();
        (
            Self {
                receiver: server.receiver,
                outbox: server.sender.into(),
                discard: None,
            },
            client,
        )
    }
}

impl Outbox {
    pub(super) fn send(&self, message: Message) -> Result<(), SendError<()>> {
        self.send_outgoing(Outgoing::Message(message))
            .map_err(|_| SendError(()))
    }

    fn send_outgoing(&self, outgoing: Outgoing) -> Result<(), SendError<Outgoing>> {
        match &self.0 {
            Output::Stdio(sender) => sender.send(outgoing),
            #[cfg(test)]
            Output::Memory(sender) => {
                let message = match outgoing {
                    Outgoing::Message(message) => message,
                    Outgoing::CodeLenses { id, items } => encode_code_lenses(&id, &items)
                        .and_then(|body| from_slice(&body))
                        .unwrap_or_else(|_| code_lens_error(id).into()),
                };
                sender
                    .send(message)
                    .map_err(|SendError(message)| SendError(Outgoing::Message(message)))
            }
        }
    }
}

#[cfg(test)]
impl From<Sender<Message>> for Outbox {
    fn from(sender: Sender<Message>) -> Self {
        Self(Output::Memory(sender))
    }
}

/// The three threads that read, write, and release stdio traffic.
pub(super) struct IoThreads {
    reader: JoinHandle<io::Result<()>>,
    writer: JoinHandle<io::Result<()>>,
    dropper: JoinHandle<()>,
}

impl IoThreads {
    /// Joins in the same order as `lsp-server`'s stdio transport.
    pub(super) fn join(self) -> io::Result<()> {
        self.reader
            .join()
            .unwrap_or_else(|error| panic_any(error))?;
        self.dropper.join().unwrap_or_else(|error| panic_any(error));
        self.writer.join().unwrap_or_else(|error| panic_any(error))
    }
}

/// Starts one stdout writer and one stdin reader with rendezvous channels.
pub(super) fn start_stdio() -> (Transport, IoThreads) {
    let (discard, discarded) = bounded(0);
    let (send, outgoing) = bounded(0);
    let (incoming, receiver) = bounded(0);

    let writer_discard = discard.clone();
    let writer = Builder::new()
        .name("LspServerWriter".into())
        .spawn(move || write_messages(&mut stdout().lock(), outgoing, writer_discard))
        .unwrap();
    let dropper = Builder::new()
        .name("LspMessageDropper".into())
        .spawn(move || discarded.into_iter().for_each(drop))
        .unwrap();
    let reader = Builder::new()
        .name("LspServerReader".into())
        .spawn(move || read_messages(&mut stdin().lock(), incoming))
        .unwrap();

    (
        Transport {
            receiver,
            outbox: Outbox(Output::Stdio(send)),
            discard: Some(discard),
        },
        IoThreads {
            reader,
            writer,
            dropper,
        },
    )
}

/// Delivers input until EOF or until the `exit` notification has been delivered.
fn read_messages(input: &mut impl BufRead, incoming: Sender<Message>) -> io::Result<()> {
    while let Some(message) = Message::read(input).map_err(|error| {
        // The dependency includes input bytes in some InvalidData errors.
        if error.kind() == io::ErrorKind::InvalidData {
            io::Error::new(io::ErrorKind::InvalidData, "invalid LSP message")
        } else {
            error
        }
    })? {
        let exit = matches!(&message, Message::Notification(note) if note.method == Exit::METHOD);
        incoming
            .send(message)
            .map_err(|_| io::Error::other(SendError(())))?;
        if exit {
            break;
        }
    }
    Ok(())
}

/// Writes and flushes each message before receiving the next one.
fn write_messages(
    output: &mut impl Write,
    outgoing: Receiver<Outgoing>,
    discard: Sender<Outgoing>,
) -> io::Result<()> {
    outgoing.into_iter().try_for_each(|message| {
        let result = match &message {
            Outgoing::Message(message) => message.write(output),
            Outgoing::CodeLenses { id, items } => write_code_lenses(output, id, items),
        };
        let _ = discard.send(message);
        result
    })
}

/// Serializes the CodeLens result and its JSON-RPC envelope in one pass.
fn encode_code_lenses(id: &RequestId, items: &[LensItem]) -> JsonResult<Vec<u8>> {
    #[derive(Serialize)]
    struct Reply<'a> {
        jsonrpc: &'static str,
        id: &'a RequestId,
        result: &'a [LensItem],
    }

    to_vec(&Reply {
        jsonrpc: "2.0",
        id,
        result: items,
    })
}

fn code_lens_error(id: RequestId) -> Response {
    Response::new_err(
        id,
        ErrorCode::InternalError as i32,
        "Unable to serialize response".into(),
    )
}

/// Writes a frame only once the complete JSON body and its length are known.
fn write_code_lenses(
    output: &mut impl Write,
    id: &RequestId,
    items: &[LensItem],
) -> io::Result<()> {
    let Ok(body) = encode_code_lenses(id, items) else {
        return Message::from(code_lens_error(id.clone())).write(output);
    };
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

#[cfg(test)]
mod tests;
