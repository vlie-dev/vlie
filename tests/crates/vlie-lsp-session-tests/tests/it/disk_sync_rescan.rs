// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_lsp_session::disk_sync::{refresh_for_command, rescanned, sync_paths};
use vlie_lsp_session::server::ServerState;
use vlie_vfs::{ChangeKind, RawFileEvent};

use crate::disk_sync::{members, open, state_over, sync};

fn text_of(state: &ServerState, path: &Path) -> String {
    let file = state.workspace.vfs.lookup(path).unwrap();
    let sf = state.workspace.db.lookup_file(file).unwrap();
    sf.content(&state.workspace.db).to_string()
}

fn raw(path: &Path, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: path.to_path_buf(),
        kind,
    }
}

#[tokio::test]
async fn an_edit_proceeds_while_a_rescan_is_read_off_the_main_loop() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, b) = (root.join("A.java"), root.join("B.java"));
    std::fs::write(&a, "class A {}").unwrap();
    std::fs::write(&b, "class B {}").unwrap();
    let mut state = state_over(&root);
    open(&mut state, &a, "class A {}");
    std::fs::write(&a, "class A { int disk; }").unwrap();
    std::fs::write(&b, "class B { int disk; }").unwrap();

    let before = state.workspace.internal_changes;
    sync(&mut state, &root, ChangeKind::Created);
    assert_eq!(state.workspace.internal_changes, before);
    assert_eq!(text_of(&state, &b), "class B {}");

    let events = [raw(&root, ChangeKind::Created)];
    let stale = state.workspace.vfs.prepare_disk_stage(&events).read();
    let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
    let params = serde_json::from_value(serde_json::json!({
        "textDocument": { "uri": vlie_lsp_session::uri::from_path(&a), "version": 2 },
        "contentChanges": [{ "text": "class A { int editor; }" }],
    }))
    .unwrap();
    state.did_change(params);
    assert_eq!(text_of(&state, &a), "class A { int editor; }");

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(text_of(&state, &b), "class B { int disk; }");
    assert_eq!(text_of(&state, &a), "class A { int editor; }");

    std::fs::write(&b, "class B { int later; }").unwrap();
    state.workspace.watch.invalidate();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stale),
        },
    );
    assert_eq!(text_of(&state, &b), "class B { int disk; }");
}

#[tokio::test]
async fn a_directory_file_operation_applies_both_halves_together() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (old, new) = (root.join("old"), root.join("new"));
    std::fs::create_dir(&old).unwrap();
    let files = [("A.java", "class A {}"), ("B.kt", "class B")];
    for (name, text) in files {
        std::fs::write(old.join(name), text).unwrap();
    }
    let mut state = state_over(&root);
    std::fs::rename(&old, &new).unwrap();
    state.workspace.membership.begin_file_operations();
    sync_paths(
        &mut state,
        [
            (old.clone(), ChangeKind::Deleted),
            (new.clone(), ChangeKind::Created),
        ],
    );
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    for (name, text) in files {
        assert_eq!(text_of(&state, &old.join(name)), text);
        assert!(state.workspace.vfs.lookup(&new.join(name)).is_none());
    }

    sync(&mut state, &old, ChangeKind::Deleted);
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_some()
    );
    let events = [
        raw(&old, ChangeKind::Deleted),
        raw(&new, ChangeKind::Created),
    ];
    let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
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
    for (name, text) in files {
        let removed = state.workspace.vfs.lookup(&old.join(name)).unwrap();
        assert!(state.workspace.db.lookup_file(removed).is_none());
        assert_eq!(text_of(&state, &new.join(name)), text);
    }
}

#[tokio::test]
async fn a_failed_rescan_releases_only_requests_of_its_generation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut state = state_over(&root);
    state.workspace.watch.invalidate();
    state.workspace.membership.begin_file_operations();
    sync(&mut state, &root, ChangeKind::Created);
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation: generation - 1,
            stage: Err("obsolete read".into()),
        },
    );
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_some()
    );
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Err("failed read".into()),
        },
    );
    assert!(wait.ready().await.is_err());
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
}

#[tokio::test]
async fn a_rescan_leaves_what_a_later_report_settled() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let a = root.join("A.java");
    std::fs::write(&a, "class A {}").unwrap();
    let mut state = state_over(&root);

    std::fs::write(&a, "class A { int staged; }").unwrap();
    sync(&mut state, &root, ChangeKind::Created);
    let stage = state
        .workspace
        .vfs
        .prepare_disk_stage(&[raw(&root, ChangeKind::Created)])
        .read();
    std::fs::write(&a, "class A { int later; }").unwrap();
    sync(&mut state, &a, ChangeKind::Modified);
    assert_eq!(text_of(&state, &a), "class A { int later; }");

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(text_of(&state, &a), "class A { int later; }");
}

