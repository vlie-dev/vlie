// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system sync: extract full project model via Gradle, Maven, or Bazel.

mod bazel;
mod build_inputs;
pub mod capture;
mod capture_policy;
mod completeness;
mod config;
mod fingerprint;
mod first;
mod flight;
mod freshness;
mod gradle;
mod hashes;
mod inputs;
mod inspection;
mod jdk;
#[cfg(all(test, unix))]
mod jdk_sync_tests;
#[cfg(all(test, unix))]
mod jdk_tests;
mod maven;
mod model_file;
mod nested;
mod options;
mod process;
mod refinement;
mod run;
mod template;
mod tool;

use std::path::{Path, PathBuf};

pub use build_inputs::BuildInputs;
pub use capture_policy::last_capture_mode;
pub use config::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, CompilerOutput,
    DependencyConfig, DependencyRef, FailedBuild, JavaModulePlacement, ModuleConfig,
    ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig, SourceFilter,
    SourceRootConfig, excluded_by,
};
pub use first::needs_first_sync;
pub use freshness::{Freshness, check_model, model_freshness, stale_anchors};
pub use gradle::{InitScript, bundled_gradle_init_script};
pub use hashes::{collect_build_file_hashes, is_build_input, referenced_build_inputs};
pub use inspection::{
    Launcher, LauncherInspection, ModelInspection, inspect_launcher, inspect_model,
};
pub use jdk::{LauncherJvm, inspect_launcher_jvm, inspect_launcher_jvm_in, selected_jdk_in};
pub use model_file::{ProjectConfigError, load_project_config, write_project_config};
pub use options::BuildTool as BuildSystemOverride;
pub use options::{
    BuildTool, CaptureMode, DEFAULT_BUILD_TIMEOUT, SyncError, SyncOptions, SyncStart,
};
pub use refinement::ModelViolation;

use flight::{BuildInFlight, InFlight};
use inputs::BuildFiles;
use run::{
    RunRecord, RunState, SyncLockGuard, SyncRequest, acquire_sync_lock, try_acquire_sync_lock,
};

use crate::wrapper::BuildSystem;

/// The most times one sync runs its build tool: once, and once more when a
/// build file changed while the first run read them.
const MAX_SYNC_ATTEMPTS: usize = 2;

#[derive(Debug)]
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
        model_file::discard_project_config(root)?
    } else {
        Vec::new()
    };
    let extracted = extract()?;
    let mut model = extracted.config;
    if !kept.is_empty() {
        model.working_set = kept;
    }
    let model = model_file::write_synced(root, model)?;
    if let Some(raw) = extracted.raw_output {
        gradle::remove_raw_files(&raw);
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
    /// Also initialize the model of a trusted Maven or Gradle project.
    AutoSyncIncludingFirst,
    /// Run no sync and answer from the last synced model (`--no-sync`), after
    /// comparing its build files to say whether it is stale.
    NoSync,
}

/// Outcome of [`ensure_model_current`] before a CLI or MCP call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelSyncOutcome {
    /// No sync ran because `--no-sync` was requested; the verdict says
    /// whether the model is stale, [`Freshness::Unknown`] without a model.
    Skipped(Freshness),
    /// No usable model was found and this check did not start a first sync.
    NotSynced,
    /// A build descriptor exists, but its first sync needs workspace trust.
    UntrustedUnsynced {
        /// Display name of the detected build tool.
        build_tool: &'static str,
    },
    /// The first automatic sync published a model.
    FirstSynced {
        /// Number of modules written to `.vlie/project.json`.
        modules: usize,
    },
    /// No build file of the existing `.vlie/project.json` changed, or nothing
    /// says whether one did.
    Current,
    /// Build files changed and an automatic sync succeeded.
    Synced {
        /// Number of modules written to `.vlie/project.json`.
        modules: usize,
    },
    /// An automatic sync failed. The failure is cached for these hashes
    /// when possible, and callers can answer with the available classpath.
    SyncFailed {
        /// Reason the sync failed, and why the failure couldn't be recorded
        /// when it couldn't.
        error: String,
        /// The build files changed since the last sync, none for a first sync.
        stale: Vec<PathBuf>,
    },
    /// Build files still match the hashes of a previously failed sync; no new
    /// sync ran and callers can answer with the available classpath.
    FailedSyncCached {
        /// Reason recorded from the failed sync.
        error: String,
        /// The build files changed since the last sync, none for a first sync.
        stale: Vec<PathBuf>,
    },
}

