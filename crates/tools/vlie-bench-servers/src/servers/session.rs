// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One server session: the client, what the server offers, the documents it
//! has open and the results the scenarios record (SPC-0831, "A run").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::catalog::Spec;
use super::record::ScenarioResult;
use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::judge::failure;
use vlie_bench_harness::lsp_client::{Client, Message, Response};
use vlie_bench_harness::outcome::{Outcome, Tally};
use vlie_bench_harness::record::Unit;
use vlie_bench_harness::sampler::{self, Sample, Sampler};
use vlie_bench_harness::servers::{CLIENT_CAPABILITIES, Description, LaunchContext, Transport};

/// How long one request may take before it counts as `timeout` (SPC-0831).
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a milestone may take before it counts as `timeout`, unless the
/// run's `--milestone-timeout` sets another.
pub(crate) const DEFAULT_MILESTONE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The milestone timeout the run set, read by every session of the run.
static MILESTONE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();

/// Set the run's milestone timeout once, before any session starts.
pub(crate) fn set_milestone_timeout(timeout: Duration) {
    let _ = MILESTONE.set(timeout);
}

/// How long a milestone may take before it counts as `timeout`.
pub(crate) fn milestone_timeout() -> Duration {
    MILESTONE
        .get()
        .copied()
        .unwrap_or(DEFAULT_MILESTONE_TIMEOUT)
}

/// The request each `ServerCapabilities` field stands for, so a dynamic
/// registration of the request counts as offering it.
const REGISTERED_AS: &[(&str, &str)] = &[
    ("completionProvider", "textDocument/completion"),
    ("hoverProvider", "textDocument/hover"),
    ("signatureHelpProvider", "textDocument/signatureHelp"),
    ("declarationProvider", "textDocument/declaration"),
    ("definitionProvider", "textDocument/definition"),
    ("typeDefinitionProvider", "textDocument/typeDefinition"),
    ("implementationProvider", "textDocument/implementation"),
    ("referencesProvider", "textDocument/references"),
    (
        "documentHighlightProvider",
        "textDocument/documentHighlight",
    ),
    ("documentSymbolProvider", "textDocument/documentSymbol"),
    ("codeActionProvider", "textDocument/codeAction"),
    ("codeLensProvider", "textDocument/codeLens"),
    ("documentLinkProvider", "textDocument/documentLink"),
    ("documentFormattingProvider", "textDocument/formatting"),
    (
        "documentRangeFormattingProvider",
        "textDocument/rangeFormatting",
    ),
    (
        "documentOnTypeFormattingProvider",
        "textDocument/onTypeFormatting",
    ),
    ("renameProvider", "textDocument/rename"),
    ("foldingRangeProvider", "textDocument/foldingRange"),
    ("selectionRangeProvider", "textDocument/selectionRange"),
    (
        "linkedEditingRangeProvider",
        "textDocument/linkedEditingRange",
    ),
    ("callHierarchyProvider", "textDocument/prepareCallHierarchy"),
    ("typeHierarchyProvider", "textDocument/prepareTypeHierarchy"),
    ("semanticTokensProvider", "textDocument/semanticTokens"),
    ("inlayHintProvider", "textDocument/inlayHint"),
    ("inlineValueProvider", "textDocument/inlineValue"),
    ("diagnosticProvider", "textDocument/diagnostic"),
    ("workspaceSymbolProvider", "workspace/symbol"),
    ("textDocumentSync", "textDocument/didChange"),
];

/// A running server and what the scenarios measured on it.
pub struct Session<'a> {
    /// Session protocol client.
    pub client: Client,
    /// Configuration of the measured server.
    pub desc: &'a Description,
    /// Expected answers derived from the project.
    pub facts: &'a Facts,
    /// The scratch clone the server works on.
    pub project: PathBuf,
    /// The instant the server's process was spawned.
    pub spawned: Instant,
    /// The instant `initialized` was sent.
    pub initialized: Instant,
    /// The `capabilities` of the server's `initialize` answer.
    pub capabilities: Value,
    /// `cold` or `warm`, appended to once-per-run figures.
    pub state: &'static str,
    sampler: Option<Sampler>,
    results: Vec<ScenarioResult>,
    /// Each whole-document request's document version at its last send.
    last_sent: BTreeMap<(String, String), i32>,
    /// The run's progress file, where the session writes as it goes.
    progress: Option<Progress>,
}

/// The run's progress file beside the session's log, `progress.jsonl`: one
/// JSON object a line, appended when a session starts and ends and for each
/// sample it records, so a watcher sees the run before its record is written
/// (REQ-3985).
pub struct Progress {
    file: std::fs::File,
    server: String,
    project: String,
    /// The session's log name, such as `run0-cold`.
    session: String,
}

