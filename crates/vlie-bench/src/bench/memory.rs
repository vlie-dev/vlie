// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference workspace's LSP and batch memory budgets (REQ-1476).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use vlie_lsp::debug::{Memory, Metrics};

use super::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};
use super::{lsp, probe};
use crate::lsp_client::Client;

const PACKAGES: usize = 500;
const PAIRS_PER_PACKAGE: usize = 50;
const FILES: usize = PACKAGES * PAIRS_PER_PACKAGE * 2;
const EDITS: usize = 100;
const LSP_LIMIT: u64 = 2_000_000_000;
/// Allows for full transient analysis waves across the reference workspace.
const BATCH_LIMIT: u64 = 4_000_000_000;
const ANALYSIS_JOBS: usize = 2;
const CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const RANKED_QUERIES: usize = 10;
/// The server's three readings, in order.
const CHECKPOINTS: [&str; 3] = [
    "After indexing",
    "After 100 edits",
    "After closing documents",
];
/// The figure of the batch check's peak resident memory.
const BATCH_PEAK: &str = "batch peak RSS";

/// Inputs for the reference memory check.
#[derive(Args)]
pub(super) struct MemoryArgs {
    /// Path to the release-profile vlie binary to measure, with its engine
    /// vlied beside it.
    #[arg(long)]
    binary: PathBuf,
    /// The name the results are saved under in `target/bench/`, after the
    /// revision.
    #[arg(long, default_value = "memory")]
    label: String,
}

/// Run both measurements even when one fails, and emit the report and the
/// record before returning the status so CI keeps them on a budget failure.
pub(super) fn run(args: &MemoryArgs) -> Result<()> {
    let binary = args.binary.canonicalize().context("locating vlie binary")?;
    println!("## Memory budgets for the {FILES}-file reference workspace");
    let conditions = Conditions::current(&probe::profile_of(&binary), Some(ANALYSIS_JOBS), true);
    let mut figures = Vec::new();
    let server = server(&binary, &mut figures);
    let batch = batch(&binary, &mut figures);
    for (mode, outcome) in [("Language server", &server), ("Batch check", &batch)] {
        if let Err(error) = outcome {
            println!();
            println!("**{mode} failed:** {error:#}");
        }
    }
    let saved = record(&args.label, conditions, figures).save(&probe::workspace_root()?)?;
    // Standard output is the Markdown report alone.
    eprintln!("saved {}", saved.display());
    server.and(batch)
}

/// The run's record. A budgeted figure whose reading never came is there
/// without a sample, so a reader sees that it's missing.
fn record(label: &str, conditions: Conditions, mut figures: Vec<Figure>) -> Record {
    let server = CHECKPOINTS.map(|phase| rss_figure(server_rss(phase), None, LSP_LIMIT));
    let batch = rss_figure(BATCH_PEAK.to_string(), None, BATCH_LIMIT);
    for budgeted in server.into_iter().chain([batch]) {
        if !figures.iter().any(|figure| figure.name == budgeted.name) {
            figures.push(budgeted);
        }
    }
    Record {
        kind: "memory".to_string(),
        label: label.to_string(),
        gated: true,
        conditions,
        projects: vec![ProjectRecord {
            language: Some(probe::ProbeLanguage::Mixed),
            invalid_reason: None,
            name: format!("reference workspace ({FILES} files)"),
            figures,
        }],
    }
}

/// The name of the server's resident memory at `phase`.
fn server_rss(phase: &str) -> String {
    format!("server RSS {}", phase.to_lowercase())
}

/// A resident-memory figure with its limit. A reading of zero is no reading.
fn rss_figure(name: String, bytes: Option<u64>, limit: u64) -> Figure {
    let samples = bytes.filter(|&bytes| bytes > 0).map(|bytes| bytes as f64);
    Figure::new(name, Unit::Bytes, samples.into_iter().collect())
        .with_budget(Bound::below(limit as f64))
}

