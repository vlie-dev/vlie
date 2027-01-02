// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_lsp_session::disk_sync::rescanned;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::workspace::{file_operations_changed, files_changed};
use vlie_sync_dispatch::{build_file_for, folder_holding};
use vlie_vfs::{ChangeKind, RawFileEvent, Vfs};

use crate::disk_sync::{members, open, state_over};
use crate::disk_sync_membership::reconcile_now;

#[tokio::test]
async fn file_operations_that_unwind_release_waiting_requests() {
    let mut state = crate::support::state::closed_state();
    state.workspace.membership.begin_file_operations();
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    let failed = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
        files_changed(&mut state, std::iter::from_fn(|| panic!("report failed")));
    }));
    assert!(failed.is_err());
    assert!(wait.ready().await.is_err());
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
}

/// REQ-9950: unrelated and unchanged events cause no database write;
/// the nearer nested config shadows a change to its parent.
#[tokio::test]
async fn only_folders_reached_by_a_changed_config_are_updated() {
    let workspace = tempfile::tempdir().unwrap();
    let first = workspace.path().join("first");
    let nested = first.join("nested");
    let second = workspace.path().join("second");
    for root in [&nested, &second] {
        std::fs::create_dir_all(root).unwrap();
    }
    let root_config = first.join(".vlie.toml");
    let nested_config = nested.join(".vlie.toml");
    std::fs::write(&root_config, "[lint.rules]\nJ50001 = \"warning\"\n").unwrap();
    std::fs::write(&nested_config, "[lint.rules]\nJ50001 = \"off\"\n").unwrap();
    let mut state = crate::support::state::closed_state();
    state.roots = vec![first, second.clone(), nested];
    assert!(state.reload_project_configs(|_| true));
    let before = state.workspace.db.diagnostics_configs().to_vec();
    let changes = state.workspace.internal_changes;
    files_changed(&mut state, [(root_config.clone(), ChangeKind::Modified)]);
    assert_eq!(state.workspace.internal_changes, changes);
    let unrelated = second.join("subdir/.vlie.toml");
    std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
    std::fs::write(&unrelated, "[lint]\nenabled = false\n").unwrap();
    files_changed(&mut state, [(unrelated, ChangeKind::Created)]);
    assert_eq!(state.workspace.internal_changes, changes);
    std::fs::write(&root_config, "[lint.rules]\nJ50001 = \"error\"\n").unwrap();
    files_changed(&mut state, [(root_config, ChangeKind::Modified)]);
    let after = state.workspace.db.diagnostics_configs();
    assert!(after[0].1 != before[0].1, "the first config did not change");
    assert!(after[1..] == before[1..], "an unaffected config changed");
    assert_eq!(state.workspace.internal_changes, changes + 1);
}

