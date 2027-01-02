// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_check::{load, scope}` covering store
//! opening, `PendingPersist`, prefetch helpers, baseline/extension config
//! loading, ref overlays, cancellation/panic boundaries, `WatchScope`,
//! `CheckScopeReport`, `read_source`, and `select_targets` / Git scoping.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustc_hash::FxHashSet;
use vlie_core::{FileId, MemoBudget};
use vlie_salsa::CallCancellation;
use vlie_test_mocks::TestDb;
use vlied_check::check::CheckError;
use vlied_check::load::config::{BaselineLoad, LoadConfigError};
use vlied_check::load::{
    LoadOptions, PendingPersist, PrefetchPolicy, Sources, analyze_beside_prefetch, is_interruption,
    load, load_effective_baseline, load_ref_overlay, load_ref_overlay_until, load_with_baseline,
    load_with_sharing, open_store_in, record_extension_report, run_cancellable_load, size_memos,
    source_stats_with,
};
use vlied_check::scope::{
    ChangedMode, ChangedSelection, CheckScope, CheckScopeReport, WatchScope, hook_baseline_buffers,
    read_source, select_changed_and_dependents, select_targets,
};

fn init_git_repo(dir: &std::path::Path) {
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "test@vlie.dev"][..],
        &["config", "user.name", "Vlie Test"][..],
    ] {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed");
    }
}

fn git_commit_all(dir: &std::path::Path, msg: &str) {
    for args in [&["add", "-A"][..], &["commit", "-q", "-m", msg][..]] {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed");
    }
}

#[test]
fn open_store_in_pending_persist_prefetch_and_size_memos_follow_contracts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache_dir = tempfile::tempdir().expect("cache dir");

    // `open_store_in` opens a workspace store inside an explicit cache directory.
    let store = open_store_in(dir.path(), cache_dir.path(), 42);
    assert!(store.is_some());
    drop(store);

    // `PendingPersist` tracks active handle, joins prior handle on replace, and joins on Drop.
    let mut persist = PendingPersist::default();
    assert!(!persist.is_pending());
    let done1 = Arc::new(AtomicBool::new(false));
    let done1_c = Arc::clone(&done1);
    persist.set(Some(std::thread::spawn(move || {
        done1_c.store(true, Ordering::Release);
    })));
    assert!(persist.is_pending());

    let done2 = Arc::new(AtomicBool::new(false));
    let done2_c = Arc::clone(&done2);
    persist.set(Some(std::thread::spawn(move || {
        done2_c.store(true, Ordering::Release);
    })));
    assert!(
        done1.load(Ordering::Acquire),
        "previous handle must join on set"
    );
    drop(persist);
    assert!(
        done2.load(Ordering::Acquire),
        "active handle must join on drop"
    );

    // `analyze_beside_prefetch` with `prefetch: None` returns `(out, None)` for both policies.
    for policy in [PrefetchPolicy::Join, PrefetchPolicy::Background] {
        let (val, timing) = analyze_beside_prefetch(None, policy, || 123usize);
        assert_eq!(val, 123);
        assert!(timing.is_none());
    }

    // `size_memos` accepts both explicit `diet_trees: Some(n)` and `None`.
    let mut db = TestDb::new();
    let budget = MemoBudget::Pool {
        threads: 1,
        scale: 1,
    };
    size_memos(db.db_mut(), budget, Some(64));
    size_memos(db.db_mut(), budget, None);

    // `source_stats_with`: with/without line counting, cached jars vs None, unknown FileId skipped.
    let (_, f0) = db.add_java("class A {\n    int x;\n}\n");
    db.seal_workspace();
    let stats_lines = source_stats_with(db.db(), &[f0, FileId::new(99_999)], None, true);
    assert_eq!(stats_lines.files, 1);
    assert_eq!(stats_lines.lines, 3);
    assert_eq!(stats_lines.jars, 0);
    assert_eq!(stats_lines.jar_bytes, 0);

    let stats_cached = source_stats_with(db.db(), &[f0], Some((4, 2048)), false);
    assert_eq!(stats_cached.files, 1);
    assert_eq!(stats_cached.lines, 0);
    assert_eq!(stats_cached.jars, 4);
    assert_eq!(stats_cached.jar_bytes, 2048);
}

