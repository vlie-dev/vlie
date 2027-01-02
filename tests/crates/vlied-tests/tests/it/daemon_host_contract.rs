// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};
use vlie::daemon::{Call, Control, ControlReply};
use vlie_runtime::scheduler::Lane;
use vlie_workspace::{InternerPartition, TenantId};
use vlied::daemon::host::*;

#[test]
fn stale_model_needs_a_worker_only_with_a_build_tool() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    vlie_sync_dispatch::trust_workspace(root).unwrap();
    assert!(!needs_worker_for_sync(root));
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 4, "build_system": "gradle", "modules": []}"#,
    )
    .unwrap();
    assert!(!needs_worker_for_sync(root));
    assert!(!needs_build(root));
    // A wrapper alone can refresh an existing model.
    std::fs::write(root.join("gradlew"), "").unwrap();
    assert!(needs_worker_for_sync(root));
    // A wrapper alone is insufficient to start a first sync.
    std::fs::remove_file(root.join(".vlie/project.json")).unwrap();
    assert!(!needs_worker_for_sync(root));
    std::fs::write(root.join("build.gradle"), "").unwrap();
    assert!(needs_worker_for_sync(root));
    vlie_sync_dispatch::revoke_workspace(root).unwrap();
    assert!(!needs_worker_for_sync(root));
}

#[tokio::test]
async fn maintenance_waiting_for_a_root_leaves_background_admission_free() {
    use std::time::Duration;
    let host = Arc::new(
        DaemonHost::of_this_process(None)
            .unwrap()
            .with_scheduler(vlie_runtime::scheduler::Scheduler::new(2, 1).unwrap()),
    );
    let busy = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (background, _) = host.scheduler().background();
    let available_before = background.available_permits();
    for request in [
        Control::Gc,
        Control::Evict(busy.path().as_os_str().to_owned()),
    ] {
        let slot = host.workspace(CanonicalRoot::new(busy.path()).unwrap());
        let held = slot.admission().lock().await;
        let (entered, wait_entered) = std::sync::mpsc::channel();
        let (release, wait_release) = std::sync::mpsc::channel::<()>();
        let busy_slot = slot.clone();
        let running = std::thread::spawn(move || {
            busy_slot
                .run(&vlie_salsa::CallCancellation::default(), |_| {
                    entered.send(()).unwrap();
                    let _ = wait_release.recv();
                })
                .unwrap()
                .unwrap();
        });
        wait_entered.recv_timeout(Duration::from_secs(60)).unwrap();
        let maintenance = host.control(request);
        tokio::pin!(maintenance);
        // Poll the maintenance into its root wait before admitting
        // background work on an independent root.
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(maintenance.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        let other = host.workspace(CanonicalRoot::new(other.path()).unwrap());
        let other_root = other.root().to_path_buf();
        let other_guard = other
            .admission()
            .clone()
            .try_lock_owned()
            .expect("waiting maintenance held an unrelated root's admission");
        let (background, _) = host.scheduler().background();
        assert_eq!(
            background.available_permits(),
            available_before,
            "waiting maintenance took a background permit"
        );
        let permit = background
            .try_acquire_owned()
            .expect("waiting maintenance took the background permit");
        // Exercise the real session lock and worker pool, with a bounded
        // operation independent of classpath discovery and cache I/O.
        let visited = host.scheduler().submit(Lane::Background, move || {
            let _root = other_guard;
            let _permit = permit;
            other
                .run(&vlie_salsa::CallCancellation::default(), |_| {
                    other.root().to_path_buf()
                })
                .unwrap()
                .unwrap()
        });
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(60), visited)
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            other_root
        );
        release.send(()).unwrap();
        running.join().unwrap();
        drop(held);
        assert!(matches!(maintenance.await, ControlReply::Done));
    }
}

