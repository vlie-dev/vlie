// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor's end of a language server connection, over an in-memory
//! pipe. It frames messages, answers the requests of the server and keeps
//! what a test passed over.

use std::time::Duration;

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

/// The client end of an in-memory pipe to a server or a bare main loop,
/// which hangs up when it is dropped.
pub struct Wire {
    writer: tokio::io::WriteHalf<DuplexStream>,
    incoming: Receiver<Value>,
    /// Every message [`Wire::response`] passed over, in arrival order.
    seen: Vec<Value>,
    _reader: Reader,
}

/// The task that reads the client's end. It holds half of the pipe, which
/// stays open until the task ends, so dropping a [`Wire`] ends it.
struct Reader(tokio::task::JoinHandle<()>);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Wire {
    /// A client that talks to nothing: the main loop it belongs to has no
    /// handlers, so the wire carries exactly what the owner of the client
    /// sends.
    pub fn capture() -> (Client, Wire) {
        Wire::capture_with(async_lsp::router::Router::new(()))
    }

    /// As [`Wire::capture`], with a main loop that runs `router`, for a test
    /// that reads the events the owner of the client emits to its own loop.
    pub fn capture_with<St: Send + 'static>(
        mut router: async_lsp::router::Router<St>,
    ) -> (Client, Wire) {
        router.unhandled_notification(|_, _| std::ops::ControlFlow::Continue(()));
        router.unhandled_event(|_, _| std::ops::ControlFlow::Continue(()));
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (session, client) = vlie_lsp_protocol::transport::Session::new(|_| router);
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

    /// As [`Wire::capture`], with the events of type `E` that the owner of
    /// the client emits to its own loop.
    pub fn capture_events<E: Send + 'static>() -> (Client, Events<E>, Wire) {
        let (sender, events) = channel(WIRE_CAPACITY);
        let mut router = async_lsp::router::Router::new(());
        router.event(move |(), event: E| {
            let taken = sender.try_send(event);
            assert!(taken.is_ok(), "the test takes no events");
            std::ops::ControlFlow::Continue(())
        });
        let (client, wire) = Wire::capture_with(router);
        (client, Events(events), wire)
    }

    /// Attach the test harness to the client end of an existing pipe.
    pub fn over(client_io: DuplexStream) -> Wire {
        let (reader, writer) = tokio::io::split(client_io);
        let (sender, incoming) = channel(WIRE_CAPACITY);
        let reader = tokio::spawn(read_frames(BufReader::new(reader), sender));
        Wire {
            writer,
            incoming,
            seen: Vec::new(),
            _reader: Reader(reader),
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

    /// The next message, failing the test after `PATIENCE`.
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

/// The events of one type that reach a main loop.
pub struct Events<E>(Receiver<E>);

impl<E> Events<E> {
    /// The events that arrived since the last call and those that arrive
    /// within `duration`, for a test that runs on a paused clock.
    pub async fn within(&mut self, duration: Duration) -> Vec<E> {
        tokio::time::sleep(duration).await;
        std::iter::from_fn(|| self.0.try_recv().ok()).collect()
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
