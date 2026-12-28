// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-workspace-root working-set selection installed in the language server
//! outside tracked Salsa queries (`REQ-9907`).

use std::path::{Path, PathBuf};

use vlie_common::FileId;
use vlie_salsa::VlieDatabase;
use vlie_vfs::FileLanguage;

/// Per-workspace-root working-set selection installed from the accepted scan,
/// kept outside Salsa so delivery and background jobs can consult it without
/// mutating tracked inputs (`REQ-9907`).
///
/// Each root retains its [`vlie_workspace::WorkingSet`], its bootstrapped
/// [`vlie_workspace::RootModules`], and its root-local
/// [`vlie_workspace::SourceLayout`] claims header so overlapping workspace
/// folders always resolve both bootstrapped and post-bootstrap files against
/// their deepest owning root's own module ownership (including explicit
/// unclaimed catch-all membership), regardless of workspace-folder order.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkingSets {
    roots: Vec<PathBuf>,
    selections: Vec<vlie_workspace::WorkingSet>,
    file_modules: Vec<vlie_workspace::RootModules>,
    layouts: Vec<vlie_workspace::SourceLayout>,
}

impl WorkingSets {
    pub(crate) fn clear(&mut self) {
        self.roots.clear();
        self.selections.clear();
        self.file_modules.clear();
        self.layouts.clear();
    }

    pub(crate) fn push(
        &mut self,
        root: PathBuf,
        selection: vlie_workspace::WorkingSet,
        file_modules: vlie_workspace::RootModules,
        layout: vlie_workspace::SourceLayout,
    ) {
        self.roots.push(root);
        self.selections.push(selection);
        self.file_modules.push(file_modules);
        self.layouts.push(layout);
    }

    pub(crate) fn patterns(&self) -> Vec<String> {
        self.selections
            .iter()
            .flat_map(|selection| selection.patterns().iter().cloned())
            .collect()
    }

    /// Lightweight snapshot of each root's module working-set selection for
    /// background diagnostic jobs (`REQ-9907`).
    pub(crate) fn module_selection(&self) -> ModuleWorkingSets {
        ModuleWorkingSets {
            roots: self.roots.clone(),
            selections: self.selections.clone(),
        }
    }

    pub(crate) fn contains_file(
        &self,
        db: &VlieDatabase,
        file: FileId,
        path: &Path,
        language: FileLanguage,
    ) -> bool {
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
        if let Some(claimed_module) = self.layouts[index].module_at(path, language) {
            return selection.includes_module(claimed_module);
        }
        let module = db
            .module_assignments()
            .and_then(|assignments| assignments.module_of(db, file));
        let model_id = module.as_deref().map(|m| {
            db.compiler_options()
                .map_or(m, |opts| opts.model_module_id(db, m))
        });
        selection.includes_module(model_id)
    }
}

/// Lightweight per-workspace-root module working-set selection captured for
/// background diagnostic jobs (`REQ-9907`).
#[derive(Clone, Debug, Default)]
pub(crate) struct ModuleWorkingSets {
    roots: Vec<PathBuf>,
    selections: Vec<vlie_workspace::WorkingSet>,
}