/// Removing a middle or tail root, or replacing a root at the same index with
/// identical settings, reconciles shifted `project_configs`, `baseline_paths`,
/// and `db.diagnostics_configs()` even when `reaches` returns `false`.
#[tokio::test]
async fn reload_project_configs_reconciles_middle_tail_and_same_index_root_changes() {
    let dir = tempfile::tempdir().unwrap();
    let base = Vfs::canonical_path(dir.path());
    let root_a = base.join("a");
    let root_b = base.join("b");
    let root_c = base.join("c");
    let root_d = base.join("d");
    for root in [&root_a, &root_b, &root_c, &root_d] {
        std::fs::create_dir_all(root).unwrap();
    }
    let baseline_a = root_a.join("base-a.jsonl");
    let baseline_b = root_b.join("base-b.jsonl");
    let baseline_c = root_c.join("base-c.jsonl");
    for baseline in [&baseline_a, &baseline_b, &baseline_c] {
        std::fs::write(baseline, "").unwrap();
    }
    std::fs::write(
        root_a.join(".vlie.toml"),
        "[lint]\nbaseline = \"base-a.jsonl\"\n",
    )
    .unwrap();
    std::fs::write(
        root_b.join(".vlie.toml"),
        "[lint]\nbaseline = \"base-b.jsonl\"\n[lint.rules]\nJ50001 = \"off\"\n",
    )
    .unwrap();
    std::fs::write(
        root_c.join(".vlie.toml"),
        "[lint]\nbaseline = \"base-c.jsonl\"\n[lint.rules]\nJ50001 = \"hint\"\n",
    )
    .unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![root_a.clone(), root_b, root_c.clone()];
    assert!(state.reload_project_configs(|_| true));
    let handle_a_before = state.workspace.db.diagnostics_configs()[0].1;
    assert_eq!(state.workspace.db.diagnostics_configs().len(), 3);
    assert!(state.is_baseline_path(&baseline_a));
    assert!(state.is_baseline_path(&baseline_b));
    assert!(state.is_baseline_path(&baseline_c));

    // 1. Middle root `b` removed (`[a, b, c]` -> `[a, c]`): even when `reaches`
    //    returns `false`, shifted index 1 must reconcile to `c`'s identity and baseline.
    state.roots = vec![root_a.clone(), root_c.clone()];
    assert!(state.reload_project_configs(|_| false));
    assert_eq!(state.workspace.project_configs.len(), 2);
    assert_eq!(state.workspace.baseline_paths.len(), 2);
    assert_eq!(state.workspace.db.diagnostics_configs().len(), 2);
    assert!(
        state.workspace.db.diagnostics_configs()[0].1 == handle_a_before,
        "unchanged prefix root `a` keeps its handle"
    );
    assert_eq!(
        state.workspace.db.diagnostics_configs()[1].0,
        vlie_core::logical_path(&root_c),
        "shifted index 1 must carry `c`'s root identity"
    );
    assert!(state.is_baseline_path(&baseline_a));
    assert!(!state.is_baseline_path(&baseline_b));
    assert!(state.is_baseline_path(&baseline_c));

    // 2. Replace index 1 (`[a, c]` -> `[a, d]`) where `d` has default config and
    //    no baseline, and `reaches` returns `false`.
    state.roots = vec![root_a.clone(), root_d.clone()];
    assert!(state.reload_project_configs(|_| false));
    assert_eq!(
        state.workspace.db.diagnostics_configs()[1].0,
        vlie_core::logical_path(&root_d),
        "same-index replacement must update diagnostic root identity"
    );
    assert!(!state.is_baseline_path(&baseline_c));
    assert!(state.workspace.baseline_paths[1].is_none());

    // 3. Replace `[a, d]` -> `[a, d2]` with identical default settings on both `d` and `d2`.
    let root_d2 = base.join("d2");
    std::fs::create_dir_all(&root_d2).unwrap();
    let handle_d = state.workspace.db.diagnostics_configs()[1].1;
    state.roots = vec![root_a.clone(), root_d2.clone()];
    assert!(state.reload_project_configs(|_| false));
    assert_eq!(
        state.workspace.db.diagnostics_configs()[1].0,
        vlie_core::logical_path(&root_d2)
    );
    assert!(
        state.workspace.db.diagnostics_configs()[1].1 != handle_d,
        "replacing a root with identical settings must not reuse the old root's handle"
    );

    // 4. Tail root removal (`[a, d2]` -> `[a]`).
    state.roots = vec![root_a.clone()];
    assert!(state.reload_project_configs(|_| false));
    assert_eq!(state.workspace.project_configs.len(), 1);
    assert_eq!(state.workspace.baseline_paths.len(), 1);
    assert_eq!(state.workspace.db.diagnostics_configs().len(), 1);
    assert_eq!(
        state.workspace.db.diagnostics_configs()[0].0,
        vlie_core::logical_path(&root_a)
    );
}

