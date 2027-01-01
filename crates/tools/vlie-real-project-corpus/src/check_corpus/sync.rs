// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Best-effort `vlie sync` invocation for a downloaded project.
//!
//! Real dependency resolution needs Gradle/Maven's own dependency graph, not
//! just the local JDK/Kotlin stdlib — without it, every third-party import
//! (error-prone, jspecify, …) is a permanent false positive. This runs the
//! same `vlie_sync_dispatch::sync` a real user invokes via `vlie sync`, writing
//! `.vlie/project.json` at the repo root — exactly where `vlie check` runs
//! (see [`super`]), since `vlie_sync_dispatch::load_project_config` only
//! checks the exact directory it's given.
//!
//! A sync can still fail: a Gradle or Maven version or plugin incompatibility
//! fails it even though every corpus project builds with one of the two.
//! Sync failures are reported and skipped, not fatal — the check still runs
//! with whatever classpath is available (JDK/Kotlin-stdlib only, same as
//! today).

use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::projects::Project;

/// The fingerprint of the code that writes the model, which `build.rs`
/// computes over the sync's sources.
pub const SYNC_FINGERPRINT: &str = env!("VLIE_CORPUS_SYNC_FINGERPRINT");

/// Runs `vlie sync` against `repo_dir` (the full downloaded repo) unless the
/// sync built now already wrote a model whose archives all exist. Returns
/// `Ok` if a project.json is available (freshly synced or already present)
/// afterward, holding the error when refreshing a stale model failed and the
/// last one stays in use. Otherwise returns the error the sync gave, so a
/// report can say why the project was checked without a classpath.
pub fn ensure_synced(
    project: &Project,
    repo_dir: &Path,
    resync: bool,
) -> Result<Option<String>, vlie_sync_dispatch::SyncError> {
    // The Gradle/Maven wrapper commands run with `current_dir` set to the
    // project (or module) root; a relative `repo_dir` would then have the
    // wrapper's own relative executable path resolve against that new cwd
    // instead of this process's original one.
    let repo_dir = &repo_dir
        .canonicalize()
        .unwrap_or_else(|_| repo_dir.to_path_buf());
    // A sync that half-succeeded writes a `project.json` naming a handful of
    // jars, and is then never retried — the file's presence is the only test.
    // spring-framework sat at 51 archives for 1.5M lines that way, against
    // jenkins' 237 for 371k, and a missing dependency is a permanent false
    // positive rather than a visible failure. `resync` re-runs the build
    // system, reusing nothing an earlier sync left, so a partial resolution
    // can be replaced by a real one.
    //
    // A model is also stale once an archive it names is gone: the build
    // tools' caches (`~/.m2/repository`, `~/.gradle/caches`) are pruned and
    // cleared independently of the corpus, and a model naming deleted jars
    // gives the oracle and `vlie check` a classpath with holes — on one
    // machine 617 of elasticsearch's 797 archives and 400 of spring's 516.
    // Syncing again downloads them, because the build resolves them anew.
    // A class directory inside the project is another module's output, which
    // exists only once that module is built, so it says nothing of the caches.
    //
    // A model is stale, too, once the sync that wrote it has changed: a model
    // an older sync wrote lacks what the current one records, such as the
    // processor path, and the oracle would measure Vlie against it silently.
    //
    // Each of those syncs again as `vlie sync --resync` does, so the
    // interrupted output of an earlier run can't stand in for a new one.
    let plain = sync_options(project, repo_dir);
    let from_scratch = plain.clone().resync();
    let synced = |options| sync_and_stamp(project, options).map(|()| None);
    if resync {
        return synced(&from_scratch);
    }
    match vlie_sync_dispatch::load_project_config(repo_dir) {
        Ok(None) => synced(&plain),
        Err(e) => {
            let _ = writeln!(
                std::io::stdout(),
                "{}'s model doesn't load ({e}); syncing again",
                project.name
            );
            synced(&from_scratch)
        }
        Ok(Some(_)) if !synced_by(repo_dir, &project_stamp(project)) => {
            let _ = writeln!(
                std::io::stdout(),
                "{} was synced by an older sync; syncing again",
                project.name
            );
            synced(&from_scratch)
        }
        Ok(Some(config)) => {
            let missing = missing_archives(&config, repo_dir);
            if missing.is_empty() {
                return Ok(refresh_if_stale(project, repo_dir));
            }
            let _ = writeln!(
                std::io::stdout(),
                "{}'s model names {} archive(s) that no longer exist, such as {}; syncing again",
                project.name,
                missing.len(),
                missing[0]
            );
            synced(&from_scratch)
        }
    }
}

/// The options every corpus sync of `repo_dir` runs with. The harness
/// downloaded the project at a pinned commit to build it, so it vouches for
/// the root itself and needs no entry in the user's trust list.
pub fn sync_options(project: &Project, repo_dir: &Path) -> vlie_sync_dispatch::SyncOptions {
    let mut options = vlie_sync_dispatch::SyncOptions::new(repo_dir.to_path_buf())
        .with_trust_policy(vlie_sync_dispatch::TrustPolicy::ClientTrusted)
        .with_progress(log_line);
    for property in project.build_properties {
        let properties = options.settings.properties_mut(property.tool);
        properties.insert(property.name.to_owned(), property.value.to_owned());
    }
    options
}

/// Catalog settings are part of the model's identity, including on an
/// unchanged checkout. Keep existing stamps for projects with no properties.
pub fn project_stamp(project: &Project) -> String {
    if project.build_properties.is_empty() {
        return SYNC_FINGERPRINT.to_owned();
    }
    let properties = format!("{:?}", project.build_properties);
    let digest = xxhash_rust::xxh3::xxh3_128(properties.as_bytes());
    format!("{SYNC_FINGERPRINT}:{digest:032x}")
}

