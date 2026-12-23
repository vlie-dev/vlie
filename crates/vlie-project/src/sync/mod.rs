// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system sync: extract full project model via Gradle/Maven, the only
//! build tools `vlie sync` reads (ADR-0532).

pub mod capture;
mod config;
mod gradle;
mod hashes;
mod inputs;
mod jdk;
#[cfg(all(test, unix))]
mod jdk_sync_tests;
#[cfg(all(test, unix))]
mod jdk_tests;
mod maven;
mod nested;
mod options;
mod process;
mod refinement;
mod run;
mod tool;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use config::{
    ClasspathItem, CompilationConfig, CompilerConfig, CompilerOutput, DependencyConfig,
    DependencyRef, FailedBuild, JavaModulePlacement, ModuleConfig, ModuleCoordinates,
    ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig, ProjectConfigError, SourceRootConfig,
    excluded_by, load_project_config, write_project_config,
};
pub use gradle::{InitScript, bundled_gradle_init_script};
pub use hashes::collect_build_file_hashes;
pub use options::BuildTool as BuildSystemOverride;
pub use options::{BuildTool, CaptureMode, DEFAULT_BUILD_TIMEOUT, SyncError, SyncOptions};
pub use refinement::ModelViolation;

use inputs::BuildFiles;
use run::{RunRecord, RunState, SyncLockGuard, SyncRequest, acquire_sync_lock};

use crate::wrapper::BuildSystem;

/// The most times one sync runs its build tool: once, and once more when a
/// build file changed while the first run read them.
const MAX_SYNC_ATTEMPTS: usize = 2;

struct Extracted {
    config: ProjectConfig,
    raw_output: Option<PathBuf>,
}

#[cfg(test)]
fn sync_alone(
    root: &Path,
    options: &SyncOptions,
    extract: impl FnOnce() -> Result<Extracted, SyncError>,
) -> Result<ProjectConfig, SyncError> {
    ensure_workspace_trusted(
        root,
        options,
        build_tool_display(
            selected_build_system(root, options.build_system, None),
            None,
        ),
    )?;
    let _lock = acquire_sync_lock(root)?;
    let kept = if options.resync {
        config::discard_project_config(root)?
    } else {
        Vec::new()
    };
    let extracted = extract()?;
    let mut model = extracted.config;
    if !kept.is_empty() {
        model.working_set = kept;
    }
    let model = config::write_synced(root, model)?;
    if let Some(raw) = extracted.raw_output {
        let _ = fs::remove_file(raw);
    }
    Ok(model)
}

/// Whether pre-answer model staleness checking may invoke a build sync
/// (REQ-0678).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SyncCheckMode {
    /// Compare build-file hashes and automatically sync trusted workspaces when
    /// build files changed since the last sync.
    AutoSync,
    /// Skip checking build-file hashes and answer from the last synced model
    /// (`--no-sync`).
    NoSync,
}

/// Outcome of [`ensure_model_current`] before a CLI or MCP call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelSyncOutcome {
    /// The check was skipped because `--no-sync` was requested.
    Skipped,
    /// The workspace has never been synced (`.vlie/project.json` does not exist).
    NotSynced,
    /// The existing `.vlie/project.json` matches the current build files (or
    /// predates build-file hash recording).
    Current,
    /// Build files changed and an automatic sync succeeded.
    Synced {
        /// Number of modules written to `.vlie/project.json`.
        modules: usize,
    },
    /// Build files changed and the automatic sync failed; the failure has been
    /// cached for these hashes and callers answer from the last synced model.
    SyncFailed {
        /// Reason the sync failed, and why the failure couldn't be recorded
        /// when it couldn't.
        error: String,
    },
    /// Build files still match the hashes of a previously failed sync; no new
    /// sync ran and callers answer from the last synced model.
    FailedSyncCached {
        /// Reason recorded from the failed sync.
        error: String,
    },
}

