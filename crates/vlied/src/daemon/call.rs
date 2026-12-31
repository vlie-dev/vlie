// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One client's call: its streams and interrupts between the connection and
//! whatever runs it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use vlie::daemon::{
    CHUNK, Call, Control, ControlReply, INPUT_WINDOW, Method, Outcome, RequestId, input_credit,
};
use vlie_ipc::{Channel, Message, Receiver, Sender, StreamKind};
use vlie_lsp::logging::DAEMON_TARGET;
use vlie_project::path_map::SessionPaths;

use super::host::DaemonHost;
use super::listen::Origin;
use super::path_stream::{Direction, DisplayStream, LspStream};
use super::pipes::{Input, Output};
use super::session::Session;
use super::trace::RequestTrace;
use super::worker::Worker;

/// Messages that wait for a slow client. A full queue stops the call's
/// output, as a full pipe would.
const OUTBOX: usize = 4;

/// How long what a lost client left running may take to end by itself.
pub(super) const END_PATIENCE: Duration = Duration::from_secs(5);

/// How long a call that ended may leave its output silent before the client
/// hears of its end. A process it left behind, such as a build tool's daemon,
/// can hold the stream open for hours.
pub(super) const SILENCE: Duration = Duration::from_secs(1);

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
    fn log_start(&self, method: &str, request_id: &RequestId) {
        match self {
            Body::Worker(worker) => {
                let process = worker.process();
                tracing::debug!(
                    target: DAEMON_TARGET,
                    request_id = %request_id,
                    process,
                    "a worker runs a {method} call"
                );
            }
            Body::Session(_) => {
                tracing::debug!(
                    target: DAEMON_TARGET,
                    request_id = %request_id,
                    "this process runs a {method} call"
                );
            }
        }
    }

    pub(super) async fn wait(&mut self) -> Outcome {
        match self {
            Body::Worker(worker) => worker.wait().await,
            Body::Session(session) => session.wait().await,
        }
    }

    /// Does what Ctrl+C in the client's terminal does to a process there.
    pub(super) fn interrupt(&mut self) {
        match self {
            Body::Worker(worker) => worker.interrupt(),
            Body::Session(session) => session.stop(),
        }
    }

    /// Closes a call during daemon shutdown, allowing protocol sessions to
    /// signal that they are ending.
    fn shutdown(&mut self) {
        match self {
            Body::Worker(worker) => worker.interrupt(),
            Body::Session(session) => session.shutdown(),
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
    pub(super) fn kill(&mut self) {
        match self {
            Body::Worker(worker) => worker.kill(),
            // A thread can't be ended from outside. It ends at its next step.
            Body::Session(_) => {}
        }
    }
}

/// Runs the one call of the client on `channel`.
pub(super) async fn answer(
    channel: Channel,
    origin: Origin,
    host: &std::sync::Arc<DaemonHost>,
    trace: RequestTrace,
) {
    let (mut sender, mut receiver) = channel.split();
    // A handshaken client gets a reply even during shutdown. Give a client
    // that has not sent a request the handshake's existing patience to do so.
    let mut stopping = host.stopping.subscribe();
    let request = tokio::select! {
        request = receiver.receive() => request,
        () = async { drop(stopping.wait_for(|stopping| *stopping).await); } => {
            match tokio::time::timeout(END_PATIENCE, receiver.receive()).await {
                Ok(request) => request,
                Err(_) => {
                    trace.finish("closed", None, None);
                    return;
                }
            }
        }
    };
    let Ok(Some(Message::Request {
        id,
        method,
        payload,
    })) = request
    else {
        trace.finish("closed", None, None);
        return;
    };
    trace.set_method(&method);
    if method == vlie::daemon::CONTROL_METHOD {
        answer_control(
            id,
            &payload,
            origin,
            &mut sender,
            &mut receiver,
            host,
            &trace,
        )
        .await;
        return;
    }
    let Some(parsed_method) = Method::from_name(&method) else {
        let outcome = Outcome::Unstarted(StartError::UnknownMethod.to_string());
        trace.begin_phase("write_reply", None, None);
        if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
            drop(sender.send(&Message::Response { id, payload }).await);
        }
        trace.end_phase("ok");
        trace.finish("unstarted", None, None);
        return;
    };
    let reconnect = parsed_method == Method::LspReconnect;
    let call: Result<Call, _> = vlie::daemon::from_payload(&payload);
    let request_id = call.as_ref().ok().map(|call| call.request_id.clone());
    if let Ok(call) = &call {
        trace.set_request(&call.request_id, call.client_pid);
    }
    if *host.stopping.borrow() {
        let outcome = if reconnect {
            Outcome::ReconnectLsp
        } else {
            Outcome::Unstarted("the daemon is stopping".into())
        };
        trace.begin_phase("write_reply", None, None);
        if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
            drop(sender.send(&Message::Response { id, payload }).await);
        }
        trace.end_phase("ok");
        trace.finish("unstarted", None, None);
        return;
    }
    let (messages, outbox) = mpsc::channel(OUTBOX);
    let writer = tokio::spawn(send_all(sender, outbox));
    let mut is_check = false;
    let (outcome, cancelled) = match call {
        Ok(call) => {
            let call_id = call.request_id.clone();
            match start(parsed_method, call, origin, host, &trace) {
                Ok(started) => {
                    is_check = started.is_check;
                    started.running.body.log_start(
                        if parsed_method.is_lsp() {
                            Method::Lsp.name()
                        } else {
                            parsed_method.name()
                        },
                        &call_id,
                    );
                    if reconnect {
                        host.record_reconnect();
                        tracing::info!(
                            target: DAEMON_TARGET,
                            request_id = %call_id,
                            "language server reconnected"
                        );
                    }
                    let worker_pid = match &started.running.body {
                        Body::Worker(worker) => worker.process(),
                        Body::Session(_) => None,
                    };
                    let is_worker = matches!(started.running.body, Body::Worker(_));
                    if let Some(pid) = worker_pid {
                        trace.set_worker_pid(pid);
                    }
                    // The client reads its input from here on, so nothing after this
                    // may answer that the call never started.
                    if let Ok(credit) = input_credit(INPUT_WINDOW) {
                        drop(messages.send(credit).await);
                    }
                    let stop = started.open_ended.then(|| host.stopping.subscribe());
                    if is_worker {
                        trace.begin_phase("work", Some("worker"), worker_pid);
                        let (outcome, cancelled) =
                            conduct(started, receiver, id, &messages, stop).await;
                        trace.end_phase(outcome_status(&outcome, cancelled, is_check));
                        (outcome, cancelled)
                    } else {
                        conduct(started, receiver, id, &messages, stop).await
                    }
                }
                Err(reason) => {
                    tracing::warn!(
                        target: DAEMON_TARGET,
                        request_id = %call_id,
                        "a {} call didn't start: {reason}",
                        parsed_method.name()
                    );
                    (
                        match reason {
                            StartError::Policy(error) => Outcome::Refused(error.to_string()),
                            reason => Outcome::Unstarted(reason.to_string()),
                        },
                        false,
                    )
                }
            }
        }
        Err(reason) => {
            tracing::warn!(
                target: DAEMON_TARGET,
                "a {} call didn't start: {reason}",
                parsed_method.name()
            );
            (Outcome::Unstarted(reason.to_string()), false)
        }
    };
    let status = outcome_status(&outcome, cancelled, is_check);
    let (exit_code, signal) = match &outcome {
        Outcome::Exited(code) => (Some(*code), None),
        Outcome::Signaled(signal) => (None, Some(*signal)),
        Outcome::Unstarted(_) | Outcome::Refused(_) | Outcome::ReconnectLsp => (None, None),
    };
    trace.begin_phase("write_reply", None, None);
    // A client that left needs no answer.
    if let Ok(payload) = vlie::daemon::to_payload(&outcome) {
        drop(messages.send(Message::Response { id, payload }).await);
    }
    drop(messages);
    drop(writer.await);
    trace.end_phase("ok");
    trace.finish(status, exit_code, signal);
    // Logged once the trace has closed the request, so a recording stopped
    // after this line holds the whole call.
    if let Some(request_id) = &request_id {
        tracing::debug!(
            target: DAEMON_TARGET,
            request_id = %request_id,
            status,
            "finished {method} call"
        );
    }
}