fn generate(root: &Path) -> Result<()> {
    for package in 0..PACKAGES {
        let name = format!("bench.p{package:03}");
        let dir = root.join(format!("src/main/java/bench/p{package:03}"));
        fs::create_dir_all(&dir)?;
        for index in 0..PAIRS_PER_PACKAGE {
            fs::write(
                dir.join(format!("Java{index:02}.java")),
                format!(
                    "package {name};\npublic class Java{index:02} {{\n    \
                     public int value(int x) {{ return x + {index}; }}\n}}\n"
                ),
            )?;
            fs::write(
                dir.join(format!("Kotlin{index:02}.kt")),
                format!(
                    "package {name}\nclass Kotlin{index:02} {{\n    \
                     fun value(x: Int): Int = Java{index:02}().value(x)\n}}\n"
                ),
            )?;
        }
    }
    Ok(())
}

fn server(binary: &Path, figures: &mut Vec<Figure>) -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path();
    generate(root).context("generating the LSP reference workspace")?;
    let runtime = tempfile::tempdir()?;
    let log = runtime.path().join("lsp.log");
    let mut command = Command::new(binary);
    command
        .arg("lsp")
        .env("VLIE_NO_RELEASE_CHECK", "1")
        .current_dir(root)
        .env("XDG_CACHE_HOME", runtime.path())
        .env("VLIE_JOBS", ANALYSIS_JOBS.to_string())
        // The budget is this process's, not a daemon's.
        .env("VLIE_NO_DAEMON", "1");
    let mut client = Client::spawn(command, Some(&log), Box::new(lsp::reply_to))?;
    let measured = measure_server(&mut client, root, figures).and_then(|within_budget| {
        // Shutdown can persist indexes across the whole workspace.
        client.finish_checked(CHECKPOINT_TIMEOUT)?;
        ensure!(within_budget, "the server exceeded the RSS budget");
        Ok(())
    });
    measured.with_context(|| {
        let stderr = fs::read_to_string(&log).unwrap_or_default();
        format!("measuring the language server\n{stderr}")
    })
}

fn measure_server(client: &mut Client, root: &Path, figures: &mut Vec<Figure>) -> Result<bool> {
    let [after_indexing, after_edits, after_closing] = CHECKPOINTS;
    request(
        client,
        "initialize",
        json!({
            "rootUri": lsp::file_uri(root),
            "trace": "messages",
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"trusted": false}
        }),
    )?;
    client.notify("initialized", json!({}))?;
    let indexed = client
        .wait_notification(CHECKPOINT_TIMEOUT, |event| {
            event["method"] == "$/logTrace"
                && event["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
        })
        .context("waiting for the LSP index")?;
    let indexed = &indexed.value["params"]["message"];
    ensure!(
        indexed == &format!("indexed {FILES} files"),
        "expected the index to contain {FILES} files, server reported {indexed}"
    );
    trace(client, "usage collection finished")?;
    trace(client, "idle memory flushed")?;
    let indexed = checkpoint(client, after_indexing, 0, figures)?;

    client.clear_notifications();
    let documents = edit_documents(client, root)?;
    let edited = checkpoint(client, after_edits, documents.len(), figures)?;

    client.clear_notifications();
    for uri in documents {
        client.close(&uri)?;
    }
    trace(client, "idle memory flushed")?;
    let closed = checkpoint(client, after_closing, 0, figures)?;
    Ok(indexed && edited && closed)
}

fn edit_documents(client: &mut Client, root: &Path) -> Result<Vec<String>> {
    let mut documents = Vec::new();
    for (file, language, value) in [
        ("Java00.java", "java", "return x + 0;"),
        ("Kotlin00.kt", "kotlin", "Java00().value(x)"),
    ] {
        let path = root.join("src/main/java/bench/p000").join(file);
        let text = fs::read_to_string(&path)?;
        ensure!(
            text.contains(value),
            "the edit target is missing from {file}"
        );
        let uri = lsp::file_uri(&path);
        client.open(&uri, language, &text)?;
        for edit in 1..=EDITS / 2 {
            let replacement = match language {
                "java" => format!("return x + {edit};"),
                _ => format!("Java00().value(x + {edit})"),
            };
            let changed = text.replacen(value, &replacement, 1);
            client.change(&uri, json!([{"text": changed}]))?;
            document_diagnostics(client, &uri)?;
        }
        documents.push(uri);
    }
    Ok(documents)
}

fn document_diagnostics(client: &mut Client, uri: &str) -> Result<()> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    loop {
        let response = client.request(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
            deadline.saturating_duration_since(Instant::now()),
        )?;
        match response.result {
            Ok(result) => {
                ensure!(
                    result["kind"] == "full",
                    "unexpected diagnostic result: {result}"
                );
                return Ok(());
            }
            Err(error)
                if matches!(error["code"].as_i64(), Some(-32801 | -32802))
                    && Instant::now() < deadline => {}
            Err(error) => bail!("textDocument/diagnostic: {error}"),
        }
    }
}