/// Format the exact user-facing trust refusal message for `root` (REQ-0757).
pub fn untrusted_refusal(root: &Path) -> String {
    let published = load_project_config(root).ok().flatten();
    let build_system = selected_build_system(root, None, published.as_ref());
    let build_tool = build_tool_display(
        build_system,
        published.as_ref().and_then(|c| c.build_system.as_deref()),
    );
    format!("vlie: {}", SyncError::Untrusted { build_tool })
}

/// Single trust gate invoked before any Gradle, Maven, or wrapper process runs
/// (REQ-0756).
pub(crate) fn ensure_workspace_trusted(
    root: &Path,
    options: &SyncOptions,
    build_tool: &'static str,
) -> Result<(), SyncError> {
    let in_user_list = |candidate: &Path| -> bool {
        match options.trust_config_dir.as_deref() {
            Some(dir) => crate::trust::is_workspace_trusted_in(candidate, Some(dir)),
            None => crate::trust::is_workspace_trusted(candidate),
        }
    };
    let is_root_trusted = |candidate: &Path| -> bool {
        match options.trust_policy {
            crate::TrustPolicy::ClientTrusted => {
                crate::trust::same_canonical_root(candidate, &options.project_dir)
                    || in_user_list(candidate)
            }
            crate::TrustPolicy::ClientUntrusted => false,
            crate::TrustPolicy::UserList => in_user_list(candidate),
        }
    };

    if is_root_trusted(root) {
        return Ok(());
    }
    // A nested build inherits the trust of `options.project_dir`, whether or
    // not the outer model references it, when its canonical root stays inside
    // `options.project_dir` without crossing into a separate VCS root.
    if !crate::trust::same_canonical_root(root, &options.project_dir)
        && crate::trust::is_nested_under_canonical(root, &options.project_dir)
        && !crate::trust::has_nested_vcs_root(root, &options.project_dir)
        && is_root_trusted(&options.project_dir)
    {
        return Ok(());
    }
    Err(SyncError::Untrusted { build_tool })
}

/// Check whether `.vlie/project.json` matches the workspace's current build
/// files, automatically running a locked sync in a trusted workspace when
/// hashes differ (REQ-0678, REQ-0756, REQ-0757).
///
/// - Never-synced workspaces (no `.vlie/project.json`) return
///   [`ModelSyncOutcome::NotSynced`] and refuse nothing.
/// - Legacy `.vlie/project.json` files without recorded `build_files` hashes
///   return [`ModelSyncOutcome::Current`] until the next explicit `vlie sync`.
/// - When hashes differ in an untrusted workspace, returns
///   `Err(SyncError::Untrusted { .. })` immediately without acquiring locks or
///   starting a build process.
/// - Serializes concurrent callers on `.vlie/sync.lock` and re-checks hashes
///   after acquiring the lock so two callers never run two syncs.
/// - Syncs with the tool the published model was synced with, so a root that
///   holds both tools' files keeps the one the user chose.
/// - Answers from the failure `.vlie/sync-run.json` records while the build
///   files it failed on are unchanged, so repeated calls against an unchanged
///   broken build run only one sync.
///
/// # Errors
///
/// Returns [`SyncError::Untrusted`] if build files changed in an untrusted
/// workspace, or [`SyncError::IoError`] if locking `.vlie/sync.lock` fails.
pub fn ensure_model_current(
    root: &Path,
    options: &SyncOptions,
    mode: SyncCheckMode,
) -> Result<ModelSyncOutcome, SyncError> {
    if mode == SyncCheckMode::NoSync {
        return Ok(ModelSyncOutcome::Skipped);
    }
    let Ok(Some(config)) = load_project_config(root) else {
        return Ok(ModelSyncOutcome::NotSynced);
    };
    let Some(recorded) = config.build_files.as_ref() else {
        return Ok(ModelSyncOutcome::Current);
    };
    let current = hashes::collect_build_file_hashes(root, Some(&config));
    if current == *recorded {
        return Ok(ModelSyncOutcome::Current);
    }

    let build_tool = build_tool_display(
        selected_build_system(root, options.build_system, Some(&config)),
        config.build_system.as_deref(),
    );
    ensure_workspace_trusted(root, options, build_tool)?;

    let sync_lock = acquire_sync_lock(root)?;
    let published = load_project_config(root)?;
    let current = hashes::collect_build_file_hashes(root, published.as_ref());
    if let Some(latest) = published.as_ref()
        && latest.build_files.as_ref() == Some(&current)
    {
        return Ok(ModelSyncOutcome::Current);
    }
    if let Some(RunRecord {
        build_files,
        state: RunState::Failed { error },
        ..
    }) = run::load_run(root)
        && build_files == current
    {
        return Ok(ModelSyncOutcome::FailedSyncCached { error });
    }

    let build_system = selected_build_system(root, options.build_system, published.as_ref());
    match run_sync(&sync_lock, root, options, build_system, published) {
        Ok(new_config) => Ok(ModelSyncOutcome::Synced {
            modules: new_config.modules.len(),
        }),
        Err(err) if err.is_untrusted() => Err(err),
        Err(err) => Ok(ModelSyncOutcome::SyncFailed {
            error: err.to_string(),
        }),
    }
}

