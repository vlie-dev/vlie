// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bazel build-system sync backend, aspect runner, and aquery parser.
//!
//! Bazel sync: invoke Bazel with the bundled Starlark aspect to extract Java,
//! Kotlin, and Android JVM target compilation metadata into
//! `.vlie/project.json` (REQ-9519, REQ-9520, REQ-9521, REQ-9522).

#[cfg(test)]
use vlie_test_support as _;

mod actions;
mod bep;
mod incremental;
mod javac;
mod model;
mod sources;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rustc_hash::FxHashSet;

use vlie_project_model::wrapper::BuildSystem;
use vlie_sync_core::Extracted;
use vlie_sync_core::config::FailedBuild;
use vlie_sync_core::download;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

/// Bundled Starlark aspect body that reads `JavaInfo` from Bazel Java targets.
const BUNDLED_ASPECT_BODY: &str = include_str!("vlie_aspect.bzl");

/// Leading `load(...)` prepended for Bazel 8+ / 9+, where `JavaInfo` is loaded
/// explicitly from `@rules_java` rather than exposed as a built-in global.
const RULES_JAVA_LOAD: &str = "load(\"@rules_java//java/common:java_info.bzl\", \"JavaInfo\")\n\n";

/// Repository name used when injecting or overriding the aspect repository.
const ASPECT_REPO_NAME: &str = "vlie_bazel_aspect";

/// Default Bazel target pattern when no explicit patterns are configured.
const DEFAULT_TARGET_PATTERN: &str = "//...";

/// Aspect name for whole-workspace sync (propagates along deps/exports).
const FULL_ASPECT_NAME: &str = "vlie_java_aspect";

/// Aspect name for target-pattern-scoped sync (no transitive propagation).
const SCOPED_ASPECT_NAME: &str = "vlie_java_scoped_aspect";

/// How the bundled aspect repository is exposed to Bazel.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AspectRepoMode {
    /// Bazel 8+ with `MODULE.bazel`: `--inject_repository` + `@vlie_bazel_aspect`.
    Inject,
    /// Bazel 8+ with `WORKSPACE`: `--override_repository` + `@vlie_bazel_aspect`.
    OverrideApparent,
    /// Bazel 7 (Bzlmod or `WORKSPACE`): `--override_repository` + `@@vlie_bazel_aspect`.
    OverrideCanonical,
}

/// Information queried once from `bazel info release execution_root`.
#[derive(Debug, PartialEq, Eq)]
struct BazelInfo {
    execution_root: PathBuf,
    major_version: Option<u32>,
}

#[cfg(test)]
pub(crate) struct BazelOnlyBackend;

#[cfg(test)]
impl vlie_sync_core::SyncBackend for BazelOnlyBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: BuildSystem,
        _scope: vlie_project_model::ExtractionScope,
        input_hashes: &BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError> {
        match build_system {
            BuildSystem::Bazel => extract(root, options, input_hashes),
            _ => Err(SyncError::NoBuild),
        }
    }
}

#[cfg(test)]
pub(crate) fn sync_bazel_full(
    root: &Path,
    options: &SyncOptions,
) -> Result<vlie_project_model::ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(root, options, Some(BuildSystem::Bazel), &BazelOnlyBackend)
}

/// Extract the project model of the Bazel workspace at `root`.
///
/// # Errors
///
/// Returns [`SyncError::InvalidBazelTarget`] if any configured target pattern
/// is syntactically invalid, [`SyncError::NoBazel`] if neither `bazel` nor
/// `bazelisk` is on `PATH`, [`SyncError::Timeout`] if Bazel exceeds
/// [`SyncOptions::timeout`], [`SyncError::Download`] on network errors, or
/// [`SyncError::BazelFailed`] if Bazel produces no usable targets.
pub fn extract(
    root: &Path,
    options: &SyncOptions,
    hashes: &BTreeMap<String, String>,
) -> Result<Extracted, SyncError> {
    validate_target_patterns(&options.settings.bazel.targets)?;
    let bazel = find_bazel(root, options)?;
    extract_snapshot(&bazel, root, options, hashes)
}

fn validate_target_patterns(patterns: &[String]) -> Result<(), SyncError> {
    for pattern in patterns {
        vlie_config::sync::validate_bazel_target_pattern(pattern).map_err(|reason| {
            SyncError::InvalidBazelTarget {
                pattern: pattern.clone(),
                reason,
            }
        })?;
    }
    Ok(())
}

