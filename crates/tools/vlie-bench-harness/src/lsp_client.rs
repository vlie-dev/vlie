// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one LSP client the benchmarks drive servers through (ADR-0486,
//! SPC-0831).
//!
//! Its clock runs on raw bytes: the reader stamps the instant each read
//! returns and gives every message the stamp of the read that delivered its
//! first byte and of the read that delivered its last, before any JSON is
//! parsed, and the writer stamps the instant it writes a message's first
//! byte (REQ-3930, REQ-3932). So a figure measures the server's bytes, not
//! the harness's parsing.
//!
//! No call waits without a limit: a server that answers nothing ends a wait
//! at its timeout, one that reads nothing ends a send at `WRITE_LIMIT`,
//! and one that exits or breaks the framing ends both at once.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

mod framing;
mod in_flight;
mod outbox;
mod process;
mod tree;

pub use in_flight::InFlight;
use outbox::Outbox;
use process::Server;
pub use tree::{Tree, refresh};

/// How long a server may leave a message unread before the send fails.
const WRITE_LIMIT: Duration = Duration::from_secs(60);

/// One message from the server, with the instants its first and last byte
/// arrived.
#[derive(Clone, Debug)]
pub struct Message {
    pub value: Value,
    pub first: Instant,
    pub last: Instant,
}

/// The answer to one request, with the instant its first byte was written.
#[derive(Clone, Debug)]
pub struct Response {
    /// The `result`, or the `error` object when the server answered with one.
    pub result: std::result::Result<Value, Value>,
    pub sent: Instant,
    pub first: Instant,
    pub last: Instant,
}

impl Response {
    /// From the request's first written byte to the response's first read
    /// byte (REQ-3930).
    pub fn latency(&self) -> Duration {
        self.first.saturating_duration_since(self.sent)
    }

    /// From the request's first written byte to the response's last read
    /// byte (REQ-3932).
    pub fn to_last_byte(&self) -> Duration {
        self.last.saturating_duration_since(self.sent)
    }
}

/// Why a wait ended without the message it waited for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WaitError {
    /// Nothing matching arrived before the deadline.
    Timeout,
    /// The server closed its output, so it exited or crashed.
    Exited,
    /// The server sent a header that doesn't say where its message ends, so
    /// nothing after it can be read.
    Malformed,
}

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WaitError::Timeout => f.write_str("the server didn't answer in time"),
            WaitError::Exited => f.write_str("the server exited"),
            WaitError::Malformed => f.write_str("the server broke the message framing"),
        }
    }
}

impl std::error::Error for WaitError {}

/// The result a client gives each request the server sends it.
pub type Responder = Box<dyn FnMut(&Value) -> Value + Send>;

/// A client of one server.
pub struct Client {
    outbox: Outbox,
    incoming: Receiver<std::result::Result<Message, WaitError>>,
    /// Why no message arrives any more, once none does.
    ended: Option<WaitError>,
    /// The instant each request still unanswered was written.
    pending: BTreeMap<i64, Instant>,
    /// Responses that arrived while the client waited for something else.
    responses: BTreeMap<i64, Message>,
    /// Notifications and server requests a wait passed over, so a later wait
    /// finds one that arrived before it began.
    notifications: Vec<Message>,
    responder: Responder,
    next_id: i64,
    /// The version of each open document, by URI.
    versions: BTreeMap<String, i32>,
    server: Option<Server>,
    /// Where every message sent and received is written, one JSON line each,
    /// when a run traces its traffic.
    trace: Option<std::io::BufWriter<std::fs::File>>,
}

impl Client {
    /// Write every message from now on to `path`, one JSON line per message
    /// with its direction, after its bytes are timed, so tracing moves no
    /// clock.
    pub fn trace_to(&mut self, path: &Path) -> Result<()> {
        let file =
            std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
        self.trace = Some(std::io::BufWriter::new(file));
        Ok(())
    }

    fn traced(&mut self, direction: &str, message: &Value) {
        if let Some(trace) = &mut self.trace {
            let _ = writeln!(trace, "{}", json!({"dir": direction, "message": message}));
        }
    }