/// Sync the project with the build tool `options` names, else the one the
/// workspace was last synced with, else the one its files name, with every
/// complete build nested inside it synced by its own tool and merged
/// (REQ-9762).
///
/// Checks workspace trust before preparing any capture plugin or running any
/// build tool (REQ-0756), serializes concurrent syncs via `.vlie/sync.lock`,
/// and builds the whole model in memory, so `.vlie/project.json` is written
/// once, with every nested build merged and the xxHash3 hashes of the build
/// files the build tool read (REQ-0678). A sync that waited on the lock for
/// an equal sync takes that sync's result and runs no build. A failure
/// leaves the last `.vlie/project.json` as it was and is recorded, with the
/// hashes it failed on, in `.vlie/sync-run.json`.
///
/// # Errors
///
/// Returns [`SyncError::NoBuild`] when no Gradle or Maven build exists,
/// [`SyncError::Untrusted`] when the workspace is untrusted, or the underlying
/// build tool / I/O error.
pub fn sync(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_locked(root, options, None)
}

/// Sync the build at `root` with Gradle, whatever tool its files name, as
/// [`sync`] does: trust-gated, under `.vlie/sync.lock`, and published once
/// with its build-file hashes.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Gradle build.
pub fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_locked(root, options, Some(BuildSystem::Gradle))
}

/// Sync the build at `root` with Maven, whatever tool its files name, as
/// [`sync`] does: trust-gated, under `.vlie/sync.lock`, and published once
/// with its build-file hashes.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Maven build.
pub fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_locked(root, options, Some(BuildSystem::Maven))
}

/// One sync of the build at `root`, with the tool `fixed` or the one
/// [`selected_build_system`] picks, holding `.vlie/sync.lock` from before the
/// tool starts until the model is published.
fn sync_locked(
    root: &Path,
    options: &SyncOptions,
    fixed: Option<BuildSystem>,
) -> Result<ProjectConfig, SyncError> {
    options.check_cancelled()?;
    let select = |published: Option<&ProjectConfig>| {
        fixed.unwrap_or_else(|| selected_build_system(root, options.build_system, published))
    };
    let build_system = select(load_project_config(root).ok().flatten().as_ref());
    if build_system == BuildSystem::Unknown && !options.resync {
        return Err(SyncError::NoBuild);
    }
    ensure_workspace_trusted(root, options, build_tool_display(build_system, None))?;

    // The last run as this sync found it on arrival: a run that ends between
    // here and the lock is one this sync waited for.
    let seen = run::load_run(root);
    let sync_lock = acquire_sync_lock(root)?;
    options.check_cancelled()?;
    let published = load_project_config(root).ok().flatten();
    let build_system = select(published.as_ref());
    let request = SyncRequest::of(build_system, options);
    if let Some(outcome) = ended_while_waiting(root, seen.as_ref(), &request, published.as_ref()) {
        return outcome;
    }
    run_sync(&sync_lock, root, options, build_system, published)
}

