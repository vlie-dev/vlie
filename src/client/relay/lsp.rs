// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A persistent editor connection over replaceable daemon calls.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json, value::RawValue};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use vlie::daemon::{self, CALL_ID, Call, Method, Outcome};
use vlie_ipc::jsonrpc::{Envelope, Frame, FrameDecoder, INTERNAL_ERROR, Rejection, encode};
use vlie_ipc::{Channel, Message, StreamKind};

use super::mirror::{Mirror, frame, with_id};
use super::{
    Chunk, End, Forwarding, INPUT_END, INTERRUPT_PATIENCE, daemon_log_hint, end_of, interrupts,
    lost_output, read_input_notifying, until, write_output,
};
use crate::client::connect;

mod connection;
mod lifetime;
use connection::{Connection, Failures, Phase, Unsent};
use lifetime::Signals;

/// A replacement must remain healthy for a minute to end its recovery.
const RETRY_WINDOW: Duration = Duration::from_secs(60);
/// Allow a stopping daemon to drain before checking again.
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// Bound a replacement that accepts the connection but stalls in replay.
const REPLAY_TIMEOUT: Duration = Duration::from_secs(20);
/// Exit after three failed replacements in the rolling retry window.
const RETRY_LIMIT: usize = 3;
const REPLAY_ID: &str = "vlie-bridge-replay";
/// How much output waits for an editor that doesn't read before the bridge
/// takes no more from the daemon, which then holds its server back. The grants
/// for the editor's input come the same way, so until then all of it passes.
const MAX_UNSENT: usize = 16 * 1024 * 1024;
/// How many of the bridge's own answers to invalid messages wait for the editor
/// before the bridge reads no more of its input. They count for themselves, so
/// that the editor can use the input it has been granted, as for a
/// cancellation, however much of the server's output waits.
const ANSWERS: usize = 64 * 1024;
/// How much input is read ahead while a replacement starts, beside what one
/// more read brings.
const MAX_HELD: usize = 16 * 1024 * 1024;

/// The bridge keeps its stdin reader and stdout writer through all daemon calls.
pub(in crate::client) async fn relay(
    channel: Channel,
    engine: &Path,
    call: &Call,
    forwarding: Forwarding,
) -> End {
    let mut interrupts = match interrupts::Interrupts::listen() {
        Ok(interrupts) => interrupts,
        Err(error) => return End::Unstarted(error.to_string()),
    };
    let (output, mut written) = write_output(forwarding);
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let (interrupt, requested) = watch::channel(false);
    let mut give_up = None;
    let end = {
        let mut context = RelayContext {
            engine,
            call,
            forwarding,
            output: &output,
            interrupt: requested,
            signals: &signals,
        };
        let mut running = std::pin::pin!(bridge.run(channel, &mut context));
        loop {
            tokio::select! {
                end = &mut running => break end,
                () = signals.editor_gone() => return End::Exited(1),
                () = interrupts.next() => {
                    if give_up.is_some() { return interrupts::end(); }
                    interrupt.send_replace(true);
                    give_up = Some(Instant::now() + INTERRUPT_PATIENCE);
                }
                () = until(give_up), if give_up.is_some() => return interrupts::end(),
                result = &mut written => return match result {
                    Ok(Err((stream, error))) => lost_output(stream, &error, forwarding),
                    _ => End::Failed("vlie: the editor output stopped early".into()),
                },
            }
        }
    };
    drop(output);
    tokio::select! {
        result = written => match result {
            Ok(Err((stream, error))) => lost_output(stream, &error, forwarding),
            _ => end,
        },
        () = interrupts.next() => interrupts::end(),
        () = until(give_up), if give_up.is_some() => interrupts::end(),
        () = signals.editor_gone() => End::Exited(1),
    }
}

/// The resources shared across the original and replacement connections.
struct RelayContext<'a> {
    engine: &'a Path,
    call: &'a Call,
    forwarding: Forwarding,
    output: &'a mpsc::Sender<Chunk>,
    interrupt: watch::Receiver<bool>,
    signals: &'a Signals,
}

