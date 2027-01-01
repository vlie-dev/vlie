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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vlie_salsa::VlieDatabase;
    use vlie_vfs::Vfs;

    use crate::{apply_workspace_scan, bootstrap_workspace, scan_workspace};

    fn write_java(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn model_with(
        modules: &[(&str, &str)],
        working_set: &[&str],
    ) -> vlie_project_model::ProjectConfig {
        let entries: Vec<_> = modules
            .iter()
            .map(|(id, src)| {
                serde_json::json!({
                    "id": id,
                    "source_roots": [{"path": src, "kind": "source", "language": "java"}]
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "version": 4,
            "build_system": "gradle",
            "working_set": working_set,
            "modules": entries,
        }))
        .unwrap()
    }

    /// REQ-9907: without a project model or with an empty `working_set`, the
    /// captured selection is unrestricted and includes both named modules and
    /// unclaimed catch-all sources.
    #[test]
    fn working_set_is_unrestricted_without_model_or_with_empty_patterns() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_java(tmp.path(), "core/src/A.java", "class A {}");
        write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert!(report.working_set.is_unrestricted());
        assert!(report.working_set.patterns().is_empty());
        assert!(report.working_set.matched_modules().is_none());
        assert!(report.working_set.includes_module(Some(":core")));
        assert!(report.working_set.includes_module(None));

        let config = model_with(&[(":core", "core/src")], &[]);
        vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let scan = scan_workspace(tmp.path(), &vfs.disk_reader());
        assert!(scan.working_set().is_unrestricted());
        let report = apply_workspace_scan(&mut db, &mut vfs, scan);
        assert!(report.working_set.is_unrestricted());
        assert!(report.working_set.patterns().is_empty());
        assert!(report.working_set.matched_modules().is_none());

        let assignments = db.module_assignments().unwrap();
        let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();
        assert_eq!(assignments.module_of(&db, extra), None);
        assert_eq!(report.file_modules.module_of(extra), Some(None));
        assert!(report.working_set.includes_module(None));
    }

    /// REQ-9907: a nonempty `working_set` captures its patterns and matched
    /// module IDs through `WorkspaceScan` and `BootstrapReport`, including
    /// matched modules while excluding unmatched modules and unclaimed
    /// catch-all sources.
    #[test]
    fn working_set_captures_matching_patterns_and_excludes_unclaimed_sources() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_java(tmp.path(), "core-api/src/Api.java", "class Api {}");
        write_java(tmp.path(), "core-impl/src/Impl.java", "class Impl {}");
        write_java(tmp.path(), "web/src/Web.java", "class Web {}");
        write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

        let config = model_with(
            &[
                (":core:api", "core-api/src"),
                (":core:impl", "core-impl/src"),
                (":web", "web/src"),
            ],
            &[":core:*"],
        );
        vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let scan = scan_workspace(tmp.path(), &vfs.disk_reader());
        assert!(!scan.working_set().is_unrestricted());
        assert_eq!(scan.working_set().patterns(), &[":core:*".to_owned()]);
        let report = apply_workspace_scan(&mut db, &mut vfs, scan);

        assert!(!report.working_set.is_unrestricted());
        assert_eq!(report.working_set.patterns(), &[":core:*".to_owned()]);
        let mut matched: Vec<&str> = report.working_set.matched_modules().unwrap().collect();
        matched.sort_unstable();
        assert_eq!(matched, vec![":core:api", ":core:impl"]);

        let assignments = db.module_assignments().unwrap();
        let api = vfs
            .lookup(&tmp.path().join("core-api/src/Api.java"))
            .unwrap();
        let impl_file = vfs
            .lookup(&tmp.path().join("core-impl/src/Impl.java"))
            .unwrap();
        let web = vfs.lookup(&tmp.path().join("web/src/Web.java")).unwrap();
        let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();

        assert_eq!(report.file_modules.module_of(api), Some(Some(":core:api")));
        assert_eq!(
            report.file_modules.module_of(impl_file),
            Some(Some(":core:impl"))
        );
        assert_eq!(report.file_modules.module_of(web), Some(Some(":web")));
        assert_eq!(report.file_modules.module_of(extra), Some(None));

        assert!(
            report
                .working_set
                .includes_module(assignments.module_of(&db, api).as_deref())
        );
        assert!(
            report
                .working_set
                .includes_module(assignments.module_of(&db, impl_file).as_deref())
        );
        assert!(
            !report
                .working_set
                .includes_module(assignments.module_of(&db, web).as_deref())
        );
        assert_eq!(assignments.module_of(&db, extra), None);
        assert!(
            !report
                .working_set
                .includes_module(assignments.module_of(&db, extra).as_deref())
        );
    }

    /// REQ-9907: a nonempty `working_set` whose patterns match no module stays
    /// distinct from unrestricted and excludes every module and catch-all file.
    #[test]
    fn working_set_distinguishes_nonempty_unmatched_patterns_from_unrestricted() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_java(tmp.path(), "core/src/Core.java", "class Core {}");
        write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

        let config = model_with(&[(":core", "core/src")], &[":missing:*"]);
        vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        assert!(!report.working_set.is_unrestricted());
        assert_eq!(report.working_set.patterns(), &[":missing:*".to_owned()]);
        assert_eq!(
            report
                .working_set
                .matched_modules()
                .unwrap()
                .collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
        let assignments = db.module_assignments().unwrap();
        let core = vfs.lookup(&tmp.path().join("core/src/Core.java")).unwrap();
        let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();
        assert!(
            !report
                .working_set
                .includes_module(assignments.module_of(&db, core).as_deref())
        );
        assert!(
            !report
                .working_set
                .includes_module(assignments.module_of(&db, extra).as_deref())
        );
    }
}