impl Progress {
    /// The progress file in the directory of `log`, the session's log under
    /// `<server>-<project>/logs/`, opened to append. `None` where the
    /// directory doesn't name the server and its project, or can't be
    /// written: the run goes on without it.
    pub fn open(log: &Path, server: &str) -> Option<Self> {
        let dir = log.parent()?;
        let session = log.file_stem()?.to_string_lossy().into_owned();
        let run = dir.parent()?.file_name()?.to_string_lossy().into_owned();
        let project = run.strip_prefix(&format!("{server}-"))?.to_string();
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("progress.jsonl"))
            .ok()?;
        Some(Self {
            file,
            server: server.to_string(),
            project,
            session,
        })
    }

    /// Append `line` with the time, in milliseconds since the Unix epoch,
    /// and the server, project and session it belongs to.
    pub fn write(&mut self, mut line: Value) {
        use std::io::Write;
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        line["t"] = json!(t);
        line["server"] = json!(self.server);
        line["project"] = json!(self.project);
        line["session"] = json!(self.session);
        let _ = writeln!(self.file, "{line}");
    }
}

impl<'a> Session<'a> {
    /// Spawn the server under `ctx`, sample its process tree, and complete
    /// the `initialize` handshake with the client capabilities every server
    /// receives.
    pub(crate) fn start(
        desc: &'a Description,
        ctx: &LaunchContext,
        facts: &'a Facts,
        stderr: &Path,
        state: &'static str,
    ) -> Result<Self> {
        let capabilities = client_capabilities(true)?;
        Self::start_with(desc, ctx, facts, (stderr, state), &capabilities)
    }

    /// [`Session::start`] with the client capabilities `capabilities`.
    pub(crate) fn start_with(
        desc: &'a Description,
        ctx: &LaunchContext,
        facts: &'a Facts,
        (stderr, state): (&Path, &'static str),
        capabilities: &Value,
    ) -> Result<Self> {
        let settings = desc.clone();
        let folders = workspace_folders(&ctx.project);
        let responder = Box::new(move |request: &Value| match request["method"].as_str() {
            Some("workspace/configuration") => settings.configuration(request),
            Some("workspace/workspaceFolders") => folders.clone(),
            // No scenario asks for a command, so the edit isn't one it
            // judges, and applying it would change the clone under it.
            Some("workspace/applyEdit") => json!({"applied": false}),
            _ => Value::Null,
        });
        let mut client = match &desc.transport {
            Transport::Stdio => Client::spawn(desc.command(ctx), Some(stderr), responder)?,
            Transport::Socket { .. } => {
                let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
                let mut ctx = ctx.clone();
                ctx.port = Some(listener.local_addr()?.port());
                Client::spawn_socket(
                    desc.command(&ctx),
                    Some(stderr),
                    listener,
                    milestone_timeout(),
                    responder,
                )?
            }
        };
        // `VLIE_BENCH_TRACE=<dir>` writes every message of the session beside
        // its error output, named like it, for reading why a check failed.
        if let Some(dir) = std::env::var_os("VLIE_BENCH_TRACE") {
            let name = stderr
                .file_stem()
                .map_or_else(|| "session".into(), |s| s.to_string_lossy().into_owned());
            let dir = Path::new(&dir);
            let _ = std::fs::create_dir_all(dir);
            client.trace_to(&dir.join(format!("{}-{name}-{state}.jsonl", desc.id)))?;
        }
        let mut session = Self::over(client, desc, facts, ctx.project.clone(), state);
        let spawned = session.spawned;
        session.progress = Progress::open(stderr, &desc.id);
        if let Some(progress) = &mut session.progress {
            progress.write(json!({"event": "start", "state": state}));
        }
        let initialize = session.client.request(
            "initialize",
            json!({
                "processId": std::process::id(),
                "clientInfo": {"name": "vlie-bench"},
                "rootUri": file_uri(&ctx.project),
                "rootPath": ctx.project,
                "workspaceFolders": workspace_folders(&ctx.project),
                "capabilities": capabilities,
                "initializationOptions": desc.settings.initialization_options,
                "trace": "off",
            }),
            milestone_timeout(),
        )?;
        session.record_once(
            "B1",
            "initialize answer",
            seconds(initialize.first, spawned),
        );
        session.record_once(
            "A1",
            "initialize answer",
            seconds(initialize.first, spawned),
        );
        session.capabilities = initialize
            .result
            .map_err(|e| anyhow::anyhow!("the server refused initialize: {e}"))?
            .get("capabilities")
            .cloned()
            .unwrap_or(Value::Null);
        session.initialized = session.client.notify("initialized", json!({}))?;
        let configuration = desc.settings.configuration.clone();
        if !configuration.is_null() {
            session.client.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": configuration}),
            )?;
        }
        Ok(session)
    }

