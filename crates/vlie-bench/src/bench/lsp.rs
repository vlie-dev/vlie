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
//! semantic-tokens requests, cold and warm ([`tokens`]).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Args;
use serde_json::{Value, json};

use super::budgets::Budget;
use super::probe;
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use crate::facts;
use crate::facts::positions::Site;
use crate::facts::schema::Pos;
use crate::install;
use crate::lsp_client::{Client, Response, WaitError};

mod gate;
mod report;
mod sample;
mod tokens;

use sample::{FAILED_LOOKUPS, PRIVATE_REFERENCES, Sampled};

/// How long one request may take before the session fails.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

/// Largest document covered by the formatting goal (REQ-3902).
const SHORT_DOCUMENT_LINES: usize = 1000;

#[derive(Args)]
pub(crate) struct LspArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    project: Option<String>,
    /// The corpus directory, when it isn't this checkout's
    /// `tests/.cache/check-corpus`.
    #[arg(long)]
    corpus: Option<PathBuf>,
    /// Also measure the large workspace `bench workspace` assembled here.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// Measure these directories in place of the probe set, such as a
    /// Kotlin project, which the probe set lacks.
    #[arg(long)]
    dir: Vec<PathBuf>,
    /// Runs of the whole session; the minimum is reported.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Positions each method is asked at in one run.
    #[arg(long, default_value_t = 20)]
    positions: usize,
    /// The unresolved-symbol errors javac may report before a project's
    /// facts, which choose the private-symbol positions, are refused.
    #[arg(long, default_value_t = 0)]
    max_unresolved: usize,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
    /// Enforce release latency budgets and run the 5,000-edit soak.
    #[arg(long, requires = "project")]
    gate: bool,
}

/// A request class and its budget at p95 (ADR-0442).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Class {
    Syntax,
    Semantics,
    Typing,
    PrivateReferences,
    Formatting,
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

    /// The budget in seconds; the workspace class streams and has none.
    fn budget(self) -> Option<f64> {
        match self {
            Class::Syntax => Some(Budget::Syntax.seconds()),
            Class::PrivateReferences => Some(Budget::PrivateReferences.seconds()),
            Class::Formatting => Some(Budget::Formatting.seconds()),
            Class::Semantics => Some(Budget::Semantics.seconds()),
            Class::Typing => Some(Budget::Typing.seconds()),
            Class::Workspace => None,
        }
    }

    /// Whether `p95` seconds misses the budget. REQ-3900 asks for under
    /// 20 ms, and the other classes' budgets include their bound.
    fn over(self, p95: f64) -> bool {
        self.budget().is_some_and(|budget| match self {
            Class::PrivateReferences | Class::Formatting => p95 >= budget,
            _ => p95 > budget,
        })
    }
}

/// The cold start's budget in seconds: from `initialized` to the first
/// syntax answer (REQ-9894).
const COLD_START_BUDGET: f64 = Budget::ColdStart.seconds();

/// One keystroke's budget in seconds: the reparse and, over the protocol,
/// the syntax answer that needs the new tree (ADR-0431).
pub(crate) const KEYSTROKE_BUDGET: f64 = Budget::Keystroke.seconds();