/// The result of a sync that ended at `root` while this one waited for the
/// lock, when it stands for this one: it made the request `request`, and the
/// build files are still the ones its result is for. `seen` is the last run
/// this sync found on arrival and `published` the model on disk now.
///
/// A sync that arrives after the last run ended waited for none, so it runs
/// its own build: asking again is how a user refreshes a model whose build
/// files didn't change.
fn ended_while_waiting(
    root: &Path,
    seen: Option<&RunRecord>,
    request: &SyncRequest,
    published: Option<&ProjectConfig>,
) -> Option<Result<ProjectConfig, SyncError>> {
    let last = run::load_run(root)?;
    let ended_since_arrival =
        last.ended() && seen.is_none_or(|seen| seen.run != last.run || !seen.ended());
    if !ended_since_arrival || last.request != *request {
        return None;
    }
    let current = hashes::collect_build_file_hashes(root, published);
    match last.state {
        RunState::Running => None,
        RunState::Published => published
            .filter(|model| model.build_files.as_ref() == Some(&current))
            .cloned()
            .map(Ok),
        RunState::Failed { error } => {
            (last.build_files == current).then_some(Err(SyncError::Repeated(error)))
        }
    }
}

/// One sync of the build at `root` with `build_system`'s tool, from the
/// snapshot of its build files to the published model. The caller holds
/// `sync_lock` and has checked that `root` is trusted; `published` is the
/// model on disk.
///
/// A build tool reads the build files over minutes, so a file can change
/// under it. The model of such a run describes neither the files as they
/// were nor as they are, so it is discarded and the build runs once more,
/// with every file the discarded model named in its snapshot; a second
/// change fails the sync and records nothing, so the next call tries again
/// (REQ-0678).
fn run_sync(
    sync_lock: &SyncLockGuard,
    root: &Path,
    options: &SyncOptions,
    build_system: BuildSystem,
    published: Option<ProjectConfig>,
) -> Result<ProjectConfig, SyncError> {
    // The model that names the build files an attempt snapshots: the one on
    // disk, then the one the attempt before it built.
    options.check_cancelled()?;
    let mut names_inputs = published;
    ensure_workspace_trusted(root, options, build_tool_display(build_system, None))?;
    let kept_working_set = if options.resync {
        config::discard_project_config(root)?
    } else {
        Vec::new()
    };
    if build_system == BuildSystem::Unknown {
        return Err(SyncError::NoBuild);
    }
    let (options, uncaptured) = with_capture(options, build_system)?;
    if matches!(uncaptured, Some(Uncaptured::Disabled)) {
        options.report_info(
            "Build compiler diagnostics are not captured (capture is off); \
             run a sync with capture on to collect them.",
        );
    }
    for _ in 0..MAX_SYNC_ATTEMPTS {
        let mut flight = InFlight::starting();
        let built = build_model(
            root,
            &options,
            build_system,
            names_inputs.clone(),
            None,
            &mut flight,
        )
        .and_then(|mut config| {
            options.check_cancelled()?;
            if !kept_working_set.is_empty() {
                config.working_set.clone_from(&kept_working_set);
            }
            for module in &config.modules {
                if !module.unresolved_dependencies.is_empty() {
                    config.failed_builds.push(FailedBuild {
                        path: module.path.clone().unwrap_or_else(|| module.id.clone()),
                        error: format!(
                            "Could not resolve {}",
                            module.unresolved_dependencies.join(", ")
                        ),
                    });
                }
            }
            publish(sync_lock, root, config, &flight)
        });
        match built {
            Ok(Built::Published(config)) => {
                flight.settle_published();
                for module in &config.modules {
                    for dep in &module.unresolved_dependencies {
                        options.report_warn(&format!(
                            "Warning: module {} could not resolve dependency {dep}",
                            module.id,
                        ));
                    }
                }
                if let Some(kit) = &options.capture {
                    capture::collect(root, &config, kit);
                } else if let Some(uncaptured) = uncaptured {
                    // A sync with no plugin can't tell whether its compile
                    // ran, so the last capture may be older than the code;
                    // it is replaced by a record that says why the capture
                    // is absent: turned off, or a plugin that didn't build.
                    let synced_at = config.synced_at.clone();
                    capture::write_captured(
                        root,
                        &match uncaptured {
                            Uncaptured::Disabled => capture::CapturedModel::disabled(synced_at),
                            Uncaptured::Failed(reason) => {
                                capture::CapturedModel::without_plugin(synced_at, reason)
                            }
                        },
                    );
                }
                return Ok(config);
            }
            Ok(Built::Stale(config)) => {
                flight.discard();
                names_inputs = Some(config);
            }
            Err(err) => return Err(flight.record_failure(err)),
        }
    }
    Err(SyncError::BuildFilesChanged)
}