#[test]
fn load_config_baseline_and_extension_reporting_cover_all_branches() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A {}\n").expect("write");

    // 1. `load_effective_baseline`: Configured with no config -> Ok(None); Configured with
    //    default config (no baseline key) -> Ok(None); valid baseline file -> Ok(Some).
    let default_cfg = vlie_sync_dispatch::Config::default();
    assert!(
        load_effective_baseline(dir.path(), None, &default_cfg, BaselineLoad::Configured)
            .unwrap()
            .is_none()
    );
    assert!(
        load_effective_baseline(
            dir.path(),
            Some(&dir.path().join(".vlie.toml")),
            &default_cfg,
            BaselineLoad::Configured
        )
        .unwrap()
        .is_none()
    );

    let canon_root = vlie_vfs::Vfs::canonical_path(dir.path());
    let override_baseline = Arc::new(vlie_workspace::Baseline::new(dir.path(), &canon_root));
    let loaded_baseline = load_effective_baseline(
        dir.path(),
        None,
        &default_cfg,
        BaselineLoad::Override(Arc::clone(&override_baseline)),
    )
    .expect("override baseline");
    assert!(loaded_baseline.is_some());

    // Configured baseline pointing to a missing file returns `BaselineError`, which converts
    // through `LoadConfigError::Baseline` into `CheckError::Baseline`.
    let vlie_toml = dir.path().join(".vlie.toml");
    std::fs::write(&vlie_toml, "[lint]\nbaseline = \"missing-baseline.json\"\n")
        .expect("write .vlie.toml");
    let parsed_cfg = vlie_sync_dispatch::load(&vlie_toml).expect("parse config");
    let err = load_effective_baseline(
        dir.path(),
        Some(&vlie_toml),
        &parsed_cfg,
        BaselineLoad::Configured,
    )
    .expect_err("missing baseline");
    let cfg_err: LoadConfigError = err.into();
    assert!(matches!(cfg_err, LoadConfigError::Baseline(_)));
    let check_err: CheckError = cfg_err.into();
    assert!(matches!(check_err, CheckError::Baseline(_)));

    // Remove temporary `.vlie.toml` before testing `load_with_baseline`.
    std::fs::remove_file(&vlie_toml).expect("remove .vlie.toml");

    // 2. `load_with_baseline` with Ignore and Override modes.
    let (ignored_loaded, _) = load_with_baseline(
        dir.path(),
        None,
        Some(1),
        None,
        BaselineLoad::Ignore,
        &mut |_| {},
    )
    .expect("ignore baseline");
    assert_eq!(ignored_loaded.files_indexed.len(), 1);

    let (override_loaded, _) = load_with_baseline(
        dir.path(),
        None,
        Some(1),
        None,
        BaselineLoad::Override(override_baseline),
        &mut |_| {},
    )
    .expect("override baseline");
    assert_eq!(override_loaded.files_indexed.len(), 1);

    // 3. `load_with_sharing` with `Sources::Unread` leaves `files_indexed` empty and `store: None`.
    let (unread_loaded, _, sharing) = load_with_sharing(
        dir.path(),
        LoadOptions {
            config_path: None,
            jobs_flag: Some(1),
            min_severity: None,
            baseline_load: BaselineLoad::Ignore,
        },
        Sources::Unread,
        None,
        &mut |_| {},
    )
    .expect("unread load");
    assert!(unread_loaded.files_indexed.is_empty());
    assert!(unread_loaded.store.is_none());
    assert!(sharing.is_none());

    // 4. `record_extension_report`: empty report emits nothing; refused & skipped emit warnings.
    let mut warnings = Vec::new();
    let empty_ext = record_extension_report(
        vlie_workspace_extensions::ExtensionReport {
            refused: Vec::new(),
            skipped: Vec::new(),
        },
        &mut warnings,
        &mut |_| {},
    );
    assert!(empty_ext.is_empty());
    assert!(warnings.is_empty());

    let mut delivered = Vec::new();
    let skipped = record_extension_report(
        vlie_workspace_extensions::ExtensionReport {
            refused: vec![vlie_workspace_extensions::RefusedExtension {
                location: "ext-a".to_owned(),
                reason: "refused ext A".to_owned(),
            }],
            skipped: vec![PathBuf::from("ext/one.star")],
        },
        &mut warnings,
        &mut |msg| delivered.push(msg.to_owned()),
    );
    assert_eq!(skipped, vec![PathBuf::from("ext/one.star")]);
    assert_eq!(delivered.len(), 2);
    assert!(delivered.iter().any(|m| m.contains("refused ext A")));
}

