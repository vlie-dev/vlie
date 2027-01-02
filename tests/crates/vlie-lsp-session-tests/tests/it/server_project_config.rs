// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_lsp_session::server::ServerState;
use vlie_salsa::{Db, SourceFile, VlieDatabase, check_enabled, rule_params_for_code};
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::Vfs;

#[salsa::tracked(returns(clone))]
fn probe_rule_a_with_check_enabled(db: &dyn Db, source: SourceFile) -> Option<SmolStr> {
    let file = source.file_id(db);
    if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
        return None;
    }
    rule_params_for_code(db, file, "ext/rule-a")
        .get_str("pattern")
        .map(SmolStr::from)
}

#[salsa::tracked(returns(copy))]
fn probe_rule_b_with_check_enabled(db: &dyn Db, source: SourceFile) -> Option<i64> {
    let file = source.file_id(db);
    if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
        return None;
    }
    rule_params_for_code(db, file, "ext/rule-b").get_int("max")
}

#[salsa::tracked(returns(copy))]
fn probe_only_check_enabled(db: &dyn Db, source: SourceFile) -> bool {
    check_enabled(db, source.file_id(db), DiagnosticKind::UnusedImport)
}

/// REQ-6227: a reload that changes only settings by path keeps the
/// configuration's handle and re-executes checks only in the files whose
/// settings changed.
#[test]
fn a_path_only_live_reload_reruns_checks_only_where_settings_changed() {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join(".vlie.toml");
    let write = |exclude: &str, level: &str| {
        let text = format!(
            "[lint]\nexclude = [{exclude}]\n[[lint.overrides]]\nfiles = [\"a/**\"]\n\
             [lint.overrides.rules]\nJ50001 = \"{level}\"\n"
        );
        std::fs::write(&config_path, text).unwrap();
    };
    write("", "off");
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut state = crate::support::state::closed_state();
    state.workspace.db = VlieDatabase::with_logs(Arc::clone(&logs));
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    let sources = ["a/A.java", "b/B.java"].map(|path| {
        let file_id = FileId::new(if path.starts_with('a') { 0 } else { 1 });
        let path = Vfs::canonical_path(&root.path().join(path));
        let source = SourceFile::new(
            &state.workspace.db,
            file_id,
            vlie_salsa::SourceText::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            vlie_core::logical_path(&path),
        );
        state.workspace.db.insert_file(file_id, source);
        source
    });
    let handle = state.workspace.db.diagnostics_configs()[0].1;
    let probe = |state: &ServerState| {
        *logs.lock() = Some(Vec::new());
        let on = sources.map(|source| probe_only_check_enabled(&state.workspace.db, source));
        let ran = logs.lock().take().unwrap();
        let count = ran
            .iter()
            .filter(|event| event.contains("probe_only_check_enabled"))
            .count();
        (on, count)
    };
    assert_eq!(probe(&state), ([false, true], 2));
    for (exclude, level, expected) in [
        ("", "hint", ([true, true], 1)),
        ("\"b/**\"", "hint", ([true, false], 1)),
        ("\"b/**\", \"z/**\"", "hint", ([true, false], 0)),
    ] {
        write(exclude, level);
        assert!(state.reload_project_configs(|_| true));
        assert_eq!(probe(&state), expected, "exclude = [{exclude}], {level}");
        assert!(state.workspace.db.diagnostics_configs()[0].1 == handle);
    }
    // An unchanged file changes nothing.
    assert!(!state.reload_project_configs(|_| true));
}

#[test]
fn compiler_config_reload_observes_changes_and_removals() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(".vlie.toml");
    std::fs::write(&path, "").unwrap();
    let mut state = crate::support::state::closed_state();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    std::fs::write(&path, "[compiler.java]\npreview = true\n").unwrap();
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(
        state
            .project_config()
            .unwrap()
            .compiler
            .java
            .effective_args(),
        ["--enable-preview"]
    );
    assert!(!state.reload_project_configs(|_| true));
    std::fs::write(&path, "").unwrap();
    assert!(state.reload_project_configs(|_| true));
    assert!(
        state
            .project_config()
            .unwrap()
            .compiler
            .java
            .effective_args()
            .is_empty()
    );
}