/// Why a sync's compiles run with no capture.
#[derive(Debug, PartialEq, Eq)]
enum Uncaptured {
    /// The sync was asked to capture nothing ([`CaptureMode::Disabled`]).
    Disabled,
    /// The capture plugin couldn't be built, for this reason.
    Failed(String),
}

/// `options` with the capture kit the sync's compiles run with, so what the
/// build's javac reports reaches the model (ADR-0592), and why the compiles
/// run uncaptured when they do: capture is off, which builds no plugin and
/// leaves a kit the caller made out too, or no kit could be built.
fn with_capture(
    options: &SyncOptions,
    build_system: BuildSystem,
) -> Result<(SyncOptions, Option<Uncaptured>), SyncError> {
    let mut options = options.clone();
    if options.capture_mode == CaptureMode::Disabled {
        options.capture = None;
        return Ok((options, Some(Uncaptured::Disabled)));
    }
    let mut uncaptured = None;
    if options.capture.is_none() {
        let build_tool = match build_system {
            BuildSystem::Maven => BuildTool::Maven,
            _ => BuildTool::Gradle,
        };
        options.capture = match jdk::find(&options.project_dir, build_tool, &options)? {
            Err(miss) => {
                uncaptured = Some(Uncaptured::Failed(format!(
                    "no JDK was found to build the capture plugin: {miss}"
                )));
                None
            }
            Ok(home) => capture::CaptureKit::prepare(&home).or_else(|| {
                uncaptured = Some(Uncaptured::Failed(format!(
                    "the capture plugin didn't build with the JDK at {}",
                    home.display()
                )));
                None
            }),
        };
    }
    Ok((options, uncaptured))
}

/// One build root a sync's model is read from, the outermost or a nested
/// one, from the snapshot of its build files until the model is published.
struct BuildInFlight {
    root: PathBuf,
    /// The lock on a nested root, which the sync holds beside the outermost
    /// root's so no direct sync of the nested build reads or removes its raw
    /// model meanwhile. The caller holds the outermost root's.
    _lock: Option<SyncLockGuard>,
    /// The model that names the build files the walk alone doesn't find: the
    /// one published at this root when the sync began, or the one an
    /// attempt before this one built.
    names_inputs: Option<ProjectConfig>,
    /// The build files as they were before the build tool started.
    inputs: BuildFiles,
    /// The run's record at this root.
    record: RunRecord,
    /// The raw model file a Gradle build leaves until the model is
    /// published.
    raw_output: Option<PathBuf>,
    /// The finished nested model, for another parent that references it.
    model: Option<ProjectConfig>,
}

/// The builds one attempt of a sync reads its model from, the outermost
/// first. Nothing of the model is in `.vlie/project.json` yet, so a reader
/// that arrives while the sync runs still sees the last published model and
/// its hashes, and waits on `.vlie/sync.lock` (REQ-0678).
pub(super) struct InFlight {
    /// When the attempt began, before any build file was read.
    started: SystemTime,
    /// Whether a build's model was recovered from an interrupted run, which
    /// began before `started`.
    recovered: bool,
    builds: Vec<BuildInFlight>,
}

impl InFlight {
    /// An attempt that begins now.
    pub(super) fn starting() -> Self {
        Self {
            started: SystemTime::now(),
            recovered: false,
            builds: Vec::new(),
        }
    }

