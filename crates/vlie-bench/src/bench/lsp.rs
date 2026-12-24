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
//! each. The numbers are reported, never gated, until they are
//! stable (ADR-0303).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use clap::Args;
use serde_json::{Value, json};

use super::probe;
use super::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit};
use crate::lsp_client::Client;

/// How long one request may take before the session fails.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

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
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

/// A request class and its budget at p95 (ADR-0442).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Class {
    Syntax,
    Semantics,
    Typing,
    Workspace,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::Syntax => "syntax",
            Class::Semantics => "one document's semantics",
            Class::Typing => "typing",
            Class::Workspace => "workspace",
        }
    }

    /// The budget in seconds; the workspace class streams and has none.
    fn budget(self) -> Option<f64> {
        match self {
            Class::Syntax => Some(0.020),
            Class::Semantics | Class::Typing => Some(0.050),
            Class::Workspace => None,
        }
    }
}

/// The cold start's budget in seconds: from `initialized` to the first
/// syntax answer (REQ-9894).
const COLD_START_BUDGET: f64 = 1.0;

/// One keystroke's budget in seconds: the reparse and, over the protocol,
/// the syntax answer that needs the new tree (ADR-0431).
pub(crate) const KEYSTROKE_BUDGET: f64 = 0.005;

/// How one method's request is built.
#[derive(Copy, Clone)]
enum Shape {
    /// The document alone.
    Document,
    /// The document and a position.
    Position,
    /// The document and the whole text's range.
    WholeRange,
    /// The document and the range of one position.
    Range,
}

/// The methods with a hard limit in seconds beside their class's budget:
/// hover's 100 ms (REQ-1365) beside the warm 50 ms (REQ-1478).
const HARD_LIMITS: &[(&str, f64)] = &[("textDocument/hover", 0.100)];

/// Every method measured, with its class and request shape.
const METHODS: &[(&str, Class, Shape)] = &[
    (
        "textDocument/documentSymbol",
        Class::Syntax,
        Shape::Document,
    ),
    ("textDocument/foldingRange", Class::Syntax, Shape::Document),
    (
        "textDocument/selectionRange",
        Class::Syntax,
        Shape::Position,
    ),
    ("textDocument/documentLink", Class::Syntax, Shape::Document),
    (
        "textDocument/linkedEditingRange",
        Class::Syntax,
        Shape::Position,
    ),
    ("textDocument/hover", Class::Semantics, Shape::Position),
    ("textDocument/definition", Class::Semantics, Shape::Position),
    (
        "textDocument/typeDefinition",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/declaration",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/implementation",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/documentHighlight",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/inlayHint",
        Class::Semantics,
        Shape::WholeRange,
    ),
    ("textDocument/codeAction", Class::Semantics, Shape::Range),
    (
        "textDocument/prepareRename",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/inlineValue",
        Class::Semantics,
        Shape::WholeRange,
    ),
    ("textDocument/codeLens", Class::Semantics, Shape::Document),
    ("textDocument/diagnostic", Class::Semantics, Shape::Document),
    ("textDocument/completion", Class::Typing, Shape::Position),
    ("textDocument/signatureHelp", Class::Typing, Shape::Position),
    ("textDocument/references", Class::Workspace, Shape::Position),
    ("workspace/symbol", Class::Workspace, Shape::Position),
];

pub(crate) fn run(args: LspArgs) -> Result<()> {
    let root = probe::workspace_root()?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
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
    let conditions = Conditions::current(profile, None, false);
    let mut projects = Vec::new();
    for (name, dir) in targets {
        if !dir.is_dir() {
            eprintln!("skipping {name} — {} isn't there", dir.display());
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
            let mut runs = Vec::new();
            for _ in 0..args.runs {
                runs.push(session(&binary, &dir, &file, args.positions)?);
            }
            projects.push(ProjectRecord {
                name: format!("{name} ({language})"),
                figures: figures(&runs),
            });
        }
    }
    if projects.is_empty() {
        bail!("no project to measure under {}", corpus.display());
    }
    let record = Record {
        kind: "lsp".to_string(),
        label: args.label.unwrap_or_else(|| "lsp".to_string()),
        conditions,
        projects,
    };
    report(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// The largest source file of `language` under `dir` with at most 5,000
/// lines, ties broken by path, so two runs measure the same file.
pub(crate) fn measured_file(dir: &Path, language: &str) -> Option<PathBuf> {
    let mut found: Vec<(usize, PathBuf)> = walkdir::WalkDir::new(dir)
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
            let lines = text.lines().count();
            (lines <= 5000).then(|| (lines, entry.into_path()))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, path)| path)
}

