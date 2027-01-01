// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench lsp`: each request class's latency against its budget
//! (ADR-0442, REQ-1365, REQ-1478, REQ-9881, REQ-9882, REQ-9894).
//!
//! The benchmark drives `vlie lsp` over stdio as an editor does, so the
//! figures include the protocol conversion and the scheduling a user waits
//! for. For each project it opens one Java and one Kotlin file of up to
//! 5,000 lines, times the syntax requests from `initialized` (the cold
//! start), waits for the workspace to index, the file's diagnostics to
//! arrive and the background collection to finish, then sends every request
//! of each class at identifiers spread through the file. Each run reports
//! every method's p50 and p95; the report gives the minimum of the runs with
//! their spread. A method with a hard limit of its own, as hover has
//! (REQ-1365) beside the warm target (REQ-1478), gets a verdict against
//! each. Expected rename refusals are timed; unexpected errors are counted. The nightly gate
//! enforces the budgets and runs the shared soak schedule.
//!
//! A Java file also gets references requests on its private members and
//! locals, at positions taken from the facts javac derives for the project,
//! against the private-symbol budget (REQ-3900). One lookup that fails leaves
//! that file with no private-references figure.
//!
//! A second file of each language, the one nearest 1,000 lines, gets the
//! semantic-tokens requests, cold and warm (`tokens`).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};

use vlie_bench_harness::budgets::Budget;
use vlie_bench_harness::facts;
use vlie_bench_harness::facts::positions::Site;
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::install;
use vlie_bench_harness::lsp_client::{Client, Response, SERVER_CANCELLED, WaitError};
use vlie_bench_harness::record::{
    Bound, Conditions, Figure, ProbeLanguage, ProjectRecord, Record, Unit, benchmark_binary,
    release_binary, workspace_root,
};
use vlie_bench_harness::sampler::{Sampler, peak, resident_after};

/// Compiler-backed hooks supplied by `vlie-bench` so `vlie-bench-interactive`
/// stays free of Vlie compiler crate dependencies.
pub struct LspHooks {
    /// Default corpus probe names when no `--project` or `--dir` is given.
    pub default_probes: &'static [&'static str],
    /// Language classification of a known corpus project, if any.
    pub language_for: fn(&str) -> Option<ProbeLanguage>,
    /// Picks the 0-based line nearest the middle of a document for keystroke edits.
    pub keystroke_line: fn(&str, &str) -> usize,
    /// Selects Kotlin member-select completion sites inside executable bodies.
    pub kotlin_sites: fn(&Path, &str) -> Vec<Site>,
}

/// Release budget evaluation and soak editing schedule.
pub mod gate;
/// Human-readable latency and budget reports.
pub mod report;
/// Request sampling and per-method measurements.
pub mod sample;
/// Measured source selection and unavailable figures.
pub mod sources;
/// Semantic token request sampling.
pub mod tokens;

pub use gate::{SoakTarget, completion_site};
use sample::{FAILED_LOOKUPS, PRIVATE_REFERENCES, Sampled};
pub use sources::measured_file;
use sources::{Gaps, LARGEST_DOCUMENT_LINES, largest_up_to, source_files};
pub use vlie_bench_harness::lsp_client::file_uri;

/// The budget of a count of failures: none.
const NO_ERRORS: Bound = Bound::at_most(0.0);

/// How long one request may take before the session fails.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

/// The keystrokes timed in one run. From 20 samples on, a p95 is below the
/// slowest sample's rank, so one outlier doesn't decide it (REQ-3949).
pub const KEYSTROKES: usize = 25;

/// Largest document covered by the formatting goal (REQ-3902).
pub const SHORT_DOCUMENT_LINES: usize = 1000;