fn request(client: &mut Client, method: &str, params: Value) -> Result<Value> {
    client
        .request(method, params, REQUEST_TIMEOUT)?
        .result
        .map_err(|error| anyhow::anyhow!("{method}: {error}"))
}

fn trace(client: &mut Client, message: &str) -> Result<()> {
    client
        .wait_notification(CHECKPOINT_TIMEOUT, |event| {
            event["method"] == "$/logTrace" && event["params"]["message"] == message
        })
        .with_context(|| format!("waiting for the LSP trace `{message}`"))?;
    Ok(())
}

fn checkpoint(
    client: &mut Client,
    phase: &str,
    open_documents: usize,
    figures: &mut Vec<Figure>,
) -> Result<bool> {
    let memory = sample(client, phase, open_documents, REQUEST_TIMEOUT)?;
    figures.extend(checkpoint_figures(phase, &memory));
    let (rendered, within_budget) = render_checkpoint(phase, &memory)?;
    print!("{rendered}");
    Ok(within_budget)
}

fn sample(
    client: &mut Client,
    phase: &str,
    open_documents: usize,
    timeout: Duration,
) -> Result<Memory> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(
            !remaining.is_zero(),
            "{phase}: no memory sample from server"
        );
        let result = client
            .request("vlie/metrics", json!({"memory": true}), remaining)
            .with_context(|| format!("{phase}: waiting for a memory sample"))?
            .result
            .map_err(|error| anyhow::anyhow!("{phase}: vlie/metrics: {error}"))?;
        let metrics: Metrics = serde_json::from_value(result).context("reading LSP metrics")?;
        ensure!(
            metrics.availability == "FullSemantic"
                && metrics.files == FILES
                && metrics.open_documents == open_documents,
            "{phase}: expected {FILES} files and {open_documents} open documents at FullSemantic, \
             got {} files and {} open documents at {}",
            metrics.files,
            metrics.open_documents,
            metrics.availability,
        );
        if let Some(memory) = metrics.memory {
            return Ok(memory);
        }
        thread::sleep(
            Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

/// One checkpoint's figures: the resident memory with its limit, then what
/// explains it.
fn checkpoint_figures(phase: &str, memory: &Memory) -> Vec<Figure> {
    let phase_name = phase.to_lowercase();
    let mut figures = vec![rss_figure(
        server_rss(phase),
        Some(memory.rss_bytes),
        LSP_LIMIT,
    )];
    if let Some(peak) = memory.peak_rss_bytes {
        figures.push(Figure::new(
            format!("server peak RSS {phase_name}"),
            Unit::Bytes,
            vec![peak as f64],
        ));
    }
    figures.push(Figure::new(
        format!("query memos {phase_name}"),
        Unit::Bytes,
        vec![attributed_bytes(memory) as f64],
    ));
    figures
}

/// The bytes Salsa reports over every query family.
fn attributed_bytes(memory: &Memory) -> u64 {
    memory.queries.iter().map(|query| query.bytes as u64).sum()
}

fn render_checkpoint(phase: &str, report: &Memory) -> Result<(String, bool)> {
    let mut output = format!("\n### {phase}\n\n");
    let within_budget = budget(&mut output, "Server RSS", report.rss_bytes, LSP_LIMIT)?;
    if let Some(peak) = report.peak_rss_bytes {
        writeln!(output, "Server peak through this checkpoint: {peak} bytes.")?;
    }
    let attributed = attributed_bytes(report);
    let unattributed = report.rss_bytes.saturating_sub(attributed);
    writeln!(
        output,
        "\nSalsa-reported query attribution (lower bound): {attributed} bytes. \
         Unattributed RSS: {unattributed} bytes."
    )?;
    writeln!(output, "\nLargest retained query memos\n")?;
    writeln!(output, "| Query | Memos | Bytes |")?;
    writeln!(output, "| --- | ---: | ---: |")?;
    for query in report.queries.iter().take(RANKED_QUERIES) {
        writeln!(
            output,
            "| `{}` | {} | {} |",
            query.query, query.memos, query.bytes
        )?;
    }
    Ok((output, within_budget))
}

fn batch(binary: &Path, figures: &mut Vec<Figure>) -> Result<()> {
    let workspace = tempfile::tempdir()?;
    generate(workspace.path()).context("generating the batch reference workspace")?;
    let cache = tempfile::tempdir()?;
    let output = vlie_corpus::rusage::command_reporting_peak_rss(binary)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--jobs",
            &ANALYSIS_JOBS.to_string(),
            "--project",
        ])
        .arg(workspace.path())
        .current_dir(workspace.path())
        .env("XDG_CACHE_HOME", cache.path())
        .env_remove("VLIE_STORE")
        .env("LC_ALL", "C")
        .output()
        .context("running the batch check")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        "vlie check exited with {}\n{stderr}",
        output.status
    );
    let expected = format!("Analyzed {FILES} file(s),");
    ensure!(
        stderr.lines().any(|line| line.starts_with(&expected)),
        "vlie check did not analyze all {FILES} files\n{stderr}"
    );
    let peak =
        probe::parse_peak_rss(&stderr).context("missing batch peak RSS from external time")?;
    figures.push(rss_figure(BATCH_PEAK.to_string(), Some(peak), BATCH_LIMIT));
    let mut output = format!("\n### Cold batch check ({ANALYSIS_JOBS} workers)\n\n");
    let within_budget = budget(&mut output, "Batch peak RSS", peak, BATCH_LIMIT)?;
    print!("{output}");
    ensure!(within_budget, "batch check exceeded the peak RSS budget");
    Ok(())
}

