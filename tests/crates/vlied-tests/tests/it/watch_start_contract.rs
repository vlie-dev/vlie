// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlied_engine::watch::*;

/// `--jobs` reaches the watch's loaded session and wins over
/// `[analysis].jobs` in `.vlie.toml`.
#[test]
fn the_jobs_flag_sets_the_session_worker_count() {
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}\n").unwrap();
    std::fs::write(tmp.path().join(".vlie.toml"), "[analysis]\njobs = 3\n").unwrap();
    let threads = |jobs| {
        let options = WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: vlie::cli::OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: true,
            jobs,
            scope: vlied_engine::WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        };
        load_for_watch(tmp.path(), &options, &mut |_| {})
            .unwrap()
            .jobs
            .threads()
    };
    assert_eq!(threads(None), 3);
    assert_eq!(threads(Some(1)), 1);
}

/// A watcher that registers no root is no change source, while one that
/// registers any root is.
#[test]
fn a_watcher_over_no_registered_root_fails() {
    let _cache = crate::engine_test_cache();
    let roots = vec![PathBuf::from("/a"), PathBuf::from("/b")];
    let error = watch_roots(&roots, |_| Err("denied")).unwrap_err();
    assert!(error.contains("none of the 2"), "{error}");
    assert!(
        watch_roots(&roots, |root| if root.ends_with("a") {
            Err("denied")
        } else {
            Ok(())
        })
        .is_ok()
    );
    assert!(watch_roots::<String>(&[], |_| unreachable!()).is_ok());
}

/// When the watcher watches no root and the scanner's thread fails too,
/// the watch has no change source and says why for each.
#[test]
fn both_change_sources_failing_is_no_change_source() {
    let _cache = crate::engine_test_cache();
    let roots = vec![PathBuf::from("/a")];
    let watcher: Result<(), String> = watch_roots(&roots, |_| Err("denied"));
    let scanner: std::io::Result<()> = Err(std::io::Error::other("no thread"));
    match change_sources(watcher, scanner, &mut std::io::sink()) {
        Err(WatchError::NoChangeSource { watcher, scanner }) => {
            assert!(watcher.contains("denied"), "{watcher}");
            assert_eq!(scanner.to_string(), "no thread");
        }
        other => panic!("expected NoChangeSource, got {:?}", other.map(|_| ())),
    }
    assert!(matches!(
        change_sources(
            Ok(()),
            Err::<(), _>(std::io::Error::other("no thread")),
            &mut std::io::sink()
        ),
        Ok((Some(()), None))
    ));
    assert!(matches!(
        change_sources(
            Err::<(), _>("denied".to_string()),
            Ok(()),
            &mut std::io::sink()
        ),
        Ok((None, Some(())))
    ));
}
