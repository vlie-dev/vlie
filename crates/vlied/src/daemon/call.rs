// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One client's call: its streams and interrupts between the connection and
//! whatever runs it.

use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use vlie::daemon::{CHUNK, Call, INPUT_WINDOW, Method, Outcome, input_credit};
use vlie_ipc::{Channel, Message, Receiver, Sender, StreamKind};
use vlie_lsp::logging::DAEMON_TARGET;

use super::host::DaemonHost;
use super::listen::Origin;
use super::pipes::{Input, Output};
use super::session::Session;
use super::worker::Worker;

/// Messages that wait for a slow client. A full queue stops the call's
/// output, as a full pipe would.
const OUTBOX: usize = 4;

/// How long what a lost client left running may take to end by itself.
const END_PATIENCE: Duration = Duration::from_secs(5);

/// How long a call that ended may leave its output silent before the client
/// hears of its end. A process it left behind, such as a build tool's daemon,
/// can hold the stream open for hours.
const SILENCE: Duration = Duration::from_secs(1);

/// A call under way.
pub(super) struct Running {
    pub(super) body: Body,
    pub(super) input: Input,
    /// Each output, for the client's stream of that kind.
    pub(super) outputs: Vec<(StreamKind, Output)>,
}

/// What runs a call.
pub(super) enum Body {
    /// A process of its own.
    Worker(Box<Worker>),
    /// A thread of the daemon.
    Session(Session),
}

impl Body {
    fn log_start(&self, method: &str) {
        match self {
            Body::Worker(worker) => {
                let process = worker.process();
                tracing::debug!(target: DAEMON_TARGET, process, "a worker runs a {method} call");
            }
            Body::Session(_) => {
                tracing::debug!(target: DAEMON_TARGET, "this process runs a {method} call");
            }
        }
    }

    async fn wait(&mut self) -> Outcome {
        match self {
            Body::Worker(worker) => worker.wait().await,
            Body::Session(session) => session.wait().await,
        }
    }

    /// Does what Ctrl+C in the client's terminal does to a process there.
    fn interrupt(&mut self) {
        match self {
            Body::Worker(worker) => worker.interrupt(),
            Body::Session(session) => session.stop(),
        }
    }

    /// Asks the call of a lost client to end.
    fn terminate(&mut self) {
        match self {
            Body::Worker(worker) => worker.terminate(),
            Body::Session(session) => session.stop(),
        }
    }

    /// Ends what [`terminate`](Self::terminate) didn't.
    fn kill(&mut self) {
        match self {
            Body::Worker(worker) => worker.kill(),
            // A thread can't be ended from outside. It ends at its next step.
            Body::Session(_) => {}
        }
    }
}

