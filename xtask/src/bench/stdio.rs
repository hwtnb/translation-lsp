//! The benchmark's stdio client timestamps complete frames before decoding JSON.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use lsp_server::{Message, Notification, Request};
use serde_json::Value;
use tempfile::{TempDir, tempdir};

use super::cpu;

const MESSAGE_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HEADER: usize = 8 * 1024;
const MAX_BODY: usize = 32 * 1024 * 1024;

/// A process that is terminated and reaped when the client stops using it.
pub(super) struct Process {
    child: Child,
    #[cfg(target_os = "macos")]
    group: bool,
}

impl Process {
    /// A child whose PID is also the PID being measured.
    pub(super) fn new(child: Child) -> Self {
        Self {
            child,
            #[cfg(target_os = "macos")]
            group: false,
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if self.group && matches!(self.child.try_wait(), Ok(None)) {
            // The timer and its server share the process group we created.
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{}", self.child.id())])
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits for a process while keeping its termination deadline.
pub(super) fn wait_for_exit(process: &mut Process, timeout: Duration) -> Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = process.child.try_wait()? {
            return Ok(status);
        }
        ensure!(
            Instant::now() < deadline,
            "Process did not exit before deadline"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// An unread LSP message and the instant when its last byte arrived.
struct Frame {
    body: Vec<u8>,
    received: Instant,
}

/// The time between flushing the request and receiving the complete response.
pub(super) struct Timing {
    pub received: Instant,
    pub elapsed: Duration,
}

/// A validated response and its timing.
pub(super) struct Reply {
    pub result: Value,
    pub timing: Timing,
}

/// One server with independent reader and writer so blocked I/O has a deadline.
pub(super) struct Server {
    process: Process,
    pid: u32,
    /// The instant just before launching the server executable.
    pub spawned: Instant,
    outgoing: SyncSender<Message>,
    written: Receiver<io::Result<Instant>>,
    incoming: Receiver<io::Result<Frame>>,
    next_id: i32,
    home: TempDir,
    disk_cache: bool,
}

impl Server {
    /// Starts a server with its own home and no inherited API key.
    pub(super) fn spawn(binary: &Path, disk_cache: bool) -> Result<Self> {
        let home = tempdir()?;
        if disk_cache {
            fs::create_dir_all(cache_directory(home.path()))?;
        }
        let mut command = Command::new(binary);
        command.stderr(File::create(home.path().join("stderr"))?);
        #[cfg(target_os = "macos")]
        if disk_cache {
            command = timed_command(binary, home.path())?;
        }
        command
            .arg("--stdio")
            .current_dir(home.path())
            .env("HOME", home.path())
            .env("XDG_CACHE_HOME", home.path().join("cache"))
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("OPENAI_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let spawned = Instant::now();
        let mut process = Process::new(
            command
                .spawn()
                .with_context(|| format!("Starting {}", binary.display()))?,
        );
        let pid = process.child.id();
        #[cfg(target_os = "macos")]
        let pid = if disk_cache {
            process.group = true;
            wait_for_server_pid(&mut process, home.path())?
        } else {
            pid
        };
        let input = process.child.stdin.take().context("Missing server stdin")?;
        let output = process
            .child
            .stdout
            .take()
            .context("Missing server stdout")?;
        let (outgoing, outgoing_rx) = sync_channel::<Message>(1);
        let (written_tx, written) = sync_channel(1);
        let (incoming_tx, incoming) = sync_channel(1);

        thread::Builder::new()
            .name("bench-stdin".into())
            .spawn(move || {
                let mut input = input;
                while let Ok(message) = outgoing_rx.recv() {
                    // Message::write flushes the entire request before it returns.
                    let result = message.write(&mut input).map(|()| Instant::now());
                    let failed = result.is_err();
                    if written_tx.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("bench-stdout".into())
            .spawn(move || {
                let mut output = BufReader::new(output);
                loop {
                    let result = match read_frame(&mut output) {
                        Ok(Some(frame)) => Ok(frame),
                        Ok(None) => break,
                        Err(error) => Err(error),
                    };
                    let failed = result.is_err();
                    if incoming_tx.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;

        Ok(Self {
            process,
            pid,
            spawned,
            outgoing,
            written,
            incoming,
            next_id: 0,
            home,
            disk_cache,
        })
    }

    /// Returns the PID of the measured server.
    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    /// Sends a notification and waits for the writer to flush it.
    pub(super) fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(
            Notification::new(method.to_owned(), params).into(),
            Instant::now() + MESSAGE_TIMEOUT,
        )?;
        Ok(())
    }

    /// Sends one request and returns its validated response and timing.
    pub(super) fn request(&mut self, method: &str, params: Value) -> Result<Reply> {
        self.next_id += 1;
        let id = self.next_id;
        let deadline = Instant::now() + MESSAGE_TIMEOUT;
        let written = self.send(
            Request::new(id.into(), method.to_owned(), params).into(),
            deadline,
        )?;
        receive_response(&self.incoming, id, written, deadline)
    }

    /// Shuts down over LSP and returns the CPU time in disk-cache trials.
    pub(super) fn shutdown(mut self) -> Result<Option<cpu::Usage>> {
        #[cfg(target_os = "linux")]
        let cpu = self
            .disk_cache
            .then(|| cpu::sample_linux(self.pid()))
            .transpose()?;
        #[cfg(not(target_os = "linux"))]
        let cpu = None;

        self.request("shutdown", Value::Null)?;
        self.notify("exit", Value::Null)?;
        let status = wait_for_exit(&mut self.process, MESSAGE_TIMEOUT)?;
        ensure!(status.success(), "Server exited with {status}");
        if self.disk_cache {
            check_empty_cache(self.home.path())?;
            #[cfg(target_os = "macos")]
            return Ok(Some(cpu::parse_time(&fs::read_to_string(
                self.home.path().join("time"),
            )?)?));
        }
        Ok(cpu)
    }

    /// Returns the writer's timestamp after the complete message was flushed.
    fn send(&self, message: Message, deadline: Instant) -> Result<Instant> {
        self.outgoing
            .try_send(message)
            .context("Handing the message to the server writer")?;
        Ok(self
            .written
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("Waiting for the writer to flush the message")??)
    }
}

/// Runs BSD time with a shell that records its PID before becoming the server.
#[cfg(target_os = "macos")]
fn timed_command(binary: &Path, home: &Path) -> Result<Command> {
    use std::os::unix::process::CommandExt;

    let mut command = Command::new("/usr/bin/time");
    command
        .args([
            "-p",
            "/bin/sh",
            "-c",
            r#"printf '%s\n' "$$" > "$1" && shift && exec "$@" 2>stderr"#,
            "bench",
        ])
        .arg(home.join("pid"))
        .arg(binary)
        .process_group(0)
        .env("LC_ALL", "C")
        .stderr(File::create(home.join("time"))?);
    Ok(command)
}

/// Waits for exec's PID so memory readings target the server instead of time.
#[cfg(target_os = "macos")]
fn wait_for_server_pid(process: &mut Process, home: &Path) -> Result<u32> {
    let deadline = Instant::now() + MESSAGE_TIMEOUT;
    let path = home.join("pid");
    loop {
        match fs::read_to_string(&path) {
            Ok(text) if !text.is_empty() => {
                return text.trim().parse().context("Invalid server PID");
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if let Some(status) = process.child.try_wait()? {
            bail!("CPU timer exited before starting the server: {status}");
        }
        ensure!(Instant::now() < deadline, "Server did not report its PID");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Finds the disk cache of the temporary home on macOS or Linux.
fn cache_directory(home: &Path) -> PathBuf {
    let cache = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else {
        home.join("cache")
    };
    cache.join("translation-lsp/translations")
}

/// Confirms that the temporary disk cache gained no translation files.
fn check_empty_cache(home: &Path) -> Result<()> {
    let mut entries = fs::read_dir(cache_directory(home))?;
    ensure!(
        entries.next().transpose()?.is_none(),
        "Expected an empty disk cache"
    );
    Ok(())
}

/// Matches the response to the one outstanding request and calculates the time.
fn receive_response(
    incoming: &Receiver<io::Result<Frame>>,
    id: i32,
    written: Instant,
    deadline: Instant,
) -> Result<Reply> {
    loop {
        let frame = incoming
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("Waiting for a complete response frame")??;
        ensure!(
            frame.received <= deadline,
            "Response frame arrived after deadline"
        );
        let elapsed = frame.received.saturating_duration_since(written);
        let mut message: Value =
            serde_json::from_slice(&frame.body).context("Decoding LSP JSON")?;
        ensure!(message["jsonrpc"] == "2.0", "Missing JSON-RPC version");
        if message["method"].is_string() {
            ensure!(
                message.get("id").is_none(),
                "Unexpected request from the server"
            );
            ensure!(
                Instant::now() < deadline,
                "Waiting for a response exceeded the deadline"
            );
            continue;
        }
        ensure!(message["id"] == id, "Unexpected response ID");
        if let Some(error) = message.get("error") {
            bail!("Server returned LSP error {}", error["code"]);
        }
        let result = message
            .as_object_mut()
            .and_then(|object| object.remove("result"))
            .context("Missing response result")?;
        return Ok(Reply {
            result,
            timing: Timing {
                received: frame.received,
                elapsed,
            },
        });
    }
}

/// Reads one bounded LSP frame and timestamps it without decoding its body.
fn read_frame(reader: &mut impl BufRead) -> io::Result<Option<Frame>> {
    let mut remaining = MAX_HEADER;
    let mut header = Vec::new();
    let mut length = None;
    loop {
        header.clear();
        let read = reader
            .by_ref()
            .take(remaining as u64)
            .read_until(b'\n', &mut header)?;
        if read == 0 && remaining == MAX_HEADER {
            return Ok(None);
        }
        remaining -= read;
        let line = header
            .strip_suffix(b"\r\n")
            .ok_or_else(|| invalid_frame("Incomplete or oversized LSP header"))?;
        if line.is_empty() {
            break;
        }
        let line = str::from_utf8(line).map_err(|_| invalid_frame("Invalid LSP header"))?;
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| invalid_frame("Invalid LSP header"))?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(invalid_frame("Duplicate Content-Length"));
            }
            let value = value.trim();
            if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid_frame("Invalid Content-Length"));
            }
            let size = value
                .parse::<usize>()
                .map_err(|_| invalid_frame("Invalid Content-Length"))?;
            if size == 0 || size > MAX_BODY {
                return Err(invalid_frame(
                    "LSP body length is outside the allowed range",
                ));
            }
            length = Some(size);
        }
    }

    let mut body = vec![0; length.ok_or_else(|| invalid_frame("Missing Content-Length"))?];
    reader.read_exact(&mut body)?;
    let received = Instant::now();
    Ok(Some(Frame { body, received }))
}

/// Creates a framing error without including message contents.
fn invalid_frame(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_frame_at_a_time_from_fragmented_input() {
        let wire = b"content-length: 5\r\nContent-Type: application/vscode-jsonrpc\r\n\r\nfirstContent-Length: 6\r\n\r\nsecond";
        let mut reader = BufReader::with_capacity(4, wire.as_slice());
        assert_eq!(read_frame(&mut reader).unwrap().unwrap().body, b"first");
        assert_eq!(read_frame(&mut reader).unwrap().unwrap().body, b"second");
        assert!(read_frame(&mut reader).unwrap().is_none());
    }

    #[test]
    fn rejects_bad_headers_and_incomplete_bodies() {
        for body in [
            "Content-Length: x\r\n\r\n",
            "Content-Length: 0\r\n\r\n",
            "Content-Length: 33554433\r\n\r\n",
            "Content-Length: 1\r\nContent-Length: 2\r\n\r\n",
            "Content-Length: 1\r\n",
            "Content-Type: example\r\n\r\n",
            "Content-Length: 8\r\n\r\nshort",
        ] {
            assert!(read_frame(&mut body.as_bytes()).is_err(), "{body:?}");
        }
        assert!(read_frame(&mut vec![b'x'; MAX_HEADER].as_slice()).is_err());
    }

    #[test]
    fn measures_the_frame_timestamp_after_ignoring_notifications() {
        let (send, receive) = sync_channel(2);
        let written = Instant::now();
        let received = written + Duration::from_millis(5);
        for (body, received) in [
            (r#"{"jsonrpc":"2.0","method":"test"}"#, written),
            (r#"{"jsonrpc":"2.0","id":1,"result":[]}"#, received),
        ] {
            send.send(Ok(Frame {
                body: body.as_bytes().to_vec(),
                received,
            }))
            .unwrap();
        }
        let reply =
            receive_response(&receive, 1, written, written + Duration::from_secs(1)).unwrap();
        assert_eq!(reply.timing.received, received);
        assert_eq!(reply.timing.elapsed, Duration::from_millis(5));
        assert_eq!(reply.result.as_array().unwrap().len(), 0);
    }

    #[test]
    fn rejects_error_responses_and_wrong_ids() {
        for (body, error) in [
            (
                r#"{"jsonrpc":"2.0","id":4,"result":[]}"#,
                "Unexpected response ID",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"internal"}}"#,
                "Server returned LSP error -32603",
            ),
        ] {
            let (send, receive) = sync_channel(1);
            let now = Instant::now();
            send.send(Ok(Frame {
                body: body.as_bytes().to_vec(),
                received: now,
            }))
            .unwrap();
            let result = receive_response(&receive, 1, now, now);
            assert_eq!(result.err().unwrap().to_string(), error);
        }
    }
}
