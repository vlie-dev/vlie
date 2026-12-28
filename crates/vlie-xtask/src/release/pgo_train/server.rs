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

/// LSP 3.18 `ContentModified` and `ServerCancelled` error codes that invite a retry.
const RETRY_CODES: [i64; 2] = [-32801, -32802];
const MAX_REQUEST_ATTEMPTS: usize = 20;
const LOG_TAIL_BYTES: usize = 4000;

/// Wire framing used by a JSON-RPC stdio server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Framing {
    /// LSP `Content-Length` headers followed by a JSON body.
    ContentLength,
    /// MCP newline-delimited JSON messages.
    NewlineDelimited,
}

/// A JSON-RPC server running on a child process's standard streams.
pub(super) struct JsonRpcServer {
    framing: Framing,
    timeout: Duration,
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<Value, String>>,
    log: File,
    last_id: u64,
}

impl JsonRpcServer {
    /// Spawn a JSON-RPC server process with `args`, `env` overrides, and `framing`.
    pub(super) fn spawn<I, S>(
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
        // Detach the stdout reader thread: a static BOLT writer or other
        // descendant can inherit stdout and keep it open after the server
        // exits, so finish() and Drop must never block joining this thread.
        thread::spawn(move || {
            read_loop(stdout, framing, &tx);
        });

        Ok(Self {
            framing,
            timeout,
            child,
            stdin: Some(stdin),
            messages: rx,
            log,
            last_id: 0,
        })
    }

    /// Send a JSON-RPC 2.0 message with the given fields.
    pub(super) fn send(&mut self, mut fields: Map<String, Value>) -> Result<()> {
        fields.insert("jsonrpc".to_owned(), Value::String("2.0".to_owned()));
        let body = serde_json::to_vec(&Value::Object(fields))?;
        let stdin = self.stdin.as_mut().context("server stdin already closed")?;
        match self.framing {
            Framing::ContentLength => {
                write!(stdin, "Content-Length: {}\r\n\r\n", body.len())?;
                stdin.write_all(&body)?;
            }
            Framing::NewlineDelimited => {
                stdin.write_all(&body)?;
                stdin.write_all(b"\n")?;
            }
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
    }
}

fn read_loop<R: Read>(stream: R, framing: Framing, tx: &mpsc::Sender<Result<Value, String>>) {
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

        let payload = match framing {
            Framing::ContentLength => {
                let mut length: Option<usize> = None;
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
                            Ok(n) => length = Some(n),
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
                let Some(length) = length else {
                    let _ = tx.send(Err("missing Content-Length header".to_owned()));
                    return;
                };
                let mut body = vec![0u8; length];
                if let Err(error) = reader.read_exact(&mut body) {
                    let _ = tx.send(Err(error.to_string()));
                    return;
                }
                body
            }
            Framing::NewlineDelimited => line,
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn write_script(path: &Path, body: &str) -> Result<()> {
        fs::write(path, body)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    #[test]
    fn content_length_framing_handles_retries_server_requests_and_wait_for() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server_bin = dir.path().join("lsp-stub");
        write_script(
            &server_bin,
            r#"#!/usr/bin/env python3
import json, sys

def read_msg():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if not line.strip():
            break
        k, v = line.decode("ascii").split(":", 1)
        if k.lower() == "content-length":
            length = int(v)
    return json.loads(sys.stdin.buffer.read(length))

def send_msg(msg):
    body = json.dumps(msg).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body)
    sys.stdout.buffer.flush()

# 1st attempt: ContentModified (-32801)
req1 = read_msg()
send_msg({"id": req1["id"], "error": {"code": -32801, "message": "modified"}})

# 2nd attempt: ServerCancelled (-32802)
req2 = read_msg()
send_msg({"id": req2["id"], "error": {"code": -32802, "message": "cancelled"}})

# 3rd attempt: server-to-client workspace/configuration and generic request before reply
req3 = read_msg()
send_msg({"id": 900, "method": "workspace/configuration", "params": {"items": [{}, {}]}})
cfg_reply = read_msg()
assert cfg_reply["id"] == 900 and cfg_reply["result"] == [None, None], cfg_reply

send_msg({"id": 901, "method": "client/registerCapability", "params": {}})
reg_reply = read_msg()
assert reg_reply["id"] == 901 and reg_reply["result"] is None, reg_reply

send_msg({"id": req3["id"], "result": {"ok": True}})

# Trace messages before wait_for match
send_msg({"method": "$/logTrace", "params": {"message": "warming"}})
send_msg({"method": "$/logTrace", "params": {"message": "indexed 2 files"}})
"#,
        )?;

        let mut server = JsonRpcServer::spawn(
            server_bin.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::ContentLength,
            Duration::from_secs(10),
        )?;
        let reply = server.request("initialize", &json!({}))?;
        assert_eq!(reply["result"]["ok"], json!(true));
        server.wait_for("indexed")?;
        server.finish()?;
        Ok(())
    }

    #[test]
    fn newline_delimited_framing_handles_requests() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server_bin = dir.path().join("mcp-stub");
        write_script(
            &server_bin,
            r#"#!/usr/bin/env python3
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    print(json.dumps({"id": msg["id"], "result": {"echo": msg["method"]}}), flush=True)
"#,
        )?;

        let mut server = JsonRpcServer::spawn(
            server_bin.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::NewlineDelimited,
            Duration::from_secs(10),
        )?;
        let reply = server.request("tools/call", &json!({"name": "vlie_eval"}))?;
        assert_eq!(reply["result"]["echo"], json!("tools/call"));
        server.finish()?;
        Ok(())
    }