#[test]
fn a_panicked_workspace_is_rebuilt_and_others_stay_warm() {
    let host = DaemonHost::of_this_process(None).unwrap();
    let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let slots: Vec<_> = dirs
        .iter()
        .map(|dir| {
            std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
            host.workspace(CanonicalRoot::new(dir.path()).unwrap())
        })
        .collect();
    let alias = host.workspace(CanonicalRoot::new(&dirs[0].path().join(".")).unwrap());
    assert!(Arc::ptr_eq(&alias, &slots[0]));
    let check = |slot: &WorkspaceSlot, dir: &Path| {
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
                .unwrap()
                .timings
                .warm
        })
        .unwrap()
        .unwrap()
    };
    for (slot, dir) in slots.iter().zip(&dirs) {
        assert!(!check(slot, dir.path()));
    }
    std::thread::scope(|scope| {
        let panicked = scope.spawn(|| {
            slots[0].run(&vlie_salsa::CallCancellation::default(), |_| {
                panic!("injected workspace panic")
            })
        });
        let second = scope.spawn(|| check(&slots[1], dirs[1].path()));
        let third = scope.spawn(|| check(&slots[2], dirs[2].path()));
        assert!(panicked.join().unwrap().is_err());
        assert!(second.join().unwrap());
        assert!(third.join().unwrap());
    });
    assert!(!check(&slots[0], dirs[0].path()));
    assert!(check(&slots[0], dirs[0].path()));
}

/// REQ-6222: a call from an address runs as the daemon's own, where its
/// directory exists.
#[test]
fn a_call_from_an_address_takes_the_daemons_launch() {
    let host = DaemonHost::of_this_process(None).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let call = |directory: &Path| Call {
        request_id: vlie::daemon::RequestId::generate(),
        client_pid: std::process::id(),
        engine: OsString::new(),
        args: vec!["check".into()],
        path_map: Vec::new(),
        directory: directory.into(),
        environment: Vec::new(),
        umask: None,
        stdout_terminal: false,
        stderr_terminal: false,
        one_stream: false,
        no_release_check: false,
    };
    let local = host.localize(call(directory.path())).unwrap();
    assert!(!local.engine.is_empty());
    assert_eq!(local.umask, vlie::daemon::umask());
    assert!(!local.environment.is_empty());
    assert_eq!(local.args, ["check"]);
    let mut opted_out = call(directory.path());
    opted_out.args = vec!["lsp".into()];
    opted_out.no_release_check = true;
    opted_out.environment = vec![("VLIE_UNTRUSTED_REMOTE_TEST".into(), "discarded".into())];
    let opted_out = host.localize(opted_out).unwrap();
    assert!(opted_out.no_release_check);
    assert!(host.matches(&opted_out));
    assert_eq!(opted_out.environment, local.environment);
    assert!(
        !opted_out
            .environment
            .iter()
            .any(|(key, _)| key == "VLIE_UNTRUSTED_REMOTE_TEST")
    );
    let absent = host.localize(call(&directory.path().join("absent")));
    assert!(absent.unwrap_err().contains("doesn't exist"));
}