#[test]
fn load_ref_overlay_and_cancellable_load_propagate_errors_and_panics() {
    let dir = tempfile::tempdir().expect("tempdir");
    init_git_repo(dir.path());
    let trusted_root = vlie_vfs::Vfs::canonical_path(dir.path());
    vlie_sync_dispatch::trust_workspace(&trusted_root).expect("trust temp git repo");
    struct RevokeOnDrop(PathBuf);
    impl Drop for RevokeOnDrop {
        fn drop(&mut self) {
            let _ = vlie_sync_dispatch::revoke_workspace(&self.0);
        }
    }
    let _revoke = RevokeOnDrop(trusted_root);
    std::fs::write(dir.path().join("Base.java"), "class Base { int a = 1; }\n").expect("write");
    git_commit_all(dir.path(), "initial");

    let opts = LoadOptions {
        config_path: None,
        jobs_flag: Some(1),
        min_severity: None,
        baseline_load: BaselineLoad::Ignore,
    };

    // 1. Valid `HEAD` ref overlay succeeds and keeps `store == None`.
    let (loaded, _timings) = load_ref_overlay(dir.path(), opts.clone(), "HEAD", None, &mut |_| {})
        .expect("load HEAD overlay");
    assert!(loaded.store.is_none());
    assert_eq!(loaded.files_indexed.len(), 1);

    // 2. Unknown ref fails with `CheckError::Git`.
    let bad_ref = load_ref_overlay(
        dir.path(),
        opts.clone(),
        "refs/heads/does-not-exist",
        None,
        &mut |_| {},
    );
    assert!(matches!(bad_ref, Err(CheckError::Git(_))));

    // 3. Pre-cancelled `load_ref_overlay_until` returns `DriverError::Cancelled`.
    let cancel = Arc::new(CallCancellation::default());
    cancel.cancel();
    let cancelled = load_ref_overlay_until(&cancel, dir.path(), None, "HEAD", &mut |_| {});
    assert!(matches!(
        cancelled,
        Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
    ));

    // 4. `run_cancellable_load`: propagates CheckError, re-unwinds panics.
    let active = Arc::new(CallCancellation::default());
    let err_res = run_cancellable_load(&active, || {
        Err(CheckError::IncompleteSources(PathBuf::from("x.java")))
    });
    assert!(matches!(err_res, Err(CheckError::IncompleteSources(_))));

    let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = run_cancellable_load(&active, || panic!("unexpected bug"));
    }));
    assert!(panic_res.is_err(), "non-cancellation panic must re-unwind");

    // 5. `is_interruption` distinguishes checkpoint cancellation from ordinary panic payloads.
    let regular_payload: Box<dyn std::any::Any + Send> = Box::new("plain panic");
    assert!(!is_interruption(regular_payload.as_ref()));

    let cancel_check = Arc::new(CallCancellation::default());
    cancel_check.cancel();
    let cancelled_payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cancel_check.scoped(vlie_runtime::cancellation::checkpoint);
    }))
    .expect_err("checkpoint unwinds when cancelled");
    assert!(is_interruption(cancelled_payload.as_ref()));
}