/// Runs the one call of the client on `channel`.
pub(super) async fn answer(channel: Channel, origin: Origin, host: &std::sync::Arc<DaemonHost>) {
    let (mut sender, mut receiver) = channel.split();
    // A handshaken client gets a reply even during shutdown. Give a client
    // that has not sent a request the handshake's existing patience to do so.
    let mut stopping = host.stopping.subscribe();
    let request = tokio::select! {
        request = receiver.receive() => request,
        () = async { drop(stopping.wait_for(|stopping| *stopping).await); } => {
            match tokio::time::timeout(END_PATIENCE, receiver.receive()).await {
                Ok(request) => request,
                Err(_) => return,
            }
        }
    };
    let Ok(Some(Message::Request {
        id,
        method,
        payload,
    })) = request
    else {
        return;
    };
    if method == vlie::daemon::CONTROL_METHOD {
        let reply = match vlie::daemon::from_payload(&payload) {
            Ok(_) if origin == Origin::Address => vlie::daemon::ControlReply::Error(
                "remote daemon administration is unavailable".into(),
            ),
            Ok(request) => host.control(request).await,
            Err(error) => vlie::daemon::ControlReply::Error(error.to_string()),
        };
        if let Ok(payload) = vlie::daemon::to_payload(&reply) {
            drop(sender.send(&Message::Response { id, payload }).await);
        }
        return;
    }
    let Some(method) = Method::from_name(&method) else {
        let outcome = Outcome::Unstarted(StartError::UnknownMethod.to_string());
        if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
            drop(sender.send(&Message::Response { id, payload }).await);
        }
        return;
    };
    let reconnect = method == Method::LspReconnect;
    if *host.stopping.borrow() {
        let outcome = if reconnect {
            Outcome::ReconnectLsp
        } else {
            Outcome::Unstarted("the daemon is stopping".into())
        };
        if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
            drop(sender.send(&Message::Response { id, payload }).await);
        }
        return;
    }
    let (messages, outbox) = mpsc::channel(OUTBOX);
    let writer = tokio::spawn(send_all(sender, outbox));
    let outcome = match start(method, &payload, origin, host) {
        Ok((running, open_ended)) => {
            running.body.log_start(if method.is_lsp() {
                Method::Lsp.name()
            } else {
                method.name()
            });
            if reconnect {
                host.record_reconnect();
                tracing::info!(target: DAEMON_TARGET, "language server reconnected");
            }
            // The client reads its input from here on, so nothing after this
            // may answer that the call never started.
            if let Ok(credit) = input_credit(INPUT_WINDOW) {
                drop(messages.send(credit).await);
            }
            let stop = open_ended.then(|| host.stopping.subscribe());
            conduct(running, receiver, id, &messages, stop, method).await
        }
        Err(reason) => {
            tracing::warn!(target: DAEMON_TARGET, "a {} call didn't start: {reason}", method.name());
            Outcome::Unstarted(reason.to_string())
        }
    };
    // A client that left needs no answer.
    if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
        drop(messages.send(Message::Response { id, payload }).await);
    }
    drop(messages);
    drop(writer.await);
}

/// Why a request started nothing.
#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("the daemon knows no such call")]
    UnknownMethod,
    #[error("the request can't be read: {0}")]
    Request(#[from] vlie_ipc::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Elsewhere(String),
}

fn start(
    method: Method,
    payload: &[u8],
    origin: Origin,
    host: &DaemonHost,
) -> Result<(Running, bool), StartError> {
    let call: Call = vlie::daemon::from_payload(payload)?;
    let call = match origin {
        Origin::Local => call,
        Origin::Address => host.localize(call).map_err(StartError::Elsewhere)?,
    };
    let (open_ended_command, isolated_logging) = {
        use clap::Parser as _;
        let args =
            std::iter::once(std::ffi::OsString::from("vlie")).chain(call.args.iter().cloned());
        vlie::cli::Cli::try_parse_from(args).map_or((false, false), |cli| {
            (
                matches!(
                    cli.command,
                    Some(
                        vlie::cli::Commands::Check { watch: true, .. }
                            | vlie::cli::Commands::Mcp { .. }
                    )
                ),
                cli.verbose || cli.log_format == vlie::cli::LogFormat::Json,
            )
        })
    };
    let open_ended = method.is_lsp() || open_ended_command;
    let running = match method {
        Method::Lsp | Method::LspReconnect if !isolated_logging && host.matches(&call) => {
            Session::start(host.log_notice(), host.lsp_roots(), host.scheduler.clone())?
        }
        Method::Command if !isolated_logging && host.matches(&call) => {
            match tokio::task::block_in_place(|| super::check::start(&call, host))? {
                Some(running) => running,
                None => match tokio::task::block_in_place(|| super::script::start(&call, host))? {
                    Some(running) => running,
                    None => Worker::start(&call, host.log.as_deref())?,
                },
            }
        }
        Method::Lsp | Method::LspReconnect | Method::Command => {
            Worker::start(&call, host.log.as_deref())?
        }
    };
    Ok((running, open_ended))
}