/// REQ-0768: a call whose engine, environment or umask differs isn't
/// answered by this process, and neither is one whose environment leads to
/// its working directory.
#[test]
fn only_a_call_like_this_process_is_served() {
    let root = if cfg!(windows) { r"C:\" } else { "/" };
    let absolute = |name: &str| format!("{root}{name}");
    let engine = |path: &str, length| {
        Some(EngineFile {
            path: path.into(),
            length,
            modified: SystemTime::UNIX_EPOCH,
        })
    };
    let environment = |set: &[(&str, &str)]| -> BTreeMap<OsString, OsString> {
        let base = [("SHLVL", "1"), ("JAVA_HOME", &*absolute("jdk"))];
        let all = base.iter().chain(set);
        all.map(|(name, value)| (name.into(), value.into()))
            .collect()
    };
    let host = Launch {
        engine: engine("vlied", 1),
        environment: environment(&[]),
        umask: Some(0o022),
    };
    let with = |set: &[(&str, &str)]| Launch {
        environment: environment(set),
        ..host.clone()
    };
    assert!(host.serves(&host), "the same");
    for (case, call) in [
        ("another shell level", with(&[("SHLVL", "2")])),
        ("another JDK", with(&[("JAVA_HOME", &absolute("other"))])),
        ("one variable more", with(&[("EXTENSIONS", "x")])),
        (
            "another umask",
            Launch {
                umask: Some(0o077),
                ..host.clone()
            },
        ),
        (
            "another copy of the engine",
            Launch {
                engine: engine("copy/vlied", 1),
                ..host.clone()
            },
        ),
        (
            "a rebuilt engine",
            Launch {
                engine: engine("vlied", 2),
                ..host.clone()
            },
        ),
        (
            "no engine",
            Launch {
                engine: None,
                ..host.clone()
            },
        ),
    ] {
        assert!(!host.serves(&call), "{case}");
    }

    let entries = |last: &str| {
        let paths = [PathBuf::from(absolute("bin")), PathBuf::from(last)];
        std::env::join_paths(paths).unwrap().into_string().unwrap()
    };
    for (name, value, served) in [
        ("JAVA_HOME", "jdk".to_owned(), false),
        ("TMPDIR", "tmp".to_owned(), false),
        ("TMPDIR", String::new(), true),
        ("PATH", entries("tools"), false),
        ("PATH", entries(""), false),
        ("PATH", entries(&absolute("tools")), true),
        ("LANG", "en_US.UTF-8".to_owned(), true),
    ] {
        let same = with(&[(name, &value)]);
        assert_eq!(same.serves(&same), served, "{name}={value:?}");
    }
}

#[test]
fn removing_a_worktree_tears_down_its_session_and_reclaims_unique_interner_entries() {
    let git = |dir: &Path, args: &[&str]| {
        let status = std::process::Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed: {status}");
    };

    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    std::fs::create_dir_all(base_dir.join("src")).unwrap();
    for i in 0..5 {
        std::fs::write(
            base_dir.join(format!("src/C{i}.java")),
            format!("class C{i} {{ int v = {i}; }}\n"),
        )
        .unwrap();
    }
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);
    git(
        &base_dir,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling_dir.to_str().unwrap(),
        ],
    );
    std::fs::write(
        sibling_dir.join("src/C0.java"),
        "class C0 { int uniqueToSibling = 42; }\n",
    )
    .unwrap();

    let host = DaemonHost::of_this_process(None).unwrap();
    let run_check = |dir: &Path| {
        let slot = host.workspace(CanonicalRoot::new(dir).unwrap());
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
    };

    run_check(&base_dir);
    run_check(&sibling_dir);

    let group = vlie_workspace::repo_group_id(&base_dir);
    let partition = InternerPartition::new(TenantId::LOCAL, group);
    let before = host.interner().partition_stats(partition);
    assert_eq!(before.live_entries, 6);
    assert_eq!(before.shared_entries, 4);

    let sessions = host.sessions();
    assert_eq!(sessions.len(), 2);
    let sibling_key = CanonicalRoot::new(&sibling_dir).unwrap();
    let sibling_canonical = sibling_key.path().to_string_lossy().into_owned();
    let sibling_info = sessions
        .iter()
        .find(|s| s.root == sibling_canonical)
        .expect("sibling listed");
    assert_eq!(sibling_info.delta_files, Some(1));
    assert_eq!(sibling_info.shared_entries, Some(4));
    assert_eq!(
        sibling_info.repo_group.as_deref(),
        Some(group.to_hex().as_str())
    );

    // Remove the sibling worktree via `git worktree remove` and wait for
    // the root watcher to tear down the session and prune its interner entries.
    git(
        &base_dir,
        &[
            "worktree",
            "remove",
            "--force",
            sibling_dir.to_str().unwrap(),
        ],
    );
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while Instant::now() < deadline {
        if host.interner().slot_count(partition) == 5 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(host.interner().slot_count(partition), 5);
    let after = host.interner().partition_stats(partition);
    assert_eq!(after.live_entries, 5);
    assert_eq!(after.shared_entries, 0);
    assert!(
        host.slots()
            .iter()
            .all(|slot| slot.root() != sibling_key.path())
    );
    let remaining = host.sessions();
    assert_eq!(remaining.len(), 1);
    assert_ne!(remaining[0].root, sibling_canonical);
    assert_eq!(remaining[0].shared_entries, Some(0));
}

#[test]
fn attachment_resolves_newly_missing_roots_without_holding_the_registry() {
    let host = DaemonHost::of_this_process(None).unwrap();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let keys = [
        CanonicalRoot::new(first.path()).unwrap(),
        CanonicalRoot::new(second.path()).unwrap(),
    ];
    let previous = host.workspace(keys[0].clone());
    let roots = [keys[0].path().to_path_buf(), keys[1].path().to_path_buf()];
    let lookups = std::cell::RefCell::new(Vec::new());
    let slots = host.attach_roots_with(&roots, |root| {
        // Calling `slots` and `prune_missing_roots_with` acquires the
        // registry lock; doing so here would deadlock if `attach_roots_with`
        // held it across `group_for`.
        assert!(!host.slots().is_empty() || root == roots[0]);
        if root == roots[1] {
            host.prune_missing_roots_with(|path| path != keys[0].path());
        }
        lookups.borrow_mut().push(root.to_path_buf());
        vlie_workspace::repo_group_id(root)
    });
    assert_eq!(*lookups.borrow(), [roots[1].clone(), roots[0].clone()]);
    assert_eq!(host.slots().len(), 2);
    for (key, slot) in keys.iter().zip(&slots) {
        assert!(Arc::ptr_eq(&host.workspace(key.clone()), slot));
    }
    assert!(!Arc::ptr_eq(&slots[0], &previous));
    let reused = host.attach_roots_with(&roots, |_| {
        panic!("a warm attachment already has its groups")
    });
    assert!(reused.iter().zip(&slots).all(|(a, b)| Arc::ptr_eq(a, b)));
}