impl ModuleWorkingSets {
    /// Whether compilation diagnostics for `module` (whose build descriptor is
    /// `descriptor`, when known) belong to the active working set.
    pub(crate) fn contains_module(&self, module: Option<&str>, descriptor: Option<&Path>) -> bool {
        if self
            .selections
            .iter()
            .all(vlie_workspace::WorkingSet::is_unrestricted)
        {
            return true;
        }
        if let Some(path) = descriptor {
            let Some(owner) = crate::workspace::folder_holding(&self.roots, path) else {
                return true;
            };
            let Some(index) = self.roots.iter().position(|root| *root == owner) else {
                return true;
            };
            return self.selections[index].includes_module(module);
        }
        self.selections
            .iter()
            .any(|selection| selection.includes_module(module))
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
    /// different roots independent, honoring an unrestricted nested root
    /// inside a restricted outer root, excluding unclaimed catch-all files
    /// under restricted roots, and resolving post-bootstrap files cleanly.
    #[tokio::test]
    async fn file_in_working_set_isolates_duplicate_module_ids_and_deepest_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root_a = tmp.path().join("root-a");
        let nested = root_a.join("nested");
        let root_b = tmp.path().join("root-b");

        std::fs::create_dir_all(root_a.join("app/src")).unwrap();
        std::fs::create_dir_all(root_a.join("scratch")).unwrap();
        std::fs::create_dir_all(nested.join("sub/src")).unwrap();
        std::fs::create_dir_all(root_b.join("app/src")).unwrap();
        std::fs::create_dir_all(root_b.join("core/src")).unwrap();

        let a_app = root_a.join("app/src/A.java");
        let a_extra = root_a.join("scratch/Extra.java");
        let nested_sub = nested.join("sub/src/Sub.java");
        let b_app = root_b.join("app/src/B.java");
        let b_core = root_b.join("core/src/Core.java");
        for (path, text) in [
            (&a_app, "class A {}"),
            (&a_extra, "class Extra {}"),
            (&nested_sub, "class Sub {}"),
            (&b_app, "class B {}"),
            (&b_core, "class Core {}"),
        ] {
            std::fs::write(path, text).unwrap();
        }

        write_model(&root_a, &[(":app", &["app/src"])], &[":app"]);
        write_model(&nested, &[(":sub", &["sub/src"])], &[]);
        write_model(
            &root_b,
            &[(":app", &["app/src"]), (":core", &["core/src"])],
            &[":core"],
        );

        let mut state = ServerState::for_test();
        for root in [&root_a, &nested, &root_b] {
            let report = vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                root,
            );
            let root_layout = report.layout.clone_header();
            state.workspace.layout.extend(report.layout);
            state.workspace.working_sets.push(
                root.clone(),
                report.working_set,
                report.file_modules,
                root_layout,
            );
        }

        let a_app_id = state.workspace.vfs.lookup(&a_app).unwrap();
        let a_extra_id = state.workspace.vfs.lookup(&a_extra).unwrap();
        let nested_sub_id = state.workspace.vfs.lookup(&nested_sub).unwrap();
        let b_app_id = state.workspace.vfs.lookup(&b_app).unwrap();
        let b_core_id = state.workspace.vfs.lookup(&b_core).unwrap();

        assert!(state.file_in_working_set(a_app_id));
        assert!(!state.file_in_working_set(a_extra_id));
        assert!(
            state.file_in_working_set(nested_sub_id),
            "deepest owning root (`nested`) is unrestricted even when outer root is restricted"
        );
        assert!(
            !state.file_in_working_set(b_app_id),
            "duplicate `:app` in root B is excluded by root B's own working set"
        );
        assert!(state.file_in_working_set(b_core_id));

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
                let root_layout = report.layout.clone_header();
                state.workspace.layout.extend(report.layout);
                state.workspace.working_sets.push(
                    root.clone(),
                    report.working_set,
                    report.file_modules,
                    root_layout,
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

    /// REQ-9907: files created after bootstrap under an overlapping restricted
    /// root resolve through the deepest owning root's own `SourceLayout`
    /// claims in both workspace-folder orders, whether added via `sync_source`
    /// or via `Discovery::of` + `reconcile_membership`.
    #[tokio::test]
    async fn post_bootstrap_files_under_overlapping_restricted_root_respect_deepest_root() {
        for nested_first in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let outer = tmp.path().join("outer");
            let nested = outer.join("nested");
            std::fs::create_dir_all(nested.join("inner/src")).unwrap();
            std::fs::create_dir_all(nested.join("unclaimed")).unwrap();
            std::fs::write(nested.join("inner/src/Existing.java"), "class Existing {}").unwrap();

            // Outer has no project model at all (catch-all over its whole tree),
            // while nested restricts its working set to `:inner`.
            write_model(&nested, &[(":inner", &["inner/src"])], &[":inner"]);

            let roots = if nested_first {
                vec![nested.clone(), outer]
            } else {
                vec![outer, nested.clone()]
            };
            let mut state = ServerState::for_test();
            state.roots = roots.clone();
            for root in &roots {
                let report = vlie_workspace::bootstrap_workspace(
                    &mut state.workspace.db,
                    &mut state.workspace.vfs,
                    root,
                );
                let root_layout = report.layout.clone_header();
                state.workspace.layout.extend(report.layout);
                state.workspace.working_sets.push(
                    root.clone(),
                    report.working_set,
                    report.file_modules,
                    root_layout,
                );
            }

            // 1. Created via `sync_source`.
            let sync_inner = nested.join("inner/src/NewViaSync.java");
            let sync_unclaimed = nested.join("unclaimed/LooseViaSync.java");
            std::fs::write(&sync_inner, "class NewViaSync {}").unwrap();
            std::fs::write(&sync_unclaimed, "class LooseViaSync {}").unwrap();
            crate::workspace::sync_source(&mut state, &sync_inner, vlie_vfs::ChangeKind::Created);
            crate::workspace::sync_source(
                &mut state,
                &sync_unclaimed,
                vlie_vfs::ChangeKind::Created,
            );
            let sync_inner_id = state.workspace.vfs.lookup(&sync_inner).unwrap();
            let sync_unclaimed_id = state.workspace.vfs.lookup(&sync_unclaimed).unwrap();
            assert!(
                state.file_in_working_set(sync_inner_id),
                "nested_first={nested_first}: sync_source file in nested `:inner` must be included"
            );
            assert!(
                !state.file_in_working_set(sync_unclaimed_id),
                "nested_first={nested_first}: sync_source unclaimed file in nested must be excluded"
            );

            // 2. Created via `Discovery::of` + `reconcile_membership`.
            let disc_inner = nested.join("inner/src/NewViaReconcile.java");
            let disc_unclaimed = nested.join("unclaimed/LooseViaReconcile.java");
            std::fs::write(&disc_inner, "class NewViaReconcile {}").unwrap();
            std::fs::write(&disc_unclaimed, "class LooseViaReconcile {}").unwrap();
            let reader = state.workspace.vfs.disk_reader();
            let discovery = vlie_workspace::Discovery::of(&roots, &reader);
            vlie_workspace::reconcile_membership(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                &discovery,
                &[],
            );
            let disc_inner_id = state.workspace.vfs.lookup(&disc_inner).unwrap();
            let disc_unclaimed_id = state.workspace.vfs.lookup(&disc_unclaimed).unwrap();
            assert!(
                state.file_in_working_set(disc_inner_id),
                "nested_first={nested_first}: reconciled file in nested `:inner` must be included"
            );
            assert!(
                !state.file_in_working_set(disc_unclaimed_id),
                "nested_first={nested_first}: reconciled unclaimed file in nested must be excluded"
            );
        }
    }