#[test]
fn parameter_only_live_reload_updates_in_place_without_invalidating_unrelated_checks() {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join(".vlie.toml");
    std::fs::write(
        &config_path,
        concat!(
            "[lint.rules.\"ext/rule-a\"]\npattern = \"^A\"\n",
            "[lint.rules.\"ext/rule-b\"]\nmax = 80\n",
        ),
    )
    .unwrap();

    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut state = crate::support::state::closed_state();
    state.workspace.db = VlieDatabase::with_logs(Arc::clone(&logs));
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));

    let canonical_file = Vfs::canonical_path(&root.path().join("A.java"));
    let file_id = FileId::new(0);
    let source = SourceFile::new(
        &state.workspace.db,
        file_id,
        vlie_salsa::SourceText::from("class A {}"),
        ContentHash::of("class A {}"),
        Language::Java,
        vlie_core::logical_path(&canonical_file),
    );
    state.workspace.db.insert_file(file_id, source);
    let handle_before = state.workspace.db.diagnostics_configs()[0].1;

    assert_eq!(
        probe_rule_a_with_check_enabled(&state.workspace.db, source).as_deref(),
        Some("^A")
    );
    assert_eq!(
        probe_rule_b_with_check_enabled(&state.workspace.db, source),
        Some(80)
    );
    assert!(probe_only_check_enabled(&state.workspace.db, source));

    std::fs::write(
        &config_path,
        concat!(
            "[lint.rules.\"ext/rule-a\"]\npattern = \"^A\"\n",
            "[lint.rules.\"ext/rule-b\"]\nmax = 120\n",
        ),
    )
    .unwrap();
    assert!(state.reload_project_configs(|_| true));
    assert!(
        state.workspace.db.diagnostics_configs()[0].1 == handle_before,
        "parameter-only reload must update the existing DiagnosticsConfig handle in place"
    );

    *logs.lock() = Some(Vec::new());
    assert_eq!(
        probe_rule_a_with_check_enabled(&state.workspace.db, source).as_deref(),
        Some("^A")
    );
    assert!(probe_only_check_enabled(&state.workspace.db, source));
    assert_eq!(
        probe_rule_b_with_check_enabled(&state.workspace.db, source),
        Some(120)
    );
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| {
            event.contains("probe_rule_a_with_check_enabled")
                || event.contains("probe_only_check_enabled")
        }),
        "parameter-only reload must not re-execute unrelated checks: {ran:?}"
    );
    assert!(
        ran.iter()
            .any(|event| event.contains("probe_rule_b_with_check_enabled")),
        "parameter-only reload must re-execute the check whose parameter changed: {ran:?}"
    );
}

#[test]
fn baseline_live_reload_updates_in_place_without_invalidating_checks() {
    let root = tempfile::tempdir().unwrap();
    let baseline_path = root.path().join("baseline.jsonl");
    std::fs::write(
        &baseline_path,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"old\"}\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();

    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut state = crate::support::state::closed_state();
    state.workspace.db = VlieDatabase::with_logs(Arc::clone(&logs));
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));

    let canonical_file = Vfs::canonical_path(&root.path().join("A.java"));
    let file_id = FileId::new(0);
    let source = SourceFile::new(
        &state.workspace.db,
        file_id,
        vlie_salsa::SourceText::from("class A { int x = ; }"),
        ContentHash::of("class A { int x = ; }"),
        Language::Java,
        vlie_core::logical_path(&canonical_file),
    );
    state.workspace.db.insert_file(file_id, source);
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let handle_before = state.workspace.db.diagnostics_configs()[0].1;
    assert!(probe_only_check_enabled(&state.workspace.db, source));
    let initial_diags = vlie_analysis::all_diagnostics(&state.workspace.db, source);
    assert!(!initial_diags.is_empty());
    assert!(
        handle_before
            .baseline(&state.workspace.db)
            .unwrap()
            .as_ref()
            .clone()
            .suppress(Path::new("A.java"), "J08001", "old")
    );

    // Editing the baseline file reloads in place without invalidating
    // check_enabled or all_diagnostics memos.
    std::fs::write(
        &baseline_path,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"updated\"}\n",
    )
    .unwrap();
    assert!(state.is_baseline_path(&baseline_path));
    assert!(state.reload_baselines_for(&baseline_path));
    assert!(
        state.workspace.db.diagnostics_configs()[0].1 == handle_before,
        "baseline reload must update the existing DiagnosticsConfig handle in place"
    );

    *logs.lock() = Some(Vec::new());
    assert!(probe_only_check_enabled(&state.workspace.db, source));
    assert_eq!(
        vlie_analysis::all_diagnostics(&state.workspace.db, source),
        initial_diags
    );
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| {
            event.contains("probe_only_check_enabled") || event.contains("WillExecute")
        }),
        "baseline reload must not re-execute analysis queries: {ran:?}"
    );
    assert!(
        handle_before
            .baseline(&state.workspace.db)
            .unwrap()
            .as_ref()
            .clone()
            .suppress(Path::new("A.java"), "J08001", "updated")
    );

    // Switching [lint].baseline to a different file with equal content must
    // also keep the same DiagnosticsConfig handle and leave analysis warm.
    let alias_path = root.path().join("baseline-copy.jsonl");
    std::fs::write(
        &alias_path,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"updated\"}\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline-copy.jsonl\"\n",
    )
    .unwrap();
    assert!(!state.reload_project_configs(|_| true));
    assert!(
        state.workspace.db.diagnostics_configs()[0].1 == handle_before,
        "equal-content baseline path change must keep the existing handle"
    );
    assert!(state.is_baseline_path(&alias_path));

    *logs.lock() = Some(Vec::new());
    assert_eq!(
        vlie_analysis::all_diagnostics(&state.workspace.db, source),
        initial_diags
    );
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| event.contains("WillExecute")),
        "equal-content baseline path switch must not re-execute analysis: {ran:?}"
    );
}

