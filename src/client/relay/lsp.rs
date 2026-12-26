// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A persistent editor connection over replaceable daemon calls.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json, value::RawValue};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use vlie::daemon::{self, CALL_ID, Call, Method, Outcome};
use vlie_ipc::{Channel, Message, StreamKind};

use super::mirror::{Frames, Mirror, WireMessage, frame, frame_bytes};
use super::{
    Chunk, End, Forwarding, INPUT_END, INTERRUPT_PATIENCE, daemon_log_hint, end_of, interrupts,
    lost_output, read_input_notifying, until, write_output,
};
use crate::client::connect;

mod connection;
mod lifetime;
use connection::{Connection, Failures, Phase};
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
    editor_frames: Frames,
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
                            drop(
                                log(
                                    context.output,
                                    "vlie: reconnecting the language server to the daemon",
                                )
                                .await,
                            );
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
                        drop(log(context.output, "vlie: waiting for the daemon to drain").await);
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
            drop(
                log(
                    context.output,
                    &format!("vlie: language server disconnected: {reason}"),
                )
                .await,
            );
            method = Method::LspReconnect;
            self.failures.begin_attempt();
        }
    }

    /// Keep reading editor input while the replacement is being started.
    async fn reconnect(&mut self, context: &mut RelayContext<'_>) -> Result<Channel, CallEnd> {
        let engine = context.engine.to_owned();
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
                chunk = super::next(&mut self.input), if self.input.is_some() => {
                    if let Some(bytes) = chunk { self.editor_frames.extend(&bytes); }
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
            send_editor(output, &response).await?;
        }
        Ok(())
    }

    /// Complete the old daemon's connection-local editor state. The new
    /// daemon can register its own capabilities and create its progress tokens.
    async fn retire_server(&mut self, output: &mpsc::Sender<Chunk>) -> Result<(), vlie_ipc::Error> {
        for (id, _) in std::mem::take(&mut self.server_requests) {
            send_editor(
                output,
                &json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}}),
            )
            .await?;
        }
        if !self.registrations.is_empty() {
            let registrations: Vec<_> = std::mem::take(&mut self.registrations)
                .into_values()
                .collect();
            send_editor(
                output,
                &json!({"jsonrpc":"2.0","id":self.fresh_id(),"method":"client/unregisterCapability",
                "params":{"unregisterations":registrations}}),
            )
            .await?;
        }
        for token in std::mem::take(&mut self.progress) {
            let message = json!({"jsonrpc":"2.0","method":"$/progress",
                "params":{"token":token,"value":{"kind":"end"}}});
            send_editor(output, &message).await?;
        }
        Ok(())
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
            drop(
                log(
                    context.output,
                    "vlie: reconnecting the language server to the daemon",
                )
                .await,
            );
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
        loop {
            if connection.phase == Phase::Live && connection.outgoing.is_empty() && !self.eof {
                match self.queue_editor(connection, context.signals) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        return Ok(CallEnd::Editor(format!(
                            "vlie: invalid editor frame: {error}"
                        )));
                    }
                }
            }
            let read_editor = self.input.is_some()
                && (connection.phase != Phase::Live || connection.outgoing.is_empty());
            let can_send = connection.credit > 0 && !connection.outgoing.is_empty();
            let replaying = connection.phase != Phase::Live;
            tokio::select! {
                message = receiver.receive() => {
                    match message?.ok_or(vlie_ipc::Error::Closed)? {
                        Message::Progress { payload, .. } => {
                            self.credit(connection, &payload, context).await?;
                        }
                        Message::Stream { kind: StreamKind::Stdout, bytes, .. } => {
                            connection.frames.extend(&bytes);
                            if let Some(end) = self.stdout_messages(connection, context).await? {
                                return Ok(end);
                            }
                        }
                        Message::Stream { kind, bytes, .. } => {
                            context.output.send((kind, bytes)).await
                                .map_err(|_| vlie_ipc::Error::Closed)?;
                        }
                        Message::StreamEnd { .. } => {}
                        Message::Response { payload, .. } => {
                            let outcome = daemon::from_payload(&payload)?;
                            if connection.phase == Phase::Starting
                                && outcome == Outcome::ReconnectLsp
                            {
                                return Ok(CallEnd::Draining);
                            }
                            return Ok(CallEnd::Outcome(outcome));
                        }
                        _ => return Err(vlie_ipc::Error::InvalidFrame),
                    }
                }
                chunk = super::next(&mut self.input), if read_editor => {
                    if let Some(bytes) = chunk { self.editor_frames.extend(&bytes); }
                    else {
                        self.eof = true;
                        self.input = None;
                        if connection.phase != Phase::Live {
                            return Ok(CallEnd::Editor("editor input closed".into()));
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
    ) -> std::io::Result<bool> {
        let Some(message) = self.editor_frames.next()? else {
            return Ok(false);
        };
        if let Some(bytes) = self.editor_message(message, signals)? {
            connection.outgoing.push_back(bytes);
        }
        Ok(true)
    }

    async fn credit(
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
            log(
                context.output,
                "vlie: reconnecting the language server to the daemon",
            )
            .await?;
            let mut initialize = initialize.clone();
            initialize["id"] = json!(REPLAY_ID);
            connection.queue(&initialize);
            connection.phase = Phase::Initializing;
        }
        Ok(())
    }

    async fn stdout_messages(
        &mut self,
        connection: &mut Connection,
        context: &RelayContext<'_>,
    ) -> Result<Option<CallEnd>, vlie_ipc::Error> {
        while let Some(message) = connection.frames.next()? {
            let envelope = message.envelope()?;
            let id = envelope.id()?;
            if envelope.method.is_none()
                && id.as_ref().is_some_and(|id| id == REPLAY_ID)
                && connection.phase != Phase::Live
            {
                if envelope.error.is_some() {
                    return Ok(Some(CallEnd::Lost(
                        "replacement initialization or replay failed".into(),
                    )));
                }
                self.replay_answer(connection, context).await?;
            } else if let Some(bytes) = self.server_message(message, connection)? {
                context
                    .output
                    .send((StreamKind::Stdout, bytes))
                    .await
                    .map_err(|_| vlie_ipc::Error::Closed)?;
            }
        }
        Ok(None)
    }

    async fn replay_answer(
        &mut self,
        connection: &mut Connection,
        context: &RelayContext<'_>,
    ) -> Result<(), vlie_ipc::Error> {
        if connection.phase == Phase::Initializing {
            for message in self.mirror.replay() {
                connection.queue(&message);
            }
            if self.mirror.initialized.is_some() {
                connection.queue(
                    &json!({"jsonrpc":"2.0","id":REPLAY_ID,"method":"vlie/metrics","params":null}),
                );
                connection.phase = Phase::Replaying;
                return Ok(());
            }
        }
        let initialized = connection.phase == Phase::Replaying;
        connection.phase = Phase::Live;
        self.failures.replayed(Instant::now());
        context.signals.recovering.send_replace(false);
        if !initialized {
            return Ok(());
        }
        for method in self.mirror.refresh_methods().collect::<Vec<_>>() {
            let id = format!("{}-refresh", self.fresh_id());
            send_editor(
                context.output,
                &json!({"jsonrpc":"2.0","id":id,"method":method}),
            )
            .await?;
        }
        log(
            context.output,
            "vlie: language server reconnected and editor state replayed",
        )
        .await
    }

    fn server_message(
        &mut self,
        message: WireMessage,
        connection: &mut Connection,
    ) -> std::io::Result<Option<Vec<u8>>> {
        let envelope = message.envelope()?;
        let id = envelope.id()?;
        let Some(method) = envelope.method.as_deref() else {
            if let Some(id) = id {
                if self.mirror.initializing(&id) {
                    self.mirror.answer(&message.value()?);
                } else {
                    self.mirror.answer(&json!({"id":id}));
                }
            }
            return Ok(Some(message.into_bytes()));
        };
        // Progress can also carry arbitrary partial results. Inspect only the
        // work-done shape and leave other payloads untouched.
        if method == "$/progress" {
            if let Some(params) = envelope.params
                && let Ok(progress) = serde_json::from_str::<Progress>(params.get())
            {
                self.record_server_message(&mut json!({"method":method,
                    "params":{"token":progress.token,"value":{"kind":progress.value.kind}}}));
            }
        } else if matches!(
            method,
            "client/registerCapability"
                | "client/unregisterCapability"
                | "window/workDoneProgress/create"
                | "$/cancelRequest"
        ) {
            let mut value = message.value()?;
            self.record_server_message(&mut value);
            if method == "$/cancelRequest" {
                return Ok(Some(frame(&value)));
            }
        }
        let Some(id) = id else {
            return Ok(Some(message.into_bytes()));
        };
        let configuration = if method == "workspace/configuration" {
            let params = envelope
                .params
                .map(|params| serde_json::from_str(params.get()))
                .transpose()?
                .unwrap_or(Value::Null);
            if self.failures.attempting
                && let Some((cached_params, result)) = &self.configuration
                && &params == cached_params
            {
                let body = format!(
                    r#"{{"jsonrpc":"2.0","id":{},"result":{}}}"#,
                    id,
                    result.get()
                );
                connection.outgoing.push_back(frame_bytes(body.as_bytes()));
                return Ok(None);
            }
            Some((self.configuration_version, params))
        } else {
            None
        };
        let external = self.fresh_id();
        self.server_requests
            .insert(external.clone(), ServerRequest { id, configuration });
        Ok(Some(message.with_id(&json!(external))?))
    }

    fn fresh_id(&mut self) -> String {
        self.next_id += 1;
        format!("vlie-bridge-{}", self.next_id)
    }

    fn editor_message(
        &mut self,
        message: WireMessage,
        signals: &Signals,
    ) -> std::io::Result<Option<Vec<u8>>> {
        let envelope = message.envelope()?;
        let id = envelope.id()?;
        let Some(method) = envelope.method.as_deref() else {
            let Some(id) = id.as_ref().and_then(Value::as_str) else {
                return Ok(None);
            };
            let Some(request) = self.server_requests.remove(id) else {
                return Ok(None);
            };
            if let Some((version, params)) = request.configuration
                && version == self.configuration_version
                && let Some(result) = envelope.result
            {
                self.configuration = Some((params, result.to_owned()));
            }
            return Ok(Some(message.with_id(&request.id)?));
        };
        if method == "exit" {
            signals.exiting.send_replace(true);
        }
        if matches!(
            method,
            "workspace/didChangeConfiguration" | "workspace/didChangeWorkspaceFolders"
        ) {
            self.configuration_version += 1;
            self.configuration = None;
        }
        if matches!(
            method,
            "initialize"
                | "initialized"
                | "$/setTrace"
                | "textDocument/didOpen"
                | "textDocument/didChange"
                | "textDocument/didClose"
                | "workspace/didChangeConfiguration"
                | "workspace/didChangeWorkspaceFolders"
        ) {
            let value = message.value()?;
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
        } else {
            let mut summary = json!({"method":method});
            if let Some(id) = id {
                summary["id"] = id;
            }
            self.mirror.record(&summary);
        }
        Ok(Some(message.into_bytes()))
    }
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

async fn log(output: &mpsc::Sender<Chunk>, message: &str) -> Result<(), vlie_ipc::Error> {
    output
        .send((StreamKind::Stderr, format!("{message}\n").into_bytes()))
        .await
        .map_err(|_| vlie_ipc::Error::Closed)
}

async fn send_editor(output: &mpsc::Sender<Chunk>, message: &Value) -> Result<(), vlie_ipc::Error> {
    output
        .send((StreamKind::Stdout, frame(message)))
        .await
        .map_err(|_| vlie_ipc::Error::Closed)
}

#[cfg(test)]
mod tests;