impl ModelSyncOutcome {
    /// The build files changed since the last sync when the caller answers
    /// from a stale model: under `--no-sync`, or after a sync that failed now
    /// or before. Empty otherwise.
    #[must_use]
    pub fn stale_build_files(&self) -> &[PathBuf] {
        match self {
            Self::Skipped(freshness) => freshness.changed(),
            Self::SyncFailed { stale, .. } | Self::FailedSyncCached { stale, .. } => stale,
            Self::NotSynced
            | Self::UntrustedUnsynced { .. }
            | Self::FirstSynced { .. }
            | Self::Current
            | Self::Synced { .. } => &[],
        }
    }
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
/// files and run a locked sync in a trusted workspace when hashes differ
/// or first-sync mode is enabled (REQ-0678, REQ-0756, REQ-0757).
///
/// - In [`SyncCheckMode::AutoSyncIncludingFirst`], a build descriptor with
///   no model triggers a first sync if trusted, or returns
///   [`ModelSyncOutcome::UntrustedUnsynced`] without running the build.
/// - Other workspaces without a usable model return [`ModelSyncOutcome::NotSynced`].
/// - A legacy `.vlie/project.json` without recorded `build_files` hashes is
///   stale when a build file is newer than its `synced_at`.
/// - Under [`SyncCheckMode::NoSync`], returns the verdict of
///   [`model_freshness`] and runs nothing.
/// - When hashes differ in an untrusted workspace, returns
///   `Err(SyncError::Untrusted { .. })` immediately without acquiring locks or
///   starting a build process.
/// - Serializes concurrent callers on `.vlie/sync.lock` and re-checks hashes
///   after acquiring the lock so two callers never run two syncs.
/// - Syncs with the tool the published model was synced with, so a root that
///   holds both tools' files keeps the one the user chose.
/// - Publishes the model a sync of the same build files stored for the
///   repository, without running a build tool, unless `options` asks to
///   resync (REQ-6223).
/// - Reuses the failure recorded in `.vlie/sync-run.json` while the build
///   files it failed on are unchanged.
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
        let freshness = load_project_config(root)
            .ok()
            .flatten()
            .map_or(Freshness::Unknown, |config| model_freshness(root, &config));
        return Ok(ModelSyncOutcome::Skipped(freshness));
    }
    let Ok(config) = load_project_config(root) else {
        return Ok(ModelSyncOutcome::NotSynced);
    };
    if let Some(config) = &config {
        if model_freshness(root, config).changed().is_empty() {
            return Ok(ModelSyncOutcome::Current);
        }
    } else if mode != SyncCheckMode::AutoSyncIncludingFirst
        || detect_build_system(root) == BuildSystem::Unknown
    {
        return Ok(ModelSyncOutcome::NotSynced);
    }

    let build_tool = build_tool_display(
        selected_build_system(root, options.build_system, config.as_ref()),
        config.as_ref().and_then(|c| c.build_system.as_deref()),
    );
    if let Err(error) = ensure_workspace_trusted(root, options, build_tool) {
        if config.is_none() && error.is_untrusted() {
            return Ok(ModelSyncOutcome::UntrustedUnsynced { build_tool });
        }
        return Err(error);
    }

    let sync_lock = acquire_sync_lock(root)?;
    let published = load_project_config(root)?;
    let current = hashes::collect_build_file_hashes(root, published.as_ref());
    // What a failure reports is what differs from the model it leaves in
    // use, which another sync may have published during the wait.
    let stale = match published.as_ref() {
        Some(latest) => match freshness::compare(root, latest, &current) {
            Freshness::Stale { changed } => changed,
            Freshness::Current | Freshness::Unknown => return Ok(ModelSyncOutcome::Current),
        },
        None => Vec::new(),
    };
    let build_system = selected_build_system(root, options.build_system, published.as_ref());
    let first_sync = config.is_none();
    // A sibling worktree's model of the same build files stands for a sync,
    // and for a failure recorded here too. `--resync` asks for the build.
    let configured = options.configured(root)?;
    if !options.resync {
        match template::reuse(&sync_lock, root, &configured, build_system) {
            Ok(Some(reused)) => {
                let modules = reused.modules.len();
                return Ok(if first_sync {
                    ModelSyncOutcome::FirstSynced { modules }
                } else {
                    ModelSyncOutcome::Synced { modules }
                });
            }
            Ok(None) => {}
            Err(err) => {
                return Ok(ModelSyncOutcome::SyncFailed {
                    error: err.to_string(),
                    stale,
                });
            }
        }
    }
    if let Some(RunRecord {
        build_files,
        request,
        state: RunState::Failed { error },
        ..
    }) = run::load_run(root)
        && build_files == current
        && request.same_settings(&configured)
    {
        return Ok(ModelSyncOutcome::FailedSyncCached { error, stale });
    }

    let build_tool = build_tool_display(
        build_system,
        published.as_ref().and_then(|c| c.build_system.as_deref()),
    );
    options.notify_start(SyncStart {
        build_tool,
        first_sync,
    });
    match run_sync(&sync_lock, root, options, build_system, published) {
        Ok(new_config) if first_sync => Ok(ModelSyncOutcome::FirstSynced {
            modules: new_config.modules.len(),
        }),
        Ok(new_config) => Ok(ModelSyncOutcome::Synced {
            modules: new_config.modules.len(),
        }),
        Err(err) if err.is_untrusted() => Err(err),
        Err(err) => Ok(ModelSyncOutcome::SyncFailed {
            error: err.to_string(),
            stale,
        }),
    }
}