#[test]
fn delayed_root_retirement_keeps_the_replacement_registered() {
    use vlied::daemon::root_watch::{Registration, RootWatcher};

    let host = DaemonHost::of_this_process(None).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("workspace");
    std::fs::create_dir(&dir).unwrap();
    let root = CanonicalRoot::new(&dir).unwrap();
    let old = host.workspace(root.clone());
    let replacement_cell = std::cell::RefCell::new(None);
    // Simulate a delayed filesystem observation about `old` completing only
    // after another pass retired `old` and registered a replacement slot.
    host.prune_missing_roots_with(|path| {
        if path == old.root() {
            host.prune_missing_roots_with(|p| p != old.root());
            let replacement = host.workspace(root.clone());
            assert!(!Arc::ptr_eq(&replacement, &old));
            *replacement_cell.borrow_mut() = Some(replacement);
            return false;
        }
        true
    });
    let replacement = replacement_cell.into_inner().expect("replacement created");
    assert!(Arc::ptr_eq(&host.workspace(root), &replacement));

    // Removing the directory on disk proves the replacement's real watch
    // stayed registered and still triggers teardown.
    std::fs::remove_dir_all(&dir).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while Instant::now() < deadline && !host.slots().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(host.slots().is_empty());

    // A stale unwatch or stale `is_current() == false` watch call on
    // `RootWatcher` leaves the active replacement registration intact.
    let dir2 = tmp.path().join("workspace2");
    std::fs::create_dir(&dir2).unwrap();
    let dir2_canon = dir2.canonicalize().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let watcher = RootWatcher::new(move |removed, reg| {
        let _ = tx.send((removed.to_path_buf(), Arc::clone(reg)));
        true
    });
    let old_reg = Arc::new(Registration);
    let new_reg = Arc::new(Registration);
    watcher.watch(&dir2_canon, &old_reg, || true);
    watcher.watch(&dir2_canon, &new_reg, || true);
    watcher.unwatch(&dir2_canon, &old_reg);
    watcher.watch(&dir2_canon, &old_reg, || false);
    assert_eq!(watcher.watched_root_count(), 1);
    std::fs::remove_dir_all(&dir2_canon).unwrap();
    let (removed, fired_reg) = rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("replacement registration still fires on deletion");
    assert_eq!(removed, dir2_canon);
    assert!(Arc::ptr_eq(&fired_reg, &new_reg));
}

#[test]
fn root_reclamation_checks_filesystem_outside_the_registry_lock() {
    let host = DaemonHost::of_this_process(None).unwrap();
    let retained = tempfile::tempdir().unwrap();
    let removed = tempfile::tempdir().unwrap();
    let recreated = tempfile::tempdir().unwrap();
    let retained_slot = host.workspace(CanonicalRoot::new(retained.path()).unwrap());
    let removed_slot = host.workspace(CanonicalRoot::new(removed.path()).unwrap());
    let stale_key = CanonicalRoot::new(recreated.path()).unwrap();
    let stale_slot = host.workspace(stale_key.clone());
    let replacement_cell = std::cell::RefCell::new(None);
    host.prune_missing_roots_with(|path| {
        // Accessing the registry inside `exists` would deadlock if
        // `prune_missing_roots_with` held the registry lock across the check.
        assert!(!host.slots().is_empty());
        if path == stale_slot.root() {
            // The path has acquired a new slot since the snapshot. An
            // earlier observation must not remove its new session.
            host.prune_missing_roots_with(|p| p != stale_slot.root());
            let replacement = host.workspace(stale_key.clone());
            *replacement_cell.borrow_mut() = Some(replacement);
            return false;
        }
        path != removed_slot.root()
    });
    let replacement = replacement_cell.into_inner().expect("replacement created");
    assert!(!Arc::ptr_eq(&replacement, &stale_slot));
    let slots = host.slots();
    assert_eq!(slots.len(), 2);
    assert!(slots.iter().any(|slot| Arc::ptr_eq(slot, &retained_slot)));
    assert!(slots.iter().any(|slot| Arc::ptr_eq(slot, &replacement)));
}