/// Arguments for `cargo xtask bench lsp`.
#[derive(Args)]
pub struct LspArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    pub project: Option<String>,
    /// The corpus directory, when it isn't this checkout's
    /// `tests/.cache/check-corpus`.
    #[arg(long)]
    pub corpus: Option<PathBuf>,
    /// Also measure the large workspace `bench workspace` assembled here.
    #[arg(long)]
    pub workspace: Option<PathBuf>,
    /// Measure these directories in place of the probe set, such as a
    /// local project outside the downloaded corpus.
    #[arg(long)]
    pub dir: Vec<PathBuf>,
    /// Runs of the whole session; the minimum is reported.
    #[arg(long, default_value_t = 3)]
    pub runs: usize,
    /// Positions each method is asked at in one run.
    #[arg(long, default_value_t = 20)]
    pub positions: usize,
    /// The unresolved-symbol errors javac may report before a project's
    /// facts, which choose the private-symbol positions, are refused.
    #[arg(long, default_value_t = 0)]
    pub max_unresolved: usize,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    pub label: Option<String>,
    /// Enforce release latency budgets and run the 5,000-edit soak.
    #[arg(long, requires = "project")]
    pub gate: bool,
    /// Enforce request correctness and the RSS soak without latency budgets.
    #[arg(long, requires = "gate")]
    pub checks_only: bool,
}

/// A request class and its budget at p95 (ADR-0442).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Class {
    /// Document syntax requests.
    Syntax,
    /// Document semantic requests.
    Semantics,
    /// Typing-sensitive requests.
    Typing,
    /// References to a private symbol in the same file.
    PrivateReferences,
    /// Whole document formatting.
    Formatting,
    /// Requests spanning the workspace.
    Workspace,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::Syntax => "syntax",
            Class::Semantics => "one document's semantics",
            Class::Typing => "typing",
            Class::PrivateReferences => "private references",
            Class::Formatting => "formatting",
            Class::Workspace => "workspace",
        }
    }

    /// The p95's budget; the workspace class streams and has none.
    pub fn budget(self) -> Option<Bound> {
        match self {
            Class::Syntax => Some(Budget::Syntax.bound()),
            Class::PrivateReferences => Some(Budget::PrivateReferences.bound()),
            Class::Formatting => Some(Budget::Formatting.bound()),
            Class::Semantics => Some(Budget::Semantics.bound()),
            Class::Typing => Some(Budget::Typing.bound()),
            Class::Workspace => None,
        }
    }
}

/// The cold start's budget: from `initialized` to the first syntax answer
/// (REQ-9894).
const COLD_START_BUDGET: Bound = Budget::ColdStart.bound();

/// One keystroke's budget: the reparse and, over the protocol, the syntax
/// answer that needs the new tree (ADR-0431).
pub const KEYSTROKE_BUDGET: Bound = Budget::Keystroke.bound();

/// A project to measure.
pub struct Target {
    /// Project label.
    pub name: String,
    /// Project directory.
    pub dir: PathBuf,
    /// Whether the command names it. A probe that isn't there is left out, and
    /// a project asked for by name fails the run.
    pub named: bool,
}