/// Materialize `.vlie/project.json` for `root` from a sibling worktree's
/// build-fingerprint template without invoking any external build tool.
///
/// Returns `Ok(true)` when the workspace already has a current model or a
/// matching template was materialized on disk. Returns `Ok(false)` when the
/// workspace is untrusted, has no recognized build system, or no matching
/// template exists (so a real build sync is required).
///
/// # Errors
///
/// Returns [`SyncError`] if locking `.vlie/sync.lock` or writing the
/// materialized model fails.
pub fn try_reuse_template(root: &Path, options: &SyncOptions) -> Result<bool, SyncError> {
    if options.resync || !crate::is_workspace_trusted(root) {
        return Ok(false);
    }
    if let Ok(Some(config)) = load_project_config(root)
        && model_freshness(root, &config).changed().is_empty()
    {
        return Ok(true);
    }
    let Some(sync_lock) = try_acquire_sync_lock(root)? else {
        return Ok(false);
    };
    let published = load_project_config(root)?;
    if let Some(latest) = published.as_ref() {
        let current = hashes::collect_build_file_hashes(root, Some(latest));
        if matches!(
            freshness::compare(root, latest, &current),
            Freshness::Current | Freshness::Unknown
        ) {
            return Ok(true);
        }
    }
    let build_system = selected_build_system(root, options.build_system, published.as_ref());
    if build_system == BuildSystem::Unknown {
        return Ok(false);
    }
    let options = options.configured(root)?;
    Ok(template::reuse(&sync_lock, root, &options, build_system)?.is_some())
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

/// Sync the build at `root` with Bazel, whatever tool its files name, as
/// [`sync`] does: trust-gated, under `.vlie/sync.lock`, and published once
/// with its build-file hashes.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Bazel build.
pub fn sync_bazel(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_locked(root, options, Some(BuildSystem::Bazel))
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
    let configured = options.configured(root)?;
    let request = SyncRequest::of(build_system, &configured);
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
        model_file::discard_project_config(root)?
    } else {
        Vec::new()
    };
    if build_system == BuildSystem::Unknown {
        return Err(SyncError::NoBuild);
    }
    let base_options = options;
    for _ in 0..MAX_SYNC_ATTEMPTS {
        let configured = base_options.configured(root)?;
        let (options, uncaptured) = capture_policy::with_capture(&configured, build_system)?;
        if matches!(uncaptured, Some(capture_policy::Uncaptured::Disabled)) {
            options.report_info(capture_policy::DISABLED_NOTE);
        }
        let mut flight = InFlight::starting();
        // Read before the build reads the files, and checked against what it
        // published before a template is filed under it.
        let inputs = template::inputs(root, build_system, &options);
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
                        unresolved_only: false,
                    });
                }
            }
            if base_options.configured(root)?.settings != options.settings {
                return Ok(Built::Stale(config));
            }
            publish(sync_lock, root, config, &flight)
        });
        match built {
            Ok(Built::Published(config)) => {
                flight.settle_published();
                if let Some(inputs) = inputs {
                    template::store(root, &options, &inputs, &config);
                }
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
                    capture_policy::record(root, &options, &config, uncaptured);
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
    Ok(Built::Published(model_file::write_synced(root, config)?))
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
        gradle::remove_raw_files(raw_output);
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

    let scope = if is_nested {
        refinement::ExtractionScope::Nested
    } else {
        refinement::ExtractionScope::Root
    };
    let extracted = match build_system {
        BuildSystem::Gradle => gradle::extract(root, options, scope)?,
        BuildSystem::Maven => maven::extract(root, options)?,
        BuildSystem::Bazel => {
            bazel::extract(root, options, &flight.builds[active_build].inputs.hashes)?
        }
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
        Some("bazel") if has_bazel_workspace(root) => BuildSystem::Bazel,
        _ => detect_build_system_or_wrapper(root),
    }
}

fn resolve_build_system(root: &Path, named: Option<BuildSystemOverride>) -> BuildSystem {
    named
        .map(|bs| match bs {
            BuildSystemOverride::Gradle => BuildSystem::Gradle,
            BuildSystemOverride::Maven => BuildSystem::Maven,
            BuildSystemOverride::Bazel => BuildSystem::Bazel,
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
        BuildSystem::Bazel => "Bazel",
        BuildSystem::Unknown => match recorded_build_system {
            Some("maven") => "Maven",
            Some("bazel") => "Bazel",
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
    } else if has_bazel_workspace(root) {
        BuildSystem::Bazel
    } else {
        BuildSystem::Unknown
    }
}

pub(super) fn has_bazel_workspace(root: &Path) -> bool {
    crate::detector::has_bazel_workspace_marker(root)
}

fn has_gradle_wrapper(root: &Path) -> bool {
    root.join("gradlew").exists() || root.join("gradlew.bat").exists()
}

fn has_maven_wrapper(root: &Path) -> bool {
    root.join("mvnw").exists() || root.join("mvnw.cmd").exists()
}