async fn answer_control(
    id: u64,
    payload: &[u8],
    origin: Origin,
    sender: &mut Sender,
    receiver: &mut Receiver,
    host: &std::sync::Arc<DaemonHost>,
    trace: &RequestTrace,
) {
    trace.set_session_kind("control");
    let reply = match vlie::daemon::from_payload::<Control>(payload) {
        Ok(_) if origin == Origin::Address => {
            ControlReply::Error("remote daemon administration is unavailable".into())
        }
        Ok(Control::Trace { output }) => {
            trace.exclude_from_trace();
            let output = PathBuf::from(output);
            match super::trace::TraceGuard::start(&output) {
                Ok(guard) => {
                    if sender
                        .send(&Message::Progress {
                            id,
                            payload: Vec::new(),
                        })
                        .await
                        .is_ok()
                    {
                        let mut stopping = host.stopping.subscribe();
                        loop {
                            tokio::select! {
                                message = receiver.receive() => match message {
                                    Ok(Some(Message::Cancel { .. })) | Ok(None) | Err(_) => break,
                                    Ok(Some(_)) => {}
                                },
                                () = async { drop(stopping.wait_for(|s| *s).await); } => break,
                            }
                        }
                    }
                    match tokio::task::spawn_blocking(move || guard.finish()).await {
                        Ok(Ok(())) => ControlReply::Done,
                        Ok(Err(error)) => ControlReply::Error(error.to_string()),
                        Err(error) => ControlReply::Error(error.to_string()),
                    }
                }
                Err(error) => ControlReply::Error(error.to_string()),
            }
        }
        Ok(Control::EditorSession { process }) if process != std::process::id() => {
            ControlReply::Error("worker belongs to another daemon".into())
        }
        Ok(Control::EditorSession { .. }) if *host.stopping.borrow() => {
            ControlReply::Error("the daemon is stopping".into())
        }
        Ok(Control::EditorSession { .. }) => {
            trace.exclude_from_trace();
            let stopping = host.stopping.subscribe();
            host.editors.register(id, sender, receiver, stopping).await;
            ControlReply::Done
        }
        Ok(request) => {
            trace.begin_phase("work", Some("control"), None);
            let reply = host.control(request).await;
            let status = if matches!(reply, ControlReply::Error(_)) {
                "failed"
            } else {
                "ok"
            };
            trace.end_phase(status);
            reply
        }
        Err(error) => ControlReply::Error(error.to_string()),
    };
    let status = if matches!(reply, ControlReply::Error(_)) {
        "failed"
    } else {
        "ok"
    };
    trace.begin_phase("write_reply", None, None);
    if let Ok(payload) = vlie::daemon::to_payload(&reply) {
        drop(sender.send(&Message::Response { id, payload }).await);
    }
    trace.end_phase("ok");
    trace.finish(status, None, None);
}

