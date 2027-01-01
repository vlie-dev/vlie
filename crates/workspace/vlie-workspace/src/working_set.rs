// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-workspace-root working-set selection and root-local module ownership
//! captured during workspace bootstrap (`REQ-9907`).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;

/// The working-set selection captured from one workspace root's validated
/// `.vlie/project.json` (`REQ-9907`).
///
/// Distinguishes an unrestricted workspace (no model or an empty `working_set`
/// list) from a restricted selection whose patterns match zero modules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkingSet {
    patterns: Vec<String>,
    /// `None` when unrestricted (`patterns.is_empty()`), or `Some(matched)`
    /// holding every module ID from the validated model matched by `patterns`.
    matched: Option<FxHashSet<smol_str::SmolStr>>,
}

impl WorkingSet {
    /// An unrestricted working set that includes every file.
    pub fn unrestricted() -> Self {
        Self::default()
    }

    /// Capture the working-set patterns and matching module IDs from a
    /// validated [`vlie_project_model::ProjectConfig`].
    pub fn from_config(config: &vlie_project_model::ProjectConfig) -> Self {
        if config.working_set.is_empty() {
            return Self::unrestricted();
        }
        let matched = config
            .modules
            .iter()
            .filter(|module| config.in_working_set(&module.id))
            .map(|module| smol_str::SmolStr::new(&module.id))
            .collect();
        // Module resolution consumes the validated `ProjectConfig` while the
        // accepted scan and `BootstrapReport` retain an independent owned
        // copy of the active pattern list.
        Self {
            patterns: config.working_set.clone(),
            matched: Some(matched),
        }
    }

    /// Whether no working-set restriction is active.
    pub fn is_unrestricted(&self) -> bool {
        self.matched.is_none()
    }

    /// The active working-set patterns from `.vlie/project.json`, empty when
    /// unrestricted.
    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    /// The matched module IDs when restricted, or `None` when unrestricted.
    pub fn matched_modules(&self) -> Option<impl Iterator<Item = &str>> {
        self.matched
            .as_ref()
            .map(|set| set.iter().map(smol_str::SmolStr::as_str))
    }

    /// Whether a file assigned to `module` (`None` for an unclaimed catch-all
    /// source outside any named module) belongs to this working set.
    pub fn includes_module(&self, module: Option<&str>) -> bool {
        match &self.matched {
            None => true,
            Some(matched) => module.is_some_and(|id| matched.contains(id)),
        }
    }
}

/// Per-file module ownership recorded for one workspace root during bootstrap.
///
/// Tracks every [`FileId`] indexed by that root — `Some(id)` when a named
/// module in that root claimed the file, or `None` when the root's catch-all
/// indexed it outside any named module — so overlapping workspace roots can
/// consult their deepest owning root's own module assignment even when another
/// root's scan overwrote the workspace-global `ModuleAssignments`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootModules {
    by_file: FxHashMap<FileId, Option<smol_str::SmolStr>>,
}

impl RootModules {
    pub fn from_map(by_file: FxHashMap<FileId, Option<smol_str::SmolStr>>) -> Self {
        Self { by_file }
    }

    /// The root-local module assignment for `file`:
    /// - `Some(Some(id))` if this root assigned `file` to named module `id`,
    /// - `Some(None)` if this root indexed `file` as an unclaimed catch-all,
    /// - `None` if `file` was not indexed by this root (for example, a file
    ///   created after bootstrap).
    pub fn module_of(&self, file: FileId) -> Option<Option<&str>> {
        self.by_file.get(&file).map(Option::as_deref)
    }
}
