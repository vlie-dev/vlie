// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A session's limits, seen from a client that floods it or doesn't read.

use std::future::ready;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_lsp::ErrorCode;
use gen_lsp_types::{
    ExitNotification, LogTraceNotification, LogTraceParams, LspNotificationMethod,
    LspRequestMethod, MessageDirection, Notification, ProgressNotification, ProgressParams,
    ProgressToken, PublishDiagnosticsNotification, PublishDiagnosticsParams, Request, Uri,
    WorkspaceFoldersRequest,
};
use rustc_hash::FxHashSet;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, ReadHalf};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::Layer as _;

use super::*;
use crate::concurrency::ConcurrencyLayer;
use crate::router::Router;

/// How long one wait lasts before its test fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// Answers with the text it is asked for.
enum Text {}

impl Request for Text {
    type Params = usize;
    type Result = String;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/text");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// Runs until the test lets it go.
enum Hold {}

impl Request for Hold {
    type Params = Value;
    type Result = ();
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/hold");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// Asks the client and answers with the marks that were made meanwhile.
enum Ask {}

impl Request for Ask {
    type Params = Value;
    type Result = Vec<i64>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/ask");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// Records that it was handled.
enum Mark {}

impl Notification for Mark {
    type Params = i64;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/mark");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// A client that reads only when its test does, and writes as fast as the session reads.
struct Peer {
    client: Client,
    outgoing: UnboundedSender<Vec<u8>>,
    /// How many whole messages the session's pipe has taken.
    written: Arc<AtomicUsize>,
    reader: ReadHalf<DuplexStream>,
    decoder: FrameDecoder,
    /// The marks the server has handled.
    marks: Arc<Mutex<Vec<i64>>>,
    /// Ends every request that holds.
    release: Arc<Notify>,
    served: JoinHandle<Result<(), ServerError>>,
}

impl Peer {
    fn start() -> Self {
        let marks = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new(Notify::new());
        let (handled, asked, held) = (marks.clone(), marks.clone(), release.clone());
        let (session, client) = Session::new(|client| {
            let mut router = Router::new((), client.filter().clone());
            let asker = client.clone();
            router
                .request::<Text, _>(|(), size| ready(Ok("x".repeat(size))))
                .request::<Hold, _>(move |(), _| {
                    let held = held.clone();
                    async move {
                        held.notified().await;
                        Ok(())
                    }
                })
                .request::<Ask, _>(move |(), _| {
                    let (asker, asked) = (asker.clone(), asked.clone());
                    async move {
                        asker.request::<WorkspaceFoldersRequest>(()).await.ok();
                        Ok(asked.lock().clone())
                    }
                })
                .notification::<Mark>(move |(), mark| {
                    handled.lock().push(mark);
                    ControlFlow::Continue(())
                });
            router.notification::<ExitNotification>(|(), ()| ControlFlow::Break(Ok(())));
            ConcurrencyLayer::new(&client).layer(router)
        });
        let (ours, theirs) = tokio::io::duplex(4096);
        let (input, output) = tokio::io::split(theirs);
        let served = tokio::spawn(async move {
            let input = futures::io::BufReader::new(input.compat());
            session.run(input, output.compat_write()).await
        });
        let (reader, mut writer) = tokio::io::split(ours);
        let (outgoing, mut messages) = unbounded_channel::<Vec<u8>>();
        let written = Arc::new(AtomicUsize::new(0));
        let taken = written.clone();
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if writer.write_all(&message).await.is_err() {
                    break;
                }
                taken.fetch_add(1, Ordering::SeqCst);
            }
            writer.shutdown().await.ok();
        });
        Self {
            client,
            outgoing,
            written,
            reader,
            decoder: FrameDecoder::default(),
            marks,
            release,
            served,
        }
    }

    fn send(&self, message: &Value) {
        // A send fails once the session has ended, and the test then fails at its next wait.
        self.outgoing
            .send(encode(message.to_string().as_bytes()))
            .ok();
    }

