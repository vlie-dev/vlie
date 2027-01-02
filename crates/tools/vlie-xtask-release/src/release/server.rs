// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JSON-RPC stdio client for LSP (Content-Length framed) and MCP
//! (newline-delimited) training sessions.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::release::wait_until;
use vlie_xtask_core::process::receive_until;

use vlie_xtask_core::rpc::{read_lsp_frame, write_lsp_frame};

/// LSP 3.18 `ContentModified` and `ServerCancelled` error codes that invite a retry.
const RETRY_CODES: [i64; 2] = [-32801, -32802];
const MAX_REQUEST_ATTEMPTS: usize = 20;
const LOG_TAIL_BYTES: usize = 4000;

/// Wire framing used by a JSON-RPC stdio server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// LSP `Content-Length` headers followed by a JSON body.
    ContentLength,
    /// MCP newline-delimited JSON messages.
    NewlineDelimited,
}

impl Framing {
    /// Writes one JSON message and flushes the stream. Content-Length counts
    /// bytes, including every byte of a multibyte UTF-8 character.
    ///
    /// # Errors
    ///
    /// Serializing the message or writing to the stream fails.
    pub fn write(self, stream: &mut impl Write, message: &Value) -> Result<()> {
        match self {
            Self::ContentLength => write_lsp_frame(stream, message),
            Self::NewlineDelimited => {
                let body = serde_json::to_vec(message)?;
                stream.write_all(&body)?;
                stream.write_all(b"\n")?;
                stream.flush()?;
                Ok(())
            }
        }
    }

    /// Reads one JSON frame, or returns `None` when the stream ends between
    /// frames. A truncated frame is an error.
    ///
    /// # Errors
    ///
    /// Reading the stream, parsing the headers or decoding the JSON fails.
    pub fn read(self, stream: &mut impl BufRead) -> Result<Option<Value>> {
        match self {
            Self::ContentLength => read_lsp_frame(stream),
            Self::NewlineDelimited => {
                let mut line = Vec::new();
                if stream.read_until(b'\n', &mut line)? == 0 {
                    return Ok(None);
                }
                Ok(Some(serde_json::from_slice(&line)?))
            }
        }
    }
}

/// Sends and receives JSON-RPC frame objects through an external connection.
pub trait Transport {
    /// Writes a complete JSON-RPC frame object.
    ///
    /// # Errors
    ///
    /// Writing to the connection fails.
    fn send(&mut self, message: Map<String, Value>) -> Result<()>;

    /// Receives an object before the deadline. The awaited operation names
    /// the request or notification for contextual error reports.
    ///
    /// # Errors
    ///
    /// Reading or decoding the connection fails, or the deadline expires.
    fn receive(&mut self, awaited: &str, deadline: Instant) -> Result<Map<String, Value>>;
}

/// The protocol decisions of a JSON-RPC conversation, independent of the
/// connection's framing or process lifetime.
#[derive(Default)]
pub struct Session {
    last_id: u64,
}

impl Session {
    /// Writes the given fields with the JSON-RPC version set to 2.0.
    ///
    /// # Errors
    ///
    /// The transport cannot send the message.
    pub fn send(transport: &mut impl Transport, mut fields: Map<String, Value>) -> Result<()> {
        fields.insert("jsonrpc".to_owned(), Value::String("2.0".to_owned()));
        transport.send(fields)
    }

    /// Sends a notification without allocating a request ID.
    ///
    /// # Errors
    ///
    /// The transport cannot send the message.
    pub fn notify(transport: &mut impl Transport, method: &str, params: Value) -> Result<()> {
        let mut fields = Map::new();
        fields.insert("method".to_owned(), Value::String(method.to_owned()));
        fields.insert("params".to_owned(), params);
        Self::send(transport, fields)
    }

    /// Receives the next message and answers any server-to-client request.
    ///
    /// # Errors
    ///
    /// The transport cannot receive or answer the message.
    pub fn receive(
        transport: &mut impl Transport,
        awaited: &str,
        deadline: Instant,
    ) -> Result<Value> {
        let message = transport.receive(awaited, deadline)?;
        if let (Some(method), Some(id)) = (
            message.get("method").and_then(Value::as_str),
            message.get("id"),
        ) {
            let result = if method == "workspace/configuration" {
                let count = message
                    .get("params")
                    .and_then(|p| p.get("items"))
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                Value::Array(vec![Value::Null; count])
            } else {
                Value::Null
            };
            let mut reply = Map::new();
            reply.insert("id".to_owned(), id.clone());
            reply.insert("result".to_owned(), result);
            Self::send(transport, reply)?;
        }
        Ok(Value::Object(message))
    }

