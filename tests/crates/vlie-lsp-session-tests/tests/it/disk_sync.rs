// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::support::state::take_due;
use vlie_lsp_delivery::refresh::Feature;
use vlie_lsp_session::disk_sync::{apply, closed, reconcile_later, sync_paths};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::workspace::{file_operations_changed, files_changed, replay_buffered};
use vlie_salsa::{Db as _, FileId};
use vlie_vfs::{ChangeKind, DiskValidation};

use crate::disk_sync_membership::reconcile_now;

pub(crate) fn state_over(root: &Path) -> ServerState {
    let mut state = crate::support::state::closed_state();
    state.roots = vec![root.to_path_buf()];
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, root);
    state
}

pub(crate) fn sync(state: &mut ServerState, path: &Path, kind: ChangeKind) {
    sync_paths(state, [(path.to_path_buf(), kind)]);
}

pub(crate) fn open(state: &mut ServerState, path: &Path, text: &str) {
    let language_id = if path.extension().is_some_and(|ext| ext == "kt") {
        "kotlin"
    } else {
        "java"
    };
    let params = serde_json::from_value(serde_json::json!({
        "textDocument": {
            "uri": vlie_lsp_session::uri::from_path(path),
            "languageId": language_id, "version": 1, "text": text,
        }
    }))
    .unwrap();
    state.did_open(params);
}

pub(crate) fn members(state: &ServerState) -> Vec<FileId> {
    state
        .workspace
        .db
        .workspace()
        .unwrap()
        .files(&state.workspace.db)
        .to_vec()
}

#[test]
fn unread_disk_events_are_retained_for_discovery() {
    let mut state = crate::support::state::closed_state();
    let unread = PathBuf::from("src/A.kt");
    apply(
        &mut state,
        DiskValidation {
            unread: vec![unread.clone()],
            ..DiskValidation::default()
        },
    );
    assert!(
        state
            .workspace
            .layout
            .unread_paths()
            .any(|p| p == unread.as_path())
    );
}

#[tokio::test]
async fn a_rename_chain_reaches_both_destinations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, b, c) = (
        root.join("A.java"),
        root.join("B.java"),
        root.join("C.java"),
    );
    std::fs::write(&a, "class A {}").unwrap();
    std::fs::write(&b, "class B {}").unwrap();
    let mut state = state_over(&root);

    std::fs::rename(&b, &c).unwrap();
    std::fs::rename(&a, &b).unwrap();
    sync_paths(
        &mut state,
        [
            (b.clone(), ChangeKind::Deleted),
            (c.clone(), ChangeKind::Created),
            (a.clone(), ChangeKind::Deleted),
            (b.clone(), ChangeKind::Created),
        ],
    );
    reconcile_now(&mut state);

    for (path, text) in [(&b, "class A {}"), (&c, "class B {}")] {
        let file = state.workspace.vfs.lookup(path).unwrap();
        let sf = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(sf.content(&state.workspace.db).as_ref(), text);
        assert!(members(&state).contains(&file));
    }
    assert!(
        state
            .workspace
            .vfs
            .lookup(&a)
            .is_none_or(|f| state.workspace.db.lookup_file(f).is_none())
    );
    let mut fresh = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(&mut fresh.workspace.db, &mut fresh.workspace.vfs, &root);
    assert_eq!(members(&state).len(), members(&fresh).len());
}

#[tokio::test]
async fn syncing_skips_unchanged_content_and_repeated_deletes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();

    let mut state = state_over(&root);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    assert_eq!(take_due(&mut state), []);
    let before_changes = state.workspace.internal_changes;

    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(2))
        .unwrap();
    sync(&mut state, &path, ChangeKind::Modified);
    assert_eq!(state.workspace.internal_changes, before_changes);
    assert_eq!(take_due(&mut state), []);

    std::fs::write(&path, "class A { int x; }").unwrap();
    sync(&mut state, &path, ChangeKind::Modified);
    assert_eq!(state.workspace.internal_changes, before_changes + 1);
    assert!(!take_due(&mut state).is_empty());
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class A { int x; }"
    );

    std::fs::write(&path, b"class A { // \xFF\n}").unwrap();
    sync(&mut state, &path, ChangeKind::Modified);
    let after_first_bad = state.workspace.internal_changes;
    std::fs::write(&path, b"class A { // \xFE\n}").unwrap();
    sync(&mut state, &path, ChangeKind::Modified);
    assert_eq!(state.workspace.internal_changes, after_first_bad + 1);

    std::fs::remove_file(&path).unwrap();
    sync(&mut state, &path, ChangeKind::Deleted);
    let after_delete = state.workspace.internal_changes;
    assert!(state.workspace.db.lookup_file(file).is_none());
    sync(&mut state, &path, ChangeKind::Deleted);
    assert_eq!(state.workspace.internal_changes, after_delete);

    std::fs::write(&path, "class A { int x; }").unwrap();
    sync(&mut state, &path, ChangeKind::Created);
    assert_eq!(state.workspace.internal_changes, after_delete + 1);
    reconcile_now(&mut state);
    assert!(state.workspace.db.lookup_file(file).is_some() && members(&state).contains(&file));
}

