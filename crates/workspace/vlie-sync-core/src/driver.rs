// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generic build-sync driver parameterized over build-tool extractors.
//!
//! Concrete build-tool crates (`vlie-sync-maven`, `vlie-sync-gradle`,
//! `vlie-sync-bazel`) supply a [`SyncBackend`] implementation through the
//! top-level `vlie-sync-dispatch` facade so all three tool crates compile in parallel
//! without depending on one another.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vlie_project_model::model::{FailedBuild, MODEL_FEATURES, ProjectConfig};
use vlie_project_model::refinement::ExtractionScope;
use vlie_project_model::wrapper::BuildSystem;

use crate::capture_policy;
use crate::flight::{BuildInFlight, BuildOutcome, InFlight};
use crate::model_file::{self, load_project_config};
use crate::nested;
use crate::options::{SyncError, SyncOptions, SyncStart};
use crate::raw_files;
use crate::run::{
    self, RunRecord, RunState, SyncLockGuard, SyncRequest, await_sync_lock, try_acquire_sync_lock,
};
use crate::selection::{build_tool_display, detect_build_system, selected_build_system};
use crate::template;
use vlie_sync_inputs::freshness::{self, Freshness, StaleInput, model_freshness};
use vlie_sync_inputs::hashes;
use vlie_sync_inputs::inputs::BuildFiles;

/// The most times one sync runs its build tool: once, and once more when a
/// build file changed while the first run read them.
const MAX_SYNC_ATTEMPTS: usize = 2;

/// Extracted project model returned by a build-tool backend before publication.
#[derive(Debug)]
pub struct Extracted {
    /// Extracted model ready to merge and publish.
    pub config: ProjectConfig,
    /// Optional raw intermediate output path (e.g. `.vlie/sync-output.json`)
    /// retained until publication succeeds or the attempt is discarded.
    pub raw_output: Option<PathBuf>,
}

/// Build-tool extraction backend injected by the `vlie-sync-dispatch` sync dispatcher.
pub trait SyncBackend {
    /// Extract the model of the build at `root` using `build_system`.
    ///
    /// # Errors
    /// Returns [`SyncError`] if extraction fails or the tool is unsupported.
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: BuildSystem,
        scope: ExtractionScope,
        input_hashes: &BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError>;

    /// Package outer Maven `modules` before running a nested Gradle build at `nested_rel`.
    ///
    /// # Errors
    /// Returns [`SyncError`] if Maven packaging fails.
    fn package_maven_modules(
        &self,
        root: &Path,
        modules: &[String],
        nested_rel: &str,
        options: &SyncOptions,
    ) -> Result<(), SyncError> {
        let _ = (root, modules, nested_rel, options);
        Ok(())
    }
}

/// Run a single-build extraction directly under `.vlie/sync.lock` without
/// nested build merging. Used by focused tool unit tests.
///
/// # Errors
/// Returns [`SyncError`] if trust, locking, extraction, or publication fails.
pub fn sync_alone(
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
    let _lock = await_sync_lock(root, options)?;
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
    model.model_features = MODEL_FEATURES;
    let model = model_file::write_synced(root, model)?;
    if let Some(raw) = extracted.raw_output {
        raw_files::remove_raw_files(&raw);
    }
    Ok(model)
}

/// Whether pre-answer model staleness checking may invoke a build sync
/// (REQ-0678).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SyncCheckMode {
    /// Automatically sync trusted workspaces when their model is stale.
    AutoSync,
    /// Also initialize the model of a trusted Maven, Gradle or Bazel project.
    AutoSyncIncludingFirst,
    /// Run no sync and answer from the last synced model (`--no-sync`), after
    /// checking its freshness.
    NoSync,
}