/// Syncs `repo_dir` again when a build file changed since the model there
/// was written, as `vlie check` itself would before answering (REQ-0678).
///
/// The harness does it here, in the serial preparation, and runs each check
/// with `--no-sync`: the checks run several at once, and a check that found
/// stale hashes would either refuse, having no trust of its own, or start a
/// build beside another project's (REQ-3751). A refresh that fails leaves
/// the last model, which the check then answers from, and returns the error,
/// as does every later call while the build files are unchanged (REQ-7925).
fn refresh_if_stale(project: &Project, repo_dir: &Path) -> Option<String> {
    use vlie_sync_dispatch::ModelSyncOutcome;

    let outcome = vlie_sync_dispatch::ensure_model_current(
        repo_dir,
        &sync_options(project, repo_dir),
        vlie_sync_dispatch::SyncCheckMode::AutoSync,
    );
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(error) => ModelSyncOutcome::SyncFailed {
            stale: Vec::new(),
            error: error.to_string(),
        },
    };
    match outcome {
        ModelSyncOutcome::Current
        | ModelSyncOutcome::NotSynced
        | ModelSyncOutcome::UntrustedUnsynced { .. }
        | ModelSyncOutcome::FirstSynced { .. }
        | ModelSyncOutcome::Skipped(_) => None,
        ModelSyncOutcome::Synced { modules } => {
            let _ = writeln!(
                std::io::stdout(),
                "{}'s build files changed since its sync; synced {modules} module(s) again",
                project.name
            );
            None
        }
        ModelSyncOutcome::SyncFailed { error, .. }
        | ModelSyncOutcome::FailedSyncCached { error, .. } => {
            let _ = writeln!(
                std::io::stderr(),
                "Warning: {}'s build files changed since its sync and syncing again failed, \
                 so it is checked against the last model: {error}",
                project.name
            );
            Some(error)
        }
    }
}

/// Writes one line the sync reported to this command's stderr, where
/// `vlie sync` writes it too: a build run with its seconds, a build phase,
/// or a partial-sync warning.
fn log_line(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// How the console describes a project with a usable model.
pub fn model_status(config: &vlie_sync_dispatch::ProjectConfig) -> &'static str {
    if config.is_complete() {
        "synced"
    } else {
        "partly synced"
    }
}

/// Runs the sync `options` describe and stamps the model it writes with
/// `project_stamp(project)`. The stamp is removed first, and a resync discards
/// the stale model itself, so a failed sync leaves neither behind for the
/// check run to misread as a current synced model. The sync prints nothing
/// itself; each build run, build phase and partial-sync warning it reports
/// goes to the progress sink `options` carry.
pub fn sync_and_stamp(
    project: &Project,
    options: &vlie_sync_dispatch::SyncOptions,
) -> Result<(), vlie_sync_dispatch::SyncError> {
    let repo_dir = options.project_dir.as_path();
    let _ = std::fs::remove_file(stamp_path(repo_dir));
    for property in project.build_properties {
        log_line(&format!(
            "{:?} {}={} ({})",
            property.tool, property.name, property.value, property.reason
        ));
    }
    match vlie_sync_dispatch::sync(repo_dir, options) {
        Ok(config) => {
            if let Err(e) = std::fs::write(stamp_path(repo_dir), project_stamp(project)) {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: couldn't stamp {}'s model, so it will sync again next time: {e}",
                    project.name
                );
            }
            // Report the archive count, not just the module count: it is the
            // number that says whether dependency resolution actually worked,
            // and it correlates directly with the unresolved-reference rate.
            // A module carries its jars inline or references them in the
            // project's pool, as a Gradle model does; both are entries.
            let jars: usize = config
                .modules
                .iter()
                .map(|m| m.dependencies.len() + m.dependency_refs.len())
                .sum();
            let _ = writeln!(
                std::io::stdout(),
                "{} {}: {} module(s), {} dependency entr(y/ies)",
                project.name,
                model_status(&config),
                config.modules.len(),
                jars
            );
            Ok(())
        }
        Err(e) => {
            let _ = writeln!(
                std::io::stderr(),
                "Warning: vlie sync failed for {}: {e}",
                project.name
            );
            Err(e)
        }
    }
}

/// The file beside the model that names the sync that wrote it. It is the
/// corpus harness's own record, so the product's `project.json` format
/// carries nothing of it.
pub fn stamp_path(repo_dir: &Path) -> PathBuf {
    repo_dir.join(".vlie/corpus-sync.stamp")
}

/// Whether the sync whose fingerprint is `fingerprint` wrote the model in
/// `repo_dir`. A model with no stamp predates the stamp, so it counts as
/// written by another sync.
pub fn synced_by(repo_dir: &Path, fingerprint: &str) -> bool {
    std::fs::read_to_string(stamp_path(repo_dir)).is_ok_and(|stamp| stamp.trim() == fingerprint)
}

/// Every archive or class directory outside `project` that `config` names
/// and that doesn't exist, from both the inline and the pooled dependency
/// forms, sorted.
pub fn missing_archives(config: &vlie_sync_dispatch::ProjectConfig, project: &Path) -> Vec<String> {
    let mut missing: Vec<String> = config
        .jar_pool
        .iter()
        .chain(config.modules.iter().flat_map(|m| &m.dependencies))
        .map(|d| Path::new(&d.path))
        .filter(|p| !p.starts_with(project) && !p.exists())
        .map(|p| p.display().to_string())
        .collect();
    missing.sort();
    missing.dedup();
    missing
}
