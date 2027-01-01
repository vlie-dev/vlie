// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory LSP wire fixture shared by session and feature tests.

mod wire_server;

use std::time::Duration;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use vlie_lsp_protocol::bridge::Client;

/// How long one wait for a wire message lasts before the test fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// Bounded frame queue for [`Wire`]; if a test stops draining messages,
/// `read_frames` applies backpressure on the duplex pipe rather than
/// growing memory without bound.
const WIRE_CAPACITY: usize = 256;

/// The client end of an in-memory pipe to a server or a bare main loop.
pub struct Wire {
    writer: tokio::io::WriteHalf<DuplexStream>,
    incoming: Receiver<Value>,
    /// Every message [`Wire::response`] passed over, in arrival order.
    seen: Vec<Value>,
}

/// Test request reporting whether the latest usage collection runs.
pub enum UsageCollectionRunning {}

impl Request for UsageCollectionRunning {
    type Params = Value;
    type Result = bool;
    const METHOD: LspRequestMethod<'static> =
        LspRequestMethod::Custom("test/usageCollectionRunning");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

impl Wire {
    /// A client that talks to nothing: the main loop it belongs to has no
    /// handlers, so the wire carries exactly what a [`vlie_lsp_session::server::ServerState`] built
    /// on the client sends.
    pub fn capture() -> (Client, Wire) {
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (session, client) =
            vlie_lsp_protocol::transport::Session::new(|_| async_lsp::router::Router::new(()));
        tokio::spawn(async move {
            let _ = session
                .run(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                )
                .await;
        });
        (client, Wire::over(client_io))
    }

    /// Attach the test harness to the client end of an existing pipe.
    pub fn over(client_io: DuplexStream) -> Wire {
        let (reader, writer) = tokio::io::split(client_io);
        let (sender, incoming) = channel(WIRE_CAPACITY);
        tokio::spawn(read_frames(BufReader::new(reader), sender));
        Wire {
            writer,
            incoming,
            seen: Vec::new(),
        }
    }

    /// Send `message` as one frame.
    pub async fn send(&mut self, message: Value) {
        self.send_body(message.to_string().as_bytes()).await;
    }

    /// Frame a raw body, including malformed JSON, and send it unchanged.
    ///
    /// # Panics
    /// If the server closed the pipe.
    pub async fn send_body(&mut self, body: &[u8]) {
        let frame = vlie_lsp_protocol::transport::encode(body);
        let written = self.writer.write_all(&frame).await;
        assert!(written.is_ok(), "the server closed the pipe");
    }

    /// Send request `id` with `method` and `params`.
    pub async fn send_request(&mut self, id: i64, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
    }

    /// Send notification `method`.
    pub async fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await;
    }

    /// Initialize a client with no capabilities and no workspace.
    pub async fn initialize(&mut self) {
        self.initialize_with(json!({"processId": null, "capabilities": {}}))
            .await;
    }

    /// Initialize a client with `params`.
    pub async fn initialize_with(&mut self, params: Value) {
        self.send_request(0, "initialize", params).await;
        let initialized = self.response(0).await;
        assert!(initialized.get("result").is_some(), "{initialized}");
        self.notify("initialized", json!({})).await;
    }

    /// Initialize a rootless session and wait until it loads the platform.
    pub async fn initialize_full(&mut self, capabilities: Value) {
        self.initialize_ready(json!({
            "processId": null,
            "capabilities": capabilities,
            "trace": "messages"
        }))
        .await;
    }

    /// Initialize a session with `params`, which must trace messages,
    /// and wait until it indexes its folders, or loads the platform
    /// when it has none.
    pub async fn initialize_ready(&mut self, params: Value) {
        self.initialize_with(params).await;
        loop {
            let message = self.next().await;
            if message["method"] == "$/logTrace"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
            {
                return;
            }
            if message.get("id").is_some() && message.get("method").is_some() {
                self.send(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}))
                    .await;
            }
            self.seen.push(message);
        }
    }

    /// Let index and usage refreshes settle before holding a snapshot.
    pub async fn wait_for_usage_collection(&mut self) {
        tokio::time::timeout(PATIENCE, async {
            loop {
                self.send_request(-1, "test/usageCollectionRunning", Value::Null)
                    .await;
                let response = self.response(-1).await;
                match response["result"].as_bool() {
                    Some(false) => break,
                    Some(true) => tokio::time::sleep(Duration::from_millis(5)).await,
                    None => panic!("missing usage collection status: {response}"),
                }
            }
        })
        .await
        .expect("usage collection settled");
    }

    /// The response to request `id`, answering every server request on the
    /// way with `null`, as a client does.
    pub async fn response(&mut self, id: i64) -> Value {
        self.until(|message| {
            message.get("id") == Some(&json!(id)) && message.get("method").is_none()
        })
        .await
    }

    /// The first message `matches` accepts, from those
    /// [`Wire::response`] passed over or the next to arrive, answering
    /// every server request on the way with `null`, as a client does.
    pub async fn until(&mut self, matches: impl Fn(&Value) -> bool) -> Value {
        if let Some(index) = self.seen.iter().position(&matches) {
            return self.seen.remove(index);
        }
        loop {
            let message = self.next().await;
            if matches(&message) {
                return message;
            }
            if message.get("id").is_some() && message.get("method").is_some() {
                self.send(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}))
                    .await;
            }
            self.seen.push(message);
        }
    }

    /// Drop the messages passed over so far.
    pub fn forget_seen(&mut self) {
        self.seen.clear();
    }

    /// The messages [`Wire::response`] passed over.
    pub fn seen(&self) -> &[Value] {
        &self.seen
    }

    /// The next message, failing the test after [`PATIENCE`].
    pub async fn next(&mut self) -> Value {
        match tokio::time::timeout(PATIENCE, self.incoming.recv()).await {
            Ok(Some(message)) => message,
            Ok(None) => panic!("the server closed the pipe"),
            Err(_) => panic!(
                "no message within {PATIENCE:?}; passed over {:?}",
                self.seen
            ),
        }
    }
}

/// Parse frames from `reader` into `incoming` until the pipe closes.
async fn read_frames(
    mut reader: BufReader<tokio::io::ReadHalf<DuplexStream>>,
    incoming: Sender<Value>,
) {
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let Some(length) = length else {
            return;
        };
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).await.is_err() {
            return;
        }
        let Ok(message) = serde_json::from_slice(&body) else {
            return;
        };
        if incoming.send(message).await.is_err() {
            return;
        }
    }
}

/// Hold `db` until a write cancels it, telling `started` first. A run
/// still holding it after 30 s returns, so a broken test fails rather
/// than hangs.
pub fn hold_until_cancelled(
    db: &vlie_salsa::VlieDatabase,
    started: &std::sync::mpsc::Sender<()>,
) {
    use salsa::Database;

    let _ = started.send(());
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(Duration::from_millis(1));
    }
}