pub(crate) fn aspect_source(load_rules_java: bool) -> String {
    if load_rules_java {
        format!("{RULES_JAVA_LOAD}{BUNDLED_ASPECT_BODY}")
    } else {
        BUNDLED_ASPECT_BODY.to_owned()
    }
}

#[cfg(test)]
fn extract_with_bazel(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
) -> Result<Extracted, SyncError> {
    let hashes = vlie_sync_inputs::hashes::collect_build_file_hashes(root, None);
    extract_snapshot(bazel, root, options, &hashes)
}

fn extract_snapshot(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
    hashes: &BTreeMap<String, String>,
) -> Result<Extracted, SyncError> {
    extract_targets(bazel, root, options, hashes, incremental::Mode::Incremental)
}

fn extract_full(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
    hashes: &BTreeMap<String, String>,
) -> Result<Extracted, SyncError> {
    extract_targets(bazel, root, options, hashes, incremental::Mode::Full)
}

fn extract_targets(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
    hashes: &BTreeMap<String, String>,
    mode: incremental::Mode,
) -> Result<Extracted, SyncError> {
    validate_target_patterns(&options.settings.bazel.targets)?;
    let root = vlie_project_model::trust::strip_verbatim_prefix(&root.canonicalize()?);
    let root = root.as_path();

    let configured_scope = !options.settings.bazel.targets.is_empty();
    let full_patterns: Vec<&str> = if configured_scope {
        options
            .settings
            .bazel
            .targets
            .iter()
            .map(String::as_str)
            .collect()
    } else {
        vec![DEFAULT_TARGET_PATTERN]
    };

    options.check_cancelled()?;
    let info = query_bazel_info(bazel, root, options)?;

    options.check_cancelled()?;
    let has_module_bazel = vlie_project_model::detector::exact_file_exists(root, "MODULE.bazel");
    let use_rules_java_load = info.major_version.is_none_or(|major| major >= 8);
    let initial_mode = if info.major_version.is_some_and(|major| major <= 7) {
        AspectRepoMode::OverrideCanonical
    } else if has_module_bazel {
        AspectRepoMode::Inject
    } else {
        AspectRepoMode::OverrideApparent
    };

    let snapshot = incremental::Snapshot::new(root, options, &info, hashes);
    let mut delta = match mode {
        incremental::Mode::Incremental => snapshot.plan(bazel, root, options, &full_patterns)?,
        incremental::Mode::Full => None,
    };
    if let Some(empty) = delta.take_if(|delta| delta.labels.is_empty()) {
        let targets = empty.merge(Vec::new());
        // Retain the resolved metadata for the next snapshot; model building
        // takes ownership to sort and deduplicate its inputs.
        let project = model::prepare_project_config(
            root,
            &info.execution_root,
            targets.clone(),
            &FxHashSet::default(),
        )?;
        if project.config.is_complete() {
            let config = project.commit(root)?;
            snapshot.store(root, targets, options);
            return Ok(Extracted {
                config,
                raw_output: None,
            });
        }
        drop(project);
        return extract_full(bazel, root, options, hashes);
    }
    let incremental = delta.is_some();
    let scoped = configured_scope || incremental;
    let target_patterns: Vec<&str> = delta.as_ref().map_or_else(
        || full_patterns.clone(),
        |delta| delta.labels.iter().map(String::as_str).collect(),
    );
    let aspect_dir = prepare_aspect_repo(&aspect_source(use_rules_java_load), options)?;
    let bep_dir = TempDirGuard::new("bep")?;
    let bep_path = bep_dir.path().join("bep.json");

    let started = Instant::now();
    options.report_info(&format!(
        "Running Bazel aspect over {} to extract JVM targets",
        target_patterns.join(" ")
    ));

    let build = AspectBuild {
        bazel,
        root,
        aspect_dir: &aspect_dir,
        repo_mode: initial_mode,
        aspect_name: if scoped {
            SCOPED_ASPECT_NAME
        } else {
            FULL_ASPECT_NAME
        },
        target_patterns: &target_patterns,
        bep_path: &bep_path,
    };
    let mut output = build.run(options)?;

    // When `bazel info release` did not report a version (for example, a
    // development build) and Bazel rejects `--inject_repository`, fall back
    // once to canonical `--override_repository` with built-in `JavaInfo`.
    if initial_mode == AspectRepoMode::Inject
        && !output.status.success()
        && unrecognized_inject_flag(&output)
    {
        let _ = fs::remove_file(&bep_path);
        let legacy_dir = prepare_aspect_repo(&aspect_source(false), options)?;
        output = AspectBuild {
            aspect_dir: &legacy_dir,
            repo_mode: AspectRepoMode::OverrideCanonical,
            ..build
        }
        .run(options)?;
    }

    let elapsed = started.elapsed();
    options.report_info(&format!(
        "Bazel aspect finished in {:.2}s",
        elapsed.as_secs_f64()
    ));

    let bep_result = if bep_path.is_file() {
        fs::File::open(&bep_path)
            .map_err(SyncError::from)
            .and_then(|file| {
                bep::parse_bep_reader(std::io::BufReader::new(file), &info.execution_root)
            })
    } else {
        Ok(bep::BepSummary::default())
    };

    let bep_summary = match bep_result {
        Ok(summary) => summary,
        Err(err) => {
            if !output.status.success() {
                if let Some(net_err) = download::failure(BuildTool::Bazel, &output, root, options) {
                    return Err(net_err);
                }
                if delta.is_some() {
                    return extract_full(bazel, root, options, hashes);
                }
                let detail = tool::error_lines(BuildTool::Bazel, &output);
                let detail = if detail.is_empty() {
                    format!("Bazel exited with {}", output.status)
                } else {
                    detail
                };
                return Err(SyncError::BazelFailed(detail));
            }
            if delta.is_some() {
                return extract_full(bazel, root, options, hashes);
            }
            return Err(err);
        }
    };

    let mut targets = Vec::with_capacity(bep_summary.target_files.len());
    for target_file in &bep_summary.target_files {
        if !target_file.is_file() {
            continue;
        }
        let raw = fs::read_to_string(target_file)?;
        let parsed: model::AspectTarget = serde_json::from_str(&raw).map_err(|err| {
            SyncError::ParseError(format!(
                "invalid Bazel aspect target output {}: {err}",
                target_file.display()
            ))
        })?;
        targets.push(parsed);
    }

    if !output.status.success() && targets.is_empty() {
        if let Some(net_err) = download::failure(BuildTool::Bazel, &output, root, options) {
            return Err(net_err);
        }
        if delta.is_some() {
            return extract_full(bazel, root, options, hashes);
        }
        let detail = tool::error_lines(BuildTool::Bazel, &output);
        let detail = if detail.is_empty() {
            format!("Bazel exited with {}", output.status)
        } else {
            detail
        };
        let detail = if scoped && !target_patterns.iter().all(|p| detail.contains(p)) {
            format!("target pattern(s) {}: {detail}", target_patterns.join(", "))
        } else {
            detail
        };
        return Err(SyncError::BazelFailed(detail));
    }

    let mut action_failure = None;
    if !targets.is_empty() {
        let mut command = Command::new(bazel);
        let query_scope = if scoped {
            let mut seen_labels: FxHashSet<&str> = FxHashSet::default();
            let labels = format!(
                "set({})",
                targets
                    .iter()
                    .filter(|target| seen_labels.insert(target.label.as_str()))
                    .map(|target| format!("\"{}\"", target.label))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            // Platform transitions, such as Android ABI splits, put actions
            // in configurations that only the dependency graph reaches.
            if targets.iter().any(model::AspectTarget::is_android) {
                format!("deps({labels})")
            } else {
                labels
            }
        } else {
            "deps(//...)".to_owned()
        };
        let query = format!(
            r#"mnemonic("KotlinCompile|KotlinKapt|KotlinKsp|KotlinKsp2|Javac", {query_scope})"#
        );
        command.current_dir(root).arg("aquery");
        if query.len() > 16 * 1024 {
            let qfile = bep_dir.path().join("aquery.txt");
            if fs::write(&qfile, &query).is_ok() {
                command.arg(format!("--query_file={}", qfile.display()));
            } else {
                command.arg(&query);
            }
        } else {
            command.arg(&query);
        }
        command.args([
            "--output=jsonproto",
            "--include_param_files",
            "--include_artifacts=false",
            "--keep_going",
        ]);
        if options.offline {
            command.arg("--nofetch");
        }
        let output = tool::run(&mut command, BuildTool::Bazel, options)?;
        if !output.status.success() {
            if let Some(err) = download::failure(BuildTool::Bazel, &output, root, options) {
                return Err(err);
            }
            let detail = tool::error_lines(BuildTool::Bazel, &output);
            let error = if detail.is_empty() {
                format!("Bazel aquery exited with {}", output.status)
            } else {
                detail
            };
            options.report_warn(&error);
            action_failure = Some(error);
        }
        let graph = match actions::parse_actions(&output.stdout) {
            Ok(graph) => graph,
            Err(_) if action_failure.is_some() => Default::default(),
            Err(err) => return Err(err),
        };
        for target in &mut targets {
            target.apply_actions(graph.actions_for(target));
            if action_failure.is_some() {
                target.actions_incomplete |= target.is_kotlin || target.is_android();
            }
        }
    }

    let failed_targets: FxHashSet<String> = bep_summary.failed_targets.iter().cloned().collect();
    if delta.is_some() && (!output.status.success() || action_failure.is_some()) {
        // A partial extraction cannot certify the unchanged targets.
        return extract_full(bazel, root, options, hashes);
    }
    if let Some(delta) = delta.take() {
        targets = delta.merge(targets);
    }
    // Retain the resolved inputs for the next compatible snapshot.
    let mut project = match model::prepare_project_config(
        root,
        &info.execution_root,
        targets.clone(),
        &failed_targets,
    ) {
        Ok(project) => project,
        Err(_) if incremental => return extract_full(bazel, root, options, hashes),
        Err(err) => return Err(err),
    };

    if !output.status.success() {
        for failed in &bep_summary.failed_targets {
            options.report_warn(&format!(
                "Warning: Bazel target {failed} failed to build during sync"
            ));
        }
        let detail = tool::error_lines(BuildTool::Bazel, &output);
        let mut error = if detail.is_empty() {
            format!("Bazel exited with {}", output.status)
        } else {
            detail
        };
        if let Some(aquery_err) = action_failure.take() {
            error.push('\n');
            error.push_str(&aquery_err);
        }
        project.config.failed_builds.push(FailedBuild {
            path: ".".to_owned(),
            error,
            unresolved_only: false,
            downloads: download::failures(BuildTool::Bazel, &output, root, options),
        });
    } else if let Some(error) = action_failure {
        project.config.failed_builds.push(FailedBuild {
            path: ".".to_owned(),
            error,
            unresolved_only: false,
            downloads: Vec::new(),
        });
    }

    if incremental && !project.config.is_complete() {
        drop(project);
        return extract_full(bazel, root, options, hashes);
    }
    let config = project.commit(root)?;
    if config.is_complete() {
        snapshot.store(root, targets, options);
    }
    Ok(Extracted {
        config,
        raw_output: None,
    })
}

fn find_bazel(root: &Path, options: &SyncOptions) -> Result<PathBuf, SyncError> {
    tool::find_system_tool(BuildSystem::Bazel, options.sync_environment(), root)
        .ok_or(SyncError::NoBazel)
}

fn query_bazel_info(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
) -> Result<BazelInfo, SyncError> {
    let mut cmd = Command::new(bazel);
    cmd.current_dir(root)
        .args(["info", "release", "execution_root"]);
    let output = tool::run(&mut cmd, BuildTool::Bazel, options)?;
    if !output.status.success() {
        if let Some(net_err) = download::failure(BuildTool::Bazel, &output, root, options) {
            return Err(net_err);
        }
        let detail = tool::error_lines(BuildTool::Bazel, &output);
        let detail = if detail.is_empty() {
            format!(
                "`bazel info release execution_root` exited with {}",
                output.status
            )
        } else {
            detail
        };
        return Err(SyncError::BazelFailed(detail));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_bazel_info(&text)
}

fn parse_bazel_info(stdout: &str) -> Result<BazelInfo, SyncError> {
    let mut execution_root: Option<PathBuf> = None;
    let mut major_version: Option<u32> = None;
    let mut non_empty_lines = Vec::new();

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        non_empty_lines.push(line);
        if let Some(val) = line.strip_prefix("execution_root:") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                execution_root = Some(PathBuf::from(trimmed));
            }
        } else if let Some(val) = line.strip_prefix("release:") {
            major_version = parse_release_major(val.trim());
        }
    }

    let execution_root = execution_root
        .or_else(|| {
            // Single-line output fallback (e.g. `bazel info execution_root` without key prefix).
            (non_empty_lines.len() == 1 && !non_empty_lines[0].contains(": "))
                .then(|| PathBuf::from(non_empty_lines[0]))
        })
        .map(|p| vlie_project_model::trust::strip_verbatim_prefix(&p))
        .ok_or_else(|| {
            SyncError::ParseError(
                "`bazel info release execution_root` did not report execution_root".to_owned(),
            )
        })?;

    Ok(BazelInfo {
        execution_root,
        major_version,
    })
}

