// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JSON-RPC stdio client for LSP (Content-Length framed) and MCP
//! (newline-delimited) training sessions.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::release::wait_until;

/// LSP 3.18 `ContentModified` and `ServerCancelled` error codes that invite a retry.
const RETRY_CODES: [i64; 2] = [-32801, -32802];
const MAX_REQUEST_ATTEMPTS: usize = 20;
const LOG_TAIL_BYTES: usize = 4000;

/// A JSON-RPC server running on a child process's standard streams.
pub(super) struct JsonRpcServer {
    framed: bool,
    timeout: Duration,
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<Value, String>>,
    reader_handle: Option<JoinHandle<()>>,
    log: File,
    last_id: u64,
}

impl JsonRpcServer {
    /// Spawn a JSON-RPC server process with `args` and `env` overrides.
    pub(super) fn spawn<I, S>(
        binary: &OsStr,
        args: I,
        env: &[(&'static str, OsString)],
        framed: bool,
        timeout: Duration,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let log = tempfile::tempfile().context("creating temporary stderr log file")?;
        let stderr_log = log.try_clone().context("cloning stderr log file handle")?;

        let mut command = Command::new(binary);
        command
            .args(args)
            .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr_log));

        let mut child = command
            .spawn()
            .with_context(|| format!("spawning {}", binary.to_string_lossy()))?;
        let stdin = child.stdin.take().context("missing server stdin pipe")?;
        let stdout = child.stdout.take().context("missing server stdout pipe")?;

        let (tx, rx) = mpsc::channel();
        let reader_handle = thread::spawn(move || {
            read_loop(stdout, framed, &tx);
        });

        Ok(Self {
            framed,
            timeout,
            child,
            stdin: Some(stdin),
            messages: rx,
            reader_handle: Some(reader_handle),
            log,
            last_id: 0,
        })
    }

    /// Send a JSON-RPC 2.0 message with the given fields.
    pub(super) fn send(&mut self, mut fields: Map<String, Value>) -> Result<()> {
        fields.insert("jsonrpc".to_owned(), Value::String("2.0".to_owned()));
        let body = serde_json::to_vec(&Value::Object(fields))?;
        let stdin = self.stdin.as_mut().context("server stdin already closed")?;
        if self.framed {
            write!(stdin, "Content-Length: {}\r\n\r\n", body.len())?;
            stdin.write_all(&body)?;
        } else {
            stdin.write_all(&body)?;
            stdin.write_all(b"\n")?;
        }
        stdin.flush()?;
        Ok(())
    }

    /// Send a JSON-RPC notification.
    pub(super) fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let mut fields = Map::new();
        fields.insert("method".to_owned(), Value::String(method.to_owned()));
        fields.insert("params".to_owned(), params);
        self.send(fields)
    }

    /// Receive the next JSON-RPC message, replying to server-to-client requests.
    pub(super) fn receive(&mut self, awaited: &str) -> Result<Value> {
        let received = match self.messages.recv_timeout(self.timeout) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err("None".to_owned()),
            Err(RecvTimeoutError::Disconnected) => Err("None".to_owned()),
        };

        let message = match received {
            Ok(value) if value.is_object() => value,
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
        };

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
            self.send(reply)?;
        }

        Ok(message)
    }

    /// Send a request and retry while the server responds with a retryable error.
    pub(super) fn request(&mut self, method: &str, params: &Value) -> Result<Value> {
        for _ in 0..MAX_REQUEST_ATTEMPTS {
            self.last_id += 1;
            let request_id = self.last_id;
            let mut fields = Map::new();
            fields.insert("id".to_owned(), json!(request_id));
            fields.insert("method".to_owned(), Value::String(method.to_owned()));
            fields.insert("params".to_owned(), params.clone());
            self.send(fields)?;

            let reply = loop {
                let msg = self.receive(method)?;
                let matches_id = msg.get("id").and_then(Value::as_u64) == Some(request_id);
                if matches_id && msg.get("method").is_none() {
                    break msg;
                }
            };

            let code = reply
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_i64);
            if !code.is_some_and(|c| RETRY_CODES.contains(&c)) {
                return Ok(reply);
            }
        }
        bail!("{method}: the server kept cancelling the request");
    }

    /// Wait until a `$/logTrace` notification starts with `prefix`.
    pub(super) fn wait_for(&mut self, prefix: &str) -> Result<()> {
        loop {
            let message = self.receive(prefix)?;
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

    /// Close stdin, wait for the server to exit, and fail if it exits non-zero.
    pub(super) fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let status = wait_until(&mut self.child, Instant::now() + self.timeout)
            .map_err(|_| anyhow!("the server didn't exit"))?;
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
        let log = read_log_tail(&mut self.log);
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
        drop(self.stdin.take());
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_loop<R: Read>(stream: R, framed: bool, tx: &mpsc::Sender<Result<Value, String>>) {
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = Vec::new();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return,
            Ok(_) => {}
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
        }

        let payload = if framed {
            let mut length: usize = 0;
            loop {
                if line.iter().all(u8::is_ascii_whitespace) {
                    break;
                }
                let text = match std::str::from_utf8(&line) {
                    Ok(t) => t,
                    Err(error) => {
                        let _ = tx.send(Err(error.to_string()));
                        return;
                    }
                };
                let Some((name, value)) = text.split_once(':') else {
                    let _ = tx.send(Err(format!("invalid header: {text:?}")));
                    return;
                };
                if name.eq_ignore_ascii_case("content-length") {
                    match value.trim().parse::<usize>() {
                        Ok(n) => length = n,
                        Err(error) => {
                            let _ = tx.send(Err(error.to_string()));
                            return;
                        }
                    }
                }
                line.clear();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error) => {
                        let _ = tx.send(Err(error.to_string()));
                        return;
                    }
                }
            }
            let mut body = vec![0u8; length];
            if let Err(error) = reader.read_exact(&mut body) {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
            body
        } else {
            line
        };

        match serde_json::from_slice::<Value>(&payload) {
            Ok(value) => {
                if tx.send(Ok(value)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
        }
    }
}

/// Read all bytes written to a temporary log file.
pub(super) fn read_log_bytes(file: &mut File) -> Vec<u8> {
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(0)).is_ok() {
        let _ = file.read_to_end(&mut bytes);
    }
    bytes
}

/// Format up to the last `LOG_TAIL_BYTES` of `bytes` as lossy UTF-8.
pub(super) fn log_tail(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(LOG_TAIL_BYTES);
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

/// Read up to the last `LOG_TAIL_BYTES` of a temporary log file as lossy UTF-8.
pub(super) fn read_log_tail(file: &mut File) -> String {
    log_tail(&read_log_bytes(file))
}