/// The projects `args` asks for, under `corpus` when it names no directory.
///
/// # Errors
///
/// Returns `Err` when a project the command names isn't there, before anything
/// is measured. The gate records it as a failure of the run instead.
pub fn targets(args: &LspArgs, corpus: &Path, default_probes: &[&str]) -> Result<Vec<Target>> {
    let target = |name: String, dir: PathBuf, named: bool| Target { name, dir, named };
    let mut targets: Vec<Target> = match &args.project {
        Some(name) => vec![target(name.clone(), corpus.join(name), true)],
        None if !args.dir.is_empty() => args
            .dir
            .iter()
            .map(|dir| {
                let name = dir.file_name().map_or_else(
                    || dir.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                target(name, dir.clone(), true)
            })
            .collect(),
        None => default_probes
            .iter()
            .map(|p| target((*p).to_string(), corpus.join(p), false))
            .collect(),
    };
    if let Some(workspace) = &args.workspace {
        targets.push(target(
            "large-workspace".to_string(),
            workspace.clone(),
            true,
        ));
    }
    if !args.gate
        && let Some(missing) = targets.iter().find(|t| t.named && !t.dir.is_dir())
    {
        bail!(
            "no project {} to measure: {} isn't a directory",
            missing.name,
            missing.dir.display()
        );
    }
    Ok(targets)
}

/// Runs the LSP latency benchmark and optional nightly release gate.
pub fn run(args: LspArgs, hooks: &LspHooks) -> Result<()> {
    ensure!(args.runs > 0, "--runs must be at least 1");
    ensure!(args.positions > 0, "--positions must be at least 1");
    if args.gate && args.runs != 1 {
        bail!("the gate requires --runs 1");
    }
    let root = workspace_root()?;
    let corpus = args
        .corpus
        .clone()
        .unwrap_or_else(|| root.join("tests/.cache/check-corpus"));
    let targets = targets(&args, &corpus, hooks.default_probes)?;
    let (binary, profile) = if args.gate {
        (release_binary(&root)?, "release")
    } else {
        benchmark_binary(&root)?
    };
    let conditions = Conditions::current(profile, None, false);
    let mut jdk = None;
    let mut projects = Vec::new();
    let mut gaps = Gaps::default();
    for Target { name, dir, named } in targets {
        let before = projects.len();
        if !dir.is_dir() {
            gaps.failures.push(format!("missing project {name}"));
            let _ = writeln!(
                std::io::stderr(),
                "skipping {name} — {} isn't there",
                dir.display()
            );
            continue;
        }
        if args.gate && !dir.join(".vlie/project.json").is_file() {
            gaps.failures
                .push(format!("missing prepared project model for {name}"));
            continue;
        }
        for language in ["java", "kt"] {
            let project = format!("{name} ({language})");
            // Read once: a large project's sources take longer to read than
            // to choose from.
            let sources = source_files(&dir, language);
            let Some(sources) = gaps.selected(&project, args.gate, sources)? else {
                continue;
            };
            let Some(file) = largest_up_to(&sources, LARGEST_DOCUMENT_LINES) else {
                continue;
            };
            let _ = writeln!(
                std::io::stderr(),
                "measuring {name} ({} runs, {})...",
                args.runs,
                file.strip_prefix(&dir).unwrap_or(file).display()
            );
            let sites = if language == "java" {
                java_sites(&mut jdk, &dir, file, &args).unwrap_or_else(|error| {
                    let _ = writeln!(
                        std::io::stderr(),
                        "  no private-references figure for {name}: {error:#}"
                    );
                    JavaSites::default()
                })
            } else {
                let _ = writeln!(
                    std::io::stderr(),
                    "  no private-references figure for Kotlin: javac derives no facts for it"
                );
                JavaSites::default()
            };
            let documents = Documents {
                measured: file,
                short: largest_up_to(&sources, SHORT_DOCUMENT_LINES),
                tokens: gaps.tokens_file(&project, &sources),
            };
            match documents.tokens {
                Some(file) => {
                    let _ = writeln!(
                        std::io::stderr(),
                        "  semantic tokens on {}",
                        file.strip_prefix(&dir).unwrap_or(file).display()
                    );
                }
                None => {
                    let _ = writeln!(
                        std::io::stderr(),
                        "  no semantic-tokens figure for {project}"
                    );
                }
            }
            let mut runs = Vec::new();
            for _ in 0..args.runs {
                match session(
                    &binary,
                    &dir,
                    &documents,
                    args.positions,
                    &sites,
                    args.gate,
                    args.checks_only,
                    hooks,
                ) {
                    Ok(run) => {
                        gaps.failures.extend(
                            run.failures
                                .iter()
                                .map(|error| format!("{project}: {error}")),
                        );
                        runs.push(run);
                    }
                    Err(error) if args.gate => {
                        gaps.failures.push(format!("{project}: {error:#}"));
                    }
                    Err(error) => return Err(error),
                }
            }
            projects.push(ProjectRecord {
                language: (hooks.language_for)(&name),
                invalid_reason: None,
                name: project,
                figures: figures(&runs, language, args.gate),
            });
        }
        if projects.len() == before {
            if named && !args.gate {
                bail!(
                    "no Java or Kotlin file of up to {LARGEST_DOCUMENT_LINES} lines \
                     in {name} at {}",
                    dir.display()
                );
            }
            gaps.failures.push(format!("no source file in {name}"));
        }
    }
    if projects.is_empty() && !args.gate {
        bail!("no project to measure under {}", corpus.display());
    }
    let mut record = Record {
        kind: if args.gate { "lsp-gate" } else { "lsp" }.to_string(),
        label: args.label.unwrap_or_else(|| "lsp".to_string()),
        gated: args.gate,
        conditions,
        projects,
    };
    let verdict = if args.gate {
        Some(gate::evaluate_mode(
            &record,
            &gaps.failures,
            &gaps.without_tokens,
            args.checks_only,
        ))
    } else {
        None
    };
    if args.checks_only {
        record.retain_checks();
        record.print_checks();
    } else {
        report::print(&record);
    }
    let path = record.save(&root)?;
    let _ = writeln!(std::io::stdout());
    let _ = writeln!(std::io::stdout(), "saved {}", path.display());
    if let Some((passed, summary)) = verdict {
        gate::check(passed, &summary)?;
    }
    Ok(())
}

/// The positions in `file` of uses of its private members and locals, from
/// the facts javac derives for the project at `dir`. `jdk` keeps the pinned
/// JDK once it's installed.
#[derive(Default)]
struct JavaSites {
    private: Vec<Pos>,
    members: Vec<Site>,
}

fn java_sites(
    jdk: &mut Option<PathBuf>,
    dir: &Path,
    file: &Path,
    args: &LspArgs,
) -> Result<JavaSites> {
    let jdk = match jdk {
        Some(jdk) => jdk,
        None => jdk.insert(install::ensure_jdk()?),
    };
    let facts = facts::derive(dir, jdk, args.max_unresolved)?;
    let positions = facts.private_symbol_positions(file, args.positions);
    if positions.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "  the measured file uses no private member or local"
        );
    }
    Ok(JavaSites {
        private: positions,
        members: if args.gate {
            facts.soak_member_sites(20)
        } else {
            Vec::new()
        },
    })
}

