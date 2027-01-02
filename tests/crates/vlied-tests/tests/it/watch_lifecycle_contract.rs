// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_watch::watch` (`watch.rs`, `interrupt.rs`,
//! `session.rs`) covering change-source degradation, `start_watcher`, `watch_roots`,
//! `emit_watch_output`, `WatchError` conversions, Unix `SIGINT` guard delivery and
//! restoration, `WatchSession` scoping/deletions/interruption, and `load_for_watch`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie::cli::OutputFormat;
use vlie_core::FileId;
use vlie_vfs::{ChangeKind, RawFileEvent, SourceRootRegistry, Vfs};
use vlied_check::{LoadConfigError, WatchScope, load};
use vlied_watch::watch::interrupt;
use vlied_watch::watch::{
    WatchError, WatchOptions, WatchSession, change_sources, emit_watch_output, load_for_watch,
    start_watcher, watch_roots,
};

struct FailingWriter;

impl io::Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken stdout"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn watch_change_sources_start_watcher_watch_roots_and_emit_output_cover_all_paths() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. `change_sources`: all four combinations of `(watcher, scanner)`.
    let mut err_buf = Vec::new();
    let (w, s) = change_sources::<&str, &str>(Ok("w"), Ok("s"), &mut err_buf).expect("both ok");
    assert_eq!((w, s), (Some("w"), Some("s")));
    assert!(err_buf.is_empty(), "both ok must emit no warning");

    let mut err_buf = Vec::new();
    let (w, s) =
        change_sources::<&str, &str>(Ok("w"), Err(io::Error::other("scanner-fail")), &mut err_buf)
            .expect("watcher only");
    assert_eq!((w, s), (Some("w"), None));
    let msg = String::from_utf8(err_buf).unwrap();
    assert!(
        msg.contains("background scanner didn't start") && msg.contains("scanner-fail"),
        "{msg}"
    );

    let mut err_buf = Vec::new();
    let (w, s) = change_sources::<&str, &str>(Err("watcher-fail".into()), Ok("s"), &mut err_buf)
        .expect("scanner only");
    assert_eq!((w, s), (None, Some("s")));
    let msg = String::from_utf8(err_buf).unwrap();
    assert!(
        msg.contains("file watcher didn't start") && msg.contains("watcher-fail"),
        "{msg}"
    );

    let both_err = change_sources::<&str, &str>(
        Err("w-err".into()),
        Err(io::Error::other("s-err")),
        &mut Vec::new(),
    )
    .expect_err("neither started");
    assert!(matches!(both_err, WatchError::NoChangeSource { .. }));
    let disp = both_err.to_string();
    assert!(disp.contains("w-err") && disp.contains("s-err"), "{disp}");

    // 2. `watch_roots`: empty slice ok; partial failure ok; total failure errors with count.
    assert!(watch_roots(&[], |_| Ok::<(), &str>(())).is_ok());
    let roots = vec![PathBuf::from("a"), PathBuf::from("b")];
    assert!(
        watch_roots(&roots, |p| {
            if p == Path::new("a") {
                Err("a-failed")
            } else {
                Ok(())
            }
        })
        .is_ok()
    );
    let all_fail = watch_roots(&roots, |p| Err(format!("boom-{}", p.display()))).unwrap_err();
    assert!(
        all_fail.contains("none of the 2 source root(s)") && all_fail.contains("boom-b"),
        "{all_fail}"
    );

    // 3. `start_watcher`: empty roots fails; valid dir succeeds; missing dir fails; mixed succeeds.
    let vfs = Vfs::new();
    let reader = vfs.disk_reader();
    let (_pipeline, senders) = vlie_vfs::ChangePipeline::new(vfs, SourceRootRegistry::new());

    let empty_err = start_watcher(&[], senders.disk.clone(), reader.clone())
        .err()
        .expect("empty roots");
    assert!(empty_err.contains("no source roots"), "{empty_err}");

    let missing_root = dir.path().join("does-not-exist");
    let missing_err = start_watcher(
        std::slice::from_ref(&missing_root),
        senders.disk.clone(),
        reader.clone(),
    )
    .err()
    .expect("missing root");
    assert!(missing_err.contains("none of the 1"), "{missing_err}");

    let valid = start_watcher(
        &[dir.path().to_path_buf()],
        senders.disk.clone(),
        reader.clone(),
    )
    .expect("valid dir watches");
    drop(valid);

    let mixed = start_watcher(
        &[missing_root, dir.path().to_path_buf()],
        senders.disk,
        reader,
    )
    .expect("mixed valid+missing succeeds");
    drop(mixed);

    // 4. `emit_watch_output`: stdout happy path, stdout failing writer, file path ok, dir path error.
    let mut stdout = Vec::new();
    emit_watch_output("batch-1\n", None, &mut stdout).expect("stdout emit");
    assert_eq!(stdout, b"batch-1\n");

    let stream_err = emit_watch_output("batch-2\n", None, &mut FailingWriter).unwrap_err();
    assert!(matches!(stream_err, WatchError::Stream(_)));
    assert!(stream_err.to_string().contains("broken stdout"));

    let out_file = dir.path().join("report.json");
    emit_watch_output("{\"ok\":true}\n", Some(&out_file), &mut Vec::new()).expect("file emit");
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap(),
        "{\"ok\":true}\n"
    );

    let out_err = emit_watch_output("x", Some(dir.path()), &mut Vec::new()).unwrap_err();
    assert!(matches!(out_err, WatchError::Output { .. }));
    assert!(out_err.to_string().contains("could not write output"));

    // 5. `WatchError` conversions from `LoadConfigError::Config` and `LoadConfigError::Baseline`.
    let bad_toml = dir.path().join("bad.toml");
    std::fs::write(&bad_toml, "[[[invalid").unwrap();
    let cfg_err = vlie_sync_dispatch::load(&bad_toml).unwrap_err();
    let watch_cfg: WatchError = LoadConfigError::Config(cfg_err).into();
    assert!(matches!(watch_cfg, WatchError::Config(_)));

    let missing_bl = dir.path().join("missing-bl.json");
    let bl_err = vlie_workspace::read_baseline(&missing_bl, dir.path()).unwrap_err();
    let watch_bl: WatchError = LoadConfigError::Baseline(bl_err).into();
    assert!(matches!(watch_bl, WatchError::Baseline(_)));
}