#[tokio::test]
async fn one_report_is_one_batch_classified_by_what_the_workspace_held() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, b) = (root.join("A.java"), root.join("B.java"));
    std::fs::write(&a, "class A {}").unwrap();
    let mut state = state_over(&root);
    let file = state.workspace.vfs.lookup(&a).unwrap();
    let before = state.workspace.internal_changes;

    std::fs::write(&a, "class A { int x; }").unwrap();
    std::fs::write(&b, "class B {}").unwrap();
    files_changed(
        &mut state,
        [
            (a.clone(), ChangeKind::Deleted),
            (a, ChangeKind::Created),
            (b.clone(), ChangeKind::Created),
        ],
    );
    assert_eq!(state.workspace.internal_changes, before + 1);
    let sf = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(
        sf.content(&state.workspace.db).as_ref(),
        "class A { int x; }"
    );
    reconcile_now(&mut state);
    let b_file = state.workspace.vfs.lookup(&b).unwrap();
    assert!(members(&state).contains(&file) && members(&state).contains(&b_file));
}

#[tokio::test]
async fn overlaid_java_and_kotlin_files_keep_editor_text_on_disk_edit_or_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (java, kotlin) = (root.join("Edited.java"), root.join("Deleted.kt"));
    std::fs::write(&java, "class Edited {}").unwrap();
    std::fs::write(&kotlin, "class Deleted").unwrap();
    let mut state = state_over(&root);

    open(&mut state, &java, "class Edited { int overlay = 1; }");
    open(&mut state, &kotlin, "class Deleted { val overlay = 2 }");
    let (java_id, kotlin_id) = (
        state.workspace.vfs.lookup(&java).unwrap(),
        state.workspace.vfs.lookup(&kotlin).unwrap(),
    );
    let _ = take_due(&mut state);
    let before = state.workspace.internal_changes;

    std::fs::write(&java, "class Edited { int onDisk = 9; }").unwrap();
    std::fs::remove_file(&kotlin).unwrap();
    sync_paths(
        &mut state,
        [(java, ChangeKind::Modified), (kotlin, ChangeKind::Deleted)],
    );

    assert_eq!(state.workspace.internal_changes, before);
    assert_eq!(take_due(&mut state), []);
    for (id, expected) in [
        (java_id, "class Edited { int overlay = 1; }"),
        (kotlin_id, "class Deleted { val overlay = 2 }"),
    ] {
        assert_eq!(
            state
                .workspace
                .db
                .lookup_file(id)
                .unwrap()
                .content(&state.workspace.db)
                .as_ref(),
            expected
        );
        assert!(members(&state).contains(&id));
    }
}

#[tokio::test]
async fn java_and_kotlin_arrivals_and_closed_hook_manage_discovery_jobs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let base = root.join("Base.java");
    std::fs::write(&base, "class Base {}").unwrap();
    let mut state = state_over(&root);
    let base_id = state.workspace.vfs.lookup(&base).unwrap();

    let jobs_before = crate::support::state::jobs_started(&state, "membership");
    closed(&mut state, base_id);
    assert_eq!(
        crate::support::state::jobs_started(&state, "membership"),
        jobs_before
    );
    assert!(!state.workspace.membership.discovery_pending());

    let mut rootless = crate::support::state::closed_state();
    reconcile_later(&mut rootless, vec![base_id]);
    assert_eq!(
        crate::support::state::jobs_started(&rootless, "membership"),
        0
    );

    let (j_new, k_new) = (root.join("Arrived.java"), root.join("Arrived.kt"));
    std::fs::write(&j_new, "class Arrived {}").unwrap();
    std::fs::write(&k_new, "class ArrivedKt { val ok = true }").unwrap();
    sync_paths(
        &mut state,
        [
            (j_new.clone(), ChangeKind::Created),
            (k_new.clone(), ChangeKind::Created),
        ],
    );
    let j_id = state.workspace.vfs.lookup(&j_new).unwrap();
    let k_id = state.workspace.vfs.lookup(&k_new).unwrap();
    assert!(members(&state).contains(&j_id) && members(&state).contains(&k_id));
    assert!(state.workspace.membership.waits_for(j_id));
    assert!(state.workspace.membership.waits_for(k_id));
    let jobs_after = crate::support::state::jobs_started(&state, "membership");
    assert_eq!(jobs_after, jobs_before + 1);

    closed(&mut state, j_id);
    assert_eq!(
        crate::support::state::jobs_started(&state, "membership"),
        jobs_after + 1
    );

    reconcile_now(&mut state);
    assert!(!state.workspace.membership.waits_for(j_id));
    assert!(!state.workspace.membership.waits_for(k_id));
    assert!(members(&state).contains(&j_id) && members(&state).contains(&k_id));
}