pub(crate) fn run(args: LspArgs) -> Result<()> {
    if args.gate && (args.runs != 1 || args.positions == 0) {
        bail!("the gate requires --runs 1 and positive --positions");
    }
    let root = probe::workspace_root()?;
    let (binary, profile) = if args.gate {
        (root.join("target/release/vlie").canonicalize()?, "release")
    } else {
        probe::benchmark_binary(&root)?
    };
    let corpus = args
        .corpus
        .clone()
        .unwrap_or_else(|| root.join("tests/.cache/check-corpus"));
    let mut targets: Vec<(String, PathBuf)> = match &args.project {
        Some(name) => vec![(name.clone(), corpus.join(name))],
        None if !args.dir.is_empty() => args
            .dir
            .iter()
            .map(|dir| {
                let name = dir.file_name().map_or_else(
                    || dir.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                (name, dir.clone())
            })
            .collect(),
        None => probe::PROBES
            .iter()
            .map(|p| (p.name.to_string(), corpus.join(p.name)))
            .collect(),
    };
    if let Some(workspace) = &args.workspace {
        targets.push(("large-workspace".to_string(), workspace.clone()));
    }
    let mut conditions = Conditions::current(profile, None, false);
    if args.gate
        && let Ok(class) = std::env::var("VLIE_BENCH_RUNNER_CLASS")
    {
        conditions.machine = format!("{class}: {}", conditions.machine);
    }
    let mut jdk = None;
    let mut projects = Vec::new();
    let mut failures = Vec::new();
    let mut without_tokens = Vec::new();
    for (name, dir) in targets {
        let before = projects.len();
        if !dir.is_dir() {
            failures.push(format!("missing project {name}"));
            eprintln!("skipping {name} — {} isn't there", dir.display());
            continue;
        }
        if args.gate && !dir.join(".vlie/project.json").is_file() {
            failures.push(format!("missing prepared project model for {name}"));
            continue;
        }
        for language in ["java", "kt"] {
            let Some(file) = measured_file(&dir, language) else {
                continue;
            };
            eprintln!(
                "measuring {name} ({} runs, {})...",
                args.runs,
                file.strip_prefix(&dir).unwrap_or(&file).display()
            );
            let sites = if language == "java" {
                java_sites(&mut jdk, &dir, &file, &args).unwrap_or_else(|error| {
                    eprintln!("  no private-references figure for {name}: {error:#}");
                    JavaSites::default()
                })
            } else {
                eprintln!(
                    "  no private-references figure for Kotlin: javac derives no facts for it"
                );
                JavaSites::default()
            };
            let tokens_file = tokens::tokens_file(&dir, language);
            if tokens_file.is_none() {
                without_tokens.push(format!("{name} ({language})"));
            }
            match &tokens_file {
                Some(file) => eprintln!(
                    "  semantic tokens on {}",
                    file.strip_prefix(&dir).unwrap_or(file).display()
                ),
                None => eprintln!(
                    "  no semantic-tokens figure for {name}: no {language} file has about 1,000 lines"
                ),
            }
            let mut runs = Vec::new();
            for _ in 0..args.runs {
                match session(
                    &binary,
                    &dir,
                    &file,
                    tokens_file.as_deref(),
                    args.positions,
                    &sites,
                    args.gate,
                ) {
                    Ok(run) => {
                        failures.extend(
                            run.failures
                                .iter()
                                .map(|error| format!("{name} ({language}): {error}")),
                        );
                        runs.push(run);
                    }
                    Err(error) if args.gate => {
                        failures.push(format!("{name} ({language}): {error:#}"));
                    }
                    Err(error) => return Err(error),
                }
            }
            projects.push(ProjectRecord {
                name: format!("{name} ({language})"),
                figures: figures(&runs),
            });
        }
        if projects.len() == before {
            failures.push(format!("no source file in {name}"));
        }
    }
    if projects.is_empty() && !args.gate {
        bail!("no project to measure under {}", corpus.display());
    }
    let record = Record {
        kind: if args.gate { "lsp-gate" } else { "lsp" }.to_string(),
        label: args.label.unwrap_or_else(|| "lsp".to_string()),
        conditions,
        projects,
    };
    report::print(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    if args.gate {
        gate::check(&record, &failures, &without_tokens)?;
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
        eprintln!("  the measured file uses no private member or local");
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

/// The largest source file of `language` under `dir` with at most 5,000
/// lines, ties broken by path, so two runs measure the same file.
pub(crate) fn measured_file(dir: &Path, language: &str) -> Option<PathBuf> {
    measured_file_up_to(dir, language, 5000)
}

fn measured_file_up_to(dir: &Path, language: &str, max_lines: usize) -> Option<PathBuf> {
    source_files(dir, language)
        .into_iter()
        .filter(|(lines, _)| *lines <= max_lines)
        .max()
        .map(|(_, path)| path)
}

/// Each source file of `language` under `dir`, outside its `build`
/// directories, with its line count.
fn source_files(dir: &Path, language: &str) -> Vec<(usize, PathBuf)> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| entry.path().extension().is_some_and(|e| e == language))
        .filter(|entry| {
            let inside = entry.path().strip_prefix(dir).unwrap_or(entry.path());
            !inside.components().any(|c| c.as_os_str() == "build")
        })
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path()).ok()?;
            Some((text.lines().count(), entry.into_path()))
        })
        .collect()
}