    /// An earlier visit to a build that more than one parent references.
    fn visited(&self, root: &Path) -> Option<&BuildInFlight> {
        self.builds
            .iter()
            .find(|build| crate::trust::same_canonical_root(&build.root, root))
    }

    /// Whether the model describes the build files as they are: each build's
    /// files are still what its tool began with, by their digests, and every
    /// file of `after`, the files the finished model names, that no build's
    /// snapshot held is older than the attempt. A recovered model began
    /// before the attempt, so nothing vouches for such a file beside it.
    fn inputs_held(&self, after: &BuildFiles) -> bool {
        let unchanged = self.builds.iter().all(|build| {
            BuildFiles::read(&build.root, build.names_inputs.as_ref()) == build.inputs
        });
        let snapshots = self.builds.iter().map(|build| &build.inputs);
        unchanged
            && if self.recovered {
                after.held_by(snapshots)
            } else {
                after.unheld_older_than(snapshots, self.started)
            }
    }

    /// The model is published: each raw model goes, the outermost root's
    /// record says so, and a nested root, which got no model of its own,
    /// keeps no record.
    ///
    /// The model on disk is the result, and the record only tells a sync
    /// that waited for this one that it may take it. A record that can't be
    /// rewritten is therefore removed, so the waiting sync runs its own
    /// build; one that can't be removed either stays `running`, which no
    /// sync takes for a result and, with the raw models gone, no sync
    /// recovers from.
    fn settle_published(self) {
        for (index, build) in self.builds.iter().enumerate() {
            if let Some(raw_output) = &build.raw_output {
                let _ = fs::remove_file(raw_output);
            }
            let published = build.record.in_state(RunState::Published);
            if index > 0 || run::write_run(&build.root, &published).is_err() {
                run::remove_run(&build.root);
            }
        }
    }

    /// The model is discarded: no raw model of the attempt may stand in for
    /// a build run.
    fn discard(&self) {
        for raw_output in self.builds.iter().filter_map(|b| b.raw_output.as_ref()) {
            let _ = fs::remove_file(raw_output);
        }
    }

    /// Record that the sync failed with `err` on the build files the
    /// outermost build began with, and return the error the sync ends with:
    /// `err`, or one that also says the record couldn't be written. A model
    /// that broke a rule is discarded with its raw models, which a later
    /// sync would otherwise recover into the same model. A
    /// refusal or a sync that never read a build is no failure of the build,
    /// so it is recorded nowhere.
    fn record_failure(self, err: SyncError) -> SyncError {
        if err.is_untrusted() || matches!(err, SyncError::NoBuild) {
            return err;
        }
        let Some(outermost) = self.builds.first() else {
            return err;
        };
        if matches!(err, SyncError::InvalidModel(_)) {
            self.discard();
        }
        let failed = outermost.record.in_state(RunState::Failed {
            error: err.to_string(),
        });
        match run::write_run(&outermost.root, &failed) {
            Ok(()) => err,
            Err(record_error) => SyncError::FailureUnrecorded {
                failure: err.to_string(),
                record_error,
            },
        }
    }
}

/// What became of a model a sync built.
enum Built {
    /// It was written as `.vlie/project.json`.
    Published(ProjectConfig),
    /// A build file changed while it was built, so nothing was written. It
    /// still names the build files the next attempt snapshots.
    Stale(ProjectConfig),
}

/// Write `config` as the model of `root`: the one write of
/// `.vlie/project.json` a sync makes, with the hashes of the build files the
/// model names (REQ-0678), made while `_sync_lock` is held. Nothing is
/// written when a build file changed since a build of `flight` read it.
///
/// The hashes are read before the builds' snapshots are checked, so a file
/// that changes after the check is published under the digest the build
/// read, and the next check finds it stale.
fn publish(
    _sync_lock: &SyncLockGuard,
    root: &Path,
    mut config: ProjectConfig,
    flight: &InFlight,
) -> Result<Built, SyncError> {
    let after = BuildFiles::read(root, Some(&config));
    if !flight.inputs_held(&after) {
        return Ok(Built::Stale(config));
    }
    config.build_files = Some(after.hashes);
    Ok(Built::Published(config::write_synced(root, config)?))
}