/// One run's latencies: each method's samples and the cold start's.
pub struct Run {
    /// Per-method samples and error counts.
    pub sampled: Sampled,
    /// Seconds to the first syntax answer.
    pub cold_start: f64,
    /// Seconds to the warm document answer.
    pub warm_up: f64,
    /// From `initialized` to the index: the first run indexes cold and
    /// writes the store, and each later run reads the store the first run
    /// wrote, so it's a warm start.
    pub index: f64,
    /// One keystroke's edit and the syntax answer that needs the new tree.
    pub keystrokes: Vec<f64>,
    /// The semantic-tokens requests, none when no file has the size.
    pub tokens: tokens::Samples,
    /// Completed editing-soak window figures.
    pub soak: Vec<Figure>,
    /// Session failures.
    pub failures: Vec<String>,
}

/// The files of one language a session opens.
struct Documents<'a> {
    /// The file every request but the ones below is measured on.
    measured: &'a Path,
    /// The file formatting is measured on, when the measured one is longer
    /// than [`SHORT_DOCUMENT_LINES`].
    short: Option<&'a Path>,
    /// The file semantic tokens are measured on.
    tokens: Option<&'a Path>,
}

/// One whole session on the `documents` of the project at `dir`, asking for
/// references to a private symbol at each of the private `sites`.
fn session(
    binary: &Path,
    dir: &Path,
    documents: &Documents<'_>,
    positions: usize,
    sites: &JavaSites,
    gate: bool,
    checks_only: bool,
    hooks: &LspHooks,
) -> Result<Run> {
    let file = documents.measured;
    let text = std::fs::read_to_string(file)?;
    let uri = file_uri(file);
    let mut command = Command::new(binary);
    command
        .arg("lsp")
        .env("VLIE_NO_RELEASE_CHECK", "1")
        .env("VLIE_NO_DAEMON", "1");
    if !checks_only {
        command.env("VLIE_LOG", tokens::LOG_FILTER);
    }
    let mut client = Client::spawn(command, None, Box::new(reply_to))?;
    let sampler = if gate {
        Some(Sampler::start(
            client
                .pid()
                .ok_or_else(|| anyhow::anyhow!("missing server PID"))?,
        ))
    } else {
        None
    };
    let initialized = client.request(
        "initialize",
        json!({
            "processId": null,
            "rootUri": file_uri(dir),
            "trace": "messages",
            "capabilities": {
                "textDocument": {
                    "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "source", "refactor"]}}},
                    "codeLens": {"resolveSupport": {"properties": ["command"]}},
                    "diagnostic": {},
                    "semanticTokens": {
                        "requests": {"full": {"delta": true}, "range": true}, "tokenTypes": [],
                        "tokenModifiers": [], "formats": ["relative"]
                    }
                },
                "window": {"workDoneProgress": true}
            }
        }),
        REQUEST_TIMEOUT,
    )?;
    if let Err(error) = initialized.result {
        bail!("the server refused initialize: {error}");
    }
    let started = client.notify("initialized", json!({}))?;
    let language = if file.extension().is_some_and(|e| e == "kt") {
        "kotlin"
    } else {
        "java"
    };
    client.open(&uri, language, &text)?;
    // The cold start: the first byte of an answer the document's own tree
    // gives before any indexing (`Lexical`), timed from `initialized`.
    let folding = client.request(
        "textDocument/foldingRange",
        json!({"textDocument": {"uri": uri}}),
        REQUEST_TIMEOUT,
    )?;
    if gate && folding.result.is_err() {
        bail!("cold syntax request failed");
    }
    let cold_start = sample_seconds(folding.first, started, checks_only);
    let indexed = client.wait_notification(Duration::from_secs(1800), indexed_event)?;
    let index = sample_seconds(indexed.first, started, checks_only);
    // Keep already received notifications: small workspaces may finish
    // collection before the diagnostic request returns.
    // Full semantic availability: the document's own diagnostics.
    let diagnostics = readiness(&mut client, &uri, REQUEST_TIMEOUT)
        .context("readiness diagnostic request failed")?;
    // The steady state: the background collection that indexing starts is
    // done, so a request doesn't wait on the queries it computes.
    let collecting = (!checks_only).then(Instant::now);
    let collected = loop {
        let event = client.wait_notification(Duration::from_secs(1800), |m| {
            m["method"] == "$/logTrace" && m["params"]["message"] == "usage collection finished"
        })?;
        if event.first >= indexed.first {
            break event;
        }
    };
    let warm_up = collecting.map_or(0.0, |at| seconds(collected.first, at));
    let short_file = if text.lines().count() <= SHORT_DOCUMENT_LINES {
        None
    } else {
        documents.short
    };
    let short_uri = short_file.map(file_uri);
    if let Some((file, secondary_uri)) = short_file.zip(short_uri.as_ref()) {
        client.open(secondary_uri, language, &std::fs::read_to_string(file)?)?;
        readiness(&mut client, secondary_uri, REQUEST_TIMEOUT)
            .context("short benchmark document did not become ready")?;
    }
    let short_target = if text.lines().count() <= SHORT_DOCUMENT_LINES {
        Some(uri.as_str())
    } else {
        short_uri.as_deref()
    };
    let sampled = sample::sample_mode(
        &mut client,
        &uri,
        &text,
        positions,
        &sites.private,
        short_target,
        checks_only,
    )?;
    let keystrokes = keystrokes_mode(&mut client, &uri, &text, hooks.keystroke_line, checks_only)?;
    if let Some(secondary_uri) = short_uri {
        client.close(&secondary_uri)?;
    }
    let tokens = match documents.tokens {
        Some(file) => tokens::sample_mode(&mut client, file, &uri, positions, checks_only)?,
        None => Vec::new(),
    };
    let mut failures = Vec::new();
    let soak = if let Some(sampler) = sampler {
        let mut figures = Vec::new();
        let candidates = if language == "java" {
            sites.members.clone()
        } else {
            (hooks.kotlin_sites)(file, &text)
        };
        let result = gate::soak(
            &mut client,
            &uri,
            &candidates,
            &sampler,
            &mut figures,
            checks_only,
        );
        if let Err(error) = result {
            failures.push(format!("soak: {error:#}"));
        }
        let reads = sampler.stop();
        for (name, at) in [
            ("initialize", initialized.first),
            ("first syntax", folding.first),
            ("indexed", indexed.first),
            ("diagnostics", diagnostics.first),
            ("settled", collected.first),
        ] {
            if let Some(value) = resident_after(&reads, at) {
                figures.push(Figure::new(
                    format!("RSS at {name}"),
                    Unit::Bytes,
                    vec![value as f64],
                ));
            } else {
                failures.push(format!("missing RSS at {name}"));
            }
        }
        if let Some(peak) = peak(&reads) {
            figures.push(Figure::new("peak RSS", Unit::Bytes, vec![peak as f64]));
        } else {
            failures.push("missing peak RSS".into());
        }
        if let Err(error) = client.finish_checked(REQUEST_TIMEOUT) {
            failures.push(format!("shutdown: {error:#}"));
        }
        figures
    } else {
        client.finish();
        Vec::new()
    };
    Ok(Run {
        sampled,
        cold_start,
        warm_up,
        index,
        keystrokes,
        tokens,
        soak,
        failures,
    })
}

