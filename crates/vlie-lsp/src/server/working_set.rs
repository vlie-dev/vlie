// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-workspace-root working-set selection installed in the language server
//! outside tracked Salsa queries (`REQ-9907`).

use std::path::{Path, PathBuf};

use vlie_common::FileId;
use vlie_salsa::VlieDatabase;

/// Per-workspace-root working-set selection installed from the accepted scan,
/// kept outside Salsa so delivery and background jobs can consult it without
/// mutating tracked inputs (`REQ-9907`).
///
/// Each root retains both its [`vlie_workspace::WorkingSet`] and its
/// root-local [`vlie_workspace::RootModules`] so overlapping workspace folders
/// always resolve a file against its deepest owning root's own module
/// ownership (including explicit unclaimed catch-all membership), regardless
/// of workspace-folder order. Files created after bootstrap fall back to
/// `ModuleAssignments::module_of`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkingSets {
    roots: Vec<PathBuf>,
    selections: Vec<vlie_workspace::WorkingSet>,
    file_modules: Vec<vlie_workspace::RootModules>,
}

impl WorkingSets {
    pub(crate) fn clear(&mut self) {
        self.roots.clear();
        self.selections.clear();
        self.file_modules.clear();
    }

    pub(crate) fn push(
        &mut self,
        root: PathBuf,
        selection: vlie_workspace::WorkingSet,
        file_modules: vlie_workspace::RootModules,
    ) {
        self.roots.push(root);
        self.selections.push(selection);
        self.file_modules.push(file_modules);
    }

    pub(crate) fn patterns(&self) -> Vec<String> {
        self.selections
            .iter()
            .flat_map(|selection| selection.patterns().iter().cloned())
            .collect()
    }

