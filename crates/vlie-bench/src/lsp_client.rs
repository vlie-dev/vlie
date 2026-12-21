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

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// One message from the server, with the instants its first and last byte
/// arrived.
#[derive(Clone, Debug)]
pub(crate) struct Message {
    pub value: Value,
    pub first: Instant,
    pub last: Instant,
}

/// The answer to one request, with the instant its first byte was written.
#[derive(Clone, Debug)]
pub(crate) struct Response {
    /// The `result`, or the `error` object when the server answered with one.
    pub result: std::result::Result<Value, Value>,
    pub sent: Instant,
    pub first: Instant,
    pub last: Instant,
}

impl Response {
    /// From the request's first written byte to the response's first read
    /// byte (REQ-3930).
    pub(crate) fn latency(&self) -> Duration {
        self.first.saturating_duration_since(self.sent)
    }

    /// From the request's first written byte to the response's last read
    /// byte (REQ-3932).
    pub(crate) fn to_last_byte(&self) -> Duration {
        self.last.saturating_duration_since(self.sent)
    }
}

/// Why a wait ended without the message it waited for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum WaitError {
    /// Nothing matching arrived before the deadline.
    Timeout,
    /// The server closed its output, so it exited or crashed.
    Exited,
}

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WaitError::Timeout => f.write_str("the server didn't answer in time"),
            WaitError::Exited => f.write_str("the server exited"),
        }
    }
}

impl std::error::Error for WaitError {}

/// The result a client gives each request the server sends it.
pub(crate) type Responder = Box<dyn FnMut(&Value) -> Value + Send>;

/// A client of one server.
pub(crate) struct Client {
    writer: Box<dyn Write + Send>,
    incoming: Receiver<Message>,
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
    child: Option<Child>,
    /// Where every message sent and received is written, one JSON line each,
    /// when a run traces its traffic.
    trace: Option<std::io::BufWriter<std::fs::File>>,
}

impl Client {
    /// Write every message from now on to `path`, one JSON line per message
    /// with its direction, after its bytes are timed, so tracing moves no
    /// clock.
    pub(crate) fn trace_to(&mut self, path: &Path) -> Result<()> {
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

    /// Start `command` and talk to it over its standard streams, writing its
    /// error output to `stderr` when one is given.
    pub(crate) fn spawn(
        mut command: Command,
        stderr: Option<&Path>,
        responder: Responder,
    ) -> Result<Self> {
        let errors = match stderr {
            Some(path) => Stdio::from(
                std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?,
            ),
            None => Stdio::null(),
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()
            .with_context(|| format!("starting {:?}", command.get_program()))?;
        let stdin = child.stdin.take().context("the server's stdin")?;
        let stdout = child.stdout.take().context("the server's stdout")?;
        let mut client = Self::over(stdout, stdin, responder);
        client.child = Some(child);
        Ok(client)
    }

    /// Start `command`, which connects back to `listener`, and talk to it over
    /// the accepted socket (REQ-3977). Waits up to `timeout` for the
    /// connection.
    pub(crate) fn spawn_socket(
        mut command: Command,
        stderr: Option<&Path>,
        listener: std::net::TcpListener,
        timeout: Duration,
        responder: Responder,
    ) -> Result<Self> {
        let errors = match stderr {
            Some(path) => Stdio::from(
                std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?,
            ),
            None => Stdio::null(),
        };
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
            .with_context(|| format!("starting {:?}", command.get_program()))?;
        listener.set_nonblocking(true)?;
        let deadline = Instant::now() + timeout;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() > deadline || child.try_wait()?.is_some() {
                        let _ = child.kill();
                        return Err(WaitError::Timeout.into());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.into()),
            }
        };
        // The client takes one connection, so stop listening once it is made.
        drop(listener);
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        let mut client = Self::over(stream.try_clone()?, stream, responder);
        client.child = Some(child);
        Ok(client)
    }

    /// A client over a stream pair, read by its own thread.
    pub(crate) fn over(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        responder: Responder,
    ) -> Self {
        let (send, incoming) = channel();
        std::thread::spawn(move || read_messages(reader, |message| send.send(message).is_ok()));
        Self {
            writer: Box::new(writer),
            incoming,
            pending: BTreeMap::new(),
            responses: BTreeMap::new(),
            notifications: Vec::new(),
            responder,
            next_id: 1,
            versions: BTreeMap::new(),
            child: None,
            trace: None,
        }
    }