#[test]
fn inspection_and_reclaim_do_not_block_on_active_session_for_removed_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root_dir = tmp.path().join("ephemeral");
    std::fs::create_dir_all(root_dir.join("src")).unwrap();
    std::fs::write(root_dir.join("src/A.java"), "class A {}\n").unwrap();

    let host = DaemonHost::of_this_process(None).unwrap();
    let slot = host.workspace(CanonicalRoot::new(&root_dir).unwrap());
    slot.run(&vlie_salsa::CallCancellation::default(), |workspace| {
        workspace
            .check(
                vlied_check::CheckRequest {
                    project_dir: &root_dir,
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

    let group = vlie_workspace::repo_group_id(&root_dir);
    let partition = InternerPartition::new(TenantId::LOCAL, group);
    assert_eq!(host.interner().partition_stats(partition).live_entries, 1);
    assert_eq!(host.sessions().len(), 1);

    // Hold the session lock across root removal so inspection and reclaim
    // must skip teardown rather than blocking.
    let (entered, wait_entered) = std::sync::mpsc::channel();
    let (release, wait_release) = std::sync::mpsc::channel::<()>();
    let running = std::thread::spawn(move || {
        slot.run(&vlie_salsa::CallCancellation::default(), |_| {
            entered.send(()).unwrap();
            let _ = wait_release.recv();
        })
        .unwrap()
        .unwrap();
    });
    wait_entered
        .recv_timeout(std::time::Duration::from_secs(60))
        .unwrap();
    std::fs::remove_dir_all(&root_dir).unwrap();

    let sessions = host.sessions();
    host.reclaim(Instant::now(), None, || None);
    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].busy);

    // Completing the admitted work allows the next pass to tear down and reclaim.
    release.send(()).unwrap();
    running.join().unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while Instant::now() < deadline {
        host.prune_missing_roots();
        if host.interner().slot_count(partition) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(host.interner().slot_count(partition), 0);
    assert!(host.slots().is_empty());
    assert!(host.sessions().is_empty());
}

#[test]
fn delta_attached_sibling_persists_item_trees_to_its_workspace_store() {
    let git = |dir: &Path, args: &[&str]| {
        let status = std::process::Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed: {status}");
    };

    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    std::fs::create_dir_all(base_dir.join("src")).unwrap();
    for i in 0..4 {
        std::fs::write(
            base_dir.join(format!("src/C{i}.java")),
            format!("class C{i} {{ int v = {i}; }}\n"),
        )
        .unwrap();
    }
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);
    git(
        &base_dir,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling_dir.to_str().unwrap(),
        ],
    );
    std::fs::write(
        sibling_dir.join("src/C0.java"),
        "class C0 { int changed = 1; }\n",
    )
    .unwrap();

    let host = DaemonHost::of_this_process(None).unwrap();
    for dir in [&base_dir, &sibling_dir] {
        let slot = host.workspace(CanonicalRoot::new(dir).unwrap());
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

    let sibling_canon = sibling_dir.canonicalize().unwrap();
    let mut vfs = vlie_vfs::Vfs::new();
    let mut db = vlie_salsa::VlieDatabase::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &sibling_canon);
    let store = vlied_check::open_store(&sibling_canon, report.model_fingerprint)
        .expect("sibling store opens");
    let entries: Vec<_> = report
        .files_indexed
        .iter()
        .map(|&id| {
            let sf = db.lookup_file(id).unwrap();
            vlie_item_tree::persist::StoreEntry {
                path: sf.path(&db).clone(),
                compilation: None,
                language: sf.language(&db),
                content_hash: sf.content_hash(&db),
            }
        })
        .collect();
    let indexes = [vlie_item_tree::persist::erased::<
        vlie_item_tree::persist::ItemTreeIndex,
    >()];
    let presence = vlie_item_tree::persist::probe_paths(&store, &entries, &indexes);
    let stored_count = report
        .files_indexed
        .iter()
        .filter(|&&id| {
            let sf = db.lookup_file(id).unwrap();
            presence.needs_attach(&db, sf)
        })
        .count();
    assert_eq!(
        stored_count, 4,
        "all 4 files in delta-attached sibling must be persisted to its LMDB store"
    );
}