/// One run's latencies: each method's samples and the cold start's.
struct Run {
    sampled: Sampled,
    cold_start: f64,
    warm_up: f64,
    /// From `initialized` to the index: the first run indexes cold and
    /// writes the store, and each later run reads the store the first run
    /// wrote, so it's a warm start.
    index: f64,
    /// One keystroke's edit and the syntax answer that needs the new tree.
    keystrokes: Vec<f64>,
    /// The semantic-tokens requests, none when no file has the size.
    tokens: tokens::Samples,
    soak: Vec<Figure>,
    failures: Vec<String>,
}

/// One whole session on `file` of the project at `dir`, asking for references
/// to a private symbol at each of `private`.
fn session(
    binary: &Path,
    dir: &Path,
    file: &Path,
    tokens_file: Option<&Path>,
    positions: usize,
    sites: &JavaSites,
    gate: bool,
) -> Result<Run> {
    let text = std::fs::read_to_string(file)?;
    let uri = file_uri(file);
    let mut command = Command::new(binary);
    command.arg("lsp").env("VLIE_NO_DAEMON", "1");
    command.env("VLIE_LOG", tokens::LOG_FILTER);
    let mut client = Client::spawn(command, None, Box::new(reply_to))?;
    let sampler = if gate {
        Some(super::servers::sampler::Sampler::start(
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
    let cold_start = seconds(folding.first, started);
    let indexed = client.wait_notification(Duration::from_secs(1800), |m| {
        m["method"] == "$/logTrace"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|s| s.starts_with("indexed"))
    })?;
    let index = seconds(indexed.first, started);
    // Keep already received notifications: small workspaces may finish
    // collection before the diagnostic request returns.
    // Full semantic availability: the document's own diagnostics.
    let diagnostics = readiness(&mut client, &uri, REQUEST_TIMEOUT)
        .context("readiness diagnostic request failed")?;
    // The steady state: the background collection that indexing starts is
    // done, so a request doesn't wait on the queries it computes.
    let collecting = Instant::now();
    let collected = loop {
        let event = client.wait_notification(Duration::from_secs(1800), |m| {
            m["method"] == "$/logTrace" && m["params"]["message"] == "usage collection finished"
        })?;
        if event.first >= indexed.first {
            break event;
        }
    };
    let warm_up = seconds(collected.first, collecting);
    let short_file = if text.lines().count() <= SHORT_DOCUMENT_LINES {
        None
    } else {
        measured_file_up_to(
            dir,
            if language == "kotlin" { "kt" } else { "java" },
            SHORT_DOCUMENT_LINES,
        )
    };
    let short_uri = short_file.as_ref().map(|file| file_uri(file));
    if let Some((file, secondary_uri)) = short_file.as_ref().zip(short_uri.as_ref()) {
        client.open(secondary_uri, language, &std::fs::read_to_string(file)?)?;
        readiness(&mut client, secondary_uri, REQUEST_TIMEOUT)
            .context("short benchmark document did not become ready")?;
    }
    let short_target = if text.lines().count() <= SHORT_DOCUMENT_LINES {
        Some(uri.as_str())
    } else {
        short_uri.as_deref()
    };
    let sampled = sample::sample(
        &mut client,
        &uri,
        &text,
        positions,
        &sites.private,
        short_target,
    )?;
    if let Some(secondary_uri) = short_uri {
        client.close(&secondary_uri)?;
    }
    let keystrokes = keystrokes(&mut client, &uri, &text)?;
    let tokens = match tokens_file {
        Some(file) => tokens::sample(&mut client, file, &uri, positions)?,
        None => Vec::new(),
    };
    let mut failures = Vec::new();
    let soak = if let Some(sampler) = sampler {
        let mut figures = Vec::new();
        let candidates = if language == "java" {
            sites.members.clone()
        } else {
            gate::kotlin_sites(file, &text)
        };
        let result = gate::soak(&mut client, &uri, &candidates, &sampler, &mut figures);
        if let Err(error) = result {
            failures.push(format!("soak: {error:#}"));
        }
        let reads = sampler.stop();
        use super::servers::sampler::{peak, resident_after};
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
fn readiness(client: &mut Client, uri: &str, timeout: Duration) -> Result<Response> {
    let deadline = Instant::now() + timeout;
    let mut last_cancellation = None;
    loop {
        let response = match client.request(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
            deadline.saturating_duration_since(Instant::now()),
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
            Err(error)
                if error["code"].as_i64()
                    == Some(i64::from(vlie_lsp::cancellation::SERVER_CANCELLED.0))
                    && Instant::now() < deadline =>
            {
                last_cancellation = Some(error.clone());
            }
            Err(error) => bail!("{error}"),
        }
    }
}

/// Ten keystrokes in the middle of the file, each a space typed at a
/// line's start and then deleted, every one timed from `didChange` to the
/// folding ranges, which need the reparsed tree (ADR-0431, REQ-9883).
fn keystrokes(client: &mut Client, uri: &str, text: &str) -> Result<Vec<f64>> {
    let line = text.lines().count() / 2;
    let mut times = Vec::new();
    for keystroke in 0..10 {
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
        times.push(seconds(folding.first, typed));
    }
    Ok(times)
}

/// The seconds from `start` to `end`, zero when `end` came first.
fn seconds(end: Instant, start: Instant) -> f64 {
    end.saturating_duration_since(start).as_secs_f64()
}

/// Each run's p50 and p95 per method, and the cold start, as figures.
fn figures(runs: &[Run]) -> Vec<Figure> {
    let mut figures = vec![Figure::new(
        "cold start: syntax answer",
        Unit::Seconds,
        runs.iter().map(|r| r.cold_start).collect(),
    )];
    figures.push(Figure::new(
        "index: time to indexed",
        Unit::Seconds,
        runs.iter().map(|r| r.index).collect(),
    ));
    figures.push(Figure::new(
        "keystroke: p95 reparse and syntax answer",
        Unit::Seconds,
        runs.iter()
            .map(|r| percentile(&r.keystrokes, 0.95))
            .collect(),
    ));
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
        figures.push(Figure::new(
            FAILED_LOOKUPS,
            Unit::Count,
            vec![failed as f64],
        ));
    }
    for &(method, class, _) in sample::METHODS {
        // A failed lookup's latency measures no answer, so the file gets no
        // private-references figure at all.
        if class == Class::PrivateReferences && failed > 0 {
            continue;
        }
        for (label, quantile) in [("p50", 0.50), ("p95", 0.95)] {
            let per_run: Vec<f64> = runs
                .iter()
                .filter_map(|r| r.sampled.samples.get(method))
                .map(|samples| percentile(samples, quantile))
                .collect();
            figures.push(Figure::new(
                format!("{label} {method}"),
                Unit::Seconds,
                per_run,
            ));
        }
    }
    for &(row, _) in tokens::ROWS {
        for (label, quantile) in [("p50", 0.50), ("p95", 0.95)] {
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
                figures.push(Figure::new(
                    format!("{label} {row}"),
                    Unit::Seconds,
                    per_run,
                ));
            }
        }
    }
    for &(method, _, _) in sample::METHODS {
        figures.push(Figure::new(
            report::errors_figure(method),
            Unit::Count,
            runs.iter()
                .map(|r| r.sampled.errors.get(method).copied().unwrap_or(0) as f64)
                .collect(),
        ));
    }
    for run in runs {
        for figure in &run.soak {
            if let Some(existing) = figures.iter_mut().find(|f| f.name == figure.name) {
                existing.samples.extend(&figure.samples);
            } else {
                figures.push(figure.clone());
            }
        }
    }
    figures
}

pub(crate) fn percentile(samples: &[f64], quantile: f64) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    if sorted.is_empty() {
        return f64::NAN;
    }
    let index = ((sorted.len() as f64 * quantile).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[index]
}

/// The `file:` URI of `path` canonicalized, as the server spells one, so a
/// relative `--dir`, one with a space or a Windows path names the directory
/// the server indexes. Canonicalizing on Windows adds the `\\?\` prefix,
/// which no `file:` URI carries, so it's dropped.
pub(super) fn file_uri(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    vlie_lsp::uri::from_path(Path::new(text)).0
}

/// The result an editor with no settings gives the server's request: one
/// null per item `workspace/configuration` asks for, and null to every other
/// request.
pub(super) fn reply_to(request: &Value) -> Value {
    match request["method"].as_str() {
        Some("workspace/configuration") => {
            let items = request["params"]["items"].as_array().map_or(0, Vec::len);
            Value::Array(vec![Value::Null; items])
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests;
