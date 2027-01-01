// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read the workspace's sync inputs and outputs without running sync.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use vlie_project_model::BuildSystem;

use super::config::ProjectConfig;
use vlie_sync_inputs::freshness::{Freshness, model_freshness};
use super::model_file::{
    PROJECT_CONFIG_PATH, ProjectConfigError, load_project_config_with, read_model_at,
};
use super::run::{RunRecord, RunState, load_run};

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
    #[derive(Deserialize)]
    struct Header {
        /// Any value: a hand edit that breaks it breaks no model.
        writer_version: Option<serde_json::Value>,
    }

    let (model, writer_version) = match load_project_config_with(root, |bytes| {
        let model = read_model_at(bytes, Some(root))?;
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
        .map(|model| model_freshness(root, model));
    let last_sync_failure = match load_run(root) {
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
    match (&inspection.model, &inspection.freshness) {
        (Ok(Some(model)), Some(Freshness::Stale { .. })) => {
            super::selected_build_system(root, None, Some(model)) != BuildSystem::Unknown
        }
        (Ok(None), _) => super::detect_build_system(root) != BuildSystem::Unknown,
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

/// Select the root build tool and locate its launcher without changing it.
///
/// # Errors
/// The launcher result carries an I/O error if a wrapper cannot be resolved.
pub fn inspect_launcher(root: &Path, model: Option<&ProjectConfig>) -> LauncherInspection {
    let system = super::selected_build_system(root, None, model);
    let environment = super::SyncEnvironment::of_process();
    let daemon = if system == BuildSystem::Maven {
        vlie_project_model::config::load_sync_from(root)
            .ok()
            .and_then(|settings| {
                super::tool::find_maven_daemon(settings.maven.daemon, &environment, root)
            })
    } else {
        None
    };
    if let Some(path) = daemon {
        return LauncherInspection {
            system,
            launcher: Ok(Some(Launcher::System(path))),
        };
    }
    let launcher = super::tool::find_wrapper(root, system).map(|wrapper| match wrapper {
        Some(path) => Some(Launcher::Wrapper {
            launchable: super::tool::launcher_ready(&path),
            path,
        }),
        None => super::tool::find_system_tool(system, &environment, root).map(Launcher::System),
    });
    LauncherInspection { system, launcher }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PROJECT_CONFIG_VERSION, write_project_config};

    #[test]
    fn automatic_sync_requires_a_tool_for_a_stale_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(!needs_automatic_sync(root));
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version": 4, "modules": [], "build_system": "maven"}"#,
        )
        .unwrap();
        assert!(!needs_automatic_sync(root));
        std::fs::write(root.join("mvnw"), "").unwrap();
        assert!(needs_automatic_sync(root));
        let mut model = crate::load_project_config(root).unwrap().unwrap();
        model.model_features = crate::MODEL_FEATURES;
        model.build_files = Some(vlie_sync_inputs::collect_build_file_hashes(root, Some(&model)));
        write_project_config(root, &model).unwrap();
        assert!(!needs_automatic_sync(root));
    }

    #[test]
    fn published_writer_and_last_failed_run_are_visible_without_sync() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let model = serde_json::from_value(serde_json::json!({
            "version": PROJECT_CONFIG_VERSION,
            "model_features": crate::MODEL_FEATURES,
            "modules": [],
            "build_files": {}
        }))
        .unwrap();
        write_project_config(root, &model).unwrap();
        std::fs::write(
            root.join(".vlie/sync-run.json"),
            r#"{
            "run":"test", "request":{"build_system":"maven","build":false,"offline":false},
            "build_files":{}, "state":"failed", "error":"failed to resolve parent"
        }"#,
        )
        .unwrap();

        let report = inspect_model(root);
        assert!(report.model.unwrap().is_some());
        assert_eq!(
            report.writer_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(report.freshness, Some(Freshness::Current));
        assert_eq!(
            report.last_sync_failure.as_deref(),
            Some("failed to resolve parent")
        );
        assert!(!root.join(".vlie/sync.lock").exists());
    }

    /// The writer's version is a note beside the model: one that isn't a
    /// string reads as unknown and leaves the model valid.
    #[test]
    fn a_malformed_writer_version_leaves_the_model_readable() {
        for version in ["7", "null", "{}"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join(".vlie")).unwrap();
            std::fs::write(
                dir.path().join(PROJECT_CONFIG_PATH),
                format!(
                    r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [], "writer_version": {version}}}"#
                ),
            )
            .unwrap();
            let report = inspect_model(dir.path());
            assert!(report.model.unwrap().is_some(), "{version}");
            assert_eq!(report.writer_version, None);
        }
    }
}
