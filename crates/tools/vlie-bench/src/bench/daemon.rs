// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compare warm daemon calls with fresh processes on the probe set.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;
use vlie_ide_symbol_queries::SymbolKind;

use super::isolated_daemon::IsolatedDaemon;
use super::probe;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

#[derive(Args)]
pub(crate) struct DaemonArgs {
    /// Number of cold and warm runs per operation (at least five).
    #[arg(long, default_value_t = 5)]
    runs: usize,
}

/// REQ-0774 names these projects and requires four operations on each.
/// Each target names the project, class and member used for the operation.
const TARGETS: &[(&str, &str, &str)] = &[
    ("disruptor", "RingBuffer", "publish"),
    ("hikaricp", "HikariConfig", "getMaximumPoolSize"),
    ("vavr", "List", "append"),
    ("jackson-databind", "ObjectMapper", "readValue"),
    ("pmd", "Node", "getParent"),
];

pub fn select_projects(root: &Path) -> Result<Vec<probe::Selected>> {
    let projects = probe::select_from(
        root,
        None,
        probe::PROBES
            .iter()
            .filter(|probe| TARGETS.iter().any(|(name, _, _)| *name == probe.name)),
    )?;
    ensure!(
        projects.len() == TARGETS.len(),
        "all five projects measured by bench daemon are required (REQ-0774)"
    );
    Ok(projects)
}

/// Resolve the designated public member and ensure its rename is possible.
fn target(project: &probe::Selected) -> Result<(PathBuf, u32)> {
    let &(_, class, member) = TARGETS
        .iter()
        .find(|(name, _, _)| *name == project.name)
        .with_context(|| format!("no target for {}", project.name))?;
    let session = vlied_check::Session::open(&project.dir, None, None, |_| {})?;
    let db = session.database();
    let mut best = None;
    for &id in session.files() {
        if session.path(id).file_stem().and_then(|name| name.to_str()) != Some(class) {
            continue;
        }
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let symbols = vlie_ide_symbol_search::workspace_symbols::file_symbols(db, file);
        for symbol in symbols.iter().filter(|symbol| {
            symbol.name == member
                && symbol.kind == SymbolKind::Method
                && symbol.container.ends_with(class)
        }) {
            let offset = symbol.selection_range.start();
            let Some(definition) = vlie_ide_symbol_queries::symbol_at(db, file, offset) else {
                continue;
            };
            if vlie_ide_rename::prepare_rename(db, file, offset).is_err() {
                continue;
            }
            let count = vlie_ide_symbol_queries::find_references(db, &definition, true).len();
            if best
                .as_ref()
                .is_none_or(|(previous, _, _)| count > *previous)
            {
                best = Some((
                    count,
                    session.path(symbol.file).to_path_buf(),
                    u32::from(offset),
                ));
            }
        }
    }
    let (count, file, offset) = best.context("no renamable declaration of the probe member")?;
    ensure!(count > 1, "the probe member has no references");
    writeln!(
        std::io::stderr(),
        "  {} contributes {count} references from {}:{offset}",
        project.name,
        file.display()
    )
    .expect("failed printing to stderr");
    Ok((file, offset))
}

pub(crate) fn run(args: &DaemonArgs) -> Result<()> {
    ensure!(args.runs >= 5, "at least five runs are required");
    let root = probe::workspace_root()?;
    let projects = select_projects(&root)?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
    let conditions = Conditions::current(profile, None, false);
    writeln!(std::io::stdout(), "{}", conditions.describe()).expect("failed printing to stdout");
    let daemon = IsolatedDaemon::new(&binary)?;
    let mut records = Vec::new();
    let mut all_faster = true;
    for project in &projects {
        let (file, offset) = target(project)?;
        let mut figures = Vec::new();
        for (name, command) in operations(&file, &project.dir, offset) {
            let (answer, _) = call(&daemon, &command, false, false)?;
            let mut cold = Vec::new();
            let mut warm = Vec::new();
            for _ in 0..args.runs {
                let (cold_answer, elapsed) = call(&daemon, &command, true, false)?;
                ensure!(cold_answer == answer, "cold {name} answer changed");
                cold.push(elapsed);
                let (warm_answer, elapsed) = call(&daemon, &command, false, true)?;
                ensure!(warm_answer == answer, "warm {name} answer changed");
                warm.push(elapsed);
            }
            let compared = compare(&project.name, name, cold, warm)?;
            all_faster &= compared.faster;
            writeln!(std::io::stdout(), "{}", compared.line).expect("failed printing to stdout");
            figures.extend(compared.figures);
        }
        records.push(ProjectRecord {
            language: project.language,
            invalid_reason: None,
            name: project.name.clone(),
            figures,
        });
    }
    let record = Record {
        kind: "daemon".into(),
        label: "daemon".into(),
        gated: false,
        conditions,
        projects: records,
    };
    writeln!(std::io::stdout(), "saved {}", record.save(&root)?.display())
        .expect("failed printing to stdout");
    daemon.stop()?;
    ensure!(
        all_faster,
        "at least one warm operation did not beat its cold counterpart"
    );
    Ok(())
}

