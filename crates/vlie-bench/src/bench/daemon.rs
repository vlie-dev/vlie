// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compare warm daemon calls with fresh processes on the probe set.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;
use vlie_service::SymbolKind;

use super::probe;
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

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

fn select_projects(root: &Path) -> Result<Vec<probe::Selected>> {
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
    let session = vlied::Session::open(&project.dir, None, None, |_| {})?;
    let db = session.database();
    let mut best = None;
    for &id in session.files() {
        if session.path(id).file_stem().and_then(|name| name.to_str()) != Some(class) {
            continue;
        }
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let symbols = vlie_service::file_symbols(db, file);
        for symbol in symbols.iter().filter(|symbol| {
            symbol.name == member
                && symbol.kind == SymbolKind::Method
                && symbol.container.ends_with(class)
        }) {
            let offset = symbol.selection_range.start();
            let Some(definition) = vlie_service::symbol_at(db, file, offset) else {
                continue;
            };
            if vlie_service::prepare_rename(db, file, offset).is_err() {
                continue;
            }
            let count = vlie_service::find_references(db, &definition, true).len();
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
    eprintln!(
        "  {} contributes {count} references from {}:{offset}",
        project.name,
        file.display()
    );
    Ok((file, offset))
}

pub(crate) fn run(args: &DaemonArgs) -> Result<()> {
    ensure!(args.runs >= 5, "at least five runs are required");
    let root = probe::workspace_root()?;
    let projects = select_projects(&root)?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
    let conditions = Conditions::current(profile, None, false);
    println!("{}", conditions.describe());
    // Use one isolated endpoint. Its idle timeout also reclaims the process
    // shortly after the final measured call, including on an error path.
    let daemon = run_directory()?;
    let mut records = Vec::new();
    let mut all_faster = true;
    for project in &projects {
        let (file, offset) = target(project)?;
        let mut figures = Vec::new();
        let check = vec![
            "check".into(),
            "--no-sync".into(),
            "--file".into(),
            file.clone().into_os_string(),
            "--project".into(),
            project.dir.clone().into_os_string(),
        ];
        let query = |operation: &str| {
            vec![
                "bench".into(),
                "query".into(),
                project.dir.clone().into_os_string(),
                operation.into(),
                "--file".into(),
                file.clone().into_os_string(),
                "--offset".into(),
                offset.to_string().into(),
            ]
        };
        for (name, command) in [
            ("check", check),
            ("references", query("references")),
            ("rename", query("rename")),
            ("symbols", query("symbols")),
        ] {
            let (answer, _) = call(&binary, daemon.path(), &command, false, false)?;
            let mut cold = Vec::new();
            let mut warm = Vec::new();
            for _ in 0..args.runs {
                let (cold_answer, elapsed) = call(&binary, daemon.path(), &command, true, false)?;
                ensure!(cold_answer == answer, "cold {name} answer changed");
                cold.push(elapsed);
                let (warm_answer, elapsed) = call(&binary, daemon.path(), &command, false, true)?;
                ensure!(warm_answer == answer, "warm {name} answer changed");
                warm.push(elapsed);
            }
            let cold = Figure::new(format!("{name} cold"), Unit::Seconds, cold);
            let warm = Figure::new(format!("{name} warm"), Unit::Seconds, warm);
            let cold_stats = cold.stats().context("missing cold samples")?;
            let warm_stats = warm.stats().context("missing warm samples")?;
            all_faster &= warm_stats.min < cold_stats.min;
            println!(
                "{} {name}: cold {:.3}s ({:.1}% spread), warm {:.3}s ({:.1}% spread)",
                project.name,
                cold_stats.min,
                cold_stats.spread() * 100.0,
                warm_stats.min,
                warm_stats.spread() * 100.0
            );
            figures.extend([cold, warm]);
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
    println!("saved {}", record.save(&root)?.display());
    ensure!(
        all_faster,
        "at least one warm operation did not beat its cold counterpart"
    );
    Ok(())
}

/// The Unix transport limits socket path length and validates every ancestor.
/// Use the same short, private runtime directory as the daemon integration tests.
fn run_directory() -> Result<tempfile::TempDir> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        Ok(tempfile::Builder::new()
            .prefix("vlie-bench")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize()?)?)
    }
    #[cfg(windows)]
    {
        Ok(tempfile::tempdir()?)
    }
}

fn call(
    binary: &Path,
    daemon: &Path,
    args: &[OsString],
    cold: bool,
    expect_warm: bool,
) -> Result<((Vec<u8>, i32), f64)> {
    let mut command = Command::new(binary);
    command
        .env_remove("VLIE_NO_DAEMON")
        .env_remove("VLIE_DAEMON_ADDRESS")
        .env_remove("VLIE_DAEMON_ADDR")
        .env_remove("VLIE_PHASES")
        .env_remove("VLIE_MEMORY")
        .env_remove("VLIE_ALLOC_STATS")
        .env_remove("VLIE_TIMINGS")
        .env("VLIE_DAEMON_DIR", daemon)
        .env("VLIE_DAEMON_IDLE_SECS", "600")
        .env("VLIE_STORE", "0");
    if cold {
        command.arg("--no-daemon");
    }
    let started = Instant::now();
    let answer = command.args(args).output()?;
    let elapsed = started.elapsed().as_secs_f64();
    if expect_warm {
        ensure!(
            String::from_utf8_lossy(&answer.stderr).contains("Warm run"),
            "daemon did not reuse the workspace: {}",
            String::from_utf8_lossy(&answer.stderr)
        );
    }
    let code = answer
        .status
        .code()
        .context("benchmark command terminated by signal")?;
    ensure!(
        code <= 1,
        "benchmark command failed: {}",
        String::from_utf8_lossy(&answer.stderr)
    );
    if args.first().is_some_and(|arg| arg == "bench") {
        ensure!(
            code == 0
                && String::from_utf8_lossy(&answer.stdout)
                    .trim()
                    .parse::<usize>()?
                    > 0,
            "empty service result"
        );
    }
    Ok(((answer.stdout, code), elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_selection_keeps_the_five_required_projects_including_mixed_pmd() {
        let root = tempfile::tempdir().unwrap();
        let corpus = root.path().join("tests/.cache/check-corpus");
        for probe in probe::PROBES {
            std::fs::create_dir_all(corpus.join(probe.name)).unwrap();
        }
        let selected = select_projects(root.path()).unwrap();
        let names: Vec<_> = selected
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["disruptor", "hikaricp", "vavr", "jackson-databind", "pmd"]
        );
        assert_eq!(selected[4].language, Some(probe::ProbeLanguage::Mixed));
        std::fs::remove_dir(corpus.join("pmd")).unwrap();
        assert!(select_projects(root.path()).is_err());
    }
}