#[tokio::test]
async fn files_changed_routes_build_config_published_model_and_buffered_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join("App.java"), "class App {}").unwrap();
    let mut state = state_over(&root);
    let _ = take_due(&mut state);

    let (published, pom, gradle) = (
        root.join(".vlie/project.json"),
        root.join("pom.xml"),
        root.join("build.gradle.kts"),
    );
    std::fs::write(&published, "{}").unwrap();
    std::fs::write(&pom, "<project/>").unwrap();
    std::fs::write(&gradle, "plugins {}").unwrap();
    files_changed(
        &mut state,
        [
            (published.clone(), ChangeKind::Created),
            (pom.clone(), ChangeKind::Created),
            (gradle.clone(), ChangeKind::Created),
        ],
    );
    for excluded in [&published, &pom, &gradle] {
        assert!(state.workspace.vfs.lookup(excluded).is_none());
    }

    let config_path = root.join(".vlie.toml");
    std::fs::write(&config_path, "[analysis]\njobs = 2\n").unwrap();
    files_changed(&mut state, [(config_path.clone(), ChangeKind::Created)]);
    assert_eq!(state.project_config().unwrap().analysis.jobs, Some(2));
    assert!(take_due(&mut state).contains(&Feature::SemanticTokens));

    std::fs::remove_file(&config_path).unwrap();
    files_changed(&mut state, [(config_path, ChangeKind::Deleted)]);
    assert_eq!(state.project_config().unwrap().analysis.jobs, None);

    let buffered_kt = root.join("Buffered.kt");
    std::fs::write(&buffered_kt, "class Buffered").unwrap();
    state.workspace.scanning_sources = true;
    files_changed(&mut state, [(buffered_kt.clone(), ChangeKind::Created)]);
    assert!(state.workspace.vfs.lookup(&buffered_kt).is_none());

    state.workspace.scanning_sources = false;
    replay_buffered(&mut state);
    let kt_id = state.workspace.vfs.lookup(&buffered_kt).unwrap();
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(kt_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class Buffered"
    );
}

#[tokio::test]
async fn file_operations_settle_immediate_batches_and_fail_on_unreadable_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("Existing.java"), "class Existing {}").unwrap();
    let mut state = state_over(&root);

    let created = root.join("Created.kt");
    std::fs::write(&created, "class Created").unwrap();
    file_operations_changed(&mut state, [(created.clone(), ChangeKind::Created)]);
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    assert!(state.workspace.vfs.lookup(&created).is_some());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let unreadable = root.join("Unreadable.java");
        std::fs::write(&unreadable, "class Unreadable {}").unwrap();
        let original = std::fs::metadata(&unreadable).unwrap().permissions();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o0)).unwrap();
        let denied = std::fs::read(&unreadable).is_err();
        state.workspace.membership.begin_file_operations();
        let wait = state
            .workspace
            .membership
            .wait_for_file_operations()
            .unwrap();
        sync_paths(&mut state, [(unreadable.clone(), ChangeKind::Modified)]);
        std::fs::set_permissions(&unreadable, original).unwrap();
        if denied {
            assert_eq!(
                wait.ready().await.unwrap_err().code,
                async_lsp::ErrorCode::REQUEST_FAILED
            );
            assert!(
                state
                    .workspace
                    .layout
                    .unread_paths()
                    .any(|p| p == unreadable.as_path())
            );
        }
    }
}
