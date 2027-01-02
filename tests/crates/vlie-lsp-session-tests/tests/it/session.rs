// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite command turns over the shared editor workspace.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use parking_lot::Mutex;
use salsa::Durability;
use serde_json::{Value, json};
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_editor_state::overlays;
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::session::{
    FoldersRefused, Isolation, Lender, SessionEndpoint, TextSource, WorkspaceActor,
};
use vlie_salsa::{CallCancellation, VfsChange, apply_vfs_changes};
use vlie_vfs::Vfs;
use vlie_workspace::{BootstrapFingerprint, TemporarySource, with_temporary_sources};

use crate::support::state::closed_state;
use crate::support::wire::{ServeWire as _, Wire};

/// A command and an editor that both follow the user's trust list agree
/// on a folder, trusted or not. A policy the editor sets in its place can
/// differ, and then nothing is shared.
#[tokio::test]
async fn a_command_shares_a_folder_the_users_list_decides() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    std::fs::write(root.join(".vlie.toml"), "[lint]\n").unwrap();
    let config = vlie_sync_dispatch::load_from(&root).unwrap();
    // No directory is set, as in a server an editor starts.
    let mut state = closed_state();
    state.roots = vec![root.clone()];
    assert!(state.validate_command_config(&root, &config).is_ok());
    vlie_sync_dispatch::trust_workspace(&root).unwrap();
    assert!(state.is_folder_trusted(&root));
    assert!(state.validate_command_config(&root, &config).is_ok());
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    assert!(matches!(
        state.validate_command_config(&root, &config),
        Err(SessionError::Configuration)
    ));
    vlie_sync_dispatch::revoke_workspace(&root).unwrap();
}

/// REQ-3988: a usage collection holds no snapshot while it waits on a
/// store. A command that reclaims memos then must not outdate it, because
/// no change follows that would start another.
#[tokio::test]
async fn a_command_wave_keeps_the_revision_background_work_is_of() {
    let mut state = closed_state();
    let revision = state.workspace.db_mutations;
    let background = state.snapshot_version();
    let snapshot = state.command_wave(revision).unwrap();
    assert_eq!(state.workspace.db_mutations, revision);
    assert_eq!(state.snapshot_version(), background);
    // A live snapshot still holds the next wave up.
    assert!(matches!(
        state.command_wave(revision),
        Err(SessionError::Busy)
    ));
    drop(snapshot);
    assert!(state.command_wave(revision).is_ok());
    state.before_db_mutation(Update::Document);
    assert!(matches!(
        state.command_wave(revision),
        Err(SessionError::RevisionChanged)
    ));
}

/// If one editor saves its text while another still differs, the command
/// uses the remaining divergent buffer and labels both text selections.
#[tokio::test]
async fn a_saved_buffer_does_not_hide_another_editors_unsaved_text() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut state = closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let canonical = Vfs::canonical_path(&path);
    let first = Arc::<str>::from("class A {");
    let second = Arc::<str>::from("class A { int n; }");
    state.workspace.overlays.set(
        1,
        canonical.clone(),
        first.clone(),
        overlays::Document {
            uri: vlie_lsp_protocol::uri::from_path(&path),
            version: 1,
            encoding: Default::default(),
        },
    );
    state.workspace.overlays.set(
        2,
        canonical.clone(),
        second.clone(),
        overlays::Document {
            uri: vlie_lsp_protocol::uri::from_path(&path),
            version: 1,
            encoding: Default::default(),
        },
    );
    state.workspace.vfs.set_overlay(file, second.clone());
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, second.clone(), Durability::LOW)],
    );
    std::fs::write(&path, second.as_bytes()).unwrap();
    let revision = state.snapshot_version();
    for (source, expected) in [(TextSource::Overlay, &first), (TextSource::Disk, &second)] {
        state
            .with_workspace(source, None, |view| {
                assert_eq!(view.unsaved, std::slice::from_ref(&canonical));
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db),
                    expected
                );
            })
            .unwrap();
    }
    assert_eq!(state.workspace.vfs.content(file), second);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db),
        &second
    );
    assert_eq!(state.snapshot_version(), revision);
    let selected = state
        .command_snapshot(TextSource::Overlay, None, Isolation::Shared)
        .unwrap();
    assert!(selected.private.is_some());
    assert_eq!(
        selected.db.lookup_file(file).unwrap().content(&selected.db),
        &first
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// REQ-0767: a private disk read leaves the overlay and revision untouched
/// even when a command unwinds.
#[tokio::test]
async fn disk_turn_restores_unsaved_inputs_after_failure() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    let saved = "class A {}";
    let buffer = "class A {";
    std::fs::write(&path, saved).unwrap();
    let mut state = closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    state.workspace.vfs.set_overlay(file, buffer);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
    );
    let revision = state.snapshot_version();
    let result: Result<(), SessionError> = state.with_workspace(TextSource::Disk, None, |view| {
        assert_eq!(view.unsaved, &[Vfs::canonical_path(&path)]);
        assert_eq!(
            view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
            saved
        );
        panic!("command analysis failed");
    });
    assert!(matches!(result, Err(SessionError::Failed)));
    assert_eq!(state.snapshot_version(), revision);
    assert!(state.workspace.vfs.has_overlay(file));
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        buffer
    );
    state
        .with_workspace(TextSource::Overlay, None, |view| {
            assert_eq!(
                view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                buffer
            );
        })
        .unwrap();
}