    /// REQ-9907: `ModuleWorkingSets::contains_module` resolves each module's
    /// descriptor through its deepest owning workspace root, keeping duplicate
    /// module IDs in different roots independent and honoring an unrestricted
    /// nested root inside a restricted outer root.
    #[test]
    fn module_selection_isolates_duplicate_module_ids_and_deepest_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root_a = tmp.path().join("root-a");
        let nested = root_a.join("nested");
        let root_b = tmp.path().join("root-b");
        for dir in [&root_a, &nested, &root_b] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let a_pom = root_a.join("app/pom.xml");
        let nested_pom = nested.join("sub/pom.xml");
        let b_pom = root_b.join("app/pom.xml");
        for pom in [&a_pom, &nested_pom, &b_pom] {
            std::fs::create_dir_all(pom.parent().unwrap()).unwrap();
            std::fs::write(pom, "<project/>").unwrap();
        }
        write_model(&root_a, &[(":app", &["app/src"])], &[":app"]);
        write_model(&nested, &[(":sub", &["sub/src"])], &[]);
        write_model(
            &root_b,
            &[(":app", &["app/src"]), (":core", &["core/src"])],
            &[":core"],
        );

        let mut working_sets = super::WorkingSets::default();
        for root in [&root_a, &nested, &root_b] {
            let model = vlie_project::load_project_config(root).unwrap().unwrap();
            working_sets.push(
                root.clone(),
                vlie_workspace::WorkingSet::from_config(&model),
                vlie_workspace::RootModules::default(),
                vlie_workspace::SourceLayout::default(),
            );
        }
        let selection = working_sets.module_selection();
        assert!(selection.contains_module(Some(":app"), Some(&a_pom)));
        assert!(
            selection.contains_module(Some(":sub"), Some(&nested_pom)),
            "unrestricted nested root must include its modules"
        );
        assert!(
            !selection.contains_module(Some(":app"), Some(&b_pom)),
            "duplicate `:app` in root B must be excluded by root B's working set"
        );
        assert!(selection.contains_module(Some(":core"), Some(&b_pom)));
    }
}