#[test]
fn scope_display_read_source_watch_scope_and_git_selection_cover_all_arms() {
    // 1. `CheckScopeReport::Display` covers Changed (singular/plural/zero) and WholeWorkspaceFallback.
    assert_eq!(
        CheckScopeReport::Changed {
            changed_files: 0,
            dependents: 0,
        }
        .to_string(),
        "vlie: checked 0 changed files and 0 dependents; pass --all for the whole workspace"
    );
    assert_eq!(
        CheckScopeReport::Changed {
            changed_files: 1,
            dependents: 1,
        }
        .to_string(),
        "vlie: checked 1 changed file and 1 dependent; pass --all for the whole workspace"
    );
    assert_eq!(
        CheckScopeReport::WholeWorkspaceFallback("project model was synced".to_owned()).to_string(),
        "vlie: checking whole workspace: project model was synced"
    );

    // 2. `read_source`: UTF-8 without BOM, with BOM, empty, invalid UTF-8, and I/O read error.
    assert_eq!(
        read_source(&b"class A {}"[..]).unwrap().as_ref(),
        "class A {}"
    );
    assert_eq!(
        read_source(&b"\xEF\xBB\xBFclass A {}"[..])
            .unwrap()
            .as_ref(),
        "class A {}"
    );
    assert_eq!(read_source(&b""[..]).unwrap().as_ref(), "");
    assert_eq!(
        read_source(&[0xFF, 0xFE][..]).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    struct FailRead;
    impl io::Read for FailRead {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
        }
    }
    assert_eq!(
        read_source(FailRead).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );

    // 3. `WatchScope::canonicalized` covers All, Changed, File, and Paths.
    let dir = tempfile::tempdir().expect("tempdir");
    let a = dir.path().join("A.java");
    std::fs::write(&a, "class A {}\n").expect("write A");
    assert!(matches!(WatchScope::All.canonicalized(), WatchScope::All));
    assert!(matches!(
        WatchScope::Changed.canonicalized(),
        WatchScope::Changed
    ));
    assert!(matches!(
        WatchScope::File(a.clone()).canonicalized(),
        WatchScope::File(_)
    ));
    assert!(matches!(
        WatchScope::Paths(vec![a.clone(), dir.path().join("missing.java")]).canonicalized(),
        WatchScope::Paths(paths) if paths.len() == 2
    ));

    // 4. Non-git directory: `hook_baseline_buffers` returns None; `select_changed_and_dependents`
    //    and `select_targets` (`Changed`, `ChangedSince`) fall back to WholeWorkspace.
    let (loaded_non_git, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let mut set = FxHashSet::default();
    set.insert(vlie_vfs::Vfs::canonical_path(&a));
    assert!(hook_baseline_buffers(dir.path(), &set).is_none());

    let cfg = vlied_check::installed_diagnostics_config(&loaded_non_git.db);
    let sel = select_changed_and_dependents(
        &loaded_non_git.db,
        &loaded_non_git.vfs,
        &loaded_non_git.project_root,
        &loaded_non_git.working_set,
        &loaded_non_git.files_indexed,
        cfg,
        ChangedMode::WorkingTree,
    );
    assert!(matches!(sel, ChangedSelection::WholeWorkspace(_)));

    // `select_targets` with `Changed { synced: true }` reports "project model was synced".
    let (ids, report) = select_targets(
        &loaded_non_git.db,
        &loaded_non_git.vfs,
        &loaded_non_git.project_root,
        &loaded_non_git.files_indexed,
        cfg,
        &loaded_non_git.working_set,
        CheckScope::Changed {
            synced: true,
            mode: ChangedMode::WorkingTree,
        },
    );
    assert_eq!(ids.len(), 1);
    assert_eq!(
        report,
        Some(CheckScopeReport::WholeWorkspaceFallback(
            "project model was synced".to_owned()
        ))
    );

    // `select_targets` with `File` (indexed vs unindexed) and `ChangedSince` on non-git.
    let (file_ids, file_rep) = select_targets(
        &loaded_non_git.db,
        &loaded_non_git.vfs,
        &loaded_non_git.project_root,
        &loaded_non_git.files_indexed,
        cfg,
        &loaded_non_git.working_set,
        CheckScope::File(&a),
    );
    assert_eq!(file_ids.len(), 1);
    assert!(file_rep.is_none());

    let missing_file = dir.path().join("Missing.java");
    let (no_ids, _) = select_targets(
        &loaded_non_git.db,
        &loaded_non_git.vfs,
        &loaded_non_git.project_root,
        &loaded_non_git.files_indexed,
        cfg,
        &loaded_non_git.working_set,
        CheckScope::File(&missing_file),
    );
    assert!(no_ids.is_empty());

    let (cs_ids, cs_rep) = select_targets(
        &loaded_non_git.db,
        &loaded_non_git.vfs,
        &loaded_non_git.project_root,
        &loaded_non_git.files_indexed,
        cfg,
        &loaded_non_git.working_set,
        CheckScope::ChangedSince("HEAD"),
    );
    assert_eq!(cs_ids.len(), 1);
    assert!(matches!(
        cs_rep,
        Some(CheckScopeReport::WholeWorkspaceFallback(_))
    ));
}

#[test]
fn git_repo_scoping_covers_hook_baselines_changed_dependents_and_changed_since() {
    let dir = tempfile::tempdir().expect("tempdir");
    init_git_repo(dir.path());
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    vlie_sync_dispatch::trust_workspace(&root).expect("trust temp git repo");
    struct RevokeOnDrop(PathBuf);
    impl Drop for RevokeOnDrop {
        fn drop(&mut self) {
            let _ = vlie_sync_dispatch::revoke_workspace(&self.0);
        }
    }
    let _revoke = RevokeOnDrop(root.clone());
    let base_path = root.join("Base.java");
    let user_path = root.join("User.java");
    std::fs::write(
        &base_path,
        "public class Base { public static int v() { return 1; } }\n",
    )
    .expect("write Base");
    std::fs::write(&user_path, "public class User { int x = Base.v(); }\n").expect("write User");
    git_commit_all(&root, "initial");

    // Modify Base.java in working tree and add Added.java.
    std::fs::write(
        &base_path,
        "public class Base { public static long v() { return 1L; } }\n",
    )
    .expect("modify Base");
    let added_path = root.join("Added.java");
    std::fs::write(&added_path, "public class Added {}\n").expect("write Added");

    let mut target_paths = FxHashSet::default();
    target_paths.insert(base_path.clone());
    target_paths.insert(added_path.clone());
    let buffers = hook_baseline_buffers(&root, &target_paths).expect("hook baselines");
    assert!(
        buffers
            .iter()
            .any(|(p, text)| p == &base_path && text.contains("int v()"))
    );
    assert!(
        buffers
            .iter()
            .any(|(p, text)| p == &added_path && text.is_empty())
    );

    let (loaded, _) = load(&root, None, Some(1), None, &mut |_| {}).expect("load");
    let cfg = vlied_check::installed_diagnostics_config(&loaded.db);

    // WorkingTree changed selection includes Base, Added, and dependent User.
    let (changed_ids, changed_rep) = select_targets(
        &loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        cfg,
        &loaded.working_set,
        CheckScope::Changed {
            synced: false,
            mode: ChangedMode::WorkingTree,
        },
    );
    assert!(changed_ids.len() >= 2);
    assert!(matches!(
        changed_rep,
        Some(CheckScopeReport::Changed { changed_files, .. }) if changed_files >= 2
    ));

    // Hook scope with empty `before` vs populated `before` buffers.
    let hook_paths = vec![base_path];
    let (hook_empty_ids, _) = select_targets(
        &loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        cfg,
        &loaded.working_set,
        CheckScope::Hook {
            paths: &hook_paths,
            before: &[],
        },
    );
    assert_eq!(hook_empty_ids.len(), 1);

    let (hook_with_before, _) = select_targets(
        &loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        cfg,
        &loaded.working_set,
        CheckScope::Hook {
            paths: &hook_paths,
            before: &buffers,
        },
    );
    assert!(!hook_with_before.is_empty());

    // Commit changes and check `ChangedSince("HEAD~1")` selects only files changed in commit.
    git_commit_all(&root, "second");
    let (loaded2, _) = load(&root, None, Some(1), None, &mut |_| {}).expect("load2");
    let cfg2 = vlied_check::installed_diagnostics_config(&loaded2.db);
    let (since_ids, since_rep) = select_targets(
        &loaded2.db,
        &loaded2.vfs,
        &loaded2.project_root,
        &loaded2.files_indexed,
        cfg2,
        &loaded2.working_set,
        CheckScope::ChangedSince("HEAD~1"),
    );
    assert!(since_rep.is_none());
    assert_eq!(since_ids.len(), 2);

    // Regression: a renamed file with `head == None` (staged rename of a newly
    // added file in a repo with no prior HEAD blob for the old path) must not
    // abort `hook_baseline_buffers`.
    let orphan_dir = tempfile::tempdir().expect("orphan tempdir");
    init_git_repo(orphan_dir.path());
    let orphan_root = vlie_vfs::Vfs::canonical_path(orphan_dir.path());
    vlie_sync_dispatch::trust_workspace(&orphan_root).expect("trust orphan");
    let _revoke_orphan = RevokeOnDrop(orphan_root.clone());
    let first_p = orphan_root.join("Orig.java");
    let second_p = orphan_root.join("Moved.java");
    std::fs::write(&first_p, "public class Orig {}\n").unwrap();
    git_commit_all(&orphan_root, "base");
    let status = Command::new("git")
        .args(["mv", "Orig.java", "Moved.java"])
        .current_dir(&orphan_root)
        .status()
        .expect("git mv");
    assert!(status.success());
    let mut rename_targets = FxHashSet::default();
    rename_targets.insert(second_p.clone());
    let renamed_baselines = hook_baseline_buffers(&orphan_root, &rename_targets)
        .expect("hook_baseline_buffers handles renamed targets cleanly");
    assert!(renamed_baselines.iter().any(|(p, _)| p == &second_p));
}