#[derive(Default)]
struct Bridge {
    mirror: Mirror,
    input: Option<mpsc::Receiver<Vec<u8>>>,
    editor_frames: FrameDecoder,
    unsent: Unsent,
    eof: bool,
    started: bool,
    // Server request IDs belong to one daemon call. The editor sees unique
    // IDs across calls so late responses can't answer a replacement's request.
    next_id: u64,
    server_requests: BTreeMap<String, ServerRequest>,
    configuration: Option<(Value, Box<RawValue>)>,
    failures: Failures,
    configuration_version: u64,
    registrations: BTreeMap<String, Value>,
    progress: Vec<Value>,
}

struct ServerRequest {
    id: Value,
    configuration: Option<(u64, Value)>,
}

#[derive(Debug)]
enum CallEnd {
    Lost(String),
    Outcome(Outcome),
    Editor(String),
    Draining,
}

impl Bridge {
    async fn run(&mut self, channel: Channel, context: &mut RelayContext<'_>) -> End {
        let end = self.serve(channel, context).await;
        // The writer reports an output that closed.
        self.flush(context.output).await.ok();
        end
    }

    async fn serve(&mut self, channel: Channel, context: &mut RelayContext<'_>) -> End {
        let mut next = Some(channel);
        let mut method = Method::Lsp;
        let mut draining = false;
        loop {
            let end = match next.take() {
                Some(channel) => self.converse(channel, method, context).await,
                None => match self.reconnect(context).await {
                    Ok(channel) => self.converse(channel, method, context).await,
                    Err(end) => {
                        if let CallEnd::Lost(_) = &end {
                            self.log("vlie: reconnecting the language server to the daemon");
                        }
                        end
                    }
                },
            };
            let lost_at = Instant::now();
            if *context.interrupt.borrow() {
                return interrupts::end();
            }
            let reason = match end {
                CallEnd::Draining => {
                    if !draining {
                        self.log("vlie: waiting for the daemon to drain");
                        draining = true;
                    }
                    continue;
                }
                CallEnd::Outcome(Outcome::Unstarted(reason)) | CallEnd::Lost(reason)
                    if !self.started && method == Method::Lsp =>
                {
                    return End::Unstarted(reason);
                }
                CallEnd::Outcome(Outcome::Unstarted(reason)) | CallEnd::Lost(reason) => reason,
                CallEnd::Outcome(Outcome::ReconnectLsp) => "the daemon is stopping".to_owned(),
                CallEnd::Outcome(Outcome::Refused(reason)) => {
                    return end_of(Outcome::Refused(reason), context.forwarding);
                }
                CallEnd::Outcome(outcome)
                    if !self.failures.replaying() || self.mirror.closing || self.eof =>
                {
                    return end_of(outcome, context.forwarding);
                }
                CallEnd::Outcome(outcome) => {
                    format!("the replacement language server ended: {outcome:?}")
                }
                CallEnd::Editor(reason) => return End::Failed(reason),
            };
            draining = false;
            context.signals.recovering.send_replace(true);
            if self.reject_pending(context.output).await.is_err() {
                return End::Failed("vlie: editor output closed".into());
            }
            if self.mirror.closing || self.eof || !self.mirror.initialize_answered {
                return End::Failed(format!(
                    "vlie: the language server connection ended: {reason}{}",
                    daemon_log_hint()
                ));
            }
            if self.retire_server(context.output).await.is_err() {
                return End::Failed("vlie: editor output closed".into());
            }
            if self.failures.attempt_failed(lost_at) {
                return End::Failed(format!(
                    "vlie: three language server reconnects failed within a minute: {reason}{}",
                    daemon_log_hint()
                ));
            }
            self.log(&format!("vlie: language server disconnected: {reason}"));
            method = Method::LspReconnect;
            self.failures.begin_attempt();
        }
    }