/// Maps a call's [`Outcome`] and cancellation state to a trace status label.
/// A `check` command that completes with exit code `1` reported diagnostics
/// normally and maps to `"ok"`.
pub(super) fn outcome_status(outcome: &Outcome, cancelled: bool, is_check: bool) -> &'static str {
    if cancelled {
        return "cancelled";
    }
    match outcome {
        Outcome::Exited(0) => "ok",
        Outcome::Exited(1) if is_check => "ok",
        #[cfg(windows)]
        Outcome::Exited(code) if *code == vlie::handoff::console::INTERRUPTED_EXIT => "cancelled",
        Outcome::Exited(_) => "failed",
        #[cfg(unix)]
        Outcome::Signaled(signal) if *signal == libc::SIGINT || *signal == libc::SIGTERM => {
            "cancelled"
        }
        Outcome::Signaled(_) => "failed",
        Outcome::Unstarted(_) | Outcome::Refused(_) | Outcome::ReconnectLsp => "unstarted",
    }
}

/// Why a request started nothing.
#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("the daemon knows no such call")]
    UnknownMethod,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Policy(std::io::Error),
    #[error("{0}")]
    Elsewhere(String),
}

struct Started {
    running: Running,
    open_ended: bool,
    method: Method,
    paths: Option<Arc<SessionPaths>>,
    raw_stdout: bool,
    is_check: bool,
}