/// Outcome of [`ensure_model_current_with`] before a CLI or MCP call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelSyncOutcome {
    /// No sync ran because `--no-sync` was requested or no build tool is
    /// available. The verdict says whether the model is stale,
    /// [`Freshness::Unknown`] without a model.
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
    /// The published model is current.
    Current,
    /// A stale model was refreshed successfully.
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
        /// Stale-model diagnostic inputs, none for a first sync.
        stale: Vec<StaleInput>,
    },
    /// Build files still match the hashes of a previously failed sync; no new
    /// sync ran and callers can answer with the available classpath.
    FailedSyncCached {
        /// Reason recorded from the failed sync.
        error: String,
        /// Stale-model diagnostic inputs, none for a first sync.
        stale: Vec<StaleInput>,
    },
}

impl ModelSyncOutcome {
    /// The stale-model diagnostic inputs when the caller answers from a
    /// stale model without a successful sync. Empty otherwise.
    #[must_use]
    pub fn stale_build_files(&self) -> &[StaleInput] {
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

/// The user-facing statement of the trust refusal for `root`. The caller
/// appends the remedies it offers (REQ-0757).
#[must_use]
pub fn untrusted_refusal(root: &Path) -> String {
    let published = load_project_config(root).ok().flatten();
    let build_system = selected_build_system(root, None, published.as_ref());
    let build_tool = build_tool_display(
        build_system,
        published.as_ref().and_then(|c| c.build_system.as_deref()),
    );
    format!("vlie: {}", SyncError::Untrusted { build_tool })
}

/// How to grant `dir` trust from a command line (REQ-0757). The directory
/// follows the command on its own, so no shell quoting rule applies to it.
#[must_use]
pub fn trust_grant_remedy(dir: &Path) -> String {
    format!(
        "to trust it, pass this directory to 'vlie trust --grant': {}",
        dir.display()
    )
}

/// Single trust gate invoked before any Gradle, Maven, or wrapper process runs
/// (REQ-0756).
///
/// # Errors
/// Returns [`SyncError::Untrusted`] if `root` is not trusted under `options`.
pub fn ensure_workspace_trusted(
    root: &Path,
    options: &SyncOptions,
    build_tool: &'static str,
) -> Result<(), SyncError> {
    if vlie_runtime::filesystem::is_confined() {
        return Err(SyncError::Untrusted { build_tool });
    }
    let in_user_list = |candidate: &Path| -> bool {
        match options.trust_config_dir.as_deref() {
            Some(dir) => vlie_project_model::trust::is_workspace_trusted_in(candidate, Some(dir)),
            None => vlie_project_model::trust::is_workspace_trusted(candidate),
        }
    };
    let is_root_trusted = |candidate: &Path| -> bool {
        match options.trust_policy {
            vlie_project_model::TrustPolicy::ClientTrusted => {
                vlie_project_model::trust::same_canonical_root(candidate, &options.project_dir)
                    || in_user_list(candidate)
            }
            vlie_project_model::TrustPolicy::ClientUntrusted => false,
            vlie_project_model::TrustPolicy::UserList => in_user_list(candidate),
        }
    };

    if is_root_trusted(root) {
        return Ok(());
    }
    // A nested build inherits the trust of `options.project_dir`, whether or
    // not the outer model references it, when its canonical root stays inside
    // `options.project_dir` without crossing into a separate VCS root.
    if !vlie_project_model::trust::same_canonical_root(root, &options.project_dir)
        && vlie_project_model::trust::is_nested_under_canonical(root, &options.project_dir)
        && !vlie_project_model::trust::has_nested_vcs_root(root, &options.project_dir)
        && is_root_trusted(&options.project_dir)
    {
        return Ok(());
    }
    Err(SyncError::Untrusted { build_tool })
}

/// Check whether `.vlie/project.json` matches the workspace's current build
/// files and current sync feature level, and run a locked sync using `backend`
/// when stale or first-sync mode is enabled (REQ-0678, REQ-0756, REQ-0757).
///
/// # Errors
///
/// Returns [`SyncError::Untrusted`] if the model is stale in an untrusted
/// workspace, [`SyncError::Cancelled`] if the caller cancels while another
/// sync holds the lock, or [`SyncError::IoError`] if locking
/// `.vlie/sync.lock` fails.
pub fn ensure_model_current_with(
    root: &Path,
    options: &SyncOptions,
    mode: SyncCheckMode,
    backend: &dyn SyncBackend,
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
        let freshness = model_freshness(root, config);
        if freshness == Freshness::Current {
            return Ok(ModelSyncOutcome::Current);
        }
        if selected_build_system(root, options.build_system, Some(config)) == BuildSystem::Unknown {
            return Ok(ModelSyncOutcome::Skipped(freshness));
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

    let sync_lock = match await_sync_lock(root, options) {
        // Canceled before or during the wait, as later while it syncs.
        Err(error @ SyncError::Cancelled) => {
            return Ok(ModelSyncOutcome::SyncFailed {
                error: error.to_string(),
                stale: Vec::new(),
            });
        }
        locked => locked?,
    };
    let published = load_project_config(root)?;
    let current = hashes::collect_build_file_states(root, published.as_ref());
    // What a failure reports is what differs from the model it leaves in
    // use, which another sync may have published during the wait.
    let stale = match published.as_ref() {
        Some(latest) => {
            let Freshness::Stale { changed } = freshness::compare(root, latest, &current) else {
                return Ok(ModelSyncOutcome::Current);
            };
            changed
        }
        None => Vec::new(),
    };
    let build_system = selected_build_system(root, options.build_system, published.as_ref());
    if build_system == BuildSystem::Unknown {
        return Ok(if published.is_some() {
            ModelSyncOutcome::Skipped(Freshness::Stale { changed: stale })
        } else {
            ModelSyncOutcome::NotSynced
        });
    }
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
    if let Some(last) = run::load_run(root)
        && let RunState::Failed { error } = &last.state
        && last.ran_on(
            &hashes::digests(&current),
            hashes::holds_unreadable(&current),
        )
        && last
            .request
            .same_build(&SyncRequest::of(build_system, &configured))
    {
        let error = error.clone();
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
    match run_sync(&sync_lock, root, options, build_system, published, backend) {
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
/// # Errors
///
/// Returns [`SyncError`] if locking `.vlie/sync.lock` or writing the
/// materialized model fails.
pub fn try_reuse_template(root: &Path, options: &SyncOptions) -> Result<bool, SyncError> {
    let build_tool = build_tool_display(BuildSystem::Unknown, None);
    if options.resync || ensure_workspace_trusted(root, options, build_tool).is_err() {
        return Ok(false);
    }
    if let Ok(Some(config)) = load_project_config(root)
        && model_freshness(root, &config) == Freshness::Current
    {
        return Ok(true);
    }
    let Some(sync_lock) = try_acquire_sync_lock(root)? else {
        return Ok(false);
    };
    let published = load_project_config(root)?;
    if let Some(latest) = published.as_ref() {
        let current = hashes::collect_build_file_states(root, Some(latest));
        if matches!(
            freshness::compare(root, latest, &current),
            Freshness::Current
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

/// One sync of the build at `root`, with the tool `fixed` or the one
/// `selected_build_system` picks, holding `.vlie/sync.lock` from before the
/// tool starts until the model is published.
///
/// # Errors
/// Returns [`SyncError`] if trust, locking, extraction, or publication fails.
pub fn sync_locked(
    root: &Path,
    options: &SyncOptions,
    fixed: Option<BuildSystem>,
    backend: &dyn SyncBackend,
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
    let sync_lock = await_sync_lock(root, options)?;
    options.check_cancelled()?;
    let published = load_project_config(root).ok().flatten();
    let build_system = select(published.as_ref());
    let configured = options.configured(root)?;
    let request = SyncRequest::of(build_system, &configured);
    if let Some(outcome) =
        run::ended_while_waiting(root, seen.as_ref(), &request, published.as_ref())
    {
        return outcome;
    }
    run_sync(&sync_lock, root, options, build_system, published, backend)
}

fn run_sync(
    sync_lock: &SyncLockGuard,
    root: &Path,
    options: &SyncOptions,
    build_system: BuildSystem,
    published: Option<ProjectConfig>,
    backend: &dyn SyncBackend,
) -> Result<ProjectConfig, SyncError> {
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
        let inputs = template::inputs(root, build_system, &options);
        let built = build_model(
            root,
            &options,
            build_system,
            names_inputs.clone(),
            None,
            &mut flight,
            backend,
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
                        downloads: Vec::new(),
                    });
                }
            }
            if base_options.configured(root)?.settings != options.settings {
                return Ok(Built::Stale(config));
            }
            publish(sync_lock, root, config, &flight)
        });
        if !matches!(built, Ok(Built::Published(_)))
            && let Some(kit) = &options.capture
        {
            kit.discard();
        }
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
                    capture_policy::collect(root, &options, &config, kit);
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

enum Built {
    Published(ProjectConfig),
    Stale(ProjectConfig),
}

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
    config.model_features = MODEL_FEATURES;
    Ok(Built::Published(model_file::write_synced(root, config)?))
}

fn build_model(
    root: &Path,
    options: &SyncOptions,
    build_system: BuildSystem,
    names_inputs: Option<ProjectConfig>,
    lock: Option<SyncLockGuard>,
    flight: &mut InFlight,
    backend: &dyn SyncBackend,
) -> Result<ProjectConfig, SyncError> {
    if build_system == BuildSystem::Unknown {
        return Err(SyncError::NoBuild);
    }
    let inputs = BuildFiles::read(root, names_inputs.as_ref());
    let request = SyncRequest::of(build_system, options);
    let raw_output =
        (build_system == BuildSystem::Gradle).then(|| raw_files::raw_output_path(root));
    let recover = matches!(
        (&raw_output, run::load_run(root)),
        (Some(raw_output), Some(last)) if !options.resync
                && raw_output.is_file()
                && last.state != RunState::Published
                && last.request == request
                && last.ran_on(&inputs.hashes, inputs.unreadable)
    );
    if !recover && let Some(raw_output) = &raw_output {
        raw_files::clear_raw_files(raw_output)?;
    }
    let mut record = RunRecord::starting(request, inputs.hashes.clone());
    record.unreadable_inputs = inputs.unreadable;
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
        outcome: BuildOutcome::Running,
    });

    let scope = if is_nested {
        ExtractionScope::Nested
    } else {
        ExtractionScope::Root
    };
    let extracted = backend.extract(
        root,
        options,
        build_system,
        scope,
        &flight.builds[active_build].inputs.hashes,
    )?;
    flight.builds[active_build].raw_output = extracted.raw_output;
    let mut config = extracted.config;
    nested::merge_nested_builds(root, &mut config, options, flight, backend)?;
    if !is_nested {
        for warning in nested::confine_to_root(&mut config, root) {
            options.report_warn(&warning);
        }
    }
    Ok(config)
}

/// Build the in-memory model of a nested build at `root`, taking its own
/// `.vlie/sync.lock` and recording its outcome in `flight`.
///
/// # Errors
/// Returns the nested build failure or [`SyncError::Repeated`].
pub fn build_nested_model(
    root: &Path,
    build_system: BuildSystem,
    options: &SyncOptions,
    flight: &mut InFlight,
    backend: &dyn SyncBackend,
) -> Result<Option<ProjectConfig>, SyncError> {
    let build_tool = build_tool_display(build_system, None);
    ensure_workspace_trusted(root, options, build_tool)?;
    if let Some(visited) = flight.visited(root) {
        return match &visited.outcome {
            BuildOutcome::Running => Ok(None),
            BuildOutcome::Built(model) => Ok(Some(ProjectConfig::clone(model))),
            BuildOutcome::Failed(error) => Err(SyncError::Repeated(error.clone())),
        };
    }
    let lock = Some(await_sync_lock(root, options)?);
    ensure_workspace_trusted(root, options, build_tool)?;
    let index = flight.builds.len();
    let built = build_model(root, options, build_system, None, lock, flight, backend);
    if let Some(build) = flight.builds.get_mut(index) {
        build.outcome = match &built {
            Ok(model) => BuildOutcome::Built(Box::new(model.clone())),
            Err(error) => BuildOutcome::Failed(error.to_string()),
        };
    }
    built.map(Some)
}