    pub(crate) fn contains_file(&self, db: &VlieDatabase, file: FileId, path: &Path) -> bool {
        if self
            .selections
            .iter()
            .all(vlie_workspace::WorkingSet::is_unrestricted)
        {
            return true;
        }
        let Some(owner) = crate::workspace::folder_holding(&self.roots, path) else {
            return true;
        };
        let Some(index) = self.roots.iter().position(|root| *root == owner) else {
            return true;
        };
        let selection = &self.selections[index];
        if selection.is_unrestricted() {
            return true;
        }
        if let Some(root_module) = self.file_modules[index].module_of(file) {
            return selection.includes_module(root_module);
        }
        let module = db
            .module_assignments()
            .and_then(|assignments| assignments.module_of(db, file));
        selection.includes_module(module.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::server::ServerState;

    fn write_model(root: &Path, modules: &[(&str, &[&str])], working_set: &[&str]) {
        let entries: Vec<_> = modules
            .iter()
            .map(|(id, srcs)| {
                let source_roots: Vec<_> = srcs
                    .iter()
                    .map(|src| {
                        serde_json::json!({
                            "path": src,
                            "kind": "source",
                            "language": "java"
                        })
                    })
                    .collect();
                serde_json::json!({
                    "id": id,
                    "source_roots": source_roots
                })
            })
            .collect();
        let model: vlie_project::ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 4,
            "build_system": "gradle",
            "working_set": working_set,
            "modules": entries,
        }))
        .unwrap();
        vlie_project::write_project_config(root, &model).unwrap();
    }

    /// REQ-9907: `ServerState::file_in_working_set` resolves each file through
    /// its deepest owning workspace root, keeping duplicate module IDs in
    /// different roots independent, excluding unclaimed catch-all files under
    /// restricted roots, and falling back to `ModuleAssignments::module_of`
    /// for files created after bootstrap.
    #[tokio::test]
    async fn file_in_working_set_isolates_duplicate_module_ids_and_deepest_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root_a = tmp.path().join("root-a");
        let root_b = tmp.path().join("root-b");

        std::fs::create_dir_all(root_a.join("app/src")).unwrap();
        std::fs::create_dir_all(root_a.join("scratch")).unwrap();
        std::fs::create_dir_all(root_b.join("app/src")).unwrap();
        std::fs::create_dir_all(root_b.join("core/src")).unwrap();

        let a_app = root_a.join("app/src/A.java");
        let a_extra = root_a.join("scratch/Extra.java");
        let b_app = root_b.join("app/src/B.java");
        let b_core = root_b.join("core/src/Core.java");
        for (path, text) in [
            (&a_app, "class A {}"),
            (&a_extra, "class Extra {}"),
            (&b_app, "class B {}"),
            (&b_core, "class Core {}"),
        ] {
            std::fs::write(path, text).unwrap();
        }

        write_model(&root_a, &[(":app", &["app/src"])], &[":app"]);
        write_model(
            &root_b,
            &[(":app", &["app/src"]), (":core", &["core/src"])],
            &[":core"],
        );

        let mut state = ServerState::for_test();
        for root in [&root_a, &root_b] {
            let report = vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                root,
            );
            state.workspace.layout.extend(report.layout);
            state.workspace.working_sets.push(
                root.clone(),
                report.working_set,
                report.file_modules,
            );
        }

        let a_app_id = state.workspace.vfs.lookup(&a_app).unwrap();
        let a_extra_id = state.workspace.vfs.lookup(&a_extra).unwrap();
        let b_app_id = state.workspace.vfs.lookup(&b_app).unwrap();
        let b_core_id = state.workspace.vfs.lookup(&b_core).unwrap();

        assert!(state.file_in_working_set(a_app_id));
        assert!(!state.file_in_working_set(a_extra_id));
        assert!(
            !state.file_in_working_set(b_app_id),
            "duplicate `:app` in root B is excluded by root B's own working set"
        );
        assert!(state.file_in_working_set(b_core_id));

        // A file created after bootstrap is not in `file_modules`, so lookup
        // falls back to `ModuleAssignments::module_of`.
        let added = root_b.join("core/src/Added.java");
        std::fs::write(&added, "class Added {}").unwrap();
        crate::workspace::sync_source(&mut state, &added, vlie_vfs::ChangeKind::Created);
        let added_id = state.workspace.vfs.lookup(&added).unwrap();
        assert!(state.file_in_working_set(added_id));
    }

    /// REQ-9907: overlapping restricted roots preserve the deepest owning
    /// root's module assignment (including explicit unclaimed catch-all
    /// membership, differing module IDs, and overlapping duplicate module IDs)
    /// regardless of workspace-folder order.
    #[tokio::test]
    async fn file_in_working_set_preserves_deepest_restricted_root_in_both_folder_orders() {
        for nested_first in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let outer = tmp.path().join("outer");
            let nested = outer.join("nested");

            std::fs::create_dir_all(outer.join("outer-only/src")).unwrap();
            std::fs::create_dir_all(outer.join("outer-app/src")).unwrap();
            std::fs::create_dir_all(nested.join("inner/src")).unwrap();
            std::fs::create_dir_all(nested.join("app/src")).unwrap();
            std::fs::create_dir_all(nested.join("unclaimed")).unwrap();

            let outer_only = outer.join("outer-only/src/OuterOnly.java");
            let outer_app = outer.join("outer-app/src/OuterApp.java");
            let nested_inner = nested.join("inner/src/Inner.java");
            let nested_app = nested.join("app/src/InnerApp.java");
            let nested_unclaimed = nested.join("unclaimed/Loose.java");
            for (path, text) in [
                (&outer_only, "class OuterOnly {}"),
                (&outer_app, "class OuterApp {}"),
                (&nested_inner, "class Inner {}"),
                (&nested_app, "class InnerApp {}"),
                (&nested_unclaimed, "class Loose {}"),
            ] {
                std::fs::write(path, text).unwrap();
            }

            // Outer claims files inside `nested` under `:outer` and `:app`,
            // and restricts its own working set to `:outer` only.
            write_model(
                &outer,
                &[
                    (
                        ":outer",
                        &["outer-only/src", "nested/inner/src", "nested/unclaimed"],
                    ),
                    (":app", &["outer-app/src", "nested/app/src"]),
                ],
                &[":outer"],
            );
            // Nested restricts its own working set to `:inner` and `:app`,
            // leaving `nested/unclaimed` outside any named module.
            write_model(
                &nested,
                &[(":inner", &["inner/src"]), (":app", &["app/src"])],
                &[":inner", ":app"],
            );

            let order = if nested_first {
                [&nested, &outer]
            } else {
                [&outer, &nested]
            };
            let mut state = ServerState::for_test();
            for root in order {
                let report = vlie_workspace::bootstrap_workspace(
                    &mut state.workspace.db,
                    &mut state.workspace.vfs,
                    root,
                );
                state.workspace.working_sets.push(
                    root.clone(),
                    report.working_set,
                    report.file_modules,
                );
            }

            let outer_only_id = state.workspace.vfs.lookup(&outer_only).unwrap();
            let outer_app_id = state.workspace.vfs.lookup(&outer_app).unwrap();
            let nested_inner_id = state.workspace.vfs.lookup(&nested_inner).unwrap();
            let nested_app_id = state.workspace.vfs.lookup(&nested_app).unwrap();
            let nested_unclaimed_id = state.workspace.vfs.lookup(&nested_unclaimed).unwrap();

            assert!(
                state.file_in_working_set(outer_only_id),
                "nested_first={nested_first}: outer `:outer` is selected by outer"
            );
            assert!(
                !state.file_in_working_set(outer_app_id),
                "nested_first={nested_first}: outer `:app` is excluded by outer"
            );
            assert!(
                state.file_in_working_set(nested_inner_id),
                "nested_first={nested_first}: nested `:inner` must stay included even when outer claims it as `:outer`"
            );
            assert!(
                state.file_in_working_set(nested_app_id),
                "nested_first={nested_first}: overlapping duplicate `:app` under nested is selected by nested"
            );
            assert!(
                !state.file_in_working_set(nested_unclaimed_id),
                "nested_first={nested_first}: file unclaimed in nested must stay excluded even when outer claims it as `:outer`"
            );
        }
    }
}
