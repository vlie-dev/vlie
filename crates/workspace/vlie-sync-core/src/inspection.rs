// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read the workspace's sync inputs and outputs without running sync.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use vlie_project_model::BuildSystem;

use super::config::ProjectConfig;
use super::model_file::{PROJECT_CONFIG_PATH, ProjectConfigError};
use super::run::{RunRecord, RunState, load_run};
use vlie_project_model::discovery::WorkspaceSource;
use vlie_project_model::model_file::{
    DiskModelFileStore, ModelFileStore, load_project_config_with_from, read_model_at_from,
};
use vlie_sync_inputs::freshness::{Freshness, check_model_from};
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

/// Read-only view of the published model and the last sync failure.
pub struct ModelInspection {
    /// Location of the published model.
    pub path: PathBuf,
    /// The last published model, when present and valid.
    pub model: Result<Option<ProjectConfig>, ProjectConfigError>,
    /// The Vlie version recorded by the writer, when available.
    pub writer_version: Option<String>,
    /// Freshness, when a valid model exists.
    pub freshness: Option<Freshness>,
    /// Error from the last sync run, when it ended in failure.
    pub last_sync_failure: Option<String>,
}

/// Inspect the model and run record without acquiring a sync lock or running a build.
pub fn inspect_model(root: &Path) -> ModelInspection {
    inspect_model_from(&DiskModelFileStore, &DiskBuildDiscoverySource, root, || {
        load_run(root)
    })
}

/// Inspect published inputs and a run record using supplied observations.
pub fn inspect_model_from(
    store: &dyn ModelFileStore,
    source: &dyn BuildDiscoverySource,
    root: &Path,
    last_run: impl FnOnce() -> Option<RunRecord>,
) -> ModelInspection {
    #[derive(Deserialize)]
    struct Header {
        /// Any value: a hand edit that breaks it breaks no model.
        writer_version: Option<serde_json::Value>,
    }

    let (model, writer_version) = match load_project_config_with_from(store, root, |bytes| {
        let model = read_model_at_from(store, bytes, Some(root))?;
        let header: Header = serde_json::from_slice(bytes)?;
        let version = header
            .writer_version
            .and_then(|version| version.as_str().map(str::to_owned));
        Ok((model, version))
    }) {
        Ok(Some((model, version))) => (Ok(Some(model)), version),
        Ok(None) => (Ok(None), None),
        Err(error) => (Err(error), None),
    };
    let freshness = model
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map(|model| check_model_from(source, root, Some(model)).0);
    let last_sync_failure = match last_run() {
        Some(RunRecord {
            state: RunState::Failed { error },
            ..
        }) => Some(error),
        _ => None,
    };
    ModelInspection {
        path: root.join(PROJECT_CONFIG_PATH),
        model,
        writer_version,
        freshness,
        last_sync_failure,
    }
}

/// Whether automatic sync could invoke a build tool, before checking trust.
/// A stale model needs a selectable tool; a first sync needs a descriptor.
#[must_use]
pub fn needs_automatic_sync(root: &Path) -> bool {
    let inspection = inspect_model(root);
    needs_automatic_sync_from(
        &vlie_project_model::discovery::DiskWorkspaceSource,
        root,
        &inspection,
    )
}

/// Decide automatic sync from an inspected model and authorized build observations.
pub fn needs_automatic_sync_from(
    source: &dyn WorkspaceSource,
    root: &Path,
    inspection: &ModelInspection,
) -> bool {
    match (&inspection.model, &inspection.freshness) {
        (Ok(Some(model)), Some(Freshness::Stale { .. })) => {
            super::selection::selected_build_system_from(source, root, None, Some(model))
                != BuildSystem::Unknown
        }
        (Ok(None), _) => {
            super::selection::detect_build_system_from(source, root) != BuildSystem::Unknown
        }
        _ => false,
    }
}

/// A build launcher's origin and path.
pub enum Launcher {
    /// The workspace wrapper selected by sync.
    Wrapper {
        /// Resolved wrapper path.
        path: PathBuf,
        /// Whether the wrapper passes the platform's filesystem execution check.
        launchable: bool,
    },
    /// The system launcher selected from PATH.
    System(PathBuf),
}

/// Static launcher inspection for the selected build system.
pub struct LauncherInspection {
    /// Build system selected from the model and workspace.
    pub system: BuildSystem,
    /// Launcher or error encountered while resolving the wrapper.
    pub launcher: std::io::Result<Option<Launcher>>,
}

/// Launcher observations used for read-only inspection.
pub trait LauncherLookup {
    /// Resolve authorized wrapper candidates.
    fn wrappers(&self) -> &dyn super::tool::WrapperSource;
    /// Locate an opted-in Maven Daemon on PATH.
    fn daemon(&self, root: &Path) -> Option<PathBuf>;
    /// Locate the selected system launcher on PATH.
    fn system(&self, system: BuildSystem, root: &Path) -> Option<PathBuf>;
    /// Whether a wrapper is already executable.
    fn ready(&self, path: &Path) -> bool;
}

struct DiskLauncherLookup(super::SyncEnvironment);

impl LauncherLookup for DiskLauncherLookup {
    fn wrappers(&self) -> &dyn super::tool::WrapperSource {
        &super::tool::DiskWrapperSource
    }
    fn daemon(&self, root: &Path) -> Option<PathBuf> {
        super::tool::find_maven_daemon(Some(true), &self.0, root)
    }
    fn system(&self, system: BuildSystem, root: &Path) -> Option<PathBuf> {
        super::tool::find_system_tool(system, &self.0, root)
    }
    fn ready(&self, path: &Path) -> bool {
        super::tool::launcher_ready(path)
    }
}

/// Select the root build tool and locate its launcher without changing it.
///
/// # Errors
/// The launcher result carries an I/O error if a wrapper cannot be resolved.
pub fn inspect_launcher(root: &Path, model: Option<&ProjectConfig>) -> LauncherInspection {
    inspect_launcher_from(
        &DiskBuildDiscoverySource,
        &DiskLauncherLookup(super::SyncEnvironment::of_process()),
        root,
        model,
    )
}

/// Inspect launchers using the supplied workspace and launcher observations.
pub fn inspect_launcher_from(
    source: &dyn BuildDiscoverySource,
    lookup: &dyn LauncherLookup,
    root: &Path,
    model: Option<&ProjectConfig>,
) -> LauncherInspection {
    let system =
        super::selection::selected_build_system_from(source.workspace(), root, None, model);
    let daemon = if system == BuildSystem::Maven {
        vlie_project_model::config::find_config_file_from(
            source.workspace(),
            root,
            source.user_config_path(),
        )
        .and_then(|path| vlie_project_model::config::load_sync_with(source.workspace(), &path).ok())
        .filter(|settings| settings.maven.daemon == Some(true))
        .and_then(|_| lookup.daemon(root))
    } else {
        None
    };
    if let Some(path) = daemon {
        return LauncherInspection {
            system,
            launcher: Ok(Some(Launcher::System(path))),
        };
    }
    let launcher =
        super::tool::find_wrapper_from(root, system, lookup.wrappers()).map(
            |wrapper| match wrapper {
                Some(path) => Some(Launcher::Wrapper {
                    launchable: lookup.ready(&path),
                    path,
                }),
                None => lookup.system(system, root).map(Launcher::System),
            },
        );
    LauncherInspection { system, launcher }
}