    /// Write one framed message and return the instant its first byte went
    /// out.
    fn send(&mut self, message: &Value) -> Result<Instant> {
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let at = Instant::now();
        self.writer.write_all(frame.as_bytes())?;
        self.writer.flush()?;
        self.traced("out", message);
        Ok(at)
    }

    pub(crate) fn notify(&mut self, method: &str, params: Value) -> Result<Instant> {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        message["params"] = params;
        self.send(&message)
    }

    /// Send a request and return its id without waiting, so several can be
    /// in flight at once.
    pub(crate) fn send_request(&mut self, method: &str, params: Value) -> Result<i64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        message["params"] = params;
        let sent = self.send(&message)?;
        self.pending.insert(id, sent);
        Ok(id)
    }

    /// The answer to request `id`, within `timeout`.
    pub(crate) fn wait_response(&mut self, id: i64, timeout: Duration) -> Result<Response> {
        let deadline = Instant::now() + timeout;
        let message = loop {
            if let Some(message) = self.responses.remove(&id) {
                break message;
            }
            self.pump(deadline)?;
        };
        let sent = self
            .pending
            .remove(&id)
            .context("a response to a request the client never sent")?;
        let result = match message.value.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(message.value.get("result").cloned().unwrap_or(Value::Null)),
        };
        Ok(Response {
            result,
            sent,
            first: message.first,
            last: message.last,
        })
    }

    /// Send a request and wait for its answer.
    pub(crate) fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Response> {
        let id = self.send_request(method, params)?;
        self.wait_response(id, timeout)
    }

    /// The first notification or server request `matches` accepts, within
    /// `timeout`, including one that arrived before the wait began.
    pub(crate) fn wait_notification(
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
    pub(crate) fn notifications(&mut self) -> &[Message] {
        while let Ok(message) = self.incoming.try_recv() {
            self.dispatch(message);
        }
        &self.notifications
    }

    /// Ask the server to cancel request `id`; its response still arrives,
    /// with a result or an error, and `wait_response` returns it.
    pub(crate) fn cancel(&mut self, id: i64) -> Result<Instant> {
        self.notify("$/cancelRequest", json!({"id": id}))
    }

    /// The process id of the server this client started, if it started one.
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// The version the client last sent for `uri`.
    pub(crate) fn version(&self, uri: &str) -> Option<i32> {
        self.versions.get(uri).copied()
    }

    /// The URIs of every open document.
    pub(crate) fn open_documents(&self) -> Vec<String> {
        self.versions.keys().cloned().collect()
    }

    /// Close an open document.
    pub(crate) fn close(&mut self, uri: &str) -> Result<Instant> {
        self.versions.remove(uri);
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
    }

    /// Whether the server's process has exited.
    pub(crate) fn exited(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|c| c.try_wait().ok().flatten().is_some())
    }

    /// Forget the notifications that arrived so far, so a later wait matches
    /// only one that arrives after this call.
    pub(crate) fn clear_notifications(&mut self) {
        while let Ok(message) = self.incoming.try_recv() {
            self.dispatch(message);
        }
        self.notifications.clear();
    }

    /// Receive one message before `deadline` and file it.
    fn pump(&mut self, deadline: Instant) -> Result<()> {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = match self.incoming.recv_timeout(left) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => return Err(WaitError::Timeout.into()),
            Err(RecvTimeoutError::Disconnected) => return Err(WaitError::Exited.into()),
        };
        self.dispatch(message);
        Ok(())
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
                    // A server that stopped reading fails its next request,
                    // which reports the failure.
                    let _ = self.send(&reply);
                }
                self.notifications.push(message);
            }
        }
    }

    /// Open a document at version 1.
    pub(crate) fn open(&mut self, uri: &str, language: &str, text: &str) -> Result<Instant> {
        self.versions.insert(uri.to_string(), 1);
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
        )
    }

    /// Send `changes` to an open document under its next version, and
    /// return the instant the edit's first byte went out.
    pub(crate) fn change(&mut self, uri: &str, changes: Value) -> Result<Instant> {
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

    /// Ask the server to shut down and exit, and wait up to ten seconds for
    /// its process to end before killing it.
    pub(crate) fn finish(mut self) {
        let _ = self.request("shutdown", Value::Null, Duration::from_secs(10));
        let _ = self.notify("exit", Value::Null);
        let Some(mut child) = self.child.take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
    }
}