fn start(
    method: Method,
    call: Call,
    origin: Origin,
    host: &Arc<DaemonHost>,
    trace: &RequestTrace,
) -> Result<Started, StartError> {
    let mut call = call;
    let paths =
        super::paths::attach(&call, method, origin, &host.roots).map_err(StartError::Policy)?;
    if let Some(paths) = &paths {
        call.directory = paths.root().as_os_str().to_owned();
    }
    let mut call = match origin {
        Origin::Local => call,
        Origin::Address => host.localize(call).map_err(StartError::Elsewhere)?,
    };
    let parsed_cli = {
        use clap::Parser as _;
        let args =
            std::iter::once(std::ffi::OsString::from("vlie")).chain(call.args.iter().cloned());
        vlie::cli::Cli::try_parse_from(args).ok()
    };
    let (open_ended_command, isolated_logging, is_check) =
        parsed_cli.as_ref().map_or((false, false, false), |cli| {
            (
                matches!(
                    cli.command,
                    Some(vlie::cli::Commands::Check(ref check)) if check.watch
                ) || matches!(cli.command, Some(vlie::cli::Commands::Mcp { .. })),
                cli.verbose || cli.log_format == vlie::cli::LogFormat::Json,
                matches!(cli.command, Some(vlie::cli::Commands::Check(_))),
            )
        });
    let open_ended = method.is_lsp() || open_ended_command;
    if let Some(paths) = paths {
        super::paths::prepare_worker(&mut call, &paths)?;
        let raw_stdout = parsed_cli.as_ref().is_some_and(|cli| {
            matches!(
                cli.command,
                Some(
                    vlie::cli::Commands::Fmt { stdin: true, .. } | vlie::cli::Commands::Mcp { .. }
                )
            )
        });
        if method.is_lsp() {
            call.one_stream = false;
        }
        trace.set_session_kind("worker");
        trace.set_workspace_raw(paths.root().to_path_buf());
        let running = Worker::start(&call, host.log.as_deref())?;
        return Ok(Started {
            running,
            open_ended,
            method,
            paths: Some(Arc::new(paths)),
            raw_stdout,
            is_check,
        });
    }
    let running = match method {
        Method::Lsp | Method::LspReconnect if !isolated_logging && host.matches(&call) => {
            trace.set_session_kind("lsp");
            let (roots, tracked) = host.lsp_roots();
            trace.set_lsp_roots(tracked);
            Session::start(
                host.log_notice(),
                roots,
                host.scheduler.clone(),
                call.request_id,
                trace.clone(),
                call.no_release_check,
            )?
        }
        Method::Command if !isolated_logging && host.matches(&call) => {
            match tokio::task::block_in_place(|| start_in_process(&call, host, trace))? {
                Some((kind, running)) => {
                    trace.set_session_kind(kind);
                    running
                }
                None => {
                    trace.set_session_kind("worker");
                    record_call_workspace(&call, parsed_cli.as_ref(), trace);
                    Worker::start(&call, host.log.as_deref())?
                }
            }
        }
        Method::Lsp | Method::LspReconnect | Method::Command => {
            trace.set_session_kind("worker");
            record_call_workspace(&call, parsed_cli.as_ref(), trace);
            Worker::start(&call, host.log.as_deref())?
        }
    };
    Ok(Started {
        running,
        open_ended,
        method,
        paths: None,
        raw_stdout: false,
        is_check,
    })
}