    /// A client over a stream pair, read by its own thread.
    pub fn over(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        responder: Responder,
    ) -> Self {
        Self {
            outbox: Outbox::new(writer),
            incoming: framing::messages(reader),
            ended: None,
            pending: BTreeMap::new(),
            responses: BTreeMap::new(),
            notifications: Vec::new(),
            responder,
            next_id: 1,
            versions: BTreeMap::new(),
            server: None,
            trace: None,
        }
    }

    /// Write one framed message and return the instant its first byte went
    /// out.
    fn send(&mut self, message: &Value) -> Result<Instant> {
        // A server whose output has ended reads nothing either.
        if let Some(ended) = self.ended {
            return Err(ended.into());
        }
        self.outbox.queue(message);
        let at = self.outbox.flush(WRITE_LIMIT)?;
        self.traced("out", message);
        Ok(at)
    }

    pub fn notify(&mut self, method: &str, params: Value) -> Result<Instant> {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        message["params"] = params;
        self.send(&message)
    }

    /// Send a request and return its id without waiting, so several can be
    /// in flight at once.
    pub fn send_request(&mut self, method: &str, params: Value) -> Result<i64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        message["params"] = params;
        let sent = self.send(&message)?;
        self.pending.insert(id, sent);
        Ok(id)
    }

    /// The answer to request `id`, within `timeout`.
    pub fn wait_response(&mut self, id: i64, timeout: Duration) -> Result<Response> {
        let deadline = Instant::now() + timeout;
        while !self.responses.contains_key(&id) {
            self.pump(deadline)?;
        }
        self.answer(id)?
            .context("a response the client has already returned")
    }

    /// The answer to request `id` when it has been filed.
    fn answer(&mut self, id: i64) -> Result<Option<Response>> {
        let Some(message) = self.responses.remove(&id) else {
            return Ok(None);
        };
        let sent = self
            .pending
            .remove(&id)
            .context("a response to a request the client never sent")?;
        let result = match message.value.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(message.value.get("result").cloned().unwrap_or(Value::Null)),
        };
        Ok(Some(Response {
            result,
            sent,
            first: message.first,
            last: message.last,
        }))
    }

    /// Send a request and wait for its answer.
    pub fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Response> {
        let id = self.send_request(method, params)?;
        self.wait_response(id, timeout)
    }

    /// The first notification or server request `matches` accepts, within
    /// `timeout`, including one that arrived before the wait began.
    pub fn wait_notification(
        &mut self,
        timeout: Duration,
        matches: impl Fn(&Value) -> bool,
    ) -> Result<Message> {
        let deadline = Instant::now() + timeout;
        let mut checked = 0;
        loop {
            if let Some(at) = self.notifications[checked..]
                .iter()
                .position(|m| matches(&m.value))
            {
                return Ok(self.notifications.remove(checked + at));
            }
            checked = self.notifications.len();
            self.pump(deadline)?;
        }
    }

    /// Every notification and server request kept so far, after filing what
    /// has arrived, without removing any.
    pub fn notifications(&mut self) -> &[Message] {
        self.file_arrived();
        &self.notifications
    }

    /// Ask the server to cancel request `id`; its response still arrives,
    /// with a result or an error, and `wait_response` returns it.
    pub fn cancel(&mut self, id: i64) -> Result<Instant> {
        self.notify("$/cancelRequest", json!({"id": id}))
    }

    /// The process id of the server this client started, if it started one.
    pub fn pid(&self) -> Option<u32> {
        self.server.as_ref().map(Server::id)
    }

    /// The instant before the server's process was spawned, if this client
    /// started one.
    pub fn started(&self) -> Option<Instant> {
        self.server.as_ref().map(Server::started)
    }

    /// The version the client last sent for `uri`.
    pub fn version(&self, uri: &str) -> Option<i32> {
        self.versions.get(uri).copied()
    }

    /// The URIs of every open document.
    pub fn open_documents(&self) -> Vec<String> {
        self.versions.keys().cloned().collect()
    }

    /// Close an open document.
    pub fn close(&mut self, uri: &str) -> Result<Instant> {
        self.versions.remove(uri);
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
    }

    /// Why the server sends nothing any more, once it doesn't.
    pub fn ended(&mut self) -> Option<WaitError> {
        self.file_arrived()
    }

    /// Whether the server's process has exited.
    pub fn exited(&mut self) -> bool {
        self.server
            .as_mut()
            .is_some_and(|server| server.status().ok().flatten().is_some())
    }

    /// Forget the notifications that arrived so far, so a later wait matches
    /// only one that arrives after this call.
    pub fn clear_notifications(&mut self) {
        self.file_arrived();
        self.notifications.clear();
    }

    /// File every message that has arrived, without waiting, and return why
    /// no more will when none will.
    fn file_arrived(&mut self) -> Option<WaitError> {
        while self.ended.is_none() {
            match self.incoming.try_recv() {
                Ok(message) => self.file(message),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => self.ended = Some(WaitError::Exited),
            }
        }
        self.ended
    }

    /// Receive one message before `deadline` and file it.
    fn pump(&mut self, deadline: Instant) -> std::result::Result<(), WaitError> {
        if let Some(ended) = self.ended {
            return Err(ended);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match self.incoming.recv_timeout(left) {
            Ok(message) => self.file(message),
            Err(RecvTimeoutError::Timeout) => return Err(WaitError::Timeout),
            Err(RecvTimeoutError::Disconnected) => self.ended = Some(WaitError::Exited),
        }
        self.ended.map_or(Ok(()), Err)
    }

    /// File what the reader delivered: a message, or why there is no other.
    fn file(&mut self, arrived: std::result::Result<Message, WaitError>) {
        match arrived {
            Ok(message) => self.dispatch(message),
            Err(error) => self.ended = Some(error),
        }
    }

    /// File a message: answer a server request, keep a response by id, and
    /// keep every notification and server request for a later wait.
    fn dispatch(&mut self, message: Message) {
        self.traced("in", &message.value);
        let has_method = message.value.get("method").is_some();
        match message.value.get("id").and_then(Value::as_i64) {
            Some(id) if !has_method => {
                self.responses.insert(id, message);
            }
            _ => {
                if has_method && message.value.get("id").is_some() {
                    let result = (self.responder)(&message.value);
                    let reply =
                        json!({"jsonrpc": "2.0", "id": message.value["id"], "result": result});
                    // Not waited for: a server that stopped reading fails
                    // its next request, which reports the failure.
                    self.outbox.queue(&reply);
                    self.traced("out", &reply);
                }
                self.notifications.push(message);
            }
        }
    }

    /// Open a document at version 1.
    pub fn open(&mut self, uri: &str, language: &str, text: &str) -> Result<Instant> {
        self.versions.insert(uri.to_string(), 1);
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
        )
    }

    /// Send `changes` to an open document under its next version, and
    /// return the instant the edit's first byte went out.
    pub fn change(&mut self, uri: &str, changes: Value) -> Result<Instant> {
        let version = self
            .versions
            .get_mut(uri)
            .with_context(|| format!("{uri} isn't open"))?;
        *version += 1;
        let version = *version;
        let mut params = json!({"textDocument": {"uri": uri, "version": version}});
        params["contentChanges"] = changes;
        self.notify("textDocument/didChange", params)
    }
}

