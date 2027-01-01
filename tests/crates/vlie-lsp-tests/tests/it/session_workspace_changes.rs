// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::workspace::files_changed;
use vlie_sync_dispatch::folder_holding;
use vlie_vfs::{ChangeKind, Vfs};

#[tokio::test]
async fn file_operations_that_unwind_release_waiting_requests() {
    let mut state = vlie_lsp_tests::state::closed_state();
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
    let mut state = vlie_lsp_tests::state::closed_state();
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
                "session_workspace_changes::user_configuration_reload_respects_project_shadowing",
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
    let mut state = vlie_lsp_tests::state::closed_state();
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
    let mut state = vlie_lsp_tests::state::closed_state();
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

#[test]
fn build_files_and_sources_are_told_apart() {
    assert!(vlie_lsp_session::disk_sync::is_build_file(Path::new(
        "/w/app/build.gradle.kts"
    )));
    assert!(vlie_lsp_session::disk_sync::is_build_file(Path::new("/w/pom.xml")));
    assert!(vlie_lsp_session::disk_sync::is_build_file(Path::new(
        "/w/MODULE.bazel"
    )));
    assert!(vlie_lsp_session::disk_sync::is_build_file(Path::new(
        "/w/app/BUILD.bazel"
    )));
    assert!(!vlie_lsp_session::disk_sync::is_build_file(Path::new("/w/App.java")));
    assert!(vlie_lsp_watch::is_source(Path::new("/w/App.kt")));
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
    let strip_verbatim = |path: &Path| -> PathBuf {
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