/// Starts a command the daemon can run in its own process, with the kind of
/// its session, or gives `None` for one that needs a worker.
fn start_in_process(
    call: &Call,
    host: &Arc<DaemonHost>,
    trace: &RequestTrace,
) -> std::io::Result<Option<(&'static str, Running)>> {
    if let Some(running) = super::mcp::start(call, host, trace)? {
        return Ok(Some(("mcp", running)));
    }
    if let Some(running) = super::check::start(call, host, trace)? {
        return Ok(Some(("check", running)));
    }
    Ok(super::script::start(call, host, trace)?.map(|running| ("script", running)))
}

fn record_call_workspace(call: &Call, cli: Option<&vlie::cli::Cli>, trace: &RequestTrace) {
    use vlie::cli::{BenchScenario, Commands};
    let base = PathBuf::from(&call.directory);
    let target = cli.and_then(|cli| match cli.command.as_ref()? {
        Commands::Check(check) => Some(base.join(&check.project)),
        Commands::Sync { project_dir, .. } => Some(base.join(project_dir)),
        Commands::Bench {
            scenario: BenchScenario::Query { project_dir, .. },
        } => Some(base.join(project_dir)),
        Commands::Run { workspace, .. } | Commands::Eval { workspace, .. } => {
            Some(base.join(&workspace.root))
        }
        Commands::Trust { revoke, grant } => revoke
            .as_ref()
            .or(grant.as_ref())
            .map(|path| base.join(path)),
        command => command
            .query_workspace()
            .map(|workspace| base.join(&workspace.root)),
    });
    trace.set_workspace_raw(target.unwrap_or(base));
}

/// Carries `running`'s streams until it ends.
async fn conduct(
    started: Started,
    mut client: Receiver,
    id: u64,
    messages: &mpsc::Sender<Message>,
    mut stop: Option<watch::Receiver<bool>>,
) -> (Outcome, bool) {
    let Started {
        running,
        method,
        paths,
        raw_stdout,
        ..
    } = started;
    let Running {
        mut body,
        input,
        outputs,
    } = running;
    let lsp_paths = method.is_lsp().then(|| paths.clone()).flatten();
    let (chunks, queue) = mpsc::channel(INPUT_WINDOW);
    let mut chunks = Some(chunks);
    let mut feeder = tokio::spawn(feed(
        input,
        queue,
        messages.clone(),
        lsp_paths
            .as_ref()
            .map(|paths| LspStream::new(paths.clone(), Direction::Incoming)),
    ));
    let mut feeding = true;
    let (ended, has_ended) = watch::channel(false);
    let mut pumps = JoinSet::new();
    for (kind, output) in outputs {
        let translator = if kind == StreamKind::Stdout {
            lsp_paths
                .as_ref()
                .map(|paths| LspStream::new(paths.clone(), Direction::Outgoing))
        } else {
            None
        };
        let translator = translator.map(OutputTranslation::Lsp).or_else(|| {
            if kind == StreamKind::Stdout && raw_stdout {
                return None;
            }
            paths
                .as_ref()
                .filter(|paths| !paths.map().is_empty())
                .map(|paths| OutputTranslation::Display(DisplayStream::new(paths.clone())))
        });
        pumps.spawn(pump(
            output,
            kind,
            id,
            messages.clone(),
            has_ended.clone(),
            translator,
        ));
    }

    let mut connected = true;
    let mut cancelled = false;
    let mut kill_at = None;
    let mut draining = false;
    let mut failed = false;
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
                    Ok(Some(Message::Cancel { .. })) => {
                        cancelled = true;
                        body.interrupt();
                    }
                    // Nothing waits for the call anymore.
                    Ok(_) | Err(_) => {
                        connected = false;
                        cancelled = true;
                        chunks = None;
                        body.terminate();
                        kill_at = Some(Instant::now() + END_PATIENCE);
                    }
                }
            }
            () = wait_for_stop(&mut stop), if stop.is_some() => {
                stop = None;
                draining = true;
                cancelled = true;
                body.shutdown();
                kill_at = Some(Instant::now() + END_PATIENCE);
            }
            result = &mut feeder, if feeding => {
                feeding = false;
                if let Ok(Err(error)) = result {
                    report_stream_error(id, messages, &error).await;
                    failed = true;
                    body.terminate();
                    kill_at = Some(Instant::now() + END_PATIENCE);
                }
            }
            result = pumps.join_next(), if !pumps.is_empty() => {
                if let Some(Ok(Err(error))) = result {
                    report_stream_error(id, messages, &error).await;
                    failed = true;
                    body.terminate();
                    kill_at = Some(Instant::now() + END_PATIENCE);
                }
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
    while let Some(result) = pumps.join_next().await {
        if let Ok(Err(error)) = result {
            report_stream_error(id, messages, &error).await;
            failed = true;
        }
    }
    let outcome = if failed {
        Outcome::Exited(if method.is_lsp() { 1 } else { 2 })
    } else if draining && method.is_lsp() {
        Outcome::ReconnectLsp
    } else {
        outcome
    };
    (outcome, cancelled)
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
    mut translator: Option<LspStream>,
) -> std::io::Result<()> {
    let mut open = true;
    while let Some(bytes) = queue.recv().await {
        // A call may close its input early, and the client doesn't learn of
        // it, as a writer into its pipe would only on the next write.
        if open {
            let frames = match &mut translator {
                Some(translator) => translator.push(&bytes)?,
                None => vec![bytes],
            };
            for frame in frames {
                open = input.write_all(&frame).await.is_ok() && input.flush().await.is_ok();
                if !open {
                    break;
                }
            }
        }
        let Ok(credit) = input_credit(1) else {
            return Ok(());
        };
        if messages.send(credit).await.is_err() {
            return Ok(());
        }
    }
    if let Some(translator) = translator {
        translator.finish()?;
    }
    Ok(())
}

