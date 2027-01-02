// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite command discovery and recovery.

use std::time::Duration;

use crate::support::state::take_due;
use vlie_lsp_delivery::refresh::Feature;
use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::disk_sync::{refresh_for_command, rescanned, sync_paths};
use vlie_lsp_session::guard::Update;
use vlie_vfs::{ChangeKind, RawFileEvent};
use vlie_workspace::Discovery;

use crate::disk_sync::{members, open, state_over};
use crate::disk_sync_membership::reconcile_now;

#[cfg(unix)]
#[tokio::test]
async fn command_refresh_recovers_from_unreadable_sources_in_all_folders() {
    use std::os::unix::fs::PermissionsExt;

    for folder_count in [1, 2] {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = crate::support::state::closed_state();
        let base = tmp.path().canonicalize().unwrap();
        for index in 0..folder_count {
            let root = base.join(format!("folder{index}"));
            let dir = root.join("sources");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("A{index}.java")),
                format!("class A{index} {{}}"),
            )
            .unwrap();
            let report = vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                &root,
            );
            state.roots.push(root);
            state.workspace.layout.extend(report.layout);
        }
        assert!(!state.prepare_command_refresh().read().has_discovery());
        let last_dir = base
            .join(format!("folder{}", folder_count - 1))
            .join("sources");
        let last_file = last_dir.join(format!("A{}.java", folder_count - 1));
        for (locked, background_recovery, changed_stamp) in [
            (last_dir, false, false),
            (last_file.clone(), true, false),
            (last_file, false, true),
        ] {
            if changed_stamp {
                let mtime = locked.metadata().unwrap().modified().unwrap();
                std::fs::write(&locked, format!("class A{} {{ int n; }}", folder_count - 1))
                    .unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(&locked)
                    .unwrap()
                    .set_modified(mtime + Duration::from_secs(2))
                    .unwrap();
            }
            let permissions = locked.metadata().unwrap().permissions();
            let is_dir = locked.is_dir();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
            let denied = if is_dir {
                std::fs::read_dir(&locked).is_err()
            } else {
                std::fs::read(&locked).is_err()
            };
            let result = state.prepare_command_refresh().read();
            let outcome = state.apply_command_refresh(result);
            std::fs::set_permissions(&locked, permissions).unwrap();
            if !denied {
                continue;
            }
            assert!(
                matches!(outcome, Err(SessionError::Disk { path, .. }) if path.starts_with(&locked))
            );
            assert!(state.workspace.layout.unread_paths().next().is_some());
            if background_recovery {
                reconcile_now(&mut state);
            } else {
                let recovered = state.prepare_command_refresh().read();
                assert!(recovered.has_discovery());
                state.apply_command_refresh(recovered).unwrap();
            }
            assert!(state.workspace.layout.unread_paths().next().is_none());
            assert!(!state.prepare_command_refresh().read().has_discovery());
            assert_eq!(state.workspace.vfs.file_count(), folder_count);
            if changed_stamp {
                let file = state.workspace.vfs.lookup(&locked).unwrap();
                assert!(state.workspace.vfs.content(file).contains("int n;"));
            }
        }
    }
}