    /// Sends a request and returns its response, retrying on content modified
    /// and server cancelled errors. The same deadline covers every attempt.
    ///
    /// # Errors
    ///
    /// The transport fails, the request IDs are exhausted, or the server
    /// keeps cancelling every attempt.
    pub fn request(
        &mut self,
        transport: &mut impl Transport,
        method: &str,
        params: &Value,
        deadline: Instant,
    ) -> Result<Value> {
        for _ in 0..MAX_REQUEST_ATTEMPTS {
            self.last_id = self
                .last_id
                .checked_add(1)
                .context("request IDs exhausted")?;
            let request_id = self.last_id;
            let mut fields = Map::new();
            fields.insert("id".to_owned(), json!(request_id));
            fields.insert("method".to_owned(), Value::String(method.to_owned()));
            fields.insert("params".to_owned(), params.clone());
            Self::send(transport, fields)?;
            let reply = loop {
                let msg = Self::receive(transport, method, deadline)?;
                let matches_id = msg.get("id").and_then(Value::as_u64) == Some(request_id);
                if matches_id && msg.get("method").is_none() {
                    break msg;
                }
            };
            let code = reply
                .get("error")
                .and_then(|error| error.get("code"))
                .and_then(Value::as_i64);
            if !code.is_some_and(|code| RETRY_CODES.contains(&code)) {
                return Ok(reply);
            }
        }
        bail!("{method}: the server kept cancelling the request")
    }

    /// Waits for a trace notification whose message starts with `prefix`.
    ///
    /// # Errors
    ///
    /// The transport fails or the deadline expires.
    pub fn wait_for(transport: &mut impl Transport, prefix: &str, deadline: Instant) -> Result<()> {
        loop {
            let message = Self::receive(transport, prefix, deadline)?;
            let is_trace = message.get("method").and_then(Value::as_str) == Some("$/logTrace");
            let matches = message
                .get("params")
                .and_then(|p| p.get("message"))
                .and_then(Value::as_str)
                .is_some_and(|text| text.starts_with(prefix));
            if is_trace && matches {
                return Ok(());
            }
        }
    }
}

struct ChildTransport {
    framing: Framing,
    timeout: Duration,
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<(Instant, Value), String>>,
    log: File,
}

impl Transport for ChildTransport {
    fn send(&mut self, message: Map<String, Value>) -> Result<()> {
        let stdin = self.stdin.as_mut().context("server stdin already closed")?;
        self.framing.write(stdin, &Value::Object(message))
    }

    fn receive(&mut self, awaited: &str, deadline: Instant) -> Result<Map<String, Value>> {
        let timed_out = || format!("timed out after {:?}", self.timeout);
        let received = match receive_until(&self.messages, deadline) {
            Ok(Ok((_, value))) => Ok(value),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err(timed_out()),
            Err(RecvTimeoutError::Disconnected) => Err("the server closed its output".to_owned()),
        };

        match received {
            Ok(Value::Object(message)) => Ok(message),
            Ok(other) => {
                let _ = self.child.kill();
                let log = read_log_tail(&mut self.log);
                bail!("no answer to {awaited}: {other}\n{log}");
            }
            Err(detail) => {
                let _ = self.child.kill();
                let log = read_log_tail(&mut self.log);
                bail!("no answer to {awaited}: {detail}\n{log}");
            }
        }
    }
}

/// A JSON-RPC server running on a child process's standard streams.
pub struct JsonRpcServer {
    transport: ChildTransport,
    session: Session,
}

