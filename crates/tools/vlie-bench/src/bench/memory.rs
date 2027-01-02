// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference workspace's LSP and batch memory budgets (REQ-1476).

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use vlie_lsp::debug::{Memory, Metrics};

use super::probe;
use vlie_bench_harness::lsp_client::Client;
use vlie_bench_harness::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp;

const PACKAGES: usize = 500;
const PAIRS_PER_PACKAGE: usize = 50;
pub const FILES: usize = PACKAGES * PAIRS_PER_PACKAGE * 2;
const EDITS: usize = 100;
pub const LSP_LIMIT: u64 = 2_000_000_000;
/// Allows for full transient analysis waves across the reference workspace.
pub const BATCH_LIMIT: u64 = 4_000_000_000;
pub const ANALYSIS_JOBS: usize = 2;
const CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const RANKED_QUERIES: usize = 10;
/// The server's three readings, in order.
pub const CHECKPOINTS: [&str; 3] = [
    "After indexing",
    "After 100 edits",
    "After closing documents",
];
/// The figure of the batch check's peak resident memory.
pub const BATCH_PEAK: &str = "batch peak RSS";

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
    writeln!(
        std::io::stdout(),
        "## Memory budgets for the {FILES}-file reference workspace"
    )
    .expect("failed printing to stdout");
    let conditions = Conditions::current(&probe::profile_of(&binary), Some(ANALYSIS_JOBS), true);
    let mut figures = Vec::new();
    let server = server(&binary, &mut figures);
    let batch = batch(&binary, &mut figures);
    for (mode, outcome) in [("Language server", &server), ("Batch check", &batch)] {
        if let Err(error) = outcome {
            writeln!(std::io::stdout()).expect("failed printing to stdout");
            writeln!(std::io::stdout(), "**{mode} failed:** {error:#}")
                .expect("failed printing to stdout");
        }
    }
    let saved = record(&args.label, conditions, figures).save(&probe::workspace_root()?)?;
    // Standard output is the Markdown report alone.
    writeln!(std::io::stderr(), "saved {}", saved.display()).expect("failed printing to stderr");
    server.and(batch)
}