/// REQ-1031: `command_snapshot` with `TextSource::Disk` or a severity floor
/// must build independent inputs without writing the editor revision or
/// invalidating its warm queries.
#[tokio::test]
async fn command_snapshot_with_disk_or_floor_isolates_db_across_restore_write() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    let saved = "class A {}";
    let buffer = "class A { int x; }";
    std::fs::write(&path, saved).unwrap();
    let mut state = closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    state.workspace.vfs.set_overlay(file, buffer);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
    );

    assert!(state.reload_project_configs(|_| true));
    let logs = crate::support::state::log_queries(&mut state);
    let source = state.workspace.db.lookup_file(file).unwrap();
    let expected = vlie_parse_queries::queries::full_cst(&state.workspace.db, source);
    crate::support::state::full_parses(&logs);
    let revision = state.snapshot_version();
    let owner_floor = state.workspace.db.diagnostics_configs()[0]
        .1
        .min_severity(&state.workspace.db);

    let snapshot = state
        .command_snapshot(
            TextSource::Disk,
            Some(vlie_diagnostics::Severity::Error),
            Isolation::Shared,
        )
        .expect("disk and severity selection creates a private revision");
    assert_eq!(state.snapshot_version(), revision);
    assert_eq!(
        state.workspace.db.diagnostics_configs()[0]
            .1
            .min_severity(&state.workspace.db),
        owner_floor
    );
    assert_eq!(
        snapshot.db.diagnostics_configs()[0]
            .1
            .min_severity(&snapshot.db),
        Some(vlie_diagnostics::Severity::Error)
    );
    assert_eq!(
        vlie_parse_queries::queries::full_cst(&state.workspace.db, source),
        expected
    );
    assert_eq!(crate::support::state::full_parses(&logs), 0);
    assert_eq!(
        state.workspace.db.outstanding_snapshots(),
        0,
        "returned disk/floor snapshot must not share Salsa storage with the writer db"
    );
    assert_eq!(
        snapshot
            .db
            .lookup_file(file)
            .unwrap()
            .content(&snapshot.db)
            .as_ref(),
        saved
    );
    let editor_snapshot = state.workspace.db.clone();
    state
        .with_workspace(
            TextSource::Disk,
            Some(vlie_diagnostics::Severity::Warning),
            |view| {
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                    saved
                );
            },
        )
        .unwrap();
    assert_eq!(
        editor_snapshot
            .lookup_file(file)
            .unwrap()
            .content(&editor_snapshot)
            .as_ref(),
        buffer
    );
    drop(editor_snapshot);

    // Subsequent main-loop write succeeds even while `snapshot` is held on the same thread.
    state.before_db_mutation(Update::Document);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(
            file,
            Arc::from("class A { int y; }"),
            Durability::LOW,
        )],
    );
    drop(snapshot);
}

/// A cancelled first scan can install a platform after the index failed.
/// Full semantic availability alone must never admit a clean empty check.
#[test]
fn failed_index_refuses_commands_even_at_full_semantic() {
    let mut state = closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    assert!(state.command_index_ready());
    vlie_lsp_session::executor::indexing_failed(
        &mut state,
        async_lsp::ErrorCode::REQUEST_CANCELLED,
        "cancelled".into(),
    );
    assert!(!state.command_index_ready());
}

