// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-sync extraction substitute for exercising orchestration without
//! launching a build tool.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use vlie_project_model::{BuildSystem, ExtractionScope};
use vlie_sync_core::{Extracted, SyncBackend, SyncError, SyncOptions};

/// One model extraction requested by the shared sync driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractionRequest {
    /// Root of the build being extracted.
    pub root: PathBuf,
    /// Tool selected for this build.
    pub tool: BuildSystem,
    /// Whether this build is the outer root or a nested build.
    pub scope: ExtractionScope,
    /// Build input digests the extraction is expected to describe.
    pub input_hashes: BTreeMap<String, String>,
}

/// One packaging request for an outer Maven build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagingRequest {
    /// Root of the Maven build.
    pub root: PathBuf,
    /// Modules whose packaged output the nested build needs.
    pub modules: Vec<String>,
    /// Relative path of the nested build.
    pub nested_rel: String,
}

/// Deterministic substitute for build-tool model extraction. Each extraction
/// supplies the caller's request to the scripted response without spawning a
/// build tool; packaging requests succeed and are recorded.
pub struct MockSyncBackend<F> {
    extract: F,
    requests: Mutex<Vec<ExtractionRequest>>,
    packages: Mutex<Vec<PackagingRequest>>,
}

impl<F> MockSyncBackend<F>
where
    F: Fn(&ExtractionRequest, &SyncOptions) -> Result<Extracted, SyncError>,
{
    /// Create a substitute with a response function for model extraction.
    pub fn new(extract: F) -> Self {
        Self {
            extract,
            requests: Mutex::new(Vec::new()),
            packages: Mutex::new(Vec::new()),
        }
    }

    /// Model extractions requested so far in invocation order.
    pub fn recorded_requests(&self) -> Vec<ExtractionRequest> {
        self.requests.lock().clone()
    }

    /// Packaging operations requested so far in invocation order.
    pub fn recorded_packages(&self) -> Vec<PackagingRequest> {
        self.packages.lock().clone()
    }
}

impl<F> SyncBackend for MockSyncBackend<F>
where
    F: Fn(&ExtractionRequest, &SyncOptions) -> Result<Extracted, SyncError>,
{
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: BuildSystem,
        scope: ExtractionScope,
        input_hashes: &BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError> {
        let request = ExtractionRequest {
            root: root.to_path_buf(),
            tool: build_system,
            scope,
            input_hashes: input_hashes.clone(),
        };
        self.requests.lock().push(request.clone());
        (self.extract)(&request, options)
    }

    fn package_maven_modules(
        &self,
        root: &Path,
        modules: &[String],
        nested_rel: &str,
        _options: &SyncOptions,
    ) -> Result<(), SyncError> {
        self.packages.lock().push(PackagingRequest {
            root: root.to_path_buf(),
            modules: modules.to_vec(),
            nested_rel: nested_rel.to_string(),
        });
        Ok(())
    }
}

/// Run a single extraction fixture with the model's real publication and
/// cleanup APIs. This setup is for backend tests whose scope is the extractor
/// itself; driver tests use `sync_locked` and a `MockSyncBackend` instead.
///
/// # Errors
/// Returns the trust, locking, extraction or model publication error.
pub fn publish_extraction(
    root: &Path,
    options: &SyncOptions,
    extract: impl FnOnce() -> Result<Extracted, SyncError>,
) -> Result<vlie_sync_core::ProjectConfig, SyncError> {
    let system = vlie_sync_core::selected_build_system(root, options.build_system, None);
    vlie_sync_core::ensure_workspace_trusted(
        root,
        options,
        vlie_sync_core::selection::build_tool_display(system, None),
    )?;
    let _lock = vlie_sync_core::run::await_sync_lock(root, options)?;
    let kept = if options.resync {
        vlie_sync_core::model_file::discard_project_config(root)?
    } else {
        Vec::new()
    };
    let extracted = extract()?;
    let mut model = extracted.config;
    if !kept.is_empty() {
        model.working_set = kept;
    }
    model.model_features = vlie_sync_core::MODEL_FEATURES;
    let model = vlie_sync_core::model_file::write_synced(root, model)?;
    if let Some(raw) = extracted.raw_output {
        vlie_sync_core::raw_files::remove_raw_files(&raw);
    }
    Ok(model)
}