fn parse_release_major(release: &str) -> Option<u32> {
    let rest = release.strip_prefix("release ").unwrap_or(release).trim();
    let major = rest.split('.').next()?;
    major.parse().ok()
}

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// Owned temporary directory removed on drop (used for per-run BEP files).
struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for _ in 0..64 {
            let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("vlie-bazel-{prefix}-{pid}-{nanos}-{seq}"));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to create unique temporary directory for Bazel sync",
        ))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Write the bundled aspect repository into a stable, content-addressed cache
/// directory so subsequent `--offline` (`--nofetch`) syncs reuse the exact
/// same path without invalidating Bazel's repository cache.
fn prepare_aspect_repo(aspect_text: &str, options: &SyncOptions) -> Result<PathBuf, SyncError> {
    let hash = blake3::hash(aspect_text.as_bytes()).to_hex();
    let dir = options.cache_root().join("bazel-aspect").join(&hash[..16]);
    fs::create_dir_all(&dir)?;

    write_if_changed(&dir.join("REPO.bazel"), "")?;
    write_if_changed(&dir.join("WORKSPACE"), "")?;
    write_if_changed(&dir.join("BUILD.bazel"), "")?;
    write_if_changed(&dir.join("vlie_aspect.bzl"), aspect_text)?;
    Ok(dir)
}