/// `FoldersRefused` formats conflicting folders clearly, `set_roots`
/// canonicalizes/sorts/deduplicates and rolls back on refusal, and `detach`
/// clears roots and disconnects the endpoint client.
#[test]
fn folders_refused_display_and_endpoint_roots_dedup_rollback_and_detach() {
    let refused = FoldersRefused {
        folders: vec![PathBuf::from("/ws/one"), PathBuf::from("/ws/two")],
    };
    let msg = refused.to_string();
    assert!(msg.contains("the daemon already analyzes these folders in separate sessions:"));
    assert!(msg.contains("/ws/one, /ws/two"));

    let dir = tempfile::tempdir().unwrap();
    let root_a = dir.path().join("a");
    let root_b = dir.path().join("b");
    let root_c = dir.path().join("c");
    for p in [&root_a, &root_b, &root_c] {
        std::fs::create_dir(p).unwrap();
    }
    let can_a = Vfs::canonical_path(&root_a);
    let can_b = Vfs::canonical_path(&root_b);
    let can_c = Vfs::canonical_path(&root_c);

    let reject = Arc::new(AtomicBool::new(false));
    let reject_cl = Arc::clone(&reject);
    type RootDeltas = Vec<(Vec<PathBuf>, Vec<PathBuf>)>;
    let deltas: Arc<Mutex<RootDeltas>> = Arc::default();
    let deltas_cl = Arc::clone(&deltas);
    let endpoint = SessionEndpoint::new(move |_, added, removed| {
        if reject_cl.load(Ordering::Acquire) {
            return Err(FoldersRefused {
                folders: added.to_vec(),
            });
        }
        deltas_cl.lock().push((added.to_vec(), removed.to_vec()));
        Ok(())
    });

    assert!(endpoint.unsaved_buffers().is_empty());
    assert!(endpoint.unsaved_paths().is_empty());

    // Duplicate and unsorted inputs canonicalize, sort, and deduplicate.
    endpoint
        .set_roots(&[root_b.clone(), root_a, root_b.join(".")])
        .unwrap();
    assert_eq!(
        *deltas.lock(),
        vec![(vec![can_a.clone(), can_b.clone()], Vec::new())]
    );

    // A refused folder change leaves the stored root set intact.
    reject.store(true, Ordering::Release);
    let err = endpoint.set_roots(&[root_c]).unwrap_err();
    assert_eq!(err.folders, vec![can_c]);
    reject.store(false, Ordering::Release);

    // Removing `root_a` proves `[can_a, can_b]` remained stored across the refusal.
    endpoint.set_roots(&[root_b]).unwrap();
    assert_eq!(deltas.lock().last(), Some(&(Vec::new(), vec![can_a])));

    // Attaching an actor exposes unsaved buffer snapshots; `detach` clears roots and client.
    let actor = WorkspaceActor::new().unwrap();
    endpoint.set_actor(Arc::clone(&actor));
    assert!(endpoint.attached_actor().is_some());
    let mut state = closed_state();
    endpoint.attach(&mut state);
    let file_path = dir.path().join("Dirty.java");
    std::fs::write(&file_path, "class Dirty {}").unwrap();
    let can_file = Vfs::canonical_path(&file_path);
    let filter = state.client().filter().clone();
    let router = Arc::new(Mutex::new(vlie_lsp_session::router::Router::new(
        state, filter,
    )));
    actor
        .turn(Arc::clone(&router), {
            let can_file = can_file.clone();
            move |router| {
                let s = router.state_mut();
                s.workspace.overlays.set(
                    s.connection_id,
                    can_file.clone(),
                    Arc::from("class Dirty { int x; }"),
                    overlays::Document {
                        uri: vlie_lsp_protocol::uri::from_path(&can_file),
                        version: 1,
                        encoding: s.encoding,
                    },
                );
            }
        })
        .unwrap();
    assert_eq!(endpoint.unsaved_paths(), vec![can_file]);

    endpoint.detach();
    assert_eq!(deltas.lock().last(), Some(&(Vec::new(), vec![can_b])));
    let after_detach = endpoint.call(PathBuf::from("/"), &Arc::default(), |_| ());
    assert!(matches!(after_detach, Err(SessionError::Closed)));
    drop(router);
    drop(actor);
}

/// `require_single_folder` accepts strictly one root (`0` and `2+` fail with
/// `OtherFolders`), and `has_background_work` includes pending debounced usage
/// collection alongside `idle::busy` conditions.
#[test]
fn require_single_folder_and_has_background_work_cover_all_states() {
    let mut state = closed_state();
    assert!(matches!(
        state.require_single_folder(),
        Err(SessionError::OtherFolders)
    ));
    state.roots.push(PathBuf::from("/one"));
    assert!(state.require_single_folder().is_ok());
    state.roots.push(PathBuf::from("/two"));
    let err = state.require_single_folder().unwrap_err();
    assert!(matches!(err, SessionError::OtherFolders));
    assert!(err.can_fallback());
    assert!(!err.can_retry());

    assert!(!state.has_background_work());
    // Pending debounced usage collection makes `has_background_work` true even
    // while `idle::busy` is false!
    state.workspace.usages.edited();
    assert!(!vlie_lsp_session::idle::busy(&state));
    assert!(state.has_background_work());
    state.workspace.usages.begin();
    assert!(state.has_background_work());
    state.workspace.usages.finished();
    assert!(!state.has_background_work());

    state.workspace.indexing = Some(Progress::unreported(state.client.clone()));
    assert!(state.has_background_work());
    state.workspace.indexing = None;

    state.syncs.start(Path::new("/one"));
    assert!(state.has_background_work());
    state.syncs.remove(Path::new("/one"));

    let snap = state.snapshot();
    assert!(state.has_background_work());
    drop(snap);
    assert!(!state.has_background_work());
}