fn budget(output: &mut impl std::fmt::Write, label: &str, bytes: u64, limit: u64) -> Result<bool> {
    let pass = bytes > 0 && bytes < limit;
    let status = if pass { "PASS" } else { "FAIL" };
    writeln!(
        output,
        "**{status}** {label}: {bytes} bytes (limit < {limit} bytes)."
    )?;
    Ok(pass)
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Write as _};
    use std::net::Shutdown;

    use vlie_lsp::debug::QueryMemory;

    use super::*;
    use crate::lsp_client::tests::{connected, frame, read_frame};

    #[test]
    fn both_memory_budgets_reject_the_limit_and_missing_readings() {
        let output = &mut String::new();
        for limit in [LSP_LIMIT, BATCH_LIMIT] {
            assert!(budget(output, "reference", limit - 1, limit).unwrap());
            assert!(!budget(output, "reference", limit, limit).unwrap());
            assert!(!budget(output, "reference", limit + 1, limit).unwrap());
            assert!(!budget(output, "reference", 0, limit).unwrap());
        }
    }

    /// Every reading is in the saved record with its limit, one that never
    /// came included, and a breach is a figure over its limit.
    #[test]
    fn the_record_keeps_every_reading_beside_its_limit() {
        let memory = |rss_bytes| Memory {
            rss_bytes,
            peak_rss_bytes: Some(LSP_LIMIT + 1),
            queries: vec![QueryMemory {
                query: "item_tree".to_owned(),
                memos: 2,
                bytes: 70,
            }],
        };
        let mut figures = checkpoint_figures(CHECKPOINTS[0], &memory(LSP_LIMIT - 1));
        figures.extend(checkpoint_figures(CHECKPOINTS[1], &memory(LSP_LIMIT)));
        figures.push(rss_figure(BATCH_PEAK.to_owned(), Some(0), BATCH_LIMIT));
        let conditions = Conditions::current("release", Some(ANALYSIS_JOBS), true);
        let measured = record("test", conditions, figures);

        let root = tempfile::tempdir().unwrap();
        let path = measured.save(root.path()).unwrap();
        let loaded = Record::load(root.path(), path.to_str().unwrap()).unwrap();
        assert_eq!(loaded, measured);
        assert_eq!((loaded.kind.as_str(), loaded.gated), ("memory", true));
        assert_eq!(loaded.conditions.jobs, "2");
        assert_eq!(loaded.conditions.cache, "cold");

        let rows: Vec<_> = loaded.projects[0]
            .figures
            .iter()
            .map(|figure| {
                let limit = figure.budget.map(|budget| {
                    assert!(!budget.inclusive, "{}", figure.name);
                    budget.limit
                });
                (figure.name.as_str(), figure.measured(), limit)
            })
            .collect();
        let (server, batch) = (LSP_LIMIT as f64, BATCH_LIMIT as f64);
        assert_eq!(
            rows,
            [
                (
                    "server RSS after indexing",
                    Some(server - 1.0),
                    Some(server)
                ),
                ("server peak RSS after indexing", Some(server + 1.0), None),
                ("query memos after indexing", Some(70.0), None),
                ("server RSS after 100 edits", Some(server), Some(server)),
                ("server peak RSS after 100 edits", Some(server + 1.0), None),
                ("query memos after 100 edits", Some(70.0), None),
                ("batch peak RSS", None, Some(batch)),
                ("server RSS after closing documents", None, Some(server)),
            ]
        );
        let missed: Vec<_> = loaded.projects[0]
            .figures
            .iter()
            .filter(|figure| !figure.meets_budget())
            .map(|figure| figure.name.as_str())
            .collect();
        assert_eq!(
            missed,
            [
                "server RSS after 100 edits",
                "batch peak RSS",
                "server RSS after closing documents"
            ]
        );
    }

    fn sample_with(
        availability: &str,
        files: usize,
        open_documents: usize,
        memory: Option<Memory>,
        timeout: Duration,
    ) -> Result<Memory> {
        let (mut client, server) = connected();
        let close = server.try_clone().unwrap();
        let metrics = Metrics {
            availability: availability.to_owned(),
            files,
            open_documents,
            semantic_token_documents: 0,
            library_documents: 0,
            working_set: Vec::new(),
            work_counts: Default::default(),
            phase_times_ms: None,
            memory,
        };
        let worker = thread::spawn(move || {
            let mut input = BufReader::new(server);
            while let Some(request) = read_frame(&mut input) {
                assert_eq!(request["method"], "vlie/metrics");
                assert_eq!(request["params"], json!({"memory": true}));
                let response = json!({"jsonrpc": "2.0", "id": request["id"], "result": metrics});
                input.get_mut().write_all(&frame(&response)).unwrap();
                if metrics.memory.is_some() {
                    break;
                }
            }
        });
        let result = sample(&mut client, "After edits", 2, timeout);
        close.shutdown(Shutdown::Both).unwrap();
        worker.join().unwrap();
        result
    }

    #[test]
    fn checkpoint_rejects_each_incorrect_server_state() {
        let memory = Memory {
            rss_bytes: LSP_LIMIT - 1,
            peak_rss_bytes: None,
            queries: Vec::new(),
        };
        for (availability, files, open) in [
            ("Parsed", FILES, 2),
            ("FullSemantic", FILES - 1, 2),
            ("FullSemantic", FILES, 1),
        ] {
            let error = sample_with(
                availability,
                files,
                open,
                Some(memory.clone()),
                Duration::from_secs(2),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "After edits: expected {FILES} files and 2 open documents at FullSemantic, \
                     got {files} files and {open} open documents at {availability}"
                )
            );
        }
    }

    #[test]
    fn checkpoint_fails_when_valid_metrics_never_include_memory() {
        let error =
            sample_with("FullSemantic", FILES, 2, None, Duration::from_millis(180)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "After edits: no memory sample from server"
        );
    }

    #[test]
    fn checkpoint_renders_budget_and_attribution_over_all_queries() {
        let memory = Memory {
            rss_bytes: LSP_LIMIT,
            peak_rss_bytes: Some(LSP_LIMIT + 10),
            queries: (0..=RANKED_QUERIES)
                .map(|index| QueryMemory {
                    query: format!("query_{index}"),
                    memos: index + 1,
                    bytes: 7,
                })
                .collect(),
        };
        let sample = sample_with(
            "FullSemantic",
            FILES,
            2,
            Some(memory),
            Duration::from_secs(2),
        )
        .unwrap();
        let (rendered, passed) = render_checkpoint("After edits", &sample).unwrap();
        assert!(!passed);
        assert!(rendered.starts_with("\n### After edits\n\n**FAIL** Server RSS: 2000000000 bytes"));
        assert!(rendered.contains("Server peak through this checkpoint: 2000000010 bytes."));
        assert!(rendered.contains("77 bytes. Unattributed RSS: 1999999923 bytes."));
        assert!(rendered.contains("| Query | Memos | Bytes |\n| --- | ---: | ---: |"));
        assert!(rendered.contains("| `query_9` | 10 | 7 |"));
        assert!(!rendered.contains("`query_10`"));
    }
}