/// Standard LSP error code for a server-cancelled request (`ServerCancelled`).
pub const SERVER_CANCELLED: i64 = -32802;

/// The `file:` URI of `path` canonicalized, with Windows `\\?\` prefixes
/// stripped and non-path bytes percent-escaped.
pub fn file_uri(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = canonical.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!("//{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw.into_owned()
    };
    let text = if cfg!(windows) || !canonical.is_absolute() {
        stripped.replace('\\', "/")
    } else {
        stripped
    };
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                uri.push(byte as char);
            }
            other => {
                use std::fmt::Write as _;
                let _ = write!(uri, "%{other:02X}");
            }
        }
    }
    uri
}

/// Loopback LSP client and framing helpers shared by unit tests across bench crates.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_support {
    use std::io::BufRead;
    use std::net::{TcpListener, TcpStream};

    use serde_json::Value;

    use super::Client;

    /// Encode a fake server message with its LSP framing.
    pub fn frame(value: &Value) -> Vec<u8> {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    /// Reads one framed message from a fake server's input.
    pub fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
        let mut length = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let mut body = vec![0; length?];
        reader.read_exact(&mut body).ok()?;
        serde_json::from_slice(&body).ok()
    }

    pub(super) fn connected_streams() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback test listener");
        let addr = listener.local_addr().expect("read loopback listener addr");
        let client_end = TcpStream::connect(addr).expect("connect to loopback test listener");
        let (server_end, _) = listener.accept().expect("accept loopback test client");
        server_end
            .set_nodelay(true)
            .expect("disable Nagle on test server socket");
        client_end
            .set_nodelay(true)
            .expect("disable Nagle on test client socket");
        (client_end, server_end)
    }

    /// A connected client and the server end of its socket.
    pub fn connected() -> (Client, TcpStream) {
        let (client_end, server_end) = connected_streams();
        let client = Client::over(
            client_end
                .try_clone()
                .expect("clone loopback test client stream"),
            client_end,
            Box::new(|_| Value::Null),
        );
        (client, server_end)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::BufReader;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::{Sender, channel};

    use super::test_support::connected_streams;
    pub(crate) use super::test_support::{connected, frame, read_frame};
    use super::*;

    /// The fake server stamps the instant it writes each response's first
    /// byte, in the same process clock as the client, so the client's
    /// first-byte stamp must sit right after it, however slow the server's
    /// injected delay was.
    #[test]
    fn the_first_byte_stamp_follows_the_servers_write_within_a_millisecond() {
        let (mut client, server) = connected();
        let (stamps, written): (Sender<Instant>, _) = channel();
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut writer = server;
            for _ in 0..21 {
                let request = read_frame(&mut reader).unwrap();
                std::thread::sleep(Duration::from_millis(20));
                let bytes = frame(&json!({"jsonrpc": "2.0", "id": request["id"], "result": []}));
                stamps.send(Instant::now()).unwrap();
                writer.write_all(&bytes).unwrap();
            }
        });
        let mut gaps = Vec::new();
        for _ in 0..21 {
            let response = client
                .request(
                    "textDocument/foldingRange",
                    json!({}),
                    Duration::from_secs(5),
                )
                .unwrap();
            let server_wrote = written.recv().unwrap();
            gaps.push(response.first.saturating_duration_since(server_wrote));
            assert!(response.latency() >= Duration::from_millis(20));
        }
        gaps.sort();
        assert!(
            gaps[10] < Duration::from_millis(1),
            "p50 gap {:?}",
            gaps[10]
        );
        server_thread.join().unwrap();
    }

    /// The client stamps the first read before the server starts its delay.
    #[test]
    fn a_slow_large_answer_stamps_its_first_and_last_byte_apart() {
        struct SignalBeforeReading {
            stream: TcpStream,
            signal: Option<Sender<Instant>>,
        }

        impl Read for SignalBeforeReading {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if let Some(signal) = self.signal.take() {
                    signal.send(Instant::now()).unwrap();
                }
                self.stream.read(buf)
            }
        }

        let delay = Duration::from_millis(50);
        let timeout = Duration::from_secs(5);
        let (client_end, server) = connected_streams();
        let (signal, first_read) = channel();
        // The chain enters its second reader after the client stamps the first byte.
        let reader = client_end
            .try_clone()
            .unwrap()
            .take(1)
            .chain(SignalBeforeReading {
                stream: client_end.try_clone().unwrap(),
                signal: Some(signal),
            });
        let mut client = Client::over(reader, client_end, Box::new(|_| Value::Null));
        let (stamps, written) = channel();
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut writer = server;
            let request = read_frame(&mut reader).unwrap();
            let items: Vec<Value> = (0..20_000)
                .map(|i| json!({"name": format!("s{i}")}))
                .collect();
            let bytes = frame(&json!({"jsonrpc": "2.0", "id": request["id"], "result": items}));
            let half = bytes.len() / 2;
            let first = Instant::now();
            writer.write_all(&bytes[..half]).unwrap();
            let after_first_read = first_read.recv_timeout(timeout).unwrap();
            std::thread::sleep(delay);
            let second = Instant::now();
            writer.write_all(&bytes[half..]).unwrap();
            stamps.send((first, after_first_read, second)).unwrap();
        });
        let response = client
            .request("workspace/symbol", json!({"query": ""}), timeout)
            .unwrap();
        let (first, after_first_read, second) = written.recv().unwrap();
        assert!(
            response.first >= first,
            "first stamp {:?} preceded server write {:?}",
            response.first,
            first
        );
        assert!(
            response.first <= after_first_read,
            "first stamp {:?} was recorded after the first chunk had been framed ({:?})",
            response.first,
            after_first_read
        );
        assert!(
            response.last >= second,
            "last stamp {:?} preceded second write {:?}",
            response.last,
            second
        );
        let gap = second.saturating_duration_since(after_first_read);
        assert!(
            gap >= delay,
            "expected at least {delay:?} between parts, measured {gap:?}"
        );
        assert!(
            response.to_last_byte() >= response.latency() + gap,
            "to_last_byte {:?} was not separated from latency {:?} by gap {gap:?}",
            response.to_last_byte(),
            response.latency()
        );
        server_thread.join().unwrap();
    }

    /// Two requests in flight are answered out of order, and each wait gets
    /// its own answer; a notification between them waits for a later wait.
    #[test]
    fn requests_in_flight_are_matched_by_id() {
        let (mut client, server) = connected();
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut writer = server;
            let one = read_frame(&mut reader).unwrap();
            let two = read_frame(&mut reader).unwrap();
            for message in [
                json!({"jsonrpc": "2.0", "id": two["id"], "result": "two"}),
                json!({"jsonrpc": "2.0", "method": "$/progress", "params": {"token": 1}}),
                json!({"jsonrpc": "2.0", "id": one["id"], "error": {"code": -32801, "message": "modified"}}),
            ] {
                writer.write_all(&frame(&message)).unwrap();
            }
        });
        let one = client.send_request("a", json!({})).unwrap();
        let two = client.send_request("b", json!({})).unwrap();
        let first = client.wait_response(one, Duration::from_secs(5)).unwrap();
        assert_eq!(first.result.unwrap_err()["code"], -32801);
        let second = client.wait_response(two, Duration::from_secs(5)).unwrap();
        assert_eq!(second.result.unwrap(), "two");
        let progress = client
            .wait_notification(Duration::from_secs(5), |m| m["method"] == "$/progress")
            .unwrap();
        assert_eq!(progress.value["params"]["token"], 1);
        server_thread.join().unwrap();
    }

    /// The server's own request is answered by the responder, and a server
    /// that closes its output ends the wait as exited.
    #[test]
    fn a_server_request_is_answered_and_a_closed_server_reports_exited() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let mut client = Client::over(
            client_end.try_clone().unwrap(),
            client_end,
            Box::new(|request| json!([request["params"]["items"].as_array().map_or(0, Vec::len)])),
        );
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut writer = server;
            let ask = json!({"jsonrpc": "2.0", "id": 7, "method": "workspace/configuration",
                "params": {"items": [{}, {}]}});
            writer.write_all(&frame(&ask)).unwrap();
            read_frame(&mut reader).unwrap()
        });
        let error = client
            .wait_notification(Duration::from_secs(5), |m| m["method"] == "never")
            .unwrap_err();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
        let reply = server_thread.join().unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["result"], json!([2]));
    }

    /// The bytes of a server that breaks the framing end the wait with that
    /// reason, while the server still holds its output open.
    fn wait_after(bytes: &'static [u8]) -> String {
        let (mut client, mut server) = connected();
        server.write_all(bytes).unwrap();
        let error = client
            .wait_notification(Duration::from_millis(500), |_| true)
            .unwrap_err();
        drop(server);
        error.to_string()
    }

    const BROKEN_FRAMING: &str = "the server broke the message framing";

    #[test]
    fn a_header_block_without_a_usable_length_ends_the_wait() {
        for bytes in [
            &b"Content-Type: application/json\r\n\r\n{}"[..],
            b"Content-Length: two\r\n\r\n{}",
            b"Content-Length: -2\r\n\r\n{}",
        ] {
            assert_eq!(wait_after(bytes), BROKEN_FRAMING);
        }
    }

    #[test]
    fn two_lengths_that_disagree_end_the_wait() {
        let bytes = b"Content-Length: 2\r\nContent-Length: 40\r\n\r\n{}";
        assert_eq!(wait_after(bytes), BROKEN_FRAMING);
    }

    #[test]
    fn a_length_no_message_has_ends_the_wait() {
        let bytes = b"Content-Length: 18446744073709551615\r\n\r\n{}";
        assert_eq!(wait_after(bytes), BROKEN_FRAMING);
    }

    #[test]
    fn output_that_never_ends_a_header_block_ends_the_wait() {
        static NOISE: [u8; 64 * 1024] = [b'x'; 64 * 1024];
        assert_eq!(wait_after(&NOISE), BROKEN_FRAMING);
    }

    /// The reader is back for the next bytes before it parses the answer it
    /// has, so the time to parse a large answer isn't in the first byte of
    /// the message behind it (REQ-3930).
    #[test]
    fn a_large_answer_is_not_parsed_before_the_next_read() {
        struct Chunks {
            chunks: std::vec::IntoIter<Vec<u8>>,
            calls: Sender<Instant>,
        }

        impl Read for Chunks {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let _ = self.calls.send(Instant::now());
                let Some(chunk) = self.chunks.next() else {
                    return Ok(0);
                };
                buf[..chunk.len()].copy_from_slice(&chunk);
                Ok(chunk.len())
            }
        }

        let numbers: Vec<u32> = (0..1_000_000).collect();
        let bytes = frame(&json!({"id": 1, "result": numbers}));
        let started = Instant::now();
        let parsed: Value =
            serde_json::from_slice(&bytes[bytes.iter().position(|b| *b == b'{').unwrap()..])
                .unwrap();
        let parsing = started.elapsed();
        assert_eq!(parsed["id"], 1);
        let chunks: Vec<Vec<u8>> = bytes.chunks(32 * 1024).map(<[u8]>::to_vec).collect();
        let (calls, called) = channel();
        let reader = Chunks {
            chunks: chunks.into_iter(),
            calls,
        };
        let mut client = Client::over(reader, std::io::sink(), Box::new(|_| Value::Null));
        client.pending.insert(1, started);
        client.wait_response(1, Duration::from_secs(60)).unwrap();
        // The last call finds the end of the output; the one before it
        // returned the last bytes of the answer.
        let calls: Vec<Instant> = called.iter().collect();
        let gap = calls[calls.len() - 1] - calls[calls.len() - 2];
        assert!(
            gap < parsing / 2,
            "the reader was away for {gap:?}; parsing the answer takes {parsing:?}"
        );
    }

    #[test]
    fn a_message_to_a_closed_server_reports_exited() {
        struct Closed;

        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let (_open, output) = connected_streams();
        let mut client = Client::over(output, Closed, Box::new(|_| Value::Null));
        let error = client.notify("initialized", json!({})).unwrap_err();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
    }

    #[test]
    fn a_change_sends_the_next_version_of_an_open_document() {
        let (mut client, server) = connected();
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server);
            let open = read_frame(&mut reader).unwrap();
            let change = read_frame(&mut reader).unwrap();
            (open, change)
        });
        client.open("file:///a.java", "java", "class A {}").unwrap();
        client
            .change("file:///a.java", json!([{"text": "class B {}"}]))
            .unwrap();
        assert!(client.change("file:///b.java", json!([])).is_err());
        let (open, change) = server_thread.join().unwrap();
        assert_eq!(open["params"]["textDocument"]["version"], 1);
        assert_eq!(change["params"]["textDocument"]["version"], 2);
    }
}