    fn request(&self, id: usize, method: &str, params: impl Into<Value>) {
        let params = params.into();
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn mark(&self, mark: i64) {
        self.send(&json!({"jsonrpc": "2.0", "method": "test/mark", "params": mark}));
    }

    fn cancel(&self, id: usize) {
        self.send(&json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": id}}));
    }

    /// Send the client notifications it doesn't read until the queue is at its limit.
    async fn block_output(&self) {
        while !self.client.link().at_limit() {
            while !self.client.link().at_limit() {
                let filler = ProgressParams {
                    token: ProgressToken::String("filler".to_owned()),
                    value: Value::Null,
                };
                self.client.notify::<ProgressNotification>(filler).unwrap();
            }
            // The pipe takes the first few.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The next message that isn't of [`Peer::block_output`].
    async fn receive_past_filler(&mut self) -> Value {
        loop {
            let message = self.receive().await;
            if message["params"]["token"] != "filler" {
                return message;
            }
        }
    }

    async fn receive(&mut self) -> Value {
        loop {
            if let Some(frame) = self.decoder.next_frame().unwrap() {
                return serde_json::from_slice(&frame.body).unwrap();
            }
            let mut bytes = [0; 4096];
            let size = tokio::time::timeout(PATIENCE, self.reader.read(&mut bytes))
                .await
                .expect("the session writes")
                .unwrap();
            assert!(size > 0, "the session ended");
            self.decoder.push(&bytes[..size]);
        }
    }

    /// Wait until `holds` does.
    async fn until(&self, what: &str, holds: impl Fn(&Self) -> bool) {
        let waited = async {
            while !holds(self) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(PATIENCE, waited).await.expect(what);
    }
}

/// REQ-9812: a client that sends without reading fills the queue to its limit and no further, and
/// the session stops reading. Once the client reads, every request has its response.
#[tokio::test]
async fn a_client_that_does_not_read_stops_the_session() {
    const SIZE: usize = 256 * 1024;
    const SENT: usize = 700;
    let mut peer = Peer::start();
    for id in 0..SENT {
        peer.request(id, "test/text", SIZE);
    }
    peer.until("the queue reaches its limit", |peer| {
        peer.client.link().at_limit()
    })
    .await;
    let handled = MAX_QUEUED_BYTES / SIZE + 1;
    peer.until("the session reads ahead", |peer| {
        peer.written.load(Ordering::SeqCst) >= handled + MAX_READ_AHEAD - 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (_, bytes) = peer.client.link().queued();
    assert!(bytes < MAX_QUEUED_BYTES + 2 * SIZE, "{bytes}");
    // The pipe and the two buffers around it hold less than 400 of these messages.
    let written = peer.written.load(Ordering::SeqCst);
    assert!(written < handled + MAX_READ_AHEAD + 400, "{written}");

    let mut answered = FxHashSet::default();
    for _ in 0..SENT {
        let response = peer.receive().await;
        assert_eq!(response["result"].as_str().unwrap().len(), SIZE);
        assert!(
            answered.insert(response["id"].as_u64().unwrap()),
            "{}",
            response["id"]
        );
    }
}

/// REQ-1299, REQ-9812: at the limit of requests in flight the next one waits, and what is behind it
/// too. A cancellation passes them all: it ends a request that runs, which lets the next one run,
/// and one that waits.
#[tokio::test]
async fn cancellation_passes_the_requests_that_wait() {
    let mut peer = Peer::start();
    for id in 0..=MAX_IN_FLIGHT {
        peer.request(id, "test/hold", Value::Null);
    }
    peer.mark(1);
    peer.request(5000, "test/text", 1);
    peer.cancel(5000);
    let cancelled = peer.receive().await;
    assert_eq!(cancelled["id"], 5000);
    assert_eq!(cancelled["error"]["code"], ErrorCode::REQUEST_CANCELLED.0);
    let at_limit = |peer: &Peer| peer.client.ongoing().len() == MAX_IN_FLIGHT;
    peer.until("the limit is reached", at_limit).await;
    assert!(
        peer.marks.lock().is_empty(),
        "the mark passed a request before it"
    );

    peer.cancel(7);
    let cancelled = peer.receive().await;
    assert_eq!(cancelled["id"], 7);
    assert_eq!(cancelled["error"]["code"], ErrorCode::REQUEST_CANCELLED.0);
    peer.until("the mark is handled", |peer| *peer.marks.lock() == [1])
        .await;
    assert_eq!(peer.client.ongoing().len(), MAX_IN_FLIGHT);

    peer.release.notify_waiters();
    let mut answered = FxHashSet::default();
    for _ in 0..MAX_IN_FLIGHT {
        let response = peer.receive().await;
        assert_eq!(response["result"], Value::Null, "{response}");
        answered.insert(response["id"].as_u64().unwrap());
    }
    assert_eq!(answered.len(), MAX_IN_FLIGHT);
    assert!(!answered.contains(&7));
}

/// REQ-1299: a client that doesn't read can still cancel what waits, and gets each answer once it
/// reads.
#[tokio::test]
async fn cancellation_reaches_a_request_behind_blocked_output() {
    let mut peer = Peer::start();
    peer.request(1, "test/hold", Value::Null);
    peer.until("the request runs", |peer| peer.client.ongoing().len() == 1)
        .await;
    peer.block_output().await;
    peer.request(4, "test/text", 1);
    peer.mark(1);
    peer.cancel(1);
    peer.cancel(4);
    peer.until("the running request ends", |peer| {
        peer.client.ongoing().len() == 0
    })
    .await;
    assert!(peer.marks.lock().is_empty());
    let mut answers = Vec::new();
    for _ in 0..2 {
        let response = peer.receive_past_filler().await;
        answers.push((
            response["id"].as_u64().unwrap(),
            response["error"]["code"].clone(),
        ));
    }
    let cancelled = json!(ErrorCode::REQUEST_CANCELLED.0);
    assert_eq!(answers, [(1, cancelled.clone()), (4, cancelled)]);
    peer.until("the mark is handled", |peer| *peer.marks.lock() == [1])
        .await;
}

/// REQ-9812: a request that waits for the client's answer gets it although the requests before the
/// answer are past the limit, and after everything the client sent before it. A client that sends
/// only requests instead is refused.
#[tokio::test]
async fn a_client_answer_is_reached_past_the_limit_and_in_order() {
    let mut peer = Peer::start();
    peer.request(0, "test/ask", Value::Null);
    let asked = peer.receive().await;
    assert_eq!(asked["method"], "workspace/workspaceFolders");
    for id in 1..=MAX_IN_FLIGHT + MAX_READ_AHEAD {
        peer.request(id, "test/hold", Value::Null);
    }
    let refused = peer.receive().await;
    assert_eq!(refused["id"], MAX_IN_FLIGHT);
    assert_eq!(refused["error"]["code"], ErrorCode::REQUEST_FAILED.0);

    peer.mark(1);
    peer.mark(2);
    peer.send(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": null}));
    peer.mark(3);
    let answer = loop {
        let answer = peer.receive().await;
        if answer["id"] == 0 {
            break answer;
        }
        assert_eq!(
            answer["error"]["code"],
            ErrorCode::REQUEST_FAILED.0,
            "{answer}"
        );
    };
    let marks = answer["result"].as_array().unwrap();
    assert!(marks.starts_with(&[json!(1), json!(2)]), "{answer}");
}

/// REQ-9810: an answer that is no valid response ends the server's request at once, and one to no
/// open request changes nothing.
#[tokio::test]
async fn an_invalid_answer_ends_the_request_of_the_server() {
    let mut peer = Peer::start();
    for (answer, refusals) in [
        (json!({"jsonrpc": "2.0"}), 1),
        (
            json!({"jsonrpc": "2.0", "result": 1, "error": {"code": 1, "message": "m"}}),
            1,
        ),
        (json!({"result": null}), 1),
        (
            json!({"jsonrpc": "2.0", "error": {"code": 1, "message": "m"}}),
            0,
        ),
    ] {
        peer.request(1, "test/ask", Value::Null);
        let asked = peer.receive().await;
        peer.send(&json!({"jsonrpc": "2.0", "id": 77, "result": null}));
        let mut answer = answer;
        answer["id"] = asked["id"].clone();
        peer.send(&answer);
        for _ in 0..refusals {
            let refused = peer.receive().await;
            assert_eq!(refused["id"], Value::Null, "{refused}");
            assert_eq!(
                refused["error"]["code"],
                ErrorCode::INVALID_REQUEST.0,
                "{refused}"
            );
        }
        assert_eq!(peer.receive().await["id"], 1);
    }
}

/// REQ-9810: a report that a message couldn't be read gets no answer, also one that can't be
/// decoded as a whole, so two peers never report each other's reports.
#[tokio::test]
async fn a_report_of_the_client_is_not_answered() {
    let mut peer = Peer::start();
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    for extra in ["1", "1e999", &deep] {
        let report = format!(
            r#"{{"jsonrpc":"2.0","id":null,"error":{{"code":1,"message":"m"}},"extra":{extra}}}"#
        );
        peer.outgoing.send(encode(report.as_bytes())).unwrap();
        peer.request(1, "test/text", 1);
        assert_eq!(peer.receive().await["id"], 1, "{extra:.20}");
    }
}

/// Counts what is left of a flood when the session first writes.
struct FirstWrite {
    left: Arc<AtomicUsize>,
    seen: Arc<Mutex<Option<usize>>>,
}

impl std::io::Write for FirstWrite {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.seen
            .lock()
            .get_or_insert(self.left.load(Ordering::SeqCst));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// REQ-9812: a client that sends without a pause messages that take no room, such as cancellations,
/// doesn't keep the session from its other work.
#[tokio::test]
async fn an_answer_leaves_during_a_flood_of_cancellations() {
    let (session, _client) = Session::new(|client| {
        let mut router = Router::new((), client.filter().clone());
        router.request::<Text, _>(|(), size| ready(Ok("x".repeat(size))));
        ConcurrencyLayer::new(&client).layer(router)
    });
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "test/text", "params": 1});
    let cancel = json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 2}});
    let left = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(None));
    let count = left.clone();
    let flood = futures::stream::iter((0..MAX_READ_AHEAD * 16).rev().map(move |after| {
        count.store(after, Ordering::SeqCst);
        std::io::Result::Ok(encode(cancel.to_string().as_bytes()))
    }));
    let first = futures::stream::iter([Ok(encode(request.to_string().as_bytes()))]);
    let input = futures::TryStreamExt::into_async_read(futures::StreamExt::chain(first, flood));
    let output = FirstWrite {
        left,
        seen: seen.clone(),
    };
    session
        .run(input, futures::io::AllowStdIo::new(output))
        .await
        .ok();
    let seen = *seen.lock();
    assert!(seen.is_some_and(|left| left > 0), "{seen:?}");
}

/// REQ-9959: a session ends although its client reads nothing, whether the client says `exit` or
/// closes its input.
#[tokio::test]
async fn a_session_ends_although_its_client_does_not_read() {
    for exits in [true, false] {
        let peer = Peer::start();
        peer.block_output().await;
        let Peer {
            outgoing,
            served,
            client,
            reader: _reader,
            ..
        } = peer;
        if exits {
            let exit = json!({"jsonrpc": "2.0", "method": "exit"}).to_string();
            outgoing.send(encode(exit.as_bytes())).unwrap();
        } else {
            drop(outgoing);
        }
        let ended = tokio::time::timeout(DRAIN * 2, served)
            .await
            .expect("it ends")
            .unwrap();
        assert_eq!(ended.is_ok(), exits, "{ended:?}");
        let late = LogTraceParams {
            message: "late".to_owned(),
            verbose: None,
        };
        assert!(client.notify::<LogTraceNotification>(late).is_err());
    }
}

/// REQ-9812: what the server sends by itself gives way at the limit. The newest report of a
/// document or a progress token replaces the one that waits, the log is dropped and counted, and
/// the rest stays in order.
#[tokio::test]
async fn reports_and_logs_give_way_at_the_limit() {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    client.filter().set_client(json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    peer.block_output().await;
    let publish = |name: &str, version| {
        client
            .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                uri: Uri(format!("file:///{name}.java")),
                version: Some(version),
                diagnostics: Vec::new(),
            })
            .unwrap();
    };
    let progress = |token: i32, value: Value| {
        let token = ProgressToken::Int(token);
        client
            .notify::<ProgressNotification>(ProgressParams { token, value })
            .unwrap();
    };
    let trace = |message: &str| {
        let message = message.to_owned();
        client
            .notify::<LogTraceNotification>(LogTraceParams {
                message,
                verbose: None,
            })
            .unwrap();
    };
    progress(1, json!({"kind": "begin", "title": "t"}));
    publish("A", 1);
    publish("B", 1);
    for step in 0..50 {
        progress(1, json!({"kind": "report", "percentage": step}));
        progress(2, json!({"kind": "report", "percentage": step}));
        publish("A", step + 2);
        trace("dropped");
    }
    progress(1, json!({"kind": "end"}));
    progress(3, json!([1]));
    progress(3, json!([2]));
    let mut seen = Vec::new();
    for _ in 0..9 {
        let mut message = peer.receive_past_filler().await;
        seen.push(message["params"].take());
    }
    assert_eq!(
        seen,
        [
            json!({"token": 1, "value": {"kind": "begin", "title": "t"}}),
            json!({"uri": "file:///B.java", "version": 1, "diagnostics": []}),
            json!({"token": 1, "value": {"kind": "report", "percentage": 49}}),
            json!({"token": 2, "value": {"kind": "report", "percentage": 49}}),
            json!({"uri": "file:///A.java", "version": 51, "diagnostics": []}),
            json!({"token": 1, "value": {"kind": "end"}}),
            json!({"token": 3, "value": [1]}),
            json!({"token": 3, "value": [2]}),
            json!({"type": 2, "message": "50 log messages were dropped while the client wasn't reading"}),
        ]
    );
    trace("kept");
    assert_eq!(peer.receive().await["params"]["message"], "kept");
}