/// Wait for the document's diagnostic answer before taking measurements.
pub fn readiness(client: &mut Client, uri: &str, timeout: Duration) -> Result<Response> {
    readiness_with_clock(client, uri, timeout, Instant::now)
}

/// Wait for a diagnostic response against a supplied monotonic clock. A
/// cancellation can be retried only within the original request deadline.
pub fn readiness_with_clock(
    client: &mut Client,
    uri: &str,
    timeout: Duration,
    mut now: impl FnMut() -> Instant,
) -> Result<Response> {
    let deadline = now() + timeout;
    let mut last_cancellation = None;
    loop {
        let response = match client.request(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
            deadline.saturating_duration_since(now()),
        ) {
            Ok(response) => response,
            Err(error) if error.downcast_ref::<WaitError>() == Some(&WaitError::Timeout) => {
                if let Some(cancelled) = last_cancellation {
                    return Err(error.context(format!("last readiness cancellation: {cancelled}")));
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        match &response.result {
            Ok(_) => return Ok(response),
            Err(error) if error["code"].as_i64() == Some(SERVER_CANCELLED) && now() < deadline => {
                last_cancellation = Some(error.clone());
            }
            Err(error) => bail!("{error}"),
        }
    }
}

/// [`KEYSTROKES`] keystrokes inside the method or function body nearest the
/// middle of the file, each a space typed at a line's start and then deleted,
/// every one timed from `didChange` to the folding ranges, which need the
/// reparsed tree (REQ-9883). Warms the document's syntax tree once before
/// timing so keystroke 0 measures incremental reparsing rather than an
/// LRU-evicted full parse.
pub fn keystrokes_with(
    client: &mut Client,
    uri: &str,
    text: &str,
    keystroke_line: fn(&str, &str) -> usize,
) -> Result<Vec<f64>> {
    keystrokes_mode(client, uri, text, keystroke_line, false)
}

fn keystrokes_mode(
    client: &mut Client,
    uri: &str,
    text: &str,
    keystroke_line: fn(&str, &str) -> usize,
    checks_only: bool,
) -> Result<Vec<f64>> {
    let warm = client.request(
        "textDocument/foldingRange",
        json!({"textDocument": {"uri": uri}}),
        REQUEST_TIMEOUT,
    )?;
    if warm.result.is_err() {
        bail!("keystroke warmup syntax request failed");
    }
    let line = keystroke_line(uri, text);
    let mut times = Vec::new();
    // Every space typed is deleted again, the last one untimed when the count
    // is odd, because the later requests' positions are the original text's.
    for keystroke in 0..KEYSTROKES.next_multiple_of(2) {
        let at = json!({"line": line, "character": 0});
        let change = if keystroke % 2 == 0 {
            json!({"range": {"start": at, "end": at}, "text": " "})
        } else {
            json!({"range": {"start": at, "end": {"line": line, "character": 1}}, "text": ""})
        };
        let typed = client.change(uri, json!([change]))?;
        let folding = client.request(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": uri}}),
            REQUEST_TIMEOUT,
        )?;
        if folding.result.is_err() {
            bail!("keystroke syntax request failed");
        }
        if keystroke < KEYSTROKES {
            times.push(sample_seconds(folding.first, typed, checks_only));
        }
    }
    Ok(times)
}

/// A successful sample is a presence marker during correctness-only runs.
fn sample_seconds(end: Instant, start: Instant, checks_only: bool) -> f64 {
    if checks_only {
        0.0
    } else {
        seconds(end, start)
    }
}

/// The seconds from `start` to `end`, zero when `end` came first.
fn seconds(end: Instant, start: Instant) -> f64 {
    end.saturating_duration_since(start).as_secs_f64()
}

/// Each run's p50 and p95 per method, and the cold start, as figures of a
/// `language` file. A budgeted figure is there even when no run measured it,
/// so a reader of the record sees that it's missing. Only the semantic-tokens
/// rows are left out then, because a project may have no file to ask for them.
/// The soak has its figures in the record of a `gate` alone, which runs it.
pub fn figures(runs: &[Run], language: &str, gate: bool) -> Vec<Figure> {
    let mut figures = vec![
        Figure::new(
            "cold start: syntax answer",
            Unit::Seconds,
            runs.iter().map(|r| r.cold_start).collect(),
        )
        .with_budget(COLD_START_BUDGET),
    ];
    figures.push(Figure::new(
        "index: time to indexed",
        Unit::Seconds,
        runs.iter().map(|r| r.index).collect(),
    ));
    figures.push(
        Figure::new(
            "keystroke: p95 reparse and syntax answer",
            Unit::Seconds,
            runs.iter()
                .map(|r| percentile(&r.keystrokes, 0.95))
                .collect(),
        )
        .with_budget(KEYSTROKE_BUDGET),
    );
    figures.push(Figure::new(
        "warm-up: background collection",
        Unit::Seconds,
        runs.iter().map(|r| r.warm_up).collect(),
    ));
    let failed: usize = runs.iter().map(|r| r.sampled.failed_lookups).sum();
    if runs
        .iter()
        .any(|r| r.sampled.samples.contains_key(PRIVATE_REFERENCES))
    {
        figures.push(
            Figure::new(FAILED_LOOKUPS, Unit::Count, vec![failed as f64]).with_budget(NO_ERRORS),
        );
    }
    for &(method, class, _) in sample::METHODS {
        // A failed lookup's latency measures no answer, so the file gets no
        // private-references figure at all. javac derives no private symbols
        // for a Kotlin file, so none is asked for there.
        if class == Class::PrivateReferences && (failed > 0 || language == "kt") {
            continue;
        }
        let budget = report::budget(method, class);
        for (label, quantile, budget) in [("p50", 0.50, None), ("p95", 0.95, budget)] {
            let per_run: Vec<f64> = runs
                .iter()
                .filter_map(|r| r.sampled.samples.get(method))
                .map(|samples| percentile(samples, quantile))
                .collect();
            figures.push(
                Figure::new(format!("{label} {method}"), Unit::Seconds, per_run)
                    .with_budget(budget),
            );
        }
    }
    for &(row, budget) in tokens::ROWS {
        for (label, quantile, budget) in [("p50", 0.50, None), ("p95", 0.95, budget)] {
            let per_run: Vec<f64> = runs
                .iter()
                .filter_map(|r| {
                    let samples: Vec<f64> = r
                        .tokens
                        .iter()
                        .filter_map(|&(name, took)| (name == row).then_some(took))
                        .collect();
                    (!samples.is_empty()).then(|| percentile(&samples, quantile))
                })
                .collect();
            if !per_run.is_empty() {
                figures.push(
                    Figure::new(format!("{label} {row}"), Unit::Seconds, per_run)
                        .with_budget(budget),
                );
            }
        }
    }
    for &(method, class, _) in sample::METHODS {
        let errors = runs
            .iter()
            .map(|r| r.sampled.errors.get(method).copied().unwrap_or(0) as f64)
            .collect();
        figures.push(
            Figure::new(report::errors_figure(method), Unit::Count, errors)
                .with_budget(class.budget().map(|_| NO_ERRORS)),
        );
    }
    for run in runs {
        // The growth of a session is taken before its windows join the others'.
        for figure in run.soak.iter().chain(&gate::growth(&run.soak)) {
            if let Some(existing) = figures.iter_mut().find(|f| f.name == figure.name) {
                existing.samples.extend(&figure.samples);
            } else {
                figures.push(figure.clone());
            }
        }
    }
    if gate {
        gate::complete_soak(&mut figures);
    }
    figures
}

/// The sample at rank `ceil(n * quantile)`, by the nearest-rank method.
pub fn percentile(samples: &[f64], quantile: f64) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    if sorted.is_empty() {
        return f64::NAN;
    }
    let index = ((sorted.len() as f64 * quantile).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[index]
}

/// Whether a notification is the server's report that the workspace is indexed.
pub fn indexed_event(event: &Value) -> bool {
    event["method"] == "$/logTrace"
        && event["params"]["message"]
            .as_str()
            .is_some_and(|text| text.starts_with("indexed "))
}

/// The result an editor with no settings gives the server's request: one
/// null per item `workspace/configuration` asks for, and null to every other
/// request.
pub fn reply_to(request: &Value) -> Value {
    match request["method"].as_str() {
        Some("workspace/configuration") => {
            let items = request["params"]["items"].as_array().map_or(0, Vec::len);
            Value::Array(vec![Value::Null; items])
        }
        _ => Value::Null,
    }
}