    /// Keep reading editor input while the replacement is being started.
    async fn reconnect(&mut self, context: &mut RelayContext<'_>) -> Result<Channel, CallEnd> {
        let engine = context.engine.to_owned();
        // The editor has all that belongs to the old connection first.
        if self.flush(context.output).await.is_err() {
            return Err(CallEnd::Editor("vlie: editor output closed".into()));
        }
        let mut connect = std::pin::pin!(async {
            tokio::time::sleep(RETRY_DELAY).await;
            let probe =
                tokio::task::spawn_blocking(move || crate::engine::check_build(&engine)).await;
            probe
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
            connect::connect(context.engine)
                .await
                .map_err(|error| error.0)
        });
        loop {
            tokio::select! {
                result = &mut connect => return result.map_err(CallEnd::Lost),
                () = interrupted(&mut context.interrupt) => {
                    return Err(CallEnd::Editor("editor interrupted".into()));
                }
                chunk = super::next(&mut self.input), if self.input.is_some() && self.has_room() => {
                    if let Some(bytes) = chunk { self.editor_frames.push(&bytes); }
                    else {
                        self.eof = true;
                        return Err(CallEnd::Editor("editor input closed".into()));
                    }
                }
            }
        }
    }

    async fn reject_pending(
        &mut self,
        output: &mpsc::Sender<Chunk>,
    ) -> Result<(), vlie_ipc::Error> {
        for response in self.mirror.cancel_pending() {
            self.send_editor(&response);
        }
        self.flush(output).await
    }

    /// Whether more of the editor's input may be held back.
    fn has_room(&self) -> bool {
        self.editor_frames.buffered() < MAX_HELD
    }

    fn log(&mut self, message: &str) {
        self.unsent
            .push(StreamKind::Stderr, format!("{message}\n").into_bytes());
    }

    fn send_editor(&mut self, message: &Value) {
        self.unsent.push(StreamKind::Stdout, frame(message));
    }

    /// Hand the editor what it takes without waiting for it.
    fn offer(&mut self, output: &mpsc::Sender<Chunk>) -> Result<(), vlie_ipc::Error> {
        while !self.unsent.is_empty() {
            match output.try_reserve() {
                Ok(room) => self.unsent.send(room),
                Err(mpsc::error::TrySendError::Full(())) => break,
                Err(mpsc::error::TrySendError::Closed(())) => return Err(vlie_ipc::Error::Closed),
            }
        }
        Ok(())
    }

    /// Hand the editor everything.
    async fn flush(&mut self, output: &mpsc::Sender<Chunk>) -> Result<(), vlie_ipc::Error> {
        while !self.unsent.is_empty() {
            let room = output
                .reserve()
                .await
                .map_err(|_| vlie_ipc::Error::Closed)?;
            self.unsent.send(room);
        }
        Ok(())
    }