    #[test]
    fn request_fails_after_twenty_retryable_cancellations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server_bin = dir.path().join("cancel-stub");
        write_script(
            &server_bin,
            r#"#!/usr/bin/env python3
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    print(json.dumps({"id": msg["id"], "error": {"code": -32802, "message": "busy"}}), flush=True)
"#,
        )?;

        let mut server = JsonRpcServer::spawn(
            server_bin.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::NewlineDelimited,
            Duration::from_secs(10),
        )?;
        let err = server
            .request("textDocument/hover", &json!({}))
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("textDocument/hover: the server kept cancelling the request"),
            "{err:#}"
        );
        Ok(())
    }

    #[test]
    fn malformed_frames_and_timeout_fail_receive() -> Result<()> {
        let dir = tempfile::tempdir()?;

        let bad_header = dir.path().join("bad-header");
        write_script(
            &bad_header,
            "#!/bin/sh\nprintf 'not-a-header\\r\\n\\r\\n'\n",
        )?;
        let mut s1 = JsonRpcServer::spawn(
            bad_header.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::ContentLength,
            Duration::from_secs(5),
        )?;
        let err1 = s1.receive("bad-header").unwrap_err();
        assert!(err1.to_string().contains("invalid header"), "{err1:#}");

        let bad_json = dir.path().join("bad-json");
        write_script(&bad_json, "#!/bin/sh\nprintf '{not json\\n'\n")?;
        let mut s2 = JsonRpcServer::spawn(
            bad_json.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::NewlineDelimited,
            Duration::from_secs(5),
        )?;
        let err2 = s2.receive("bad-json").unwrap_err();
        assert!(
            err2.to_string().contains("no answer to bad-json"),
            "{err2:#}"
        );

        let silent = dir.path().join("silent");
        write_script(&silent, "#!/bin/sh\nsleep 10\n")?;
        let mut s3 = JsonRpcServer::spawn(
            silent.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::NewlineDelimited,
            Duration::from_millis(100),
        )?;
        let err3 = s3.receive("silent").unwrap_err();
        assert!(err3.to_string().contains("no answer to silent"), "{err3:#}");
        Ok(())
    }

    #[test]
    fn finish_and_drop_do_not_block_on_descendant_holding_stdout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let holder = dir.path().join("holder");
        // Spawn a background descendant that retains stdout open for 30s while
        // the server itself exits immediately (modeling a static BOLT writer).
        write_script(&holder, "#!/bin/sh\n(sleep 30) &\nexit 0\n")?;

        let started = Instant::now();
        let server = JsonRpcServer::spawn(
            holder.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::ContentLength,
            Duration::from_secs(5),
        )?;
        server.finish()?;
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "finish blocked on descendant retaining stdout: {:?}",
            started.elapsed()
        );

        let started_drop = Instant::now();
        let server_drop = JsonRpcServer::spawn(
            holder.as_os_str(),
            std::iter::empty::<&str>(),
            &[],
            Framing::ContentLength,
            Duration::from_secs(5),
        )?;
        drop(server_drop);
        assert!(
            started_drop.elapsed() < Duration::from_secs(3),
            "drop blocked on descendant retaining stdout: {:?}",
            started_drop.elapsed()
        );
        Ok(())
    }
}