enum OutputTranslation {
    Lsp(LspStream),
    Display(DisplayStream),
}

impl OutputTranslation {
    fn push(&mut self, bytes: &[u8]) -> std::io::Result<Vec<Vec<u8>>> {
        match self {
            Self::Lsp(stream) => stream.push(bytes),
            Self::Display(stream) => stream.push(bytes),
        }
    }

    fn finish(self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Lsp(stream) => {
                stream.finish()?;
                Ok(Vec::new())
            }
            Self::Display(stream) => stream.finish(),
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
    mut translator: Option<OutputTranslation>,
) -> std::io::Result<()> {
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = tokio::select! {
            read = output.read(&mut buffer) => read,
            () = silence(ended.clone()) => break,
        };
        // A read failure is a failed call; only EOF ends the stream normally.
        let read = read?;
        if read == 0 {
            break;
        }
        let frames = match &mut translator {
            Some(translator) => translator.push(&buffer[..read])?,
            None => vec![buffer[..read].to_vec()],
        };
        for frame in frames {
            for chunk in frame.chunks(CHUNK) {
                if messages
                    .send(Message::Stream {
                        id,
                        kind,
                        bytes: chunk.to_vec(),
                    })
                    .await
                    .is_err()
                {
                    return Ok(());
                }
            }
        }
    }
    if let Some(translator) = translator {
        let remaining = translator.finish()?;
        for chunk in remaining.chunks(CHUNK) {
            if messages
                .send(Message::Stream {
                    id,
                    kind,
                    bytes: chunk.to_vec(),
                })
                .await
                .is_err()
            {
                break;
            }
        }
    }
    Ok(())
}

async fn report_stream_error(id: u64, messages: &mpsc::Sender<Message>, error: &std::io::Error) {
    drop(
        messages
            .send(Message::Stream {
                id,
                kind: StreamKind::Stderr,
                bytes: format!("vlie: {error}\n").into_bytes(),
            })
            .await,
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::{AsyncRead, ReadBuf};

    struct UnreadableOutput;

    impl AsyncRead for UnreadableOutput {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::Error::other("output stream failed")))
        }
    }

    #[tokio::test]
    async fn unreadable_output_is_a_stream_failure() {
        let (messages, _receiver) = mpsc::channel(OUTBOX);
        let (_ended, ended) = watch::channel(false);
        let error = pump(
            Box::new(UnreadableOutput),
            StreamKind::Stdout,
            1,
            messages,
            ended,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.to_string(), "output stream failed");
    }
}