/// Carries `running`'s streams until it ends.
async fn conduct(
    running: Running,
    mut client: Receiver,
    id: u64,
    messages: &mpsc::Sender<Message>,
    mut stop: Option<watch::Receiver<bool>>,
    method: Method,
) -> Outcome {
    let Running {
        mut body,
        input,
        outputs,
    } = running;
    let (chunks, queue) = mpsc::channel(INPUT_WINDOW);
    let mut chunks = Some(chunks);
    let feeder = tokio::spawn(feed(input, queue, messages.clone()));
    let (ended, has_ended) = watch::channel(false);
    let mut pumps = JoinSet::new();
    for (kind, output) in outputs {
        pumps.spawn(pump(output, kind, id, messages.clone(), has_ended.clone()));
    }

    let mut connected = true;
    let mut kill_at = None;
    let mut draining = false;
    let outcome = loop {
        tokio::select! {
            message = client.receive(), if connected => {
                match message {
                    Ok(Some(Message::Stream { bytes, .. })) => {
                        // The window keeps a client from overfilling the
                        // queue, and input for a call that closed its own is
                        // dropped.
                        if let Some(chunks) = &chunks {
                            drop(chunks.try_send(bytes));
                        }
                    }
                    Ok(Some(Message::StreamEnd { .. })) => chunks = None,
                    Ok(Some(Message::Cancel { .. })) => body.interrupt(),
                    // Nothing waits for the call anymore.
                    Ok(_) | Err(_) => {
                        connected = false;
                        chunks = None;
                        body.terminate();
                        kill_at = Some(Instant::now() + END_PATIENCE);
                    }
                }
            }
            () = wait_for_stop(&mut stop), if stop.is_some() => {
                stop = None;
                draining = true;
                body.interrupt();
                kill_at = Some(Instant::now() + END_PATIENCE);
            }
            outcome = body.wait() => break outcome,
            () = until(kill_at), if kill_at.is_some() => {
                kill_at = None;
                body.kill();
            }
        }
    };
    feeder.abort();
    ended.send_replace(true);
    while pumps.join_next().await.is_some() {}
    if draining && method.is_lsp() {
        Outcome::ReconnectLsp
    } else {
        outcome
    }
}

async fn wait_for_stop(stop: &mut Option<watch::Receiver<bool>>) {
    if let Some(stop) = stop {
        drop(stop.wait_for(|stopping| *stopping).await);
    }
}

async fn until(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    }
}

/// Writes the client's input to the call, and tells the client of each chunk
/// that left the queue.
async fn feed(
    mut input: Input,
    mut queue: mpsc::Receiver<Vec<u8>>,
    messages: mpsc::Sender<Message>,
) {
    let mut open = true;
    while let Some(bytes) = queue.recv().await {
        // A call may close its input early, and the client doesn't learn of
        // it, as a writer into its pipe would only on the next write.
        open = open && input.write_all(&bytes).await.is_ok() && input.flush().await.is_ok();
        let Ok(credit) = input_credit(1) else { return };
        if messages.send(credit).await.is_err() {
            return;
        }
    }
}

/// Sends `output` to the client until it ends, or stays silent after the call
/// has `ended`.
async fn pump(
    mut output: Output,
    kind: StreamKind,
    id: u64,
    messages: mpsc::Sender<Message>,
    ended: watch::Receiver<bool>,
) {
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = tokio::select! {
            read = output.read(&mut buffer) => read,
            () = silence(ended.clone()) => return,
        };
        // The end of the stream or an unreadable one: either way, no more.
        let Ok(read @ 1..) = read else { return };
        let bytes = buffer[..read].to_vec();
        if messages
            .send(Message::Stream { id, kind, bytes })
            .await
            .is_err()
        {
            return;
        }
    }
}

async fn silence(mut ended: watch::Receiver<bool>) {
    // The sender outlives every pump.
    drop(ended.wait_for(|ended| *ended).await);
    tokio::time::sleep(SILENCE).await;
}

async fn send_all(mut client: Sender, mut outbox: mpsc::Receiver<Message>) {
    while let Some(message) = outbox.recv().await {
        // The receiving side learns that the client left.
        if client.send(&message).await.is_err() {
            return;
        }
    }
}