#[test]
fn reloading_directory_baselines_batches_the_database_change() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = crate::support::state::closed_state();
    for name in ["one", "two"] {
        let root = directory.path().join(name);
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            "[lint]\nbaseline = \"baseline.jsonl\"\n",
        )
        .unwrap();
        std::fs::write(root.join("baseline.jsonl"), "").unwrap();
        state.roots.push(root);
    }
    assert!(state.reload_project_configs(|_| true));
    let before = state.workspace.internal_changes;
    for root in &state.roots {
        std::fs::write(
            root.join("baseline.jsonl"),
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"new\"}\n",
        )
        .unwrap();
    }
    assert!(state.reload_baselines_under(directory.path()));
    assert_eq!(state.workspace.internal_changes, before + 1);
    for (_, config) in state.workspace.db.diagnostics_configs() {
        assert!(config.baseline(&state.workspace.db).is_some());
    }
}

fn replay_source(state: &mut ServerState, path: &Path) {
    state
        .workspace
        .synced_while_indexing
        .insert(path.to_path_buf());
    vlie_lsp_session::workspace::resync_after_indexing(state);
}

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
    let model: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": working_set,
        "modules": entries,
    }))
    .unwrap();
    vlie_sync_dispatch::write_project_config(root, &model).unwrap();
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

    let mut state = crate::support::state::closed_state();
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
    replay_source(&mut state, &added);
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
        let mut state = crate::support::state::closed_state();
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
            "nested_first={nested_first}: nested `:inner` must stay included"
        );
        assert!(
            state.file_in_working_set(nested_app_id),
            "nested_first={nested_first}: nested `:app` is selected by nested"
        );
        assert!(
            !state.file_in_working_set(nested_unclaimed_id),
            "nested_first={nested_first}: unclaimed file in nested must stay excluded"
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

        write_model(&nested, &[(":inner", &["inner/src"])], &[":inner"]);

        let roots = if nested_first {
            vec![nested.clone(), outer]
        } else {
            vec![outer, nested.clone()]
        };
        let mut state = crate::support::state::closed_state();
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

        let sync_inner = nested.join("inner/src/NewViaSync.java");
        let sync_unclaimed = nested.join("unclaimed/LooseViaSync.java");
        std::fs::write(&sync_inner, "class NewViaSync {}").unwrap();
        std::fs::write(&sync_unclaimed, "class LooseViaSync {}").unwrap();
        replay_source(&mut state, &sync_inner);
        replay_source(&mut state, &sync_unclaimed);
        let sync_inner_id = state.workspace.vfs.lookup(&sync_inner).unwrap();
        let sync_unclaimed_id = state.workspace.vfs.lookup(&sync_unclaimed).unwrap();
        assert!(
            state.file_in_working_set(sync_inner_id),
            "nested_first={nested_first}: sync_source file in `:inner` must be included"
        );
        assert!(
            !state.file_in_working_set(sync_unclaimed_id),
            "nested_first={nested_first}: sync_source unclaimed file must be excluded"
        );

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
            "nested_first={nested_first}: reconciled file in `:inner` must be included"
        );
        assert!(
            !state.file_in_working_set(disc_unclaimed_id),
            "nested_first={nested_first}: reconciled unclaimed file must be excluded"
        );
    }
}