/// The run's record. A budgeted figure whose reading never came is there
/// without a sample, so a reader sees that it's missing.
pub fn record(label: &str, conditions: Conditions, mut figures: Vec<Figure>) -> Record {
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
pub fn rss_figure(name: String, bytes: Option<u64>, limit: u64) -> Figure {
    let samples = bytes.filter(|&bytes| bytes > 0).map(|bytes| bytes as f64);
    Figure::new(name, Unit::Bytes, samples.into_iter().collect())
        .with_budget(Bound::below(limit as f64))
}

/// The Java class and the Kotlin class that calls it, pair `index` of
/// `package`, each as its file name and text.
pub fn reference_pair(package: usize, index: usize) -> [(String, String); 2] {
    let name = format!("bench.p{package:03}");
    [
        (
            format!("Java{index:02}.java"),
            format!(
                "package {name};\npublic class Java{index:02} {{\n    \
                 public int value(int x) {{ return x + {index}; }}\n}}\n"
            ),
        ),
        (
            format!("Kotlin{index:02}.kt"),
            format!(
                "package {name}\nclass Kotlin{index:02} {{\n    \
                 fun value(x: Int): Int = Java{index:02}().value(x)\n}}\n"
            ),
        ),
    ]
}

fn generate(root: &Path) -> Result<()> {
    for package in 0..PACKAGES {
        let dir = root.join(format!("src/main/java/bench/p{package:03}"));
        fs::create_dir_all(&dir)?;
        for index in 0..PAIRS_PER_PACKAGE {
            for (file, text) in reference_pair(package, index) {
                fs::write(dir.join(file), text)?;
            }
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
        .wait_notification(CHECKPOINT_TIMEOUT, lsp::indexed_event)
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
            let changed = text.replacen(value, &edited_value(language, edit), 1);
            client.change(&uri, json!([{"text": changed}]))?;
            document_diagnostics(client, &uri)?;
        }
        documents.push(uri);
    }
    Ok(documents)
}

/// What the `edit`th edit of the reference file of `language` puts in place of
/// the value it computes.
pub fn edited_value(language: &str, edit: usize) -> String {
    match language {
        "java" => format!("return x + {edit};"),
        _ => format!("Java00().value(x + {edit})"),
    }
}

/// Whether a pull of diagnostics is answered: `true` with a full report, and
/// `false` when the server cancelled it and `retry` is still allowed.
pub fn diagnostics_answered(
    result: &std::result::Result<Value, Value>,
    retry: bool,
) -> Result<bool> {
    match result {
        Ok(result) => {
            ensure!(
                result["kind"] == "full",
                "unexpected diagnostic result: {result}"
            );
            Ok(true)
        }
        Err(error) if matches!(error["code"].as_i64(), Some(-32801 | -32802)) && retry => Ok(false),
        Err(error) => bail!("textDocument/diagnostic: {error}"),
    }
}

fn document_diagnostics(client: &mut Client, uri: &str) -> Result<()> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    loop {
        let response = client.request(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
            deadline.saturating_duration_since(Instant::now()),
        )?;
        if diagnostics_answered(&response.result, Instant::now() < deadline)? {
            return Ok(());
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
    write!(std::io::stdout(), "{rendered}").expect("failed printing to stdout");
    Ok(within_budget)
}

pub fn sample(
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
        if let Some(memory) = settled_memory(metrics, phase, open_documents)? {
            return Ok(memory);
        }
        thread::sleep(
            Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

/// The memory reading of `metrics`, once the server reports the whole
/// workspace at full availability with `open_documents` open. `None` while it
/// has no reading yet.
pub fn settled_memory(
    metrics: Metrics,
    phase: &str,
    open_documents: usize,
) -> Result<Option<Memory>> {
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
    Ok(metrics.memory)
}

/// One checkpoint's figures: the resident memory with its limit, then what
/// explains it.
pub fn checkpoint_figures(phase: &str, memory: &Memory) -> Vec<Figure> {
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

pub fn render_checkpoint(phase: &str, report: &Memory) -> Result<(String, bool)> {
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
    let output = vlie_real_project_corpus::rusage::command_reporting_peak_rss(binary)?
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
    let peak = batch_peak(
        output.status.success(),
        &output.status.to_string(),
        &String::from_utf8_lossy(&output.stderr),
    )?;
    figures.push(rss_figure(BATCH_PEAK.to_string(), Some(peak), BATCH_LIMIT));
    let mut output = format!("\n### Cold batch check ({ANALYSIS_JOBS} workers)\n\n");
    let within_budget = budget(&mut output, "Batch peak RSS", peak, BATCH_LIMIT)?;
    write!(std::io::stdout(), "{output}").expect("failed printing to stdout");
    ensure!(within_budget, "batch check exceeded the peak RSS budget");
    Ok(())
}

/// The peak resident memory of a batch check that ended with `status` and
/// printed `stderr`, if it analyzed the whole reference workspace.
pub fn batch_peak(success: bool, status: &str, stderr: &str) -> Result<u64> {
    ensure!(success, "vlie check exited with {status}\n{stderr}");
    let expected = format!("Analyzed {FILES} file(s),");
    ensure!(
        stderr.lines().any(|line| line.starts_with(&expected)),
        "vlie check did not analyze all {FILES} files\n{stderr}"
    );
    probe::parse_peak_rss(stderr).context("missing batch peak RSS from external time")
}

pub fn budget(
    output: &mut impl std::fmt::Write,
    label: &str,
    bytes: u64,
    limit: u64,
) -> Result<bool> {
    let pass = bytes > 0 && bytes < limit;
    let status = if pass { "PASS" } else { "FAIL" };
    writeln!(
        output,
        "**{status}** {label}: {bytes} bytes (limit < {limit} bytes)."
    )?;
    Ok(pass)
}