    /// Complete the old daemon's connection-local editor state. The new
    /// daemon can register its own capabilities and create its progress tokens.
    async fn retire_server(&mut self, output: &mpsc::Sender<Chunk>) -> Result<(), vlie_ipc::Error> {
        for (id, _) in std::mem::take(&mut self.server_requests) {
            self.send_editor(
                &json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}}),
            );
        }
        if !self.registrations.is_empty() {
            let registrations: Vec<_> = std::mem::take(&mut self.registrations)
                .into_values()
                .collect();
            let id = self.fresh_id();
            self.send_editor(
                &json!({"jsonrpc":"2.0","id":id,"method":"client/unregisterCapability",
                "params":{"unregisterations":registrations}}),
            );
        }
        for token in std::mem::take(&mut self.progress) {
            let message = json!({"jsonrpc":"2.0","method":"$/progress",
                "params":{"token":token,"value":{"kind":"end"}}});
            self.send_editor(&message);
        }
        self.flush(output).await
    }

    fn record_server_message(&mut self, message: &mut Value) {
        match message["method"].as_str() {
            Some("client/registerCapability") => {
                for registration in message["params"]["registrations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(id) = registration["id"].as_str() {
                        self.registrations.insert(
                            id.to_owned(),
                            json!({"id":id,"method":registration["method"]}),
                        );
                    }
                }
            }
            Some("client/unregisterCapability") => {
                for registration in message["params"]["unregisterations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(id) = registration["id"].as_str() {
                        self.registrations.remove(id);
                    }
                }
            }
            Some("window/workDoneProgress/create") => {
                let token = &message["params"]["token"];
                if !self.progress.contains(token) {
                    self.progress.push(token.clone());
                }
            }
            Some("$/progress") => {
                let token = &message["params"]["token"];
                match message["params"]["value"]["kind"].as_str() {
                    Some("begin") if !self.progress.contains(token) => {
                        self.progress.push(token.clone());
                    }
                    Some("end") => self.progress.retain(|active| active != token),
                    _ => {}
                }
            }
            Some("$/cancelRequest") => {
                let id = &message["params"]["id"];
                if let Some((external, _)) = self
                    .server_requests
                    .iter()
                    .find(|(_, request)| &request.id == id)
                {
                    message["params"]["id"] = json!(external);
                }
            }
            _ => {}
        }
    }

    async fn converse(
        &mut self,
        channel: Channel,
        method: Method,
        context: &mut RelayContext<'_>,
    ) -> CallEnd {
        let mut connection = Connection::new(method);
        let end = match self
            .exchange(channel, method, &mut connection, context)
            .await
        {
            Ok(end) => end,
            Err(error) => CallEnd::Lost(error.to_string()),
        };
        if connection.phase == Phase::Starting && !matches!(end, CallEnd::Draining) {
            self.log("vlie: reconnecting the language server to the daemon");
        }
        end
    }

    async fn exchange(
        &mut self,
        channel: Channel,
        method: Method,
        connection: &mut Connection,
        context: &mut RelayContext<'_>,
    ) -> Result<CallEnd, vlie_ipc::Error> {
        let (mut sender, mut receiver) = channel.split();
        drop(
            sender
                .send(&Message::Request {
                    id: CALL_ID,
                    method: method.name().to_owned(),
                    payload: daemon::to_payload(context.call)?,
                })
                .await,
        );
        let mut cancelled = false;
        let output = context.output;
        loop {
            self.offer(output)?;
            let takes_editor = connection.outgoing.is_empty() && self.unsent.answers < ANSWERS;
            if connection.phase == Phase::Live && takes_editor && !self.eof {
                match self.queue_editor(connection, context.signals) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        // The messages before this one still count, as they do for a server that
                        // reads its own input.
                        self.log(&format!("vlie: invalid editor frame: {error}"));
                        self.eof = true;
                        self.input = None;
                        drop(sender.send(&INPUT_END).await);
                    }
                }
            }
            let read_editor = self.input.is_some()
                && if connection.phase == Phase::Live {
                    takes_editor
                } else {
                    self.has_room()
                };
            let can_send = connection.credit > 0 && !connection.outgoing.is_empty();
            let replaying = connection.phase != Phase::Live;
            tokio::select! {
                message = receiver.receive(), if self.unsent.output < MAX_UNSENT => {
                    match message?.ok_or(vlie_ipc::Error::Closed)? {
                        Message::Progress { payload, .. } => {
                            self.credit(connection, &payload, context)?;
                        }
                        Message::Stream { kind: StreamKind::Stdout, bytes, .. } => {
                            connection.frames.push(&bytes);
                            if let Some(end) = self.stdout_messages(connection, context)? {
                                return Ok(end);
                            }
                        }
                        Message::Stream { kind, bytes, .. } => {
                            self.unsent.push(kind, bytes);
                        }
                        Message::StreamEnd { .. } => {}
                        Message::Response { payload, .. } => {
                            let outcome = daemon::from_payload(&payload)?;
                            if connection.phase == Phase::Starting
                                && outcome == Outcome::ReconnectLsp
                            {
                                return Ok(CallEnd::Draining);
                            }
                            // A session that ends as the editor asked can leave output unfinished.
                            if !self.mirror.closing
                                && !self.eof
                                && let Err(error) = connection.frames.finish()
                            {
                                return Ok(CallEnd::Lost(error.to_string()));
                            }
                            return Ok(CallEnd::Outcome(outcome));
                        }
                        _ => return Err(vlie_ipc::Error::InvalidFrame),
                    }
                }
                room = output.reserve(), if !self.unsent.is_empty() => {
                    let room = room.map_err(|_| vlie_ipc::Error::Closed)?;
                    self.unsent.send(room);
                }
                chunk = super::next(&mut self.input), if read_editor => {
                    if let Some(bytes) = chunk { self.editor_frames.push(&bytes); }
                    else {
                        self.eof = true;
                        self.input = None;
                        if connection.phase != Phase::Live {
                            return Ok(CallEnd::Editor("editor input closed".into()));
                        }
                        // The whole messages before the end have been taken by now.
                        if let Err(error) = self.editor_frames.finish() {
                            self.log(&format!("vlie: invalid editor frame: {error}"));
                        }
                        drop(sender.send(&INPUT_END).await);
                    }
                }
                () = std::future::ready(()), if can_send => {
                    connection.send(&mut sender).await;
                }
                () = interrupted(&mut context.interrupt), if !cancelled => {
                    cancelled = true;
                    drop(sender.send(&Message::Cancel { id: CALL_ID }).await);
                }
                () = tokio::time::sleep_until(connection.deadline), if replaying => {
                    return Ok(CallEnd::Lost(
                        "the replacement language server did not replay in time".into()
                    ));
                }
            }
        }
    }

    fn queue_editor(
        &mut self,
        connection: &mut Connection,
        signals: &Signals,
    ) -> Result<bool, vlie_ipc::jsonrpc::FrameError> {
        let Some(message) = self.editor_frames.next_frame()? else {
            return Ok(false);
        };
        let bytes = match Envelope::read(&message) {
            Ok(envelope) => self.editor_message(&message, envelope, signals),
            Err(rejection) => self.refuse_editor(rejection),
        };
        connection.outgoing.extend(bytes);
        Ok(true)
    }

    /// Answer an invalid message of the editor as the server would, and end the
    /// server's request it was meant to answer.
    fn refuse_editor(&mut self, mut rejection: Rejection) -> Option<Vec<u8>> {
        self.unsent.answer(encode(&rejection.answer()));
        let id = rejection.response_to.take()?;
        let request = self.server_requests.remove(id.as_str()?)?;
        rejection.response_to = Some(request.id);
        let failure = rejection.failure(rejection.code)?;
        Some(encode(&failure))
    }

    fn credit(
        &mut self,
        connection: &mut Connection,
        payload: &[u8],
        context: &RelayContext<'_>,
    ) -> Result<(), vlie_ipc::Error> {
        connection.credit += daemon::from_payload::<usize>(payload)?;
        self.started = true;
        if self.input.is_none() && !self.eof {
            self.input = Some(read_input_notifying(Some(context.signals.closed.clone())));
        }
        if connection.phase == Phase::Starting
            && let Some(initialize) = &self.mirror.initialize
        {
            let mut initialize = initialize.clone();
            self.log("vlie: reconnecting the language server to the daemon");
            initialize["id"] = json!(REPLAY_ID);
            connection.queue(&initialize);
            connection.phase = Phase::Initializing;
        }
        Ok(())
    }

    fn stdout_messages(
        &mut self,
        connection: &mut Connection,
        context: &RelayContext<'_>,
    ) -> Result<Option<CallEnd>, vlie_ipc::Error> {
        while let Some(message) = connection.frames.next_frame().map_err(io::Error::other)? {
            let envelope = match Envelope::read(&message) {
                Ok(envelope) => envelope,
                Err(rejection)
                    if connection.phase != Phase::Live
                        && rejection
                            .response_to
                            .as_ref()
                            .is_some_and(|id| id == REPLAY_ID) =>
                {
                    return Ok(Some(replay_failed()));
                }
                Err(rejection) => {
                    self.refuse_server(&rejection);
                    continue;
                }
            };
            if let Envelope::Response { id, outcome } = &envelope
                && connection.phase != Phase::Live
                && id.to_value() == REPLAY_ID
            {
                if outcome.is_err() {
                    return Ok(Some(replay_failed()));
                }
                self.replay_answer(connection, context);
            } else if let Some(bytes) = self.server_message(&message, envelope, connection)? {
                self.unsent.push(StreamKind::Stdout, bytes);
            }
        }
        Ok(None)
    }

    /// Report an invalid message of the server, and give the editor's request
    /// it was meant to answer an error.
    fn refuse_server(&mut self, rejection: &Rejection) {
        self.log(&format!(
            "vlie: the language server sent an invalid message: {rejection}"
        ));
        if let (Some(id), Some(failure)) =
            (&rejection.response_to, rejection.failure(INTERNAL_ERROR))
        {
            self.mirror.answer(&json!({"id":id}));
            self.unsent.push(StreamKind::Stdout, encode(&failure));
        }
    }

    fn replay_answer(&mut self, connection: &mut Connection, context: &RelayContext<'_>) {
        if connection.phase == Phase::Initializing {
            for message in self.mirror.replay() {
                connection.queue(&message);
            }
            if self.mirror.initialized.is_some() {
                connection.queue(
                    &json!({"jsonrpc":"2.0","id":REPLAY_ID,"method":"vlie/metrics","params":null}),
                );
                connection.phase = Phase::Replaying;
                return;
            }
        }
        let initialized = connection.phase == Phase::Replaying;
        connection.phase = Phase::Live;
        self.failures.replayed(Instant::now());
        context.signals.recovering.send_replace(false);
        if !initialized {
            return;
        }
        for method in self.mirror.refresh_methods().collect::<Vec<_>>() {
            let id = format!("{}-refresh", self.fresh_id());
            self.send_editor(&json!({"jsonrpc":"2.0","id":id,"method":method}));
        }
        self.log("vlie: language server reconnected and editor state replayed");
    }

    fn server_message(
        &mut self,
        message: &Frame,
        envelope: Envelope<'_>,
        connection: &mut Connection,
    ) -> io::Result<Option<Vec<u8>>> {
        let (id, method, params) = match envelope {
            Envelope::Request { id, method, params } => (Some(id), method, params),
            Envelope::Notification { method, params } => (None, method, params),
            Envelope::Response { id, .. } => {
                let id = id.to_value();
                if self.mirror.initializing(&id) {
                    self.mirror.answer(&serde_json::from_slice(&message.body)?);
                } else {
                    self.mirror.answer(&json!({"id":id}));
                }
                return Ok(Some(encode(&message.body)));
            }
            Envelope::Report { .. } => return Ok(Some(encode(&message.body))),
        };
        // Progress can also carry arbitrary partial results. Inspect only the
        // work-done shape and leave other payloads untouched.
        if method == "$/progress" {
            if let Some(params) = params
                && let Ok(progress) = serde_json::from_str::<Progress>(params.get())
            {
                self.record_server_message(&mut json!({"method":method,
                    "params":{"token":progress.token,"value":{"kind":progress.value.kind}}}));
            }
        } else if matches!(
            method.as_str(),
            "client/registerCapability"
                | "client/unregisterCapability"
                | "window/workDoneProgress/create"
                | "$/cancelRequest"
        ) {
            let mut value = serde_json::from_slice(&message.body)?;
            self.record_server_message(&mut value);
            if method == "$/cancelRequest" {
                return Ok(Some(frame(&value)));
            }
        }
        let Some(id) = id else {
            return Ok(Some(encode(&message.body)));
        };
        let configuration = if method == "workspace/configuration" {
            let params = params
                .map(|params| serde_json::from_str(params.get()))
                .transpose()?
                .unwrap_or(Value::Null);
            if self.failures.attempting
                && let Some((cached_params, result)) = &self.configuration
                && &params == cached_params
            {
                let body = format!(
                    r#"{{"jsonrpc":"2.0","id":{},"result":{}}}"#,
                    id.raw(),
                    result.get()
                );
                connection.outgoing.push_back(encode(body.as_bytes()));
                return Ok(None);
            }
            Some((self.configuration_version, params))
        } else {
            None
        };
        let external = self.fresh_id();
        let forwarded = with_id(message, id, &json!(external));
        self.server_requests.insert(
            external,
            ServerRequest {
                id: id.to_value(),
                configuration,
            },
        );
        Ok(Some(forwarded))
    }

    fn fresh_id(&mut self) -> String {
        self.next_id += 1;
        format!("vlie-bridge-{}", self.next_id)
    }

    /// What the daemon gets of a message of the editor.
    fn editor_message(
        &mut self,
        message: &Frame,
        envelope: Envelope<'_>,
        signals: &Signals,
    ) -> Option<Vec<u8>> {
        let (id, method) = match envelope {
            Envelope::Request { id, method, .. } => (Some(id.to_value()), method),
            Envelope::Notification { method, .. } => (None, method),
            Envelope::Response { id, outcome } => {
                let request = self.server_requests.remove(id.to_value().as_str()?)?;
                if let Some((version, params)) = request.configuration
                    && version == self.configuration_version
                    && let Ok(result) = outcome
                    && serde_json::from_str::<Value>(result.get()).is_ok()
                {
                    self.configuration = Some((params, result.to_owned()));
                }
                return Some(with_id(message, id, &request.id));
            }
            Envelope::Report { .. } => return Some(encode(&message.body)),
        };
        if method == "exit" {
            signals.exiting.send_replace(true);
        }
        let mirrored = matches!(
            method.as_str(),
            "initialize"
                | "initialized"
                | "$/setTrace"
                | "textDocument/didOpen"
                | "textDocument/didChange"
                | "textDocument/didClose"
                | "workspace/didChangeConfiguration"
                | "workspace/didChangeWorkspaceFolders"
        );
        if !mirrored {
            let mut summary = json!({"method":method});
            if let Some(id) = id {
                summary["id"] = id;
            }
            self.mirror.record(&summary);
        } else if let Ok(value) = serde_json::from_slice::<Value>(&message.body) {
            if matches!(
                method.as_str(),
                "workspace/didChangeConfiguration" | "workspace/didChangeWorkspaceFolders"
            ) {
                self.configuration_version += 1;
                self.configuration = None;
            }
            if method == "initialize"
                && self.mirror.initialize.is_none()
                && let Some(pid) = value["params"]["processId"]
                    .as_i64()
                    .and_then(|pid| i32::try_from(pid).ok())
                && pid > 0
            {
                signals.monitor(pid);
            }
            self.mirror.record(&value);
        } else if let Some(id) = id {
            // The server refuses what can't be decoded, so only its answer is awaited.
            self.mirror.await_answer(id);
        }
        Some(encode(&message.body))
    }
}

fn replay_failed() -> CallEnd {
    CallEnd::Lost("replacement initialization or replay failed".into())
}

#[derive(serde::Deserialize)]
struct Progress {
    token: Value,
    value: ProgressValue,
}

#[derive(serde::Deserialize)]
struct ProgressValue {
    kind: String,
}

async fn interrupted(requested: &mut watch::Receiver<bool>) {
    drop(requested.wait_for(|requested| *requested).await);
}

#[cfg(test)]
mod tests;