fn call(
    daemon: &IsolatedDaemon,
    args: &[OsString],
    cold: bool,
    expect_warm: bool,
) -> Result<((Vec<u8>, i32), f64)> {
    let mut command = daemon.command();
    if cold {
        command.arg("--no-daemon");
    }
    let started = Instant::now();
    let answer = command.args(args).output()?;
    let elapsed = started.elapsed().as_secs_f64();
    let code = accept_answer(
        args.first().is_some_and(|arg| arg == "bench"),
        answer.status.code(),
        &answer.stdout,
        &answer.stderr,
        expect_warm,
    )?;
    Ok(((answer.stdout, code), elapsed))
}

/// The four commands REQ-0774 compares, for the member that `file` declares at
/// `offset` in the project at `project`.
pub fn operations(file: &Path, project: &Path, offset: u32) -> [(&'static str, Vec<OsString>); 4] {
    let check = vec![
        "check".into(),
        "--no-sync".into(),
        "--file".into(),
        file.into(),
        "--project".into(),
        project.into(),
    ];
    let query = |operation: &str| {
        vec![
            "bench".into(),
            "query".into(),
            project.into(),
            operation.into(),
            "--file".into(),
            file.into(),
            "--offset".into(),
            offset.to_string().into(),
        ]
    };
    [
        ("check", check),
        ("references", query("references")),
        ("rename", query("rename")),
        ("symbols", query("symbols")),
    ]
}

/// The exit code of one measured command, if its answer is one to measure. A
/// warm call has to say it reused the workspace, and a `service` query has to
/// answer a positive count.
pub fn accept_answer(
    service: bool,
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    expect_warm: bool,
) -> Result<i32> {
    let said = String::from_utf8_lossy(stderr);
    if expect_warm {
        ensure!(
            said.contains("Warm run"),
            "daemon did not reuse the workspace: {said}"
        );
    }
    let code = code.context("benchmark command terminated by signal")?;
    ensure!(matches!(code, 0 | 1), "benchmark command failed: {said}");
    if service {
        ensure!(
            code == 0 && String::from_utf8_lossy(stdout).trim().parse::<usize>()? > 0,
            "empty service result"
        );
    }
    Ok(code)
}

/// One operation's cold and warm runs side by side.
pub struct Compared {
    pub line: String,
    /// Whether the fastest warm run beat the fastest cold one.
    pub faster: bool,
    pub figures: [Figure; 2],
}

/// Compare the `cold` and `warm` run times, in seconds, of `operation`.
pub fn compare(project: &str, operation: &str, cold: Vec<f64>, warm: Vec<f64>) -> Result<Compared> {
    let cold = Figure::new(format!("{operation} cold"), Unit::Seconds, cold);
    let warm = Figure::new(format!("{operation} warm"), Unit::Seconds, warm);
    let cold_stats = cold.stats().context("missing cold samples")?;
    let warm_stats = warm.stats().context("missing warm samples")?;
    Ok(Compared {
        line: format!(
            "{project} {operation}: cold {:.3}s ({:.1}% spread), warm {:.3}s ({:.1}% spread)",
            cold_stats.min,
            cold_stats.spread() * 100.0,
            warm_stats.min,
            warm_stats.spread() * 100.0
        ),
        faster: warm_stats.min < cold_stats.min,
        figures: [cold, warm],
    })
}