#[test]
fn interrupt_guard_catches_real_sigint_and_restores_previous_disposition() {
    const CHILD: &str = "VLIE_TEST_WATCH_SIGINT";
    if std::env::var_os(CHILD).is_some() {
        #[cfg(unix)]
        {
            use std::sync::atomic::{AtomicBool, Ordering};
            static PRIOR_CALLED: AtomicBool = AtomicBool::new(false);
            extern "C" fn prior_sigint(_sig: libc::c_int) {
                PRIOR_CALLED.store(true, Ordering::SeqCst);
            }

            // Install a known prior SIGINT handler before `Guard::install()`.
            // SAFETY: `prior_sigint` only performs an async-signal-safe atomic store.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = prior_sigint as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                assert_eq!(
                    libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut()),
                    0
                );
            }

            let guard = interrupt::Guard::install().expect("install first guard");
            assert!(!guard.is_interrupted());
            // Second simultaneous install must be rejected while lease is held.
            let dup = interrupt::Guard::install()
                .err()
                .expect("single owner lease");
            assert!(dup.to_string().contains("another watch owns"));

            // Raising SIGINT while Guard is active hits Guard's handler, not `prior_sigint`.
            // SAFETY: `Guard` installed an async-signal-safe SIGINT handler.
            assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
            assert!(guard.is_interrupted());
            assert!(
                !PRIOR_CALLED.load(Ordering::SeqCst),
                "prior handler must not run while Guard owns SIGINT"
            );

            drop(guard);

            // Raising SIGINT after dropping Guard MUST invoke `prior_sigint`,
            // proving `Guard::drop` restored the exact previous `sigaction`.
            // SAFETY: `prior_sigint` is async-signal-safe and was restored by `Guard::drop`.
            assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
            assert!(
                PRIOR_CALLED.load(Ordering::SeqCst),
                "Guard::drop must restore the previous SIGINT disposition"
            );
        }

        // After dropping, the lease is released and a fresh guard installs cleanly with reset flag.
        let second = interrupt::Guard::install().expect("reinstall after drop");
        assert!(
            !second.is_interrupted(),
            "fresh install resets interrupted flag"
        );
        drop(second);
        return;
    }

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "watch_lifecycle_contract::interrupt_guard_catches_real_sigint_and_restores_previous_disposition",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("spawn sigint child");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn change_sources_drops_scanner_on_stderr_stream_failure() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct TrackedScanner(Arc<AtomicBool>);
    impl Drop for TrackedScanner {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    let dropped = Arc::new(AtomicBool::new(false));
    let err = change_sources::<(), TrackedScanner>(
        Err("watcher unavailable".to_owned()),
        Ok(TrackedScanner(Arc::clone(&dropped))),
        &mut FailingWriter,
    )
    .err()
    .expect("failing stderr must return WatchError::Stream");
    assert!(matches!(err, WatchError::Stream(_)));
    assert!(
        dropped.load(Ordering::SeqCst),
        "scanner guard must be dropped immediately when change_sources fails on stderr"
    );
}