fn write_if_changed(path: &Path, content: &str) -> std::io::Result<()> {
    if let Ok(existing) = fs::read_to_string(path)
        && existing == content
    {
        return Ok(());
    }
    match vlie_runtime::fs::write_atomic(path, |file| file.write_all(content.as_bytes())) {
        Err(_) if fs::read_to_string(path).is_ok_and(|existing| existing == content) => Ok(()),
        result => result,
    }
}

/// One `bazel build` that runs the bundled aspect over a workspace.
#[derive(Copy, Clone)]
struct AspectBuild<'a> {
    bazel: &'a Path,
    root: &'a Path,
    /// The repository that holds the bundled aspect.
    aspect_dir: &'a Path,
    repo_mode: AspectRepoMode,
    aspect_name: &'a str,
    target_patterns: &'a [&'a str],
    /// The file Bazel writes its build events to.
    bep_path: &'a Path,
}

impl AspectBuild<'_> {
    fn run(&self, options: &SyncOptions) -> Result<Output, SyncError> {
        let (repo_flag, repo_prefix) = match self.repo_mode {
            AspectRepoMode::Inject => (
                format!(
                    "--inject_repository={ASPECT_REPO_NAME}={}",
                    self.aspect_dir.display()
                ),
                "@",
            ),
            AspectRepoMode::OverrideApparent => (
                format!(
                    "--override_repository={ASPECT_REPO_NAME}={}",
                    self.aspect_dir.display()
                ),
                "@",
            ),
            AspectRepoMode::OverrideCanonical => (
                format!(
                    "--override_repository={ASPECT_REPO_NAME}={}",
                    self.aspect_dir.display()
                ),
                "@@",
            ),
        };
        let aspect_spec = format!(
            "{repo_prefix}{ASPECT_REPO_NAME}//:vlie_aspect.bzl%{}",
            self.aspect_name
        );
        let mut cmd = Command::new(self.bazel);
        cmd.current_dir(self.root)
            .arg("build")
            .arg(repo_flag)
            .arg(format!("--aspects={aspect_spec}"))
            .arg("--output_groups=vlie_info,vlie_artifacts")
            .arg("--remote_download_outputs=all")
            .arg("--keep_going")
            .arg(format!(
                "--build_event_json_file={}",
                self.bep_path.display()
            ));
        if options.offline {
            cmd.arg("--nofetch");
        }
        cmd.arg("--");
        cmd.args(self.target_patterns);
        tool::run(&mut cmd, BuildTool::Bazel, options)
    }
}

fn unrecognized_inject_flag(output: &Output) -> bool {
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr.contains("Unrecognized option: --inject_repository")
        || stderr.contains("Unknown option: --inject_repository")
}
