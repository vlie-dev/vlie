// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A session whose client is driven one step at a time.
//!
//! Both streams are in memory. A test decides which bytes arrive, how many the client takes and
//! when the session runs, so it meets a limit exactly and never waits for a clock.

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::io;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use async_lsp::{AnyNotification, AnyRequest, LspService, ResponseError};
use futures::{AsyncBufRead, AsyncRead, AsyncWrite};
use gen_lsp_types::{
    ExitNotification, LspNotificationMethod, LspRequestMethod, MessageDirection, Notification,
    ProgressNotification, ProgressParams, ProgressToken, Request, WorkspaceFoldersRequest,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::Layer as _;
use vlie_lsp_protocol::ServerError;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::concurrency::ConcurrencyLayer;
use vlie_lsp_protocol::router::Router;
use vlie_lsp_protocol::transport::{FrameDecoder, Session, encode};

macro_rules! custom_request {
    ($(#[$doc:meta])* $name:ident, $method:literal, $params:ty, $result:ty) => {
        $(#[$doc])*
        pub enum $name {}

        impl Request for $name {
            type Params = $params;
            type Result = $result;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom($method);
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
    };
}

custom_request! {
    /// Answers with as many letters as it is asked for.
    Text, "test/text", usize, String
}
custom_request! {
    /// Runs until the test lets it go.
    Hold, "test/hold", Value, ()
}
custom_request! {
    /// Asks the client and answers with the marks that were made meanwhile.
    Ask, "test/ask", Value, Vec<i64>
}
custom_request! {
    /// Answers with its parameters.
    Echo, "test/echo", Value, Value
}

/// Records that it was handled.
pub enum Mark {}

impl Notification for Mark {
    type Params = i64;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/mark");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// What the handlers of [`Peer::start`] did.
#[derive(Clone, Default)]
pub struct Handled {
    pub marks: Arc<Mutex<Vec<i64>>>,
    /// How many [`Hold`] requests run.
    running: Arc<AtomicUsize>,
    /// Ends every [`Hold`] request that runs.
    pub release: Arc<Notify>,
}

impl Handled {
    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }
}

/// One running [`Hold`] request.
struct Running(Arc<AtomicUsize>);

impl Running {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The bytes the client has sent and the session hasn't read, one chunk a message.
#[derive(Default)]
struct Sent {
    chunks: VecDeque<Vec<u8>>,
    /// How the stream ends after its last chunk: closed, or with an error.
    end: Option<Option<io::ErrorKind>>,
    reader: Option<Waker>,
}

struct Input {
    sent: Arc<Mutex<Sent>>,
    chunk: Vec<u8>,
    read: usize,
}

impl AsyncBufRead for Input {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<&[u8]>> {
        let this = self.get_mut();
        if this.read == this.chunk.len() {
            let mut sent = this.sent.lock();
            this.read = 0;
            this.chunk = match (sent.chunks.pop_front(), sent.end) {
                (Some(chunk), _) => chunk,
                (None, Some(None)) => Vec::new(),
                (None, Some(Some(kind))) => return Poll::Ready(Err(kind.into())),
                (None, None) => {
                    this.chunk.clear();
                    sent.reader = Some(cx.waker().clone());
                    return Poll::Pending;
                }
            };
        }
        Poll::Ready(Ok(&this.chunk[this.read..]))
    }

    fn consume(self: Pin<&mut Self>, size: usize) {
        self.get_mut().read += size;
    }
}

impl AsyncRead for Input {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        unreachable!("the session reads through its buffer")
    }
}

/// How the client's side of the output breaks.
#[derive(Copy, Clone)]
pub enum Broken {
    Write(io::ErrorKind),
    Flush(io::ErrorKind),
    /// It takes nothing, and says so.
    Full,
}

/// What the session has written, and how much more the client takes.
struct Taken {
    bytes: Vec<u8>,
    room: usize,
    broken: Option<Broken>,
    writer: Option<Waker>,
}

struct Output(Arc<Mutex<Taken>>);

impl AsyncWrite for Output {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut taken = self.0.lock();
        match taken.broken {
            Some(Broken::Write(kind)) => return Poll::Ready(Err(kind.into())),
            Some(Broken::Full) => return Poll::Ready(Ok(0)),
            Some(Broken::Flush(_)) | None => {}
        }
        let size = bytes.len().min(taken.room);
        if size == 0 {
            taken.writer = Some(cx.waker().clone());
            return Poll::Pending;
        }
        taken.room -= size;
        taken.bytes.extend_from_slice(&bytes[..size]);
        Poll::Ready(Ok(size))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.0.lock().broken {
            Some(Broken::Flush(kind)) => Poll::Ready(Err(kind.into())),
            _ => Poll::Ready(Ok(())),
        }
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

#[derive(Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

type Served = Result<(), ServerError>;

/// A session and its client's end of the streams.
pub struct Peer {
    pub client: Client,
    pub handled: Handled,
    /// How the session ended.
    pub ended: Option<Served>,
    session: Option<Pin<Box<dyn Future<Output = Served>>>>,
    woken: Arc<Woken>,
    sent: Arc<Mutex<Sent>>,
    taken: Arc<Mutex<Taken>>,
    decoder: FrameDecoder,
}

impl Peer {
    /// A session of the service `build` makes.
    pub fn serve<S>(build: impl FnOnce(Client) -> S) -> Self
    where
        S: LspService<Response = Value> + 'static,
        ResponseError: From<S::Error>,
    {
        let (session, client) = Session::new(build);
        let sent = Arc::new(Mutex::new(Sent::default()));
        let taken = Arc::new(Mutex::new(Taken {
            bytes: Vec::new(),
            room: usize::MAX,
            broken: None,
            writer: None,
        }));
        let input = Input {
            sent: sent.clone(),
            chunk: Vec::new(),
            read: 0,
        };
        // A test polls the session from one task, which would use up its budget.
        let session = tokio::task::unconstrained(session.run(input, Output(taken.clone())));
        Self {
            client,
            handled: Handled::default(),
            ended: None,
            session: Some(Box::pin(session)),
            woken: Arc::default(),
            sent,
            taken,
            decoder: FrameDecoder::default(),
        }
    }

    /// A session of a router with the handlers `register` adds.
    pub fn route(register: impl FnOnce(&Client, &mut Router<()>)) -> Self {
        Self::serve(|client| {
            let mut router = Router::new((), client.filter().clone());
            register(&client, &mut router);
            ConcurrencyLayer::new(&client).layer(router)
        })
    }

    /// A session with the requests and the notification of this module.
    pub fn start() -> Self {
        let handled = Handled::default();
        let (marks, asked) = (handled.marks.clone(), handled.marks.clone());
        let (running, release) = (handled.running.clone(), handled.release.clone());
        let mut peer = Self::route(|client, router| {
            let asker = client.clone();
            router
                .request::<Text, _>(|(), size| ready(Ok("x".repeat(size))))
                .request::<Echo, _>(|(), params| ready(Ok(params)))
                .request::<Hold, _>(move |(), _| {
                    let (running, release) = (Running::new(&running), release.clone());
                    async move {
                        let _running = running;
                        release.notified().await;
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
                    marks.lock().push(mark);
                    ControlFlow::Continue(())
                })
                .notification::<ExitNotification>(|(), ()| ControlFlow::Break(Ok(())));
        });
        peer.handled = handled;
        peer
    }

    /// Put `bytes` on the client's stream, for the session to read at its next step.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let mut sent = self.sent.lock();
        sent.chunks.push_back(bytes);
        if let Some(reader) = sent.reader.take() {
            reader.wake();
        }
    }

    pub fn send_body(&self, body: &[u8]) {
        self.send_bytes(encode(body));
    }

    pub fn send(&self, message: &Value) {
        self.send_body(message.to_string().as_bytes());
    }

    pub fn request(&self, id: impl Into<Value>, method: &str, params: impl Into<Value>) {
        let (id, params) = (id.into(), params.into());
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    pub fn notify(&self, method: &str, params: impl Into<Value>) {
        let params = params.into();
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    pub fn mark(&self, mark: i64) {
        self.notify("test/mark", mark);
    }

    pub fn cancel(&self, id: impl Into<Value>) {
        let id = id.into();
        self.notify("$/cancelRequest", json!({"id": id}));
    }

    pub fn answer(&self, id: &Value, result: impl Into<Value>) {
        let result = result.into();
        self.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// End the client's stream, behind what it has sent.
    pub fn close_input(&self) {
        self.end_input(None);
    }

    /// Break the client's stream, behind what it has sent.
    pub fn break_input(&self, kind: io::ErrorKind) {
        self.end_input(Some(kind));
    }

    fn end_input(&self, error: Option<io::ErrorKind>) {
        let mut sent = self.sent.lock();
        sent.end = Some(error);
        if let Some(reader) = sent.reader.take() {
            reader.wake();
        }
    }

    /// How many messages the session hasn't read.
    pub fn unread(&self) -> usize {
        self.sent.lock().chunks.len()
    }

    /// Let the client take `size` more bytes and then stop reading.
    pub fn take_only(&self, size: usize) {
        let mut taken = self.taken.lock();
        taken.room = size;
        if let Some(writer) = taken.writer.take() {
            writer.wake();
        }
    }

    pub fn stop_reading(&self) {
        self.take_only(0);
    }

    pub fn resume_reading(&self) {
        self.take_only(usize::MAX);
    }

    pub fn break_output(&self, broken: Broken) {
        self.taken.lock().broken = Some(broken);
    }

    /// Tells how many bytes the client has taken that the test hasn't looked at.
    pub fn taken_counter(&self) -> impl Fn() -> usize + Send + Sync + 'static {
        let taken = self.taken.clone();
        move || taken.lock().bytes.len()
    }

    /// Queue `count` messages that never give way.
    pub fn queue_filler(&self, count: usize) {
        for _ in 0..count {
            let filler = ProgressParams {
                token: ProgressToken::String("filler".to_owned()),
                value: Value::Null,
            };
            self.client.notify::<ProgressNotification>(filler).unwrap();
        }
    }

    /// Stop reading with `count` messages in the session's queue, besides the one it tries to
    /// write.
    pub fn block_output(&mut self, count: usize) {
        self.stop_reading();
        self.queue_filler(1);
        self.settle();
        self.queue_filler(count);
        self.settle();
    }

    /// Poll the session once. Return whether it asks to be polled again.
    pub fn step(&mut self) -> bool {
        let Some(session) = &mut self.session else {
            return false;
        };
        let waker = Waker::from(self.woken.clone());
        self.woken.0.store(false, Ordering::SeqCst);
        if let Poll::Ready(ended) = session.as_mut().poll(&mut Context::from_waker(&waker)) {
            self.ended = Some(ended);
            self.session = None;
            return false;
        }
        self.woken.0.load(Ordering::SeqCst)
    }

    /// Run the session until only the client or the test can move it.
    pub fn settle(&mut self) {
        for _ in 0..1_000_000 {
            if !self.step() {
                return;
            }
        }
        panic!("the session wakes itself without end");
    }

    /// Drop the session where it is.
    pub fn abandon(&mut self) {
        self.session = None;
    }

    /// The messages the client has taken since the last call, without running the session.
    pub fn read(&mut self) -> Vec<Value> {
        self.decoder
            .push(&std::mem::take(&mut self.taken.lock().bytes));
        let mut messages = Vec::new();
        while let Some(frame) = self.decoder.next_frame().unwrap() {
            messages.push(serde_json::from_slice(&frame.body).unwrap());
        }
        messages
    }

    /// Run the session, and take what it has written since the last call.
    pub fn received(&mut self) -> Vec<Value> {
        self.settle();
        self.read()
    }

    /// Run the session, which must write exactly one message.
    pub fn one(&mut self) -> Value {
        let mut received = self.received();
        assert_eq!(received.len(), 1, "{received:?}");
        received.remove(0)
    }

    /// What [`Peer::received`] gives, without the messages of [`Peer::queue_filler`].
    pub fn received_past_filler(&mut self) -> Vec<Value> {
        let mut received = self.received();
        received.retain(|message| message["params"]["token"] != "filler");
        received
    }
}

/// The error code of a response.
pub fn code(response: &Value) -> i64 {
    response["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("no error: {response}"))
}

/// Request `id` as the main loop gives it to the first layer.
pub fn any_request(id: impl Into<Value>, method: &str, params: impl Into<Value>) -> AnyRequest {
    let (id, params) = (id.into(), params.into());
    serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap()
}

/// A notification as the main loop gives it to the first layer.
pub fn any_notification(method: &str, params: impl Into<Value>) -> AnyNotification {
    let params = params.into();
    serde_json::from_value(json!({"method": method, "params": params})).unwrap()
}
