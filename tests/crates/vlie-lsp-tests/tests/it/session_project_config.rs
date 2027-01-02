// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Db, SourceFile, check_enabled, rule_params_for_code};
use vlie_vfs::Vfs;

use vlie_lsp_session::server::ServerState;
use vlie_test_mocks::database_with_logs;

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
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = database_with_logs(Arc::clone(&logs));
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
    let mut state = vlie_lsp_tests::state::closed_state();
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
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = database_with_logs(Arc::clone(&logs));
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
        !ran.iter()
            .any(|event| event.contains("probe_rule_a_with_check_enabled")
                || event.contains("probe_only_check_enabled")),
        "parameter-only reload must not re-execute unrelated checks calling check_enabled: {ran:?}"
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
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = database_with_logs(Arc::clone(&logs));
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
    let mut state = vlie_lsp_tests::state::closed_state();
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