/// Read `reader` until it ends, handing each framed message to `deliver`
/// until `deliver` returns false.
fn read_messages(mut reader: impl Read, mut deliver: impl FnMut(Message) -> bool) {
    let mut framer = Framer::default();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let at = Instant::now();
        for (body, first, last) in framer.feed(&buffer[..read], at) {
            // A body that isn't JSON is a server defect a benchmark can't
            // time; it's dropped, and the wait for its answer times out.
            let Ok(value) = serde_json::from_slice(&body) else {
                continue;
            };
            if !deliver(Message { value, first, last }) {
                return;
            }
        }
    }
}

/// Splits a byte stream into LSP frames, remembering the instant of the read
/// that delivered each frame's first byte.
#[derive(Default)]
struct Framer {
    buffer: Vec<u8>,
    first: Option<Instant>,
}

impl Framer {
    /// Add one read's bytes, stamped `at`, and return every frame they
    /// complete as its body with its first and last instant.
    fn feed(&mut self, chunk: &[u8], at: Instant) -> Vec<(Vec<u8>, Instant, Instant)> {
        if chunk.is_empty() {
            return Vec::new();
        }
        if self.buffer.is_empty() {
            self.first = Some(at);
        }
        self.buffer.extend_from_slice(chunk);
        let mut frames = Vec::new();
        while let Some((header_end, length)) = frame_header(&self.buffer) {
            let end = header_end + length;
            if self.buffer.len() < end {
                break;
            }
            let body = self.buffer[header_end..end].to_vec();
            self.buffer.drain(..end);
            frames.push((body, self.first.unwrap_or(at), at));
            // What is left arrived in this read, so the next frame's first
            // byte arrived now.
            self.first = (!self.buffer.is_empty()).then_some(at);
        }
        frames
    }
}

/// The end of a complete header block at the start of `buffer` and the
/// body length it declares.
fn frame_header(buffer: &[u8]) -> Option<(usize, usize)> {
    let end = buffer.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let headers = std::str::from_utf8(&buffer[..end]).ok()?;
    let length = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse::<usize>().ok())?
    })?;
    Some((end, length))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::Sender;

    use super::*;

    fn frame(value: &Value) -> Vec<u8> {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    /// Reads one framed message from a fake server's input.
    fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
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

    fn connected_streams() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server_end, _) = listener.accept().unwrap();
        server_end.set_nodelay(true).unwrap();
        client_end.set_nodelay(true).unwrap();
        (client_end, server_end)
    }

    /// A connected client and the server end of its socket.
    fn connected() -> (Client, TcpStream) {
        let (client_end, server_end) = connected_streams();
        let client = Client::over(
            client_end.try_clone().unwrap(),
            client_end,
            Box::new(|_| Value::Null),
        );
        (client, server_end)
    }

    #[test]
    fn a_frame_split_across_reads_takes_its_first_and_last_read_instants() {
        let mut framer = Framer::default();
        let bytes = frame(&json!({"id": 1, "result": "x"}));
        let start = Instant::now();
        let later = start + Duration::from_millis(30);
        assert!(framer.feed(&bytes[..5], start).is_empty());
        let frames = framer.feed(&bytes[5..], later);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, start);
        assert_eq!(frames[0].2, later);
    }

    #[test]
    fn two_frames_in_one_read_both_take_that_reads_instant() {
        let mut framer = Framer::default();
        let mut bytes = frame(&json!({"id": 1}));
        bytes.extend(frame(&json!({"id": 2})));
        let at = Instant::now();
        let frames = framer.feed(&bytes, at);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.1 == at && f.2 == at));
    }

    #[test]
    fn a_header_name_matches_in_any_case() {
        assert_eq!(frame_header(b"content-length: 2\r\n\r\n{}"), Some((21, 2)));
        assert_eq!(frame_header(b"Content-Length: 2\r\n"), None);
    }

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