/// `prepare_command_refresh` and `apply_command_refresh` synchronize clean disk
/// changes, reject `RevisionChanged`, report unreadable source paths via
/// `SessionError::Disk`, and trigger `reload()` + `SessionError::Refreshing`
/// when a bootstrap fingerprint goes stale.
#[tokio::test]
async fn apply_command_refresh_covers_clean_sync_revision_changed_disk_error_and_stale_bootstrap() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let java_file = root.join("RefreshMe.java");
    std::fs::write(&java_file, "class RefreshMe { int v = 1; }\n").unwrap();

    let mut state = closed_state();
    state.roots = vec![root.clone()];
    let mut fp = BootstrapFingerprint::before(&root);
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.layout = report.layout;
    let _ = vlie_workspace::bootstrap_classpath_roots(
        &mut state.workspace.db,
        std::slice::from_ref(&root),
    );
    fp.installed(&state.workspace.db, &[]);
    state.workspace.fingerprints = vec![fp];

    // 1. Clean disk modification updates VFS and Salsa inputs.
    std::fs::write(&java_file, "class RefreshMe { int v = 2; }\n").unwrap();
    let clean = state.prepare_command_refresh().read();
    assert!(clean.has_discovery());
    state.apply_command_refresh(clean).unwrap();
    let file_id = state.workspace.vfs.lookup(&java_file).unwrap();
    assert_eq!(
        state
            .source_file(file_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class RefreshMe { int v = 2; }\n"
    );

    // 2. Concurrent database write while off-thread refresh ran -> `RevisionChanged`.
    let stale_rev = state.prepare_command_refresh().read();
    state.before_db_mutation(Update::DocumentEdit);
    let rev_err = state.apply_command_refresh(stale_rev).unwrap_err();
    assert!(matches!(rev_err, SessionError::RevisionChanged));
    assert!(rev_err.can_retry());

    // 3. Known source replaced by a directory on disk -> `SessionError::Disk`.
    std::fs::remove_file(&java_file).unwrap();
    std::fs::create_dir(&java_file).unwrap();
    let unreadable = state.prepare_command_refresh().read();
    match state.apply_command_refresh(unreadable) {
        Err(SessionError::Disk { path, .. }) => assert_eq!(path, Vfs::canonical_path(&java_file)),
        other => panic!("expected SessionError::Disk, got {other:?}"),
    }
    std::fs::remove_dir(&java_file).unwrap();
    std::fs::write(&java_file, "class RefreshMe { int v = 2; }\n").unwrap();

    // 4. Stale bootstrap input (`.vlie.toml` added after fingerprint capture)
    //    triggers `state.reload()` and returns `SessionError::Refreshing`.
    std::fs::write(root.join(".vlie.toml"), "[project]\njava_version = 21\n").unwrap();
    let stale_boot = state.prepare_command_refresh().read();
    let reloads_before = state.workspace.rebuilds.reloads();
    let boot_err = state.apply_command_refresh(stale_boot).unwrap_err();
    assert!(matches!(boot_err, SessionError::Refreshing));
    assert!(boot_err.can_retry());
    assert_eq!(state.workspace.rebuilds.reloads(), reloads_before + 1);
}