#[test]
fn watch_session_covers_project_dir_paths_scope_strict_validation_and_deletions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sub_a = dir.path().join("a");
    let sub_b = dir.path().join("b");
    std::fs::create_dir_all(&sub_a).unwrap();
    std::fs::create_dir_all(&sub_b).unwrap();
    let file_a = sub_a.join("A.java");
    let file_b = sub_b.join("B.java");
    std::fs::write(&file_a, "class A { int x = ; }\n").unwrap();
    std::fs::write(&file_b, "class B { int y = 1; }\n").unwrap();

    // 1. `load_for_watch` with explicit baseline override succeeds cleanly.
    let canon_root = vlie_vfs::Vfs::canonical_path(dir.path());
    let baseline = vlie_workspace::Baseline::new(dir.path(), &canon_root);
    let opts = WatchOptions {
        strict: false,
        baseline: Some(&baseline),
        daemon_process: None,
        config_path: None,
        format: OutputFormat::Text,
        color: false,
        output_path: None,
        quiet: true,
        jobs: Some(1),
        scope: WatchScope::Paths(vec![sub_a]),
        synced: false,
        min_severity: None,
        limit: None,
        stale_build_files: &[],
    };
    let loaded = load_for_watch(dir.path(), &opts, &mut |_| {}).expect("load_for_watch");
    let files = loaded.files_indexed.clone();

    // 2. `WatchSession` with `WatchScope::Paths` restricts targets to `a/A.java`.
    let (mut session, senders) = WatchSession::new(loaded, dir.path(), opts.scope);
    assert_eq!(session.project_dir(), dir.path());
    let (initial_files, scope_report) = session.initial_targets(&files, false);
    assert!(scope_report.is_none());
    assert_eq!(initial_files.len(), 1);
    assert!(
        session
            .pipeline()
            .vfs()
            .file_path(initial_files[0])
            .ends_with("A.java")
    );

    // 3. `validate_structure`: interrupted returns Ok(false); non-interrupted returns Ok(true).
    assert!(
        !session
            .validate_structure(&initial_files, &|| true)
            .unwrap()
    );
    assert!(
        session
            .validate_structure(&initial_files, &|| false)
            .unwrap()
    );

    // 4. `check_with` returns `Ok(None)` when interrupted and propagates `DriverError::Cancelled`.
    assert!(
        session
            .check_with(&initial_files, &|| true, |_, _, _| {
                panic!("must not analyze when interrupted")
            })
            .unwrap()
            .is_none()
    );
    let cancelled = session.check_with(&initial_files, &|| false, |_, _, _| {
        Err(vlie_analysis::DriverError::Cancelled)
    });
    assert!(matches!(
        cancelled,
        Err(vlie_analysis::DriverError::Cancelled)
    ));

    // 5. Real `check` populates `findings()` for `A.java`.
    let diags = session
        .check(&initial_files, &|| false)
        .expect("check")
        .expect("not interrupted");
    assert!(diags.iter().any(|d| d.path.ends_with("A.java")));
    assert_eq!(session.findings().count(), 1);

    // 6. Deleting `A.java` and submitting a disk Deleted event removes it from `findings()` and
    //    lists its FileId in `batch.removed`.
    std::fs::remove_file(&file_a).unwrap();
    assert!(
        senders.disk.send(RawFileEvent {
            path: Vfs::canonical_path(&file_a),
            kind: ChangeKind::Deleted,
        }),
        "send delete event"
    );
    let changes = session.drain();
    assert!(
        !changes.is_empty(),
        "drain must surface deleted file change"
    );
    let batch = session.apply(changes);
    assert!(
        !batch.removed.is_empty(),
        "deleted file must appear in batch.removed"
    );
    assert_eq!(
        session.findings().count(),
        0,
        "deleted file findings must be cleared"
    );

    // 7. `WatchScope::Changed` with `synced: true` vs non-git `synced: false` fallback.
    let (loaded2, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load2");
    let files2 = loaded2.files_indexed.clone();
    let (mut changed_session, _) = WatchSession::new(loaded2, dir.path(), WatchScope::Changed);
    let (synced_targets, synced_rep) = changed_session.initial_targets(&files2, true);
    assert_eq!(synced_targets.len(), files2.len());
    assert!(
        synced_rep
            .as_ref()
            .is_some_and(|r| r.to_string().contains("project model was synced"))
    );
    let (_unsynced_targets, unsynced_rep) = changed_session.initial_targets(&files2, false);
    assert!(
        unsynced_rep.is_some(),
        "non-git repo must report whole-workspace fallback"
    );

    // 8. `WatchScope::File` selects only that exact file (and ignores missing FileIds).
    let (loaded3, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load3");
    let files3 = loaded3.files_indexed.clone();
    let (file_session, _) = WatchSession::new(loaded3, dir.path(), WatchScope::File(file_b));
    let scoped = file_session.scope(&[files3[0], FileId::new(99_999)]);
    assert_eq!(scoped.len(), 1);
}