impl JsonRpcServer {
    /// Spawn a JSON-RPC server process with `args`, `env` overrides, and `framing`.
    pub fn spawn<I, S>(
        binary: &OsStr,
        args: I,
        env: &[(&'static str, OsString)],
        framing: Framing,
        timeout: Duration,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(binary);
        command
            .args(args)
            .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())));
        Self::spawn_command(&mut command, framing, timeout)
    }

    /// Spawn a server using the caller's working directory and environment.
    pub fn spawn_command(
        command: &mut Command,
        framing: Framing,
        timeout: Duration,
    ) -> Result<Self> {
        let log = tempfile::tempfile().context("creating temporary stderr log file")?;
        let stderr_log = log.try_clone().context("cloning stderr log file handle")?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr_log));
        let program = command.get_program().to_string_lossy().into_owned();
        let mut child = command
            .spawn()
            .with_context(|| format!("spawning {program}"))?;
        let stdin = child.stdin.take().context("missing server stdin pipe")?;
        let stdout = child.stdout.take().context("missing server stdout pipe")?;

        let (tx, rx) = mpsc::channel();
        // Detach the stdout reader thread: a static BOLT writer or other
        // descendant can inherit stdout and keep it open after the server
        // exits, so finish() and Drop must never block joining this thread.
        thread::spawn(move || {
            read_loop(stdout, framing, &tx);
        });

        Ok(Self {
            transport: ChildTransport {
                framing,
                timeout,
                child,
                stdin: Some(stdin),
                messages: rx,
                log,
            },
            session: Session::default(),
        })
    }

    /// Send a JSON-RPC 2.0 message with the given fields.
    pub fn send(&mut self, fields: Map<String, Value>) -> Result<()> {
        Session::send(&mut self.transport, fields)
    }

    /// Send a JSON-RPC notification.
    pub fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        Session::notify(&mut self.transport, method, params)
    }

    /// Receive the next JSON-RPC message before `deadline`, replying to
    /// server-to-client requests.
    pub fn receive(&mut self, awaited: &str, deadline: Instant) -> Result<Value> {
        Session::receive(&mut self.transport, awaited, deadline)
    }

    /// Receive the next frame with its arrival timestamp, leaving replies to the caller.
    #[cfg(target_os = "linux")]
    pub fn receive_until(&mut self, deadline: Instant) -> Result<(Instant, Value)> {
        let error = match receive_until(&self.transport.messages, deadline) {
            Ok(Ok((stamp, message))) if message.is_object() => return Ok((stamp, message)),
            Ok(Ok((_, message))) => format!("invalid LSP frame: {message}"),
            Ok(Err(error)) => format!("invalid LSP frame: {error}"),
            Err(RecvTimeoutError::Disconnected) => {
                "LSP closed before the diagnostic arrived".to_owned()
            }
            Err(RecvTimeoutError::Timeout) => "first-use LSP session timed out".to_owned(),
        };
        let log = read_log_tail(&mut self.transport.log);
        bail!("{error}\n{log}")
    }

    /// End the isolated process group of a first-use session.
    #[cfg(target_os = "linux")]
    pub fn stop_group(&mut self) {
        use rustix::process::Signal;

        crate::release::signal_group(&self.transport.child, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.transport.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => {
                    crate::release::signal_group(&self.transport.child, Signal::KILL);
                    let _ = self.transport.child.wait();
                    break;
                }
            }
        }
        drop(self.transport.stdin.take());
    }

    /// Send a request and retry while the server responds with a retryable
    /// error. The time limit covers every attempt and whatever else the server
    /// sends meanwhile.
    pub fn request(&mut self, method: &str, params: &Value) -> Result<Value> {
        let deadline = Instant::now() + self.transport.timeout;
        self.session
            .request(&mut self.transport, method, params, deadline)
    }

    /// Wait until a `$/logTrace` notification starts with `prefix`.
    pub fn wait_for(&mut self, prefix: &str) -> Result<()> {
        let deadline = Instant::now() + self.transport.timeout;
        Session::wait_for(&mut self.transport, prefix, deadline)
    }

    /// Close stdin, wait for the server to exit, and fail if it exits non-zero.
    pub fn finish(mut self) -> Result<()> {
        drop(self.transport.stdin.take());
        let status = wait_until(
            &mut self.transport.child,
            Instant::now() + self.transport.timeout,
        )
        .map_err(|_| anyhow!("the server didn't exit"))?;
        let log = read_log_tail(&mut self.transport.log);
        if !status.success() {
            let code = status
                .code()
                .map_or_else(|| "signal".to_owned(), |c| c.to_string());
            bail!("the server exited {code}\n{log}");
        }
        Ok(())
    }
}

impl Drop for JsonRpcServer {
    fn drop(&mut self) {
        drop(self.transport.stdin.take());
        if wait_until(
            &mut self.transport.child,
            Instant::now() + self.transport.timeout,
        )
        .is_err()
        {
            let _ = self.transport.child.kill();
            let _ = self.transport.child.wait();
        }
    }
}

fn read_loop<R: Read>(
    stream: R,
    framing: Framing,
    tx: &mpsc::Sender<Result<(Instant, Value), String>>,
) {
    let mut reader = BufReader::new(stream);
    loop {
        match framing.read(&mut reader) {
            Ok(Some(value)) => {
                if tx.send(Ok((Instant::now(), value))).is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
        }
    }
}

/// Read all bytes written to a temporary log file.
pub fn read_log_bytes(file: &mut File) -> Vec<u8> {
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(0)).is_ok() {
        let _ = file.read_to_end(&mut bytes);
    }
    bytes
}

/// Format up to the last `LOG_TAIL_BYTES` of `bytes` as lossy UTF-8.
pub fn log_tail(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(LOG_TAIL_BYTES);
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

/// Read up to the last `LOG_TAIL_BYTES` of a temporary log file as lossy UTF-8.
pub fn read_log_tail(file: &mut File) -> String {
    log_tail(&read_log_bytes(file))
}