/// One run's latencies: each method's samples, in seconds, and the cold
/// start's.
struct Run {
    samples: BTreeMap<&'static str, Vec<f64>>,
    cold_start: f64,
    warm_up: f64,
    /// From `initialized` to the index: the first run indexes cold and
    /// writes the store, and each later run reads the store the first run
    /// wrote, so it's a warm start.
    index: f64,
    /// One keystroke's edit and the syntax answer that needs the new tree.
    keystrokes: Vec<f64>,
}

/// One whole session on `file` of the project at `dir`.
fn session(binary: &Path, dir: &Path, file: &Path, positions: usize) -> Result<Run> {
    let text = std::fs::read_to_string(file)?;
    let uri = file_uri(file);
    let mut command = Command::new(binary);
    command.arg("lsp");
    let mut client = Client::spawn(command, None, Box::new(reply_to))?;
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
                    "diagnostic": {}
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
    let cold_start = seconds(folding.first, started);
    let indexed = client.wait_notification(Duration::from_secs(1800), |m| {
        m["method"] == "$/logTrace"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|s| s.starts_with("indexed"))
    })?;
    let index = seconds(indexed.first, started);
    // A collection that finished before the index did counted an empty
    // workspace, so only a later one marks the steady state.
    client.clear_notifications();
    // Full semantic availability: the document's own diagnostics.
    client.request(
        "textDocument/diagnostic",
        json!({"textDocument": {"uri": uri}}),
        REQUEST_TIMEOUT,
    )?;
    // The steady state: the background collection that indexing starts is
    // done, so a request doesn't wait on the queries it computes.
    let collecting = Instant::now();
    let collected = client.wait_notification(Duration::from_secs(1800), |m| {
        m["method"] == "$/logTrace" && m["params"]["message"] == "usage collection finished"
    })?;
    let warm_up = seconds(collected.first, collecting);
    let at = identifiers(&text, positions);
    let whole = json!({"start": {"line": 0, "character": 0}, "end": position(&text, text.len())});
    let mut samples: BTreeMap<&'static str, Vec<f64>> = BTreeMap::new();
    for &(method, class, shape) in METHODS {
        let points: Vec<usize> = match shape {
            Shape::Document | Shape::WholeRange => vec![0; positions.clamp(1, 5)],
            Shape::Position | Shape::Range => at.clone(),
        };
        for offset in points {
            let here = position(&text, offset);
            let document = json!({"uri": uri});
            let params = match (method, shape) {
                ("workspace/symbol", _) => {
                    json!({"query": word_at(&text, offset)})
                }
                ("textDocument/references", _) => json!({
                    "textDocument": document, "position": here,
                    "context": {"includeDeclaration": false}
                }),
                ("textDocument/inlineValue", _) => json!({
                    "textDocument": document, "range": whole,
                    "context": {"frameId": 0, "stoppedLocation": whole}
                }),
                ("textDocument/codeAction", _) => json!({
                    "textDocument": document, "range": {"start": here, "end": here},
                    "context": {"diagnostics": []}
                }),
                ("textDocument/selectionRange", _) => {
                    json!({"textDocument": document, "positions": [here]})
                }
                (_, Shape::Document) => json!({"textDocument": document}),
                (_, Shape::WholeRange) => json!({"textDocument": document, "range": whole}),
                (_, Shape::Position | Shape::Range) => {
                    json!({"textDocument": document, "position": here})
                }
            };
            let response = client.request(method, params, REQUEST_TIMEOUT)?;
            // A workspace answer is a list a user waits on whole, so it's
            // timed to its last byte (REQ-3932).
            let took = match class {
                Class::Workspace => response.to_last_byte(),
                _ => response.latency(),
            };
            samples.entry(method).or_default().push(took.as_secs_f64());
        }
    }
    let keystrokes = keystrokes(&mut client, &uri, &text)?;
    client.finish();
    Ok(Run {
        samples,
        cold_start,
        warm_up,
        index,
        keystrokes,
    })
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
    for &(method, _, _) in METHODS {
        for (label, quantile) in [("p50", 0.50), ("p95", 0.95)] {
            let per_run: Vec<f64> = runs
                .iter()
                .filter_map(|r| r.samples.get(method))
                .map(|samples| percentile(samples, quantile))
                .collect();
            figures.push(Figure::new(
                format!("{label} {method}"),
                Unit::Seconds,
                per_run,
            ));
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

/// What a method's row says about its p95: `OVER` its class's budget, or,
/// for a method with a hard limit, a verdict against each of the two.
fn verdict(p95: f64, budget: Option<f64>, limit: Option<f64>) -> String {
    let over = budget.is_some_and(|b| p95 > b);
    let Some(limit) = limit else {
        return if over { "  OVER" } else { "" }.to_string();
    };
    let against = |bound: f64| {
        let word = if p95 > bound { "OVER" } else { "within" };
        format!("{word} {:.0}ms", bound * 1000.0)
    };
    let budget = budget.map_or(String::new(), |b| format!("{}, ", against(b)));
    format!("  {budget}{}", against(limit))
}

/// The report: each method's p50 and p95 against its class's budget.
fn report(record: &Record) {
    println!("{}", record.conditions.describe());
    for project in &record.projects {
        println!();
        println!("{}", project.name);
        if let Some(stats) = project
            .figure("cold start: syntax answer")
            .and_then(Figure::stats)
        {
            let verdict = if stats.min <= COLD_START_BUDGET {
                "within"
            } else {
                "OVER"
            };
            println!(
                "  cold start, syntax answer: {:.0} ms (spread {:.0}%), \
                 {verdict} the {:.0} ms budget",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                COLD_START_BUDGET * 1000.0
            );
        }
        if let Some(index) = project.figure("index: time to indexed") {
            let first = index.samples.first().copied().unwrap_or(f64::NAN);
            let warm = Stats::of(index.samples.get(1..).unwrap_or(&[]));
            println!(
                "  index: {:.0} ms on the first run{}",
                first * 1000.0,
                warm.map_or(String::new(), |w| format!(
                    ", {:.0} ms warm from the store (spread {:.0}%)",
                    w.min * 1000.0,
                    w.spread() * 100.0
                ))
            );
        }
        if let Some(stats) = project
            .figure("keystroke: p95 reparse and syntax answer")
            .and_then(Figure::stats)
        {
            println!(
                "  keystroke, p95 of reparse and syntax answer: {:.1} ms (spread {:.0}%), \
                 budget {:.0} ms",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                KEYSTROKE_BUDGET * 1000.0
            );
        }
        if let Some(stats) = project
            .figure("warm-up: background collection")
            .and_then(Figure::stats)
        {
            println!(
                "  warm-up after diagnostics: {:.0} ms (spread {:.0}%), before the figures below",
                stats.min * 1000.0,
                stats.spread() * 100.0
            );
        }
        println!(
            "  {:<34} {:<26} {:>8} {:>8} {:>8} {:>7}",
            "method", "class", "budget", "p50", "p95", "spread"
        );
        for row in method_rows(project) {
            println!("{row}");
        }
    }
}

/// The report's row for each method `project` has figures for.
fn method_rows(project: &ProjectRecord) -> Vec<String> {
    let mut rows = Vec::new();
    for &(method, class, _) in METHODS {
        let limit = HARD_LIMITS
            .iter()
            .find_map(|&(limited, limit)| (limited == method).then_some(limit));
        let stats = |label: &str| {
            project
                .figure(&format!("{label} {method}"))
                .and_then(Figure::stats)
        };
        let (Some(p50), Some(p95)) = (stats("p50"), stats("p95")) else {
            continue;
        };
        let budget = class.budget();
        rows.push(format!(
            "  {:<34} {:<26} {:>8} {:>6.1}ms {:>6.1}ms {:>6.0}%{}",
            method,
            class.name(),
            budget.map_or("streamed".to_string(), |b| format!("{:.0}ms", b * 1000.0)),
            p50.min * 1000.0,
            p95.min * 1000.0,
            p95.spread() * 100.0,
            verdict(p95.min, budget, limit)
        ));
    }
    rows
}

/// Up to `count` offsets of identifiers spread evenly through `text`.
fn identifiers(text: &str, count: usize) -> Vec<usize> {
    const SKIP: &[&str] = &[
        "import",
        "package",
        "public",
        "private",
        "protected",
        "static",
        "final",
        "class",
        "return",
        "void",
        "new",
        "this",
        "val",
        "var",
        "fun",
        "override",
        "if",
        "else",
        "for",
        "while",
        "int",
        "boolean",
        "true",
        "false",
        "null",
    ];
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let starts = (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_')
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'));
        if starts {
            let end = (i..bytes.len())
                .find(|&j| !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_'))
                .unwrap_or(bytes.len());
            let word = &text[i..end];
            if word.len() > 2 && !SKIP.contains(&word) {
                found.push(i);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    if found.len() <= count {
        return found;
    }
    let step = found.len() as f64 / count as f64;
    (0..count)
        .map(|k| found[(k as f64 * step) as usize])
        .collect()
}

fn word_at(text: &str, offset: usize) -> String {
    text[offset..]
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect()
}

/// The protocol position of byte `offset`, in UTF-16 code units.
fn position(text: &str, offset: usize) -> Value {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let character: usize = before[start..].chars().map(char::len_utf16).sum();
    json!({"line": line, "character": character})
}

/// The `file:` URI of `path` canonicalized, as the server spells one, so a
/// relative `--dir`, one with a space or a Windows path names the directory
/// the server indexes. Canonicalizing on Windows adds the `\\?\` prefix,
/// which no `file:` URI carries, so it's dropped.
fn file_uri(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    vlie_lsp::uri::from_path(Path::new(text)).0
}

/// The result an editor with no settings gives the server's request: one
/// null per item `workspace/configuration` asks for, and null to every other
/// request.
fn reply_to(request: &Value) -> Value {
    match request["method"].as_str() {
        Some("workspace/configuration") => {
            let items = request["params"]["items"].as_array().map_or(0, Vec::len);
            Value::Array(vec![Value::Null; items])
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A corpus under a directory named `build` still has files to measure;
    /// only a `build` directory inside the project is skipped.
    #[test]
    fn a_measured_file_skips_only_the_projects_own_build_directory() {
        let tmp = std::env::temp_dir().join(format!("vlie-bench-{}", std::process::id()));
        let project = tmp.join("build/project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(project.join("build")).unwrap();
        std::fs::write(project.join("src/A.java"), "class A {}\n").unwrap();
        std::fs::write(project.join("build/B.java"), "class B {}\nclass C {}\n").unwrap();

        let found = measured_file(&project, "java");
        std::fs::remove_dir_all(&tmp).unwrap();

        assert_eq!(found, Some(project.join("src/A.java")));
    }

    /// The server's configuration request takes one value per item asked.
    #[test]
    fn a_configuration_request_is_answered_per_item() {
        let request = json!({
            "id": 3,
            "method": "workspace/configuration",
            "params": {"items": [{"section": "vlie"}, {"section": "java"}]}
        });
        assert_eq!(reply_to(&request), json!([null, null]));
        let other = json!({"id": 4, "method": "window/workDoneProgress/create"});
        assert_eq!(reply_to(&other), Value::Null);
    }

    #[test]
    fn a_file_uri_is_absolute_and_encoded() {
        let dir = std::env::temp_dir().join("vlie bench dir");
        std::fs::create_dir_all(&dir).unwrap();
        let uri = file_uri(&dir);
        assert!(uri.starts_with("file:///"), "{uri}");
        assert!(uri.ends_with("vlie%20bench%20dir"), "{uri}");
    }

    #[test]
    fn a_percentile_is_the_sample_at_its_rank() {
        let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(percentile(&samples, 0.5), 3.0);
        assert_eq!(percentile(&samples, 0.95), 5.0);
    }

    /// Hover's p95 between the warm target and the hard limit meets one and
    /// misses the other; a method with no hard limit keeps one verdict.
    #[test]
    fn a_hover_row_gives_a_verdict_against_each_limit() {
        let row = |p95: f64| {
            let figures = ["textDocument/hover", "textDocument/definition"]
                .iter()
                .flat_map(|method| {
                    [("p50", 0.010), ("p95", p95)].map(|(label, value)| {
                        Figure::new(format!("{label} {method}"), Unit::Seconds, vec![value])
                    })
                })
                .collect();
            method_rows(&ProjectRecord {
                name: "probe (java)".to_string(),
                figures,
            })
        };

        let between = row(0.070);
        assert!(
            between[0].ends_with("  OVER 50ms, within 100ms"),
            "{between:?}"
        );
        assert!(between[1].ends_with("  OVER"), "{between:?}");
        let fast = row(0.040);
        assert!(fast[0].ends_with("  within 50ms, within 100ms"), "{fast:?}");
        assert!(fast[1].ends_with('%'), "{fast:?}");
        let slow = row(0.120);
        assert!(slow[0].ends_with("  OVER 50ms, OVER 100ms"), "{slow:?}");
    }

    #[test]
    fn identifiers_skip_keywords_and_short_names() {
        let text = "class Box { int size; void put(int n) { size = n; } }";
        let words: Vec<String> = identifiers(text, 10)
            .into_iter()
            .map(|at| word_at(text, at))
            .collect();
        assert_eq!(words, ["Box", "size", "put", "size"]);
    }

    #[test]
    fn a_position_counts_utf16_units() {
        let text = "a\nxé𝄞b";
        assert_eq!(
            position(text, text.find('b').unwrap()),
            json!({"line": 1, "character": 4})
        );
    }
}
