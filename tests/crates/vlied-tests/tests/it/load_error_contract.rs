// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::cli::OutputFormat;

use vlied_check::load::*;
use vlied_check::{CheckError, Measure, Session, WatchScope};
use vlied_watch::{WatchError, WatchOptions, run_check_watch};
use vlied_engine::{run_check_scoped};

fn project_missing_an_archive() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Bad.java"), "class Bad {").unwrap();
    let missing = tmp.path().join("libs/missing-1.0.jar");
    let model = serde_json::json!({
        "version": 2,
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": src.to_string_lossy(),
                "kind": "source",
                "language": "java",
                "generated": false
            }],
            "dependencies": [{
                "id": "g:missing:1.0",
                "group": "g",
                "artifact": "missing",
                "version": "1.0",
                "path": missing.to_string_lossy(),
                "scope": "compile"
            }]
        }]
    });
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(tmp.path().join(".vlie/project.json"), model.to_string()).unwrap();
    (tmp, missing)
}

/// `check --watch` names the dependency archive its classpath left off on
/// stderr, and stops with the write error once its diagnostics can't be
/// delivered, rather than watch on and deliver nothing.

#[test]
fn missing_archive_warnings_survive_config_errors_and_session_open() {
    let _cache = crate::engine_test_cache();
    let _serial = vlied_watch::watch::TEST_INTERRUPT_LOCK.lock();
    let (tmp, missing) = project_missing_an_archive();
    let expected = format!("JAR not found: {}", missing.display());

    let mut session_warnings = Vec::new();
    let session = Session::open(tmp.path(), None, Some(1), |w| {
        session_warnings.push(w.to_owned());
    })
    .unwrap();
    assert_eq!(session_warnings, [expected.as_str()]);
    assert_eq!(session.warnings(), [expected.as_str()]);

    // Write a malformed `.vlie.toml` after confirming clean `Session::open`.
    std::fs::write(tmp.path().join(".vlie.toml"), "invalid toml [[[").unwrap();

    let mut check_warnings = Vec::new();
    let check_res = run_check_scoped(
        tmp.path(),
        None,
        Some(1),
        None,
        None,
        Measure::default(),
        |w| check_warnings.push(w.to_owned()),
    );
    assert!(matches!(
        check_res,
        Err(CheckError::Config(
            vlie_sync_dispatch::ConfigError::Toml { .. }
        ))
    ));
    assert_eq!(check_warnings, [expected.as_str()]);

    let mut reopen_warnings = Vec::new();
    let reopen_res = Session::open(tmp.path(), None, Some(1), |w| {
        reopen_warnings.push(w.to_owned());
    });
    assert!(matches!(
        reopen_res,
        Err(vlie_sync_dispatch::ConfigError::Toml { .. })
    ));
    assert_eq!(reopen_warnings, [expected.as_str()]);

    let mut watch_stdout = Vec::new();
    let mut watch_stderr = Vec::new();
    let watch_res = run_check_watch(
        tmp.path(),
        &WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: false,
            jobs: None,
            scope: WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        },
        &mut watch_stdout,
        &mut watch_stderr,
    );
    assert!(matches!(
        watch_res,
        Err(WatchError::Config(
            vlie_sync_dispatch::ConfigError::Toml { .. }
        ))
    ));
    let watch_stderr = String::from_utf8(watch_stderr).unwrap();
    assert!(
        watch_stderr.contains(&format!("warning: {expected}")),
        "{watch_stderr}"
    );
}

#[test]
fn pending_persist_join_swallows_background_panic() {
    let _cache = crate::engine_test_cache();
    let mut pending = PendingPersist::default();
    pending.set(Some(std::thread::spawn(|| {
        panic!("simulated background persist failure");
    })));
    pending.join();
    assert!(!pending.is_pending());
}
