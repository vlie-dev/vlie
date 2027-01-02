// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `DaemonHost::control`, `DaemonHost::lsp_roots`,
//! eviction, GC missing-root pruning, and editor attachment conflicts.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use vlie::daemon::{Control, ControlReply, SessionKind};
use vlied::daemon::host::{CanonicalRoot, DaemonHost, WorkspaceSlot};

fn run_check(slot: &WorkspaceSlot, dir: &Path) {
    slot.run(&vlie_salsa::CallCancellation::default(), |workspace| {
        workspace
            .check(
                vlied_check::CheckRequest {
                    project_dir: dir,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap();
    })
    .unwrap()
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn control_status_list_serves_and_errors_cover_admin_variants() {
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());

    match host.control(Control::Status).await {
        ControlReply::Status(status) => {
            assert_eq!(status.pid, std::process::id());
            assert!(status.sessions.is_empty());
            assert_eq!(status.connected_clients, 0);
            assert_eq!(status.reconnects, 0);
            assert!(status.log.is_none());
        }
        other => panic!("expected Status reply, got {other:?}"),
    }

    assert!(matches!(
        host.control(Control::List).await,
        ControlReply::List(list) if list.is_empty()
    ));

    // Add a warm workspace and verify List reports it as a Check session.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}\n").unwrap();
    let key = CanonicalRoot::new(dir.path()).unwrap();
    let slot = host.workspace(key.clone());
    run_check(&slot, dir.path());
    match host.control(Control::List).await {
        ControlReply::List(list) => {
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].root, key.path().to_string_lossy());
            assert!(matches!(list[0].kind, SessionKind::Check));
            assert!(!list[0].busy);
            assert!(!list[0].hibernated);
        }
        other => panic!("expected List reply, got {other:?}"),
    }

    // Serves matches empty defaults and rejects any mismatched field.
    assert!(matches!(
        host.control(Control::Serves {
            address: None,
            allow_roots: Vec::new(),
            token_roots: Vec::new(),
            library_roots: Vec::new(),
        })
        .await,
        ControlReply::Serves(true)
    ));
    for mismatched in [
        Control::Serves {
            address: Some("tcp://127.0.0.1:9999".to_owned()),
            allow_roots: Vec::new(),
            token_roots: Vec::new(),
            library_roots: Vec::new(),
        },
        Control::Serves {
            address: None,
            allow_roots: vec![OsString::from("/tmp")],
            token_roots: Vec::new(),
            library_roots: Vec::new(),
        },
        Control::Serves {
            address: None,
            allow_roots: Vec::new(),
            token_roots: vec![OsString::from("/tmp")],
            library_roots: Vec::new(),
        },
        Control::Serves {
            address: None,
            allow_roots: Vec::new(),
            token_roots: Vec::new(),
            library_roots: vec![OsString::from("/tmp")],
        },
    ] {
        assert!(matches!(
            host.control(mismatched).await,
            ControlReply::Serves(false)
        ));
    }

    // UnsavedOverlays returns empty when no editors hold overlays.
    assert!(matches!(
        host.control(Control::UnsavedOverlays {
            paths: vec![dir.path().join("A.java").into_os_string()],
        })
        .await,
        ControlReply::UnsavedOverlays(found) if found.is_empty()
    ));

    // Connection-bound control variants return explicit errors on direct dispatch.
    match host
        .control(Control::EditorSession {
            process: std::process::id(),
        })
        .await
    {
        ControlReply::Error(message) => assert!(message.contains("active connection"), "{message}"),
        other => panic!("expected Error reply, got {other:?}"),
    }
    match host
        .control(Control::Trace {
            output: OsString::from("/tmp/trace.json"),
        })
        .await
    {
        ControlReply::Error(message) => assert!(message.contains("active connection"), "{message}"),
        other => panic!("expected Error reply, got {other:?}"),
    }

    assert!(matches!(
        host.control(Control::Stop).await,
        ControlReply::Done
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn control_buffer_queries_and_lsp_roots_enforce_pid_and_writer_ownership() {
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let wrong_pid = std::process::id().wrapping_add(1);

    for request in [
        Control::BufferPaths {
            process: wrong_pid,
            root: dir1.path().as_os_str().to_owned(),
        },
        Control::EditorBuffers {
            process: wrong_pid,
            root: dir1.path().as_os_str().to_owned(),
        },
    ] {
        match host.control(request).await {
            ControlReply::Error(message) => {
                assert!(message.contains("another daemon"), "{message}");
            }
            other => panic!("expected wrong-pid Error, got {other:?}"),
        }
    }

    // Missing or unindexed roots return empty lists for the current daemon PID.
    let missing = dir1.path().join("does-not-exist");
    for root in [missing.as_os_str(), dir1.path().as_os_str()] {
        assert!(matches!(
            host.control(Control::BufferPaths {
                process: std::process::id(),
                root: root.to_owned(),
            })
            .await,
            ControlReply::BufferPaths(paths) if paths.is_empty()
        ));
        assert!(matches!(
            host.control(Control::EditorBuffers {
                process: std::process::id(),
                root: root.to_owned(),
            })
            .await,
            ControlReply::EditorBuffers(buffers) if buffers.is_empty()
        ));
    }

    // Attaching an editor publishes an LSP session in `sessions()` and
    // refuses joining two roots served by separate writers.
    let (ep1, tracked1) = host.lsp_roots();
    ep1.set_roots(&[dir1.path().to_path_buf()]).unwrap();
    assert_eq!(tracked1.lock().len(), 1);
    let sessions = host.sessions();
    assert_eq!(sessions.len(), 1);
    assert!(matches!(sessions[0].kind, SessionKind::Lsp));
    assert!(sessions[0].busy);

    assert!(matches!(
        host.control(Control::BufferPaths {
            process: std::process::id(),
            root: dir1.path().as_os_str().to_owned(),
        })
        .await,
        ControlReply::BufferPaths(paths) if paths.is_empty()
    ));

    let (ep2, _) = host.lsp_roots();
    ep2.set_roots(&[dir2.path().to_path_buf()]).unwrap();
    let refused = ep1
        .set_roots(&[dir1.path().to_path_buf(), dir2.path().to_path_buf()])
        .unwrap_err();
    assert!(!refused.folders.is_empty());

    ep1.detach();
    ep2.detach();
    assert!(tracked1.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn control_evict_validates_paths_and_removes_idle_slots() {
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());

    // Relative paths are rejected.
    match host
        .control(Control::Evict(OsString::from("relative/workspace")))
        .await
    {
        ControlReply::Error(message) => assert!(message.contains("must be absolute"), "{message}"),
        other => panic!("expected relative path Error, got {other:?}"),
    }

    // Evicting an absent absolute path succeeds as a no-op.
    let tmp = tempfile::tempdir().unwrap();
    let absent = tmp.path().join("never-registered");
    assert!(matches!(
        host.control(Control::Evict(absent.into_os_string())).await,
        ControlReply::Done
    ));

    // Evicting an idle slot with no external Arc reference removes it from the registry.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}\n").unwrap();
    {
        let slot = host.workspace(CanonicalRoot::new(dir.path()).unwrap());
        run_check(&slot, dir.path());
    }
    assert_eq!(host.slots().len(), 1);
    assert!(matches!(
        host.control(Control::Evict(dir.path().as_os_str().to_owned()))
            .await,
        ControlReply::Done
    ));
    assert!(host.slots().is_empty());
    assert!(host.sessions().is_empty());

    // When another caller holds a live Arc to the slot, Evict resets its
    // retained session without unpublishing the live slot.
    let kept_slot = host.workspace(CanonicalRoot::new(dir.path()).unwrap());
    run_check(&kept_slot, dir.path());
    assert_eq!(host.sessions().len(), 1);
    assert!(matches!(
        host.control(Control::Evict(dir.path().as_os_str().to_owned()))
            .await,
        ControlReply::Done
    ));
    assert_eq!(host.slots().len(), 1);
    assert!(host.sessions().is_empty());
    drop(kept_slot);
}

#[tokio::test(flavor = "multi_thread")]
async fn control_gc_prunes_missing_roots_and_compacts_retained_sessions() {
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
    let tmp = tempfile::tempdir().unwrap();
    let kept = tmp.path().join("kept");
    let gone = tmp.path().join("gone");
    std::fs::create_dir(&kept).unwrap();
    std::fs::create_dir(&gone).unwrap();
    std::fs::write(kept.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(gone.join("B.java"), "class B {}\n").unwrap();

    let kept_key = CanonicalRoot::new(&kept).unwrap();
    let gone_key = CanonicalRoot::new(&gone).unwrap();
    let kept_slot = host.workspace(kept_key.clone());
    let gone_slot = host.workspace(gone_key.clone());
    run_check(&kept_slot, &kept);
    run_check(&gone_slot, &gone);
    assert_eq!(host.slots().len(), 2);

    // Hold `gone_slot`'s session lock while removing the directory and give the
    // background root watcher time to observe the event and defer teardown.
    let (entered, wait_entered) = std::sync::mpsc::channel();
    let (release, wait_release) = std::sync::mpsc::channel::<()>();
    let holder = Arc::clone(&gone_slot);
    let running = std::thread::spawn(move || {
        holder
            .run(&vlie_salsa::CallCancellation::default(), |_| {
                entered.send(()).unwrap();
                let _ = wait_release.recv();
            })
            .unwrap()
            .unwrap();
    });
    wait_entered.recv_timeout(Duration::from_secs(60)).unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    // Wait long enough while `gone_slot` is locked for the OS watcher event
    // to be delivered and deferred by `teardown_removed_slot`'s `try_lock`.
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(host.slots().len(), 2);
    release.send(()).unwrap();
    running.join().unwrap();
    drop(gone_slot);

    // Precondition: the missing slot MUST still be retained before `Control::Gc`
    // runs, proving this test would fail if `Control::Gc` did not prune missing roots.
    assert!(
        host.slots()
            .iter()
            .any(|slot| slot.root() == gone_key.path()),
        "precondition failed: gone slot must still exist before Control::Gc"
    );

    assert!(matches!(
        host.control(Control::Gc).await,
        ControlReply::Done
    ));
    let remaining = host.slots();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].root(), kept_key.path());
    // Retained session stays warm and usable after compaction.
    let warm = kept_slot
        .run(&vlie_salsa::CallCancellation::default(), |workspace| {
            workspace
                .check(
                    vlied_check::CheckRequest {
                        project_dir: &kept,
                        config_path: None,
                        jobs_flag: Some(1),
                        scope: vlied_check::CheckScope::WorkingSet,
                        min_severity: None,
                        reporting: vlied_check::CheckReporting {
                            strict: false,
                            measure: vlied_check::Measure::default(),
                            format: vlie::cli::OutputFormat::Text,
                        },
                    },
                    |_| {},
                )
                .unwrap()
                .timings
                .warm
        })
        .unwrap()
        .unwrap();
    assert!(warm, "compacted retained session must remain warm");
}