/// Issue #2733: once a finite `call` or `lend` turn is admitted on the writer,
/// cancelling `CallCancellation` mid-turn either completes temporary input
/// restoration cleanly or unwinds as `SessionError::Cancelled` without
/// corrupting workspace state or wedging subsequent turns.
#[tokio::test(flavor = "multi_thread")]
async fn cancellation_after_finite_turn_admission_preserves_workspace_state() {
    enum AttachEndpoint {}
    impl Request for AttachEndpoint {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/attachEndpoint");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("Admitted.java");
    let saved = "class Admitted { int clean = 1; }\n";
    std::fs::write(&path, saved).unwrap();

    let (ep_tx, ep_rx) = mpsc::channel();
    let mut wire = Wire::serve(move |router| {
        router.request::<AttachEndpoint, _>(move |state, _| {
            let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
            endpoint.attach(state);
            ep_tx.send(endpoint).unwrap();
            std::future::ready(Ok(json!(true)))
        });
    });
    wire.initialize_ready(json!({
        "processId": null,
        "rootUri": vlie_lsp_protocol::uri::from_path(&root),
        "capabilities": {},
        "trace": "messages"
    }))
    .await;
    wire.wait_for_usage_collection().await;
    wire.send_request(1, "test/attachEndpoint", Value::Null)
        .await;
    wire.response(1).await;
    let endpoint = ep_rx.recv().unwrap();

    tokio::task::spawn_blocking(move || {
        // 1. Admitted `call` cancelled while staging a temporary source edit:
        //    `Pending::wait` waits for the admitted turn to restore inputs cleanly!
        let cancel_during_restore = Arc::<CallCancellation>::default();
        let flag_in_turn = Arc::clone(&cancel_during_restore);
        let path_cl = path.clone();
        let restored = endpoint
            .call(root.clone(), &cancel_during_restore, move |state| {
                let rev = state.workspace.db_mutations;
                state
                    .gate_turn(rev, |ws| {
                        let file = ws.vfs.lookup(&path_cl).unwrap();
                        let logical = ws.db.lookup_file(file).unwrap().path(ws.db).clone();
                        let mut draft = vlie_salsa::AnalysisDraft::from_workspace(ws.db);
                        let edits = [TemporarySource::Edit {
                            file,
                            path: logical,
                            text: "class Admitted { int temporary = 99; }\n".into(),
                        }];
                        with_temporary_sources(&mut draft, ws.vfs, ws.layout, &edits, |db, _, _| {
                            // Cancel AFTER admission while temporary inputs are live!
                            flag_in_turn.cancel();
                            std::thread::sleep(Duration::from_millis(25));
                            db.lookup_file(file).unwrap().content(db).to_string()
                        })
                        .unwrap()
                    })
                    .unwrap()
            })
            .unwrap();
        assert!(restored.contains("temporary = 99"));

        // 2. Admitted `call` that unwinds with Salsa cancellation after `cancel()`
        //    returns `Err(SessionError::Cancelled)` without reloading or corrupting text.
        let cancel_unwind = Arc::<CallCancellation>::default();
        let flag_unwind = Arc::clone(&cancel_unwind);
        let unwound_res: Result<(), SessionError> =
            endpoint.call(root.clone(), &cancel_unwind, move |state| {
                let reloads = state.workspace.rebuilds.reloads();
                flag_unwind.cancel();
                assert_eq!(state.workspace.rebuilds.reloads(), reloads);
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
            });
        assert!(matches!(unwound_res, Err(SessionError::Cancelled)));

        // 3. Admitted `lend` cancelled while borrower holds the lent value still
        //    waits for the turn's post-loan cleanup and leaves saved text intact.
        let cancel_during_loan = Arc::<CallCancellation>::default();
        let flag_borrower = Arc::clone(&cancel_during_loan);
        let path_verify = path.clone();
        let (post_loan_text, borrowed_len) = endpoint
            .lend(
                root.clone(),
                &cancel_during_loan,
                move |state, lender: Lender<String>| {
                    let file = state.workspace.vfs.lookup(&path_verify).unwrap();
                    let current = state
                        .source_file(file)
                        .unwrap()
                        .content(&state.workspace.db)
                        .to_string();
                    lender.lend(current);
                    state
                        .source_file(file)
                        .unwrap()
                        .content(&state.workspace.db)
                        .to_string()
                },
                move |text| {
                    flag_borrower.cancel();
                    std::thread::sleep(Duration::from_millis(25));
                    text.len()
                },
            )
            .unwrap();
        assert_eq!(post_loan_text, saved);
        assert_eq!(borrowed_len, Some(saved.len()));

        // 4. Wrong root returns `SessionError::Closed`, and workspace remains healthy.
        let wrong_root = endpoint.call(root.join("nonexistent"), &Arc::default(), |_| ());
        assert!(matches!(wrong_root, Err(SessionError::Closed)));

        let final_text = endpoint
            .call(root, &Arc::default(), move |state| {
                let file = state.workspace.vfs.lookup(&path).unwrap();
                state
                    .source_file(file)
                    .unwrap()
                    .content(&state.workspace.db)
                    .to_string()
            })
            .unwrap();
        assert_eq!(final_text, saved);
    })
    .await
    .unwrap();
}