/// Malformed `.vlie.toml` and malformed `[lint].baseline` files each show a
/// single `window/showMessage` warning per condition key, apply safe defaults,
/// track `is_baseline_ancestor`, and clear the condition once fixed; reloading
/// an updated project model recomputes `working_sets`.
#[tokio::test]
async fn malformed_vlie_toml_baseline_recovery_and_working_set_recomputation() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join(".vlie.toml");
    let sub = root.path().join("config");
    let base = sub.join("baseline.jsonl");
    std::fs::create_dir_all(root.path().join("a/src")).unwrap();
    std::fs::create_dir_all(root.path().join("b/src")).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    let fa = root.path().join("a/src/A.java");
    let fb = root.path().join("b/src/B.java");
    std::fs::write(&fa, "class A {}").unwrap();
    std::fs::write(&fb, "class B {}").unwrap();

    let (client, mut wire) = Wire::capture();
    client
        .filter()
        .set_client(serde_json::json!({ "window": { "showMessage": {} } }));
    let mut state = ServerState::new(client);
    state.roots = vec![root.path().to_path_buf()];

    std::fs::write(&cfg, "broken = [[[").unwrap();
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(
        state.project_config(),
        Some(&vlie_sync_dispatch::Config::default())
    );
    // Repeat while still broken -> deduplicated by `show_once`.
    assert!(!state.reload_project_configs(|_| true));

    std::fs::write(&base, "{not jsonl\n").unwrap();
    std::fs::write(&cfg, "[lint]\nbaseline = \"config/baseline.jsonl\"\n").unwrap();
    assert!(!state.reload_project_configs(|_| true));
    assert!(state.is_baseline_ancestor(&sub));
    assert!(!state.is_baseline_ancestor(&base));
    assert!(
        state.workspace.db.diagnostics_configs()[0]
            .1
            .baseline(&state.workspace.db)
            .is_none()
    );

    std::fs::write(
        &base,
        "{\"file\":\"a/src/A.java\",\"code\":\"J08001\",\"message\":\"m\"}\n",
    )
    .unwrap();
    assert!(state.reload_baselines_for(&base));
    assert!(
        state.workspace.db.diagnostics_configs()[0]
            .1
            .baseline(&state.workspace.db)
            .is_some()
    );

    vlie_lsp_session::window::log_warning(&state.client, "done");
    let mut shown = Vec::new();
    loop {
        let m = wire.next().await;
        if m["params"]["message"] == "done" {
            break;
        }
        if m["method"] == "window/showMessage" {
            shown.push(m["params"]["message"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[0].contains("Vlie ignores") && shown[1].contains("[lint].baseline"));

    let install = |state: &mut ServerState, dir: &Path| {
        use vlie_lsp_workspace_indexing::{FolderScan, Scan, Scanned};
        let prog = vlie_lsp_delivery::window::Progress::unreported(state.client.clone());
        state.workspace.indexing = Some(prog.clone());
        let scan = vlie_workspace::scan_workspace(dir, &state.workspace.vfs.disk_reader());
        state.scanned(Scanned::Done(Scan {
            progress: prog,
            files: 2,
            started: std::time::Instant::now(),
            roots: state.roots.clone(),
            fingerprints: Vec::new(),
            stores: vec![None],
            scans: vec![(dir.to_path_buf(), FolderScan::Plain(Box::new(scan)))],
        }));
    };
    write_model(
        root.path(),
        &[(":a", &["a/src"]), (":b", &["b/src"])],
        &[":a"],
    );
    install(&mut state, root.path());
    assert!(state.file_in_working_set(state.workspace.vfs.lookup(&fa).unwrap()));
    assert!(!state.file_in_working_set(state.workspace.vfs.lookup(&fb).unwrap()));

    state.reload();
    write_model(
        root.path(),
        &[(":a", &["a/src"]), (":b", &["b/src"])],
        &[":b"],
    );
    install(&mut state, root.path());
    assert!(!state.file_in_working_set(state.workspace.vfs.lookup(&fa).unwrap()));
    assert!(state.file_in_working_set(state.workspace.vfs.lookup(&fb).unwrap()));
}