#[tokio::test]
async fn refresh_for_command_applies_creates_edits_deletes_and_preserves_overlays() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (mod_java, del_kt, overlaid, created_kt) = (
        root.join("Mod.java"),
        root.join("Del.kt"),
        root.join("Overlaid.java"),
        root.join("Created.kt"),
    );
    std::fs::write(&mod_java, "class Mod {}").unwrap();
    std::fs::write(&del_kt, "class Del").unwrap();
    std::fs::write(&overlaid, "class Overlaid {}").unwrap();

    let mut state = state_over(&root);
    open(&mut state, &overlaid, "class Overlaid { int editor = 42; }");
    let mod_id = state.workspace.vfs.lookup(&mod_java).unwrap();
    let del_id = state.workspace.vfs.lookup(&del_kt).unwrap();
    let overlaid_id = state.workspace.vfs.lookup(&overlaid).unwrap();
    let _ = take_due(&mut state);
    let before_internal = state.workspace.internal_changes;

    std::fs::write(&mod_java, "class Mod { int updated = 1; }").unwrap();
    std::fs::remove_file(&del_kt).unwrap();
    std::fs::write(&overlaid, "class Overlaid { int disk = 99; }").unwrap();
    std::fs::write(&created_kt, "class Created { val ready = true }").unwrap();

    let events = [
        (&mod_java, ChangeKind::Modified),
        (&del_kt, ChangeKind::Deleted),
        (&overlaid, ChangeKind::Modified),
        (&created_kt, ChangeKind::Created),
    ]
    .map(|(path, kind)| RawFileEvent {
        path: path.clone(),
        kind,
    });
    let discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
    let unread = refresh_for_command(&mut state, &events, Some(discovery));
    assert!(unread.is_empty(), "{unread:?}");

    let created_id = state.workspace.vfs.lookup(&created_kt).unwrap();
    assert!(members(&state).contains(&created_id));
    assert!(!state.workspace.membership.waits_for(created_id));
    assert!(!members(&state).contains(&del_id) && state.workspace.db.lookup_file(del_id).is_none());
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(mod_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class Mod { int updated = 1; }"
    );
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(overlaid_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class Overlaid { int editor = 42; }"
    );
    assert!(state.workspace.internal_changes > before_internal);
    assert!(take_due(&mut state).contains(&Feature::Diagnostics));
}

#[tokio::test]
async fn refresh_for_command_returns_unread_paths_and_settles_inflight_rescans() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let kept = root.join("Kept.java");
    std::fs::write(&kept, "class Kept { int initial = 0; }").unwrap();
    let mut state = state_over(&root);
    let kept_id = state.workspace.vfs.lookup(&kept).unwrap();

    std::fs::write(&kept, "class Kept { int stale_rescan = 1; }").unwrap();
    sync_paths(&mut state, [(root.clone(), ChangeKind::Created)]);
    let stale_stage = state
        .workspace
        .vfs
        .prepare_disk_stage(&[RawFileEvent {
            path: root.clone(),
            kind: ChangeKind::Created,
        }])
        .read();

    std::fs::write(&kept, "class Kept { int command_fresh = 2; }").unwrap();
    let broken = root.join("Broken.java");
    std::fs::write(&broken, "class Broken {}").unwrap();
    #[cfg(unix)]
    let (original, denied) = {
        use std::os::unix::fs::PermissionsExt as _;
        let orig = std::fs::metadata(&broken).unwrap().permissions();
        std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o0)).unwrap();
        (orig, std::fs::read(&broken).is_err())
    };

    let events = [
        (&kept, ChangeKind::Modified),
        (&broken, ChangeKind::Modified),
    ]
    .map(|(path, kind)| RawFileEvent {
        path: path.clone(),
        kind,
    });
    let unread = refresh_for_command(&mut state, &events, None);
    #[cfg(unix)]
    {
        std::fs::set_permissions(&broken, original).unwrap();
        if denied {
            assert!(unread.iter().any(|path| path == &broken), "{unread:?}");
        }
    }
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(kept_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class Kept { int command_fresh = 2; }"
    );

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stale_stage),
        },
    );
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(kept_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class Kept { int command_fresh = 2; }"
    );
}

#[tokio::test]
async fn apply_command_refresh_is_noop_when_clean_and_rejects_stale_revisions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let a = root.join("A.kt");
    std::fs::write(&a, "class A").unwrap();

    let mut state = crate::support::state::closed_state();
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.roots = vec![root];
    state.workspace.layout.extend(report.layout);
    let _ = take_due(&mut state);

    let before = (
        state.workspace.internal_changes,
        state.workspace.db_mutations,
    );
    let clean = state.prepare_command_refresh().read();
    assert!(!clean.has_discovery());
    state.apply_command_refresh(clean).unwrap();
    assert_eq!(
        (
            state.workspace.internal_changes,
            state.workspace.db_mutations
        ),
        before
    );
    assert!(take_due(&mut state).is_empty());

    let stale_prep = state.prepare_command_refresh();
    std::fs::write(&a, "class A { val changed = 1 }").unwrap();
    let stale_result = stale_prep.read();
    state.record_db_mutation(Update::Document);
    assert!(matches!(
        state.apply_command_refresh(stale_result),
        Err(SessionError::RevisionChanged)
    ));
    let a_id = state.workspace.vfs.lookup(&a).unwrap();
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(a_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class A"
    );
}