/// Extract the model of the build at `root` with `build_system`'s tool and
/// merge every build nested in it, all in memory, as one build of `flight`.
/// `names_inputs` is the model that names the build files to snapshot, the
/// one on disk at `root` or the one an earlier attempt built, and `lock` the
/// root's own lock where the caller doesn't hold it.
///
/// The build files are snapshotted and the run recorded before the tool
/// starts. A Gradle build's raw model stays on disk for the sync that
/// publishes the model to remove, and one an earlier run left stands in for
/// this run's only when that run made the same request over the same build
/// files, by their digests.
fn build_model(
    root: &Path,
    options: &SyncOptions,
    build_system: BuildSystem,
    names_inputs: Option<ProjectConfig>,
    lock: Option<SyncLockGuard>,
    flight: &mut InFlight,
) -> Result<ProjectConfig, SyncError> {
    if build_system == BuildSystem::Unknown {
        return Err(SyncError::NoBuild);
    }
    let inputs = BuildFiles::read(root, names_inputs.as_ref());
    let request = SyncRequest::of(build_system, options);
    let raw_output = (build_system == BuildSystem::Gradle).then(|| gradle::raw_output_path(root));
    let recover = matches!(
        (&raw_output, run::load_run(root)),
        (Some(raw_output), Some(last)) if !options.resync
                && raw_output.is_file()
                && last.state != RunState::Published
                && last.request == request
                && last.build_files == inputs.hashes
    );
    // The raw model goes before the record names this run's build files, so
    // no record ever vouches for a file another run wrote.
    if !recover && let Some(raw_output) = &raw_output {
        let _ = fs::remove_file(raw_output);
    }
    let record = RunRecord::starting(request, inputs.hashes.clone());
    run::write_run(root, &record).map_err(SyncError::RunUnrecorded)?;
    flight.recovered |= recover;
    let is_nested = lock.is_some();
    let active_build = flight.builds.len();
    flight.builds.push(BuildInFlight {
        root: root.to_path_buf(),
        _lock: lock,
        names_inputs,
        inputs,
        record,
        raw_output,
        model: None,
    });

    let extracted = match build_system {
        BuildSystem::Gradle => gradle::extract(root, options)?,
        BuildSystem::Maven => maven::extract(root, options)?,
        BuildSystem::Unknown => return Err(SyncError::NoBuild),
    };
    flight.builds[active_build].raw_output = extracted.raw_output;
    let mut config = extracted.config;
    nested::merge_nested_builds(root, &mut config, options, flight)?;
    if !is_nested {
        for warning in nested::confine_to_root(&mut config) {
            options.report_warn(&warning);
        }
    }
    if is_nested {
        flight.builds[active_build].model = Some(config.clone());
    }
    Ok(config)
}

/// The model of the nested build at `root`, with its own nested builds
/// merged, for the outer sync to merge into the model it publishes. It is
/// built in memory and writes no `.vlie/project.json` of its own.
///
/// The nested root is a build root a user can sync directly, so the outer
/// sync takes its `.vlie/sync.lock` too, after the trust check and before
/// anything is written there, and holds it until the outer model is
/// published. Locks are taken from the outer root inwards only, so two
/// syncs never wait on each other, and a root two outer builds both name is
/// locked once.
pub(super) fn build_nested_model(
    root: &Path,
    options: &SyncOptions,
    flight: &mut InFlight,
) -> Result<ProjectConfig, SyncError> {
    let build_system = resolve_build_system(root, options.build_system);
    if build_system == BuildSystem::Unknown {
        return Err(SyncError::NoBuild);
    }
    ensure_workspace_trusted(root, options, build_tool_display(build_system, None))?;
    if let Some(visited) = flight.visited(root) {
        return visited.model.clone().ok_or_else(|| {
            SyncError::Repeated(format!("the earlier sync of {} failed", root.display()))
        });
    }
    let lock = Some(acquire_sync_lock(root)?);
    ensure_workspace_trusted(root, options, build_tool_display(build_system, None))?;
    build_model(root, options, build_system, None, lock, flight)
}