#[tokio::test]
async fn repeated_rescans_supersede_prior_stages_across_generations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("Base.java"), "class Base {}").unwrap();
    let mut state = state_over(&root);

    let (sub_one, sub_two) = (root.join("sub_one"), root.join("sub_two"));
    std::fs::create_dir(&sub_one).unwrap();
    std::fs::write(sub_one.join("One.java"), "class One { int v = 1; }").unwrap();
    let gen_one = state.workspace.watch.generation();
    let stage_one = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&sub_one, ChangeKind::Created)])
        .read();

    std::fs::write(sub_one.join("One.java"), "class One { int v = 2; }").unwrap();
    std::fs::create_dir(&sub_two).unwrap();
    std::fs::write(sub_two.join("Two.kt"), "class Two { val v = 2 }").unwrap();
    let stage_two = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&sub_two, ChangeKind::Created)])
        .read();

    state.workspace.watch.invalidate();
    state.workspace.membership.forget();
    let gen_two = state.workspace.watch.generation();
    assert_ne!(gen_one, gen_two);

    for stage in [stage_one, stage_two] {
        rescanned(
            &mut state,
            Rescanned {
                generation: gen_one,
                stage: Ok(stage),
            },
        );
    }
    assert!(
        state
            .workspace
            .vfs
            .lookup(&sub_one.join("One.java"))
            .is_none()
    );
    assert!(
        state
            .workspace
            .vfs
            .lookup(&sub_two.join("Two.kt"))
            .is_none()
    );

    let early_gen_two = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&sub_one, ChangeKind::Created)])
        .read();
    std::fs::write(sub_one.join("One.java"), "class One { int v = 3; }").unwrap();
    let latest_gen_two = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&sub_two, ChangeKind::Created)])
        .read();

    rescanned(
        &mut state,
        Rescanned {
            generation: gen_two,
            stage: Ok(latest_gen_two),
        },
    );
    assert_eq!(
        text_of(&state, &sub_one.join("One.java")),
        "class One { int v = 3; }"
    );
    assert_eq!(
        text_of(&state, &sub_two.join("Two.kt")),
        "class Two { val v = 2 }"
    );

    rescanned(
        &mut state,
        Rescanned {
            generation: gen_two,
            stage: Ok(early_gen_two),
        },
    );
    assert_eq!(
        text_of(&state, &sub_one.join("One.java")),
        "class One { int v = 3; }"
    );
}

#[tokio::test]
async fn rescan_overlapping_direct_file_operations_and_finite_command_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (direct_java, cmd_kt) = (root.join("Direct.java"), root.join("Cmd.kt"));
    std::fs::write(&direct_java, "class Direct { int v = 0; }").unwrap();
    std::fs::write(&cmd_kt, "class Cmd { val v = 0 }").unwrap();
    let mut state = state_over(&root);

    let walked_dir = root.join("walked");
    std::fs::create_dir(&walked_dir).unwrap();
    let walked_java = walked_dir.join("Walked.java");
    std::fs::write(&walked_java, "class Walked { int v = 1; }").unwrap();
    std::fs::write(&direct_java, "class Direct { int v = 1; }").unwrap();
    std::fs::write(&cmd_kt, "class Cmd { val v = 1 }").unwrap();

    let stage = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&root, ChangeKind::Created)])
        .read();

    let direct_new = root.join("DirectNew.kt");
    std::fs::write(&direct_java, "class Direct { int v = 2; }").unwrap();
    std::fs::write(&direct_new, "class DirectNew { val v = 2 }").unwrap();
    sync_paths(
        &mut state,
        [
            (direct_java.clone(), ChangeKind::Modified),
            (direct_new.clone(), ChangeKind::Created),
        ],
    );

    std::fs::write(&cmd_kt, "class Cmd { val v = 3 }").unwrap();
    let unread = refresh_for_command(&mut state, &[raw(&cmd_kt, ChangeKind::Modified)], None);
    assert!(unread.is_empty());

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(text_of(&state, &walked_java), "class Walked { int v = 1; }");
    assert_eq!(text_of(&state, &direct_java), "class Direct { int v = 2; }");
    assert_eq!(
        text_of(&state, &direct_new),
        "class DirectNew { val v = 2 }"
    );
    assert_eq!(text_of(&state, &cmd_kt), "class Cmd { val v = 3 }");
}

#[cfg(unix)]
#[tokio::test]
async fn incomplete_directory_walk_reports_unread_without_deleting_existing_members() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pkg = root.join("pkg");
    let locked = pkg.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    let (kept_java, kept_kt, hidden_java) = (
        pkg.join("Kept.java"),
        pkg.join("Kept.kt"),
        locked.join("Hidden.java"),
    );
    std::fs::write(&kept_java, "class Kept {}").unwrap();
    std::fs::write(&kept_kt, "class KeptKt").unwrap();
    std::fs::write(&hidden_java, "class Hidden {}").unwrap();

    let mut state = state_over(&root);
    let kept_ids = [
        state.workspace.vfs.lookup(&kept_java).unwrap(),
        state.workspace.vfs.lookup(&kept_kt).unwrap(),
        state.workspace.vfs.lookup(&hidden_java).unwrap(),
    ];

    let perms = locked.metadata().unwrap().permissions();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read_dir(&locked).is_err();

    state.workspace.membership.begin_file_operations();
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    let stage = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, [raw(&pkg, ChangeKind::Created)])
        .read();
    std::fs::set_permissions(&locked, perms).unwrap();
    if !denied {
        return;
    }

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(
        wait.ready().await.unwrap_err().code,
        async_lsp::ErrorCode::REQUEST_FAILED
    );
    assert!(
        state
            .workspace
            .layout
            .unread_paths()
            .any(|p| p.starts_with(&locked))
    );

    // Existing workspace members stay intact rather than being deleted by an incomplete walk.
    let current_members = members(&state);
    for id in kept_ids {
        assert!(current_members.contains(&id));
    }
    assert_eq!(text_of(&state, &kept_java), "class Kept {}");
    assert_eq!(text_of(&state, &kept_kt), "class KeptKt");
    assert_eq!(text_of(&state, &hidden_java), "class Hidden {}");
}