#[tokio::test]
async fn user_configuration_reload_respects_project_shadowing() {
    // A separate process isolates the user root from other tests in a
    // cargo test process. Nextest also runs this child with the chosen root.
    const CHILD: &str = "VLIE_TEST_USER_CONFIG_RELOAD_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "workspace::user_configuration_reload_respects_project_shadowing",
            ])
            .env(CHILD, "1")
            .env("XDG_CONFIG_HOME", home.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let user = vlie_sync_dispatch::config::user_config_path().unwrap();
    std::fs::create_dir_all(user.parent().unwrap()).unwrap();
    std::fs::write(&user, "[format]\nindent_width = 2\n").unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let first = workspace.path().join("first");
    let second = workspace.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(second.join(".vlie.toml"), "[format]\nindent_width = 3\n").unwrap();
    let mut state = crate::support::state::closed_state();
    state.roots = vec![first, second];
    assert!(state.reload_project_configs(|_| true));
    let widths = |state: &ServerState| {
        state
            .workspace
            .project_configs
            .iter()
            .map(|(root, config)| {
                config
                    .format
                    .resolve(
                        vlie_core::Language::Java,
                        &root.join("A.java"),
                        Default::default(),
                    )
                    .indent_width
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(widths(&state), [2, 3]);
    std::fs::write(&user, "[format]\nindent_width = 5\n").unwrap();
    files_changed(&mut state, [(user.clone(), ChangeKind::Modified)]);
    assert_eq!(widths(&state), [5, 3]);
    std::fs::remove_file(&user).unwrap();
    files_changed(&mut state, [(user.clone(), ChangeKind::Deleted)]);
    assert_eq!(
        widths(&state),
        [
            vlie_sync_dispatch::FormatSettings::default().indent_width,
            3
        ]
    );
    // Without its directory, a watcher reports only the directory, which
    // can come with the file already in it.
    let directory = user.parent().unwrap();
    std::fs::remove_dir(directory).unwrap();
    vlie_lsp_session::watch::refresh_config_watch(&mut state);
    std::fs::create_dir(directory).unwrap();
    std::fs::write(&user, "[format]\nindent_width = 7\n").unwrap();
    let directory = Vfs::canonical_path(directory);
    files_changed(&mut state, [(directory, ChangeKind::Created)]);
    assert_eq!(widths(&state), [7, 3]);
}

/// A client may name a workspace through a symlink. Its ancestor
/// configuration applies to files stored under the canonical VFS root.
#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_workspace_uses_the_clients_config_ancestors() {
    let workspace = tempfile::tempdir().unwrap();
    let physical = workspace.path().join("physical/project");
    let logical = workspace.path().join("logical/project");
    std::fs::create_dir_all(&physical).unwrap();
    std::fs::create_dir_all(logical.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&physical, &logical).unwrap();
    let config = logical.parent().unwrap().join(".vlie.toml");
    std::fs::write(&config, "[lint.rules]\nJ50001 = \"off\"\n").unwrap();
    let first = workspace.path().join("first");
    std::fs::create_dir_all(&first).unwrap();
    let mut state = crate::support::state::closed_state();
    state.roots = vec![first, logical];
    assert!(state.reload_project_configs(|_| true));
    let file = Vfs::canonical_path(&physical.join("A.java"));
    let kind = vlie_diagnostics::DiagnosticKind::UnusedImport;
    let level = |state: &ServerState| {
        vlie_salsa::diagnostics_config_for_path(&state.workspace.db, &file)
            .unwrap()
            .resolve_severity(&state.workspace.db, kind, kind.default_severity())
    };
    assert_eq!(level(&state), None);
    std::fs::write(&config, "[lint.rules]\nJ50001 = \"warning\"\n").unwrap();
    files_changed(&mut state, [(config, ChangeKind::Modified)]);
    assert_eq!(level(&state), Some(vlie_diagnostics::Severity::Warning));
}

#[cfg(unix)]
#[test]
fn folder_holding_matches_files_reached_through_a_workspace_alias() {
    use std::os::unix::fs::symlink;

    let real = tempfile::tempdir().unwrap();
    let inner = real.path().join("inner");
    let file = inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = inner.join("src/test/java/Missing.java");

    let alias_parent = tempfile::tempdir().unwrap();
    let outer_alias = alias_parent.path().join("outer-alias");
    let inner_alias = alias_parent.path().join("inner-alias");
    symlink(real.path(), &outer_alias).unwrap();
    symlink(&inner, &inner_alias).unwrap();

    // Single aliased root matches canonical file path and missing descendant.
    let single = vec![outer_alias.clone()];
    assert_eq!(folder_holding(&single, &file), Some(outer_alias.clone()));
    assert_eq!(folder_holding(&single, &missing), Some(outer_alias));

    // Overlapping real outer root + aliased deeper root must choose the deeper root
    // for both existing and missing files under the deeper folder.
    let overlapping = vec![real.path().canonicalize().unwrap(), inner_alias.clone()];
    assert_eq!(
        folder_holding(&overlapping, &file),
        Some(inner_alias.clone()),
        "an aliased deeper folder must win over an outer real folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &missing),
        Some(inner_alias),
        "a missing file under an aliased deeper folder must still select that folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &real.path().join("pom.xml")),
        Some(real.path().canonicalize().unwrap())
    );
}

#[cfg(windows)]
#[test]
fn folder_holding_matches_overlapping_verbatim_and_ordinary_windows_roots() {
    let strip_verbatim = |path: &std::path::Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let tmp = tempfile::tempdir().unwrap();
    let verbatim_outer = tmp.path().canonicalize().unwrap();
    let ordinary_outer = strip_verbatim(&verbatim_outer);
    let verbatim_inner = verbatim_outer.join("inner");
    let ordinary_inner = ordinary_outer.join("inner");
    let file = ordinary_inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = verbatim_inner.join("src/test/java/Missing.java");

    let roots = vec![ordinary_outer.clone(), verbatim_inner.clone()];
    assert_eq!(folder_holding(&roots, &file), Some(verbatim_inner.clone()));
    assert_eq!(folder_holding(&roots, &missing), Some(verbatim_inner));
    assert_eq!(
        folder_holding(&roots, &verbatim_outer.join("pom.xml")),
        Some(ordinary_outer)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn creation_notification_through_symlink_alias_preserves_open_buffer_and_single_id() {
    use gen_lsp_types::DidCloseTextDocumentParams;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let real_src = root.join("real_src");
    let alias_src = root.join("alias_src");
    std::fs::create_dir_all(&real_src).unwrap();
    std::os::unix::fs::symlink(&real_src, &alias_src).unwrap();

    let real_file = real_src.join("App.java");
    let alias_file = alias_src.join("App.java");
    std::fs::write(&real_file, "class App { int initial = 0; }\n").unwrap();

    let mut state = state_over(&root);
    let initial_id = state.workspace.vfs.lookup(&real_file).unwrap();
    let editor_text = "class App { int unsaved_overlay = 42; }\n";
    open(&mut state, &real_file, editor_text);

    // Disk text changes while a creation notification arrives under the symlink alias spelling.
    let disk_text = "class App { int disk_saved = 99; }\n";
    std::fs::write(&real_file, disk_text).unwrap();
    file_operations_changed(&mut state, [(alias_file.clone(), ChangeKind::Created)]);
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    reconcile_now(&mut state);

    assert_eq!(state.workspace.vfs.lookup(&alias_file), Some(initial_id));
    assert_eq!(state.workspace.vfs.lookup(&real_file), Some(initial_id));
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(initial_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        editor_text,
        "symlink-aliased Created notification must not clobber the active editor overlay"
    );
    assert_eq!(
        state.workspace.db.file_durability(initial_id),
        Some(salsa::Durability::LOW)
    );
    assert_eq!(
        members(&state)
            .iter()
            .filter(|&&id| id == initial_id)
            .count(),
        1
    );

    // Closing the buffer drops the overlay and reloads the on-disk text at MEDIUM durability.
    let close: DidCloseTextDocumentParams = serde_json::from_value(serde_json::json!({
        "textDocument": {"uri": vlie_lsp_session::uri::from_path(&real_file)}
    }))
    .unwrap();
    state.did_close(close);
    reconcile_now(&mut state);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(initial_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        disk_text
    );
    assert_eq!(
        state.workspace.db.file_durability(initial_id),
        Some(salsa::Durability::MEDIUM)
    );
}

#[tokio::test]
async fn large_directory_and_file_operation_batches_coalesce_and_settle_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let old_pkg = root.join("old_pkg");
    let new_pkg = root.join("new_pkg");
    let added_pkg = root.join("added_pkg");
    let flat = root.join("flat");
    std::fs::create_dir_all(&old_pkg).unwrap();
    std::fs::create_dir_all(&flat).unwrap();

    for i in 0..16 {
        std::fs::write(
            old_pkg.join(format!("Moved{i}.java")),
            format!("class Moved{i} {{}}\n"),
        )
        .unwrap();
        std::fs::write(flat.join(format!("Keep{i}.kt")), format!("class Keep{i}\n")).unwrap();
    }

    let mut state = state_over(&root);

    // Perform a multi-directory rename, directory creation, and rapid per-file churn on disk.
    std::fs::rename(&old_pkg, &new_pkg).unwrap();
    std::fs::create_dir_all(&added_pkg).unwrap();
    for i in 0..20 {
        let ext = if i % 2 == 0 { "java" } else { "kt" };
        std::fs::write(
            added_pkg.join(format!("Added{i}.{ext}")),
            format!("class Added{i} {{}}\n"),
        )
        .unwrap();
    }

    let mut batch = vec![
        (old_pkg.clone(), ChangeKind::Deleted),
        (new_pkg.clone(), ChangeKind::Created),
        (added_pkg.clone(), ChangeKind::Created),
    ];
    for i in 0..16 {
        let keep_path = flat.join(format!("Keep{i}.kt"));
        if i < 8 {
            std::fs::write(&keep_path, format!("class Keep{i} {{ val v = {i} }}\n")).unwrap();
            batch.push((keep_path.clone(), ChangeKind::Modified));
            batch.push((keep_path, ChangeKind::Modified));
        } else {
            std::fs::remove_file(&keep_path).unwrap();
            batch.push((keep_path.clone(), ChangeKind::Modified));
            batch.push((keep_path, ChangeKind::Deleted));
        }
        let transient = flat.join(format!("Transient{i}.java"));
        batch.push((transient.clone(), ChangeKind::Created));
        batch.push((transient.clone(), ChangeKind::Modified));
        if i % 2 == 0 {
            std::fs::write(&transient, format!("class Transient{i} {{}}\n")).unwrap();
        } else {
            batch.push((transient, ChangeKind::Deleted));
        }
    }

    file_operations_changed(&mut state, batch);

    // Directory rescans stage off the main loop, holding the file-operations barrier until ready.
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .expect("directory creation/move must hold the file-operation barrier until rescanned");
    assert!(
        state
            .workspace
            .db
            .lookup_file(
                state
                    .workspace
                    .vfs
                    .lookup(&old_pkg.join("Moved0.java"))
                    .unwrap()
            )
            .is_some(),
        "deletion half must wait for the staged directory rescan so state never tears"
    );

    let staged_events: Vec<RawFileEvent> = [
        (old_pkg, ChangeKind::Deleted),
        (new_pkg, ChangeKind::Created),
        (added_pkg, ChangeKind::Created),
    ]
    .into_iter()
    .chain((0..16).flat_map(|i| {
        let keep = flat.join(format!("Keep{i}.kt"));
        let keep_kind = if i < 8 {
            ChangeKind::Modified
        } else {
            ChangeKind::Deleted
        };
        let transient = flat.join(format!("Transient{i}.java"));
        let mut items = vec![(keep, keep_kind)];
        if i % 2 == 0 {
            items.push((transient, ChangeKind::Created));
        }
        items
    }))
    .map(|(path, kind)| RawFileEvent { path, kind })
    .collect();
    let stage = state
        .workspace
        .vfs
        .prepare_disk_stage(&staged_events)
        .read();
    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    wait.ready().await.unwrap();
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    reconcile_now(&mut state);

    let mut fresh = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(&mut fresh.workspace.db, &mut fresh.workspace.vfs, &root);
    let mut actual_paths: Vec<_> = members(&state)
        .into_iter()
        .map(|id| state.workspace.vfs.file_path(id).to_path_buf())
        .collect();
    let mut fresh_paths: Vec<_> = members(&fresh)
        .into_iter()
        .map(|id| fresh.workspace.vfs.file_path(id).to_path_buf())
        .collect();
    actual_paths.sort();
    fresh_paths.sort();
    assert_eq!(actual_paths, fresh_paths);
    assert_eq!(actual_paths.len(), 16 + 20 + 8 + 8);
}

#[test]
fn nested_and_duplicate_folder_changes_preserve_deepest_folder_resolution() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let outer = dir.path().canonicalize().unwrap();
    let mid = outer.join("mid");
    let inner = mid.join("inner");
    std::fs::create_dir_all(inner.join("src")).unwrap();

    std::fs::write(outer.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(mid.join("build.gradle"), "").unwrap();
    std::fs::write(inner.join("build.gradle.kts"), "").unwrap();
    std::fs::write(
        outer.join(".vlie.toml"),
        "[lint.rules]\nJ50001 = \"hint\"\n",
    )
    .unwrap();
    std::fs::write(
        mid.join(".vlie.toml"),
        "[lint.rules]\nJ50001 = \"warning\"\n",
    )
    .unwrap();
    std::fs::write(
        inner.join(".vlie.toml"),
        "[lint.rules]\nJ50001 = \"error\"\n",
    )
    .unwrap();

    let inner_file = inner.join("src/Deep.java");
    let mid_file = mid.join("Mid.java");
    let outer_file = outer.join("Top.java");

    // Duplicate and out-of-order folder registrations deduplicate and pick the deepest folder.
    let mut state = crate::support::state::closed_state();
    state.connection_roots = Some(vec![
        outer.clone(),
        inner.clone(),
        outer.clone(),
        mid.clone(),
        inner.clone(),
    ]);
    state.register_connection();
    assert_eq!(state.roots, vec![outer.clone(), inner.clone(), mid.clone()]);

    assert_eq!(
        folder_holding(&state.roots, &inner_file),
        Some(inner.clone())
    );
    assert_eq!(folder_holding(&state.roots, &mid_file), Some(mid.clone()));
    assert_eq!(
        folder_holding(&state.roots, &outer_file),
        Some(outer.clone())
    );
    assert_eq!(
        build_file_for(&state.roots, Some(&inner_file)),
        Some(inner.join("build.gradle.kts"))
    );
    assert_eq!(
        build_file_for(&state.roots, Some(&mid_file)),
        Some(mid.join("build.gradle"))
    );

    let severity_at = |state: &ServerState, file: &std::path::Path| {
        let kind = DiagnosticKind::UnusedImport;
        vlie_salsa::diagnostics_config_for_path(&state.workspace.db, file)
            .unwrap()
            .resolve_severity(&state.workspace.db, kind, kind.default_severity())
    };
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(severity_at(&state, &inner_file), Some(Severity::Error));
    assert_eq!(severity_at(&state, &mid_file), Some(Severity::Warning));
    assert_eq!(severity_at(&state, &outer_file), Some(Severity::Hint));

    // Removing the deepest folder falls back to `mid`, and removing `mid` falls back to `outer`.
    state.connection_roots = Some(vec![outer.clone(), mid.clone()]);
    state.register_connection();
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(folder_holding(&state.roots, &inner_file), Some(mid));
    assert_eq!(severity_at(&state, &inner_file), Some(Severity::Warning));

    state.connection_roots = Some(vec![outer.clone()]);
    state.register_connection();
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(folder_holding(&state.roots, &inner_file), Some(outer));
    assert_eq!(severity_at(&state, &inner_file), Some(Severity::Hint));
}