/// The tool that syncs the build at `root`: the one `named` on the command
/// line, else the one the model `published` was synced with while `root`
/// still holds a build of that tool, else the one the files at `root` name.
/// A root that holds both tools' files so keeps the tool the user chose
/// for it (REQ-0678).
fn selected_build_system(
    root: &Path,
    named: Option<BuildSystemOverride>,
    published: Option<&ProjectConfig>,
) -> BuildSystem {
    if named.is_some() {
        return resolve_build_system(root, named);
    }
    match published.and_then(|model| model.build_system.as_deref()) {
        Some("maven") if root.join("pom.xml").exists() || has_maven_wrapper(root) => {
            BuildSystem::Maven
        }
        Some("gradle")
            if detect_build_system(root) == BuildSystem::Gradle || has_gradle_wrapper(root) =>
        {
            BuildSystem::Gradle
        }
        _ => detect_build_system_or_wrapper(root),
    }
}

fn resolve_build_system(root: &Path, named: Option<BuildSystemOverride>) -> BuildSystem {
    named
        .map(|bs| match bs {
            BuildSystemOverride::Gradle => BuildSystem::Gradle,
            BuildSystemOverride::Maven => BuildSystem::Maven,
        })
        .unwrap_or_else(|| detect_build_system_or_wrapper(root))
}

fn detect_build_system_or_wrapper(root: &Path) -> BuildSystem {
    match detect_build_system(root) {
        BuildSystem::Unknown => {
            if has_gradle_wrapper(root) {
                BuildSystem::Gradle
            } else if has_maven_wrapper(root) {
                BuildSystem::Maven
            } else {
                BuildSystem::Unknown
            }
        }
        other => other,
    }
}

fn build_tool_display(detected: BuildSystem, recorded_build_system: Option<&str>) -> &'static str {
    match detected {
        BuildSystem::Gradle => "Gradle",
        BuildSystem::Maven => "Maven",
        BuildSystem::Unknown => match recorded_build_system {
            Some("maven") => "Maven",
            _ => "Gradle",
        },
    }
}

fn detect_build_system(root: &Path) -> BuildSystem {
    if root.join("build.gradle.kts").exists()
        || root.join("build.gradle").exists()
        || root.join("settings.gradle.kts").exists()
        || root.join("settings.gradle").exists()
    {
        BuildSystem::Gradle
    } else if root.join("pom.xml").exists() {
        BuildSystem::Maven
    } else {
        BuildSystem::Unknown
    }
}

fn has_gradle_wrapper(root: &Path) -> bool {
    root.join("gradlew").exists() || root.join("gradlew.bat").exists()
}

fn has_maven_wrapper(root: &Path) -> bool {
    root.join("mvnw").exists() || root.join("mvnw.cmd").exists()
}

#[cfg(test)]
mod capture_mode_tests {
    use super::*;

    /// REQ-6951: a sync with capture off makes no capture kit, whether or
    /// not the caller handed it one, so no plugin is built and no compile is
    /// wrapped for it.
    #[test]
    fn capture_off_makes_and_keeps_no_kit() {
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: PathBuf::from("/dir"),
        };
        let mut options = SyncOptions::new(PathBuf::from("/p")).capture_mode(CaptureMode::Disabled);
        options.capture = Some(kit);
        let (options, uncaptured) = with_capture(&options);
        assert!(options.capture.is_none());
        assert_eq!(uncaptured, Some(Uncaptured::Disabled));
    }

    /// REQ-6951: capture on keeps the kit the caller made.
    #[test]
    fn capture_on_keeps_a_kit_it_was_given() {
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: PathBuf::from("/dir"),
        };
        let mut options = SyncOptions::new(PathBuf::from("/p"));
        options.capture = Some(kit.clone());
        let (options, uncaptured) = with_capture(&options);
        assert_eq!(options.capture, Some(kit));
        assert_eq!(uncaptured, None);
    }
}