    /// A session on the server `client` talks to, before any handshake, with
    /// its process tree sampled where the client started it.
    pub fn over(
        client: Client,
        desc: &'a Description,
        facts: &'a Facts,
        project: PathBuf,
        state: &'static str,
    ) -> Self {
        let spawned = client.started().unwrap_or_else(Instant::now);
        let sampler = client.pid().map(Sampler::start);
        Self {
            client,
            desc,
            facts,
            project,
            spawned,
            initialized: spawned,
            capabilities: Value::Null,
            state,
            sampler,
            results: Vec::new(),
            last_sent: BTreeMap::new(),
            progress: None,
        }
    }

    /// Whether the server offers `capability`, in `initialize` or by a later
    /// registration of its request (REQ-3945).
    pub(crate) fn offers(&mut self, capability: &str) -> bool {
        !self.provider_options(capability).is_null()
    }

    /// The outcome of anything asked of the server from now on, once it has
    /// exited or can't be read any more (REQ-3944).
    pub(crate) fn gone(&mut self) -> Option<Outcome> {
        self.client.ended().map(|ended| failure(&ended.into()))
    }

    /// Whether the server offers `capability` within `limit`. A server may
    /// register a request after `initialized`, so a request is `not offered`
    /// only once `limit` has passed without one; a server that is gone before
    /// that has the outcome [`Session::gone`] gives.
    pub(crate) fn offers_within(
        &mut self,
        capability: &str,
        limit: Duration,
    ) -> Result<bool, Outcome> {
        let deadline = Instant::now() + limit;
        loop {
            if self.offers(capability) {
                return Ok(true);
            }
            if let Some(outcome) = self.gone() {
                return Err(outcome);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The options the server gave provider `capability`, such as
    /// `completionProvider`; `Value::Null` when it offers none (REQ-3990).
    pub fn provider_options(&mut self, capability: &str) -> Value {
        provider_options(&self.capabilities, self.client.notifications(), capability)
    }

    /// Open `path` and return its URI.
    pub fn open(&mut self, path: &Path) -> Result<String> {
        let uri = file_uri(path);
        if self.client.version(&uri).is_none() {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?;
            self.client.open(&uri, "java", &text)?;
        }
        Ok(uri)
    }

    /// Send `method` and wait for its answer.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Response> {
        self.client.request(method, params, REQUEST_TIMEOUT)
    }

    /// Whether a whole-document request for `uri` was sent before with no
    /// edit since, which makes this send a cached answer (REQ-3952).
    pub(crate) fn repeats(&mut self, method: &str, uri: &str) -> bool {
        let version = self.client.version(uri).unwrap_or(0);
        let key = (method.to_string(), uri.to_string());
        self.last_sent.insert(key, version) == Some(version)
    }

    /// The result entry for `spec` and `figure`, created on first use.
    fn entry(&mut self, id: &str, figure: &str, spec: Option<&Spec>) -> &mut ScenarioResult {
        let figure = figure.to_string();
        let at = self
            .results
            .iter()
            .position(|r| r.id == id && r.figure == figure);
        let at = match at {
            Some(at) => at,
            None => {
                let spec = spec.copied().or_else(|| super::catalog::find(id).copied());
                self.results.push(ScenarioResult {
                    id: id.to_string(),
                    figure,
                    start: spec.map_or("", |s| s.start).to_string(),
                    stop: spec.map_or("", |s| s.stop).to_string(),
                    unit: Unit::Seconds,
                    kind: spec.map_or(super::record::Kind::PerRun, |s| s.kind),
                    runs: vec![Vec::new()],
                    first_round: Vec::new(),
                    outcomes: Tally::default(),
                });
                self.results.len() - 1
            }
        };
        &mut self.results[at]
    }

    /// Record one sample of `spec` in round `round`: round 0 is the first
    /// round after start, reported apart (REQ-3978) and kept out of the warm
    /// figure (REQ-3938).
    pub(crate) fn record(
        &mut self,
        spec: &Spec,
        figure: &str,
        round: usize,
        (outcome, took): (Outcome, Option<f64>),
    ) {
        let entry = self.entry(spec.id, figure, Some(spec));
        entry.outcomes.add(outcome);
        if let (Outcome::Passed, Some(took)) = (outcome, took) {
            if round == 0 {
                entry.first_round.push(took);
            } else {
                entry.runs[0].push(took);
            }
        }
        let unit = entry.unit;
        let value = took.filter(|_| outcome == Outcome::Passed);
        self.sample(spec.id, figure, unit, outcome, value, Some(round));
    }

    /// Record a once-per-session figure, named with the session's state.
    pub(crate) fn record_once(&mut self, id: &str, figure: &str, value: f64) {
        self.record_once_in(id, figure, Unit::Seconds, value);
    }

    /// Record a once-per-session figure in another unit.
    pub(crate) fn record_once_in(&mut self, id: &str, figure: &str, unit: Unit, value: f64) {
        let figure = format!("{figure} ({})", self.state);
        let entry = self.entry(id, &figure, None);
        entry.unit = unit;
        entry.outcomes.add(Outcome::Passed);
        entry.runs[0].push(value);
        self.sample(id, &figure, unit, Outcome::Passed, Some(value), None);
    }

    /// Record a once-per-session time that didn't complete.
    pub(crate) fn record_once_failed(&mut self, id: &str, figure: &str, outcome: Outcome) {
        self.record_once_failed_in(id, figure, Unit::Seconds, outcome);
    }

    /// Record a once-per-session figure in another unit that has no value,
    /// under the unit its other runs are in.
    pub(crate) fn record_once_failed_in(
        &mut self,
        id: &str,
        figure: &str,
        unit: Unit,
        outcome: Outcome,
    ) {
        let figure = format!("{figure} ({})", self.state);
        let entry = self.entry(id, &figure, None);
        entry.unit = unit;
        entry.outcomes.add(outcome);
        self.sample(id, &figure, unit, outcome, None, None);
    }

    /// Record a resident-memory figure: `read`, or why there is no reading.
    /// A server that still runs and was never read is `failed`.
    pub fn record_memory(&mut self, id: &str, figure: &str, read: Option<u64>) {
        match read {
            Some(bytes) => self.record_once_in(id, figure, Unit::Bytes, bytes as f64),
            None => {
                let outcome = self.gone().unwrap_or(Outcome::Failed);
                self.record_once_failed_in(id, figure, Unit::Bytes, outcome);
            }
        }
    }

    /// Write one recorded sample to the progress file (REQ-3985).
    fn sample(
        &mut self,
        id: &str,
        figure: &str,
        unit: Unit,
        outcome: Outcome,
        value: Option<f64>,
        round: Option<usize>,
    ) {
        if let Some(progress) = &mut self.progress {
            progress.write(json!({
                "event": "sample",
                "id": id,
                "figure": figure,
                "unit": unit,
                "outcome": outcome.name(),
                "value": value,
                "round": round,
            }));
        }
    }

    /// What `read` makes of the samples the resource sampler has taken so
    /// far.
    pub(crate) fn with_samples<T>(&self, read: impl FnOnce(&[Sample]) -> T) -> T {
        match &self.sampler {
            Some(sampler) => sampler.with_samples(read),
            None => read(&[]),
        }
    }

    /// Close every open document and wait for resident memory to settle,
    /// recording it (REQ-3968).
    pub fn close_all_and_settle(&mut self) {
        for uri in self.client.open_documents() {
            let _ = self.client.close(&uri);
        }
        let closed = Instant::now();
        let deadline = closed + sampler::SETTLE_LIMIT;
        // With no sampler there is no reading to wait for.
        while self.sampler.is_some()
            && Instant::now() < deadline
            && self.client.ended().is_none()
            && self
                .with_samples(|s| sampler::stable_after(s, closed))
                .is_none()
        {
            std::thread::sleep(Duration::from_millis(500));
        }
        // What a server that crashed held isn't what it settled to.
        let settled = match self.client.ended() {
            None => self.with_samples(|s| sampler::settled_after(s, closed)),
            Some(_) => None,
        };
        self.record_memory("N3", "resident memory after every document closes", settled);
    }

    /// Shut the server down, timing `shutdown` to the process's exit (A6),
    /// and return what the session recorded. A server that ignores the
    /// request is ended with everything it started.
    pub fn finish(mut self) -> Vec<ScenarioResult> {
        let samples = self.sampler.take().map(Sampler::stop).unwrap_or_default();
        let peak = sampler::peak(&samples);
        self.record_memory("N1", "process-tree resident memory, peak", peak);
        match self.shut_down() {
            Ok(took) => self.record_once("A6", "shutdown to exit", took),
            Err(outcome) => self.record_once_failed("A6", "shutdown to exit", outcome),
        }
        if let Some(progress) = &mut self.progress {
            progress.write(json!({"event": "end"}));
        }
        self.results
    }

    /// The seconds from `shutdown` to the exit of a server that answered it.
    fn shut_down(&mut self) -> Result<f64, Outcome> {
        let limit = Duration::from_secs(10);
        let answer = self
            .client
            .request("shutdown", Value::Null, limit)
            .map_err(|e| failure(&e))?;
        if answer.result.is_err() {
            return Err(Outcome::Error);
        }
        self.client
            .notify("exit", Value::Null)
            .map_err(|e| failure(&e))?;
        let deadline = Instant::now() + limit;
        loop {
            if let Some(exited) = self.client.exited_at() {
                return Ok(seconds(exited, answer.sent));
            }
            if Instant::now() > deadline {
                return Err(Outcome::Timeout);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Recorded scenario results so far.
    pub fn results(&self) -> &[ScenarioResult] {
        &self.results
    }

    /// Whether scenario `id` has recorded anything in this session.
    pub(crate) fn has_result(&self, id: &str) -> bool {
        self.results().iter().any(|r| r.id == id)
    }

    /// The resident memory of the server's tree from a new window reading.
    pub(crate) fn resident_in_window(&self, since: Instant, at: Instant) -> Option<u64> {
        self.with_samples(|s| sampler::resident_in_window(s, since, at))
    }

    /// The resident memory of the server's tree from the first sample at or
    /// after `at`, waiting up to a second for the sampler to take it.
    pub(crate) fn resident_after(&self, at: Instant) -> Option<u64> {
        self.sampler.as_ref()?;
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if let Some(bytes) = self.with_samples(|s| sampler::resident_after(s, at)) {
                return Some(bytes);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The processor time the server's tree used between two instants.
    pub(crate) fn cpu_between(&self, from: Instant, to: Instant) -> Option<f64> {
        self.with_samples(|s| sampler::cpu_between(s, from, to))
    }
}

/// The one workspace folder of a session on `project`, as `initialize` and
/// `workspace/workspaceFolders` give it.
fn workspace_folders(project: &Path) -> Value {
    let name = project
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    json!([{"uri": file_uri(project), "name": name}])
}

/// The client capabilities `initialize` sends (REQ-3941), declaring the
/// dynamic registration of watched files only when
/// `watched_file_registration` is set: a client that takes the server's
/// watcher owes it the file events, so a session measuring discovery
/// without them declares none (REQ-3996).
pub fn client_capabilities(watched_file_registration: bool) -> Result<Value> {
    let mut capabilities: Value =
        serde_json::from_str(CLIENT_CAPABILITIES).context("client-capabilities.json")?;
    if let Some(watched) = capabilities.pointer_mut("/workspace/didChangeWatchedFiles") {
        watched["dynamicRegistration"] = json!(watched_file_registration);
    }
    Ok(capabilities)
}

/// The options of provider `capability`: those of the `initialize` answer's
/// `capabilities`, with the `registerOptions` of each registration of its
/// request among `messages` laid over them in order. A provider offered
/// without options, as `true` or by a registration with none, has an empty
/// object; one offered neither way has `Value::Null`.
pub fn provider_options(capabilities: &Value, messages: &[Message], capability: &str) -> Value {
    let mut options = match capabilities.get(capability) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Value::Null,
        Some(Value::Number(n)) if n.as_u64() == Some(0) => Value::Null,
        Some(Value::Object(advertised)) => Value::Object(advertised.clone()),
        Some(_) => json!({}),
    };
    for registration in registrations(messages, capability) {
        if !options.is_object() {
            options = json!({});
        }
        if let (Value::Object(into), Value::Object(from)) =
            (&mut options, &registration["registerOptions"])
        {
            into.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    options
}

/// Each registration among `messages` of the request `capability` stands for,
/// in the order the server sent them.
fn registrations<'m>(messages: &'m [Message], capability: &str) -> impl Iterator<Item = &'m Value> {
    let method = REGISTERED_AS
        .iter()
        .find(|(field, _)| *field == capability)
        .map(|(_, m)| *m);
    messages
        .iter()
        .filter(|m| m.value["method"] == "client/registerCapability")
        .filter_map(|m| m.value["params"]["registrations"].as_array())
        .flatten()
        .filter(move |r| {
            method.is_some_and(|method| r["method"].as_str().is_some_and(|x| x.starts_with(method)))
        })
}

pub(crate) use vlie_bench_harness::judge::seconds;
pub(crate) use vlie_bench_harness::lsp_client::file_uri;
