// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;
use vlied_check::load::{
    BaselineLoad, PREFETCH_ARCHIVE_WEIGHT, PrefetchPolicy, analyze_beside_prefetch,
    load_effective_baseline, load_until,
};
use vlie_salsa::{CallCancellation};
use vlied_check::{CheckError};

#[test]
fn prefetch_is_joined_only_when_source_dominates_the_classpath() {
    use PrefetchPolicy::{Background, Join};
    let mib = 1024 * 1024;
    // A small source tree over a fat classpath (hikaricp's shape).
    assert_eq!(PrefetchPolicy::decide(false, mib, 200 * mib), Background);
    // Source that plainly dominates the classpath (spring's shape).
    assert_eq!(PrefetchPolicy::decide(false, 80 * mib, 300 * mib), Join);
    // The weight is the boundary: one byte under it waits for nothing.
    let archive = 800;
    assert_eq!(
        PrefetchPolicy::decide(false, archive / PREFETCH_ARCHIVE_WEIGHT, archive),
        Join
    );
    assert_eq!(
        PrefetchPolicy::decide(false, archive / PREFETCH_ARCHIVE_WEIGHT - 1, archive),
        Background
    );
    // An empty classpath leaves nothing to wait for, so nothing is joined.
    assert_eq!(PrefetchPolicy::decide(false, 0, 0), Background);
    assert_eq!(PrefetchPolicy::decide(false, mib, 0), Background);
    // A single file never joins, however small the classpath.
    assert_eq!(PrefetchPolicy::decide(true, 80 * mib, 0), Background);
    assert_eq!(PrefetchPolicy::decide(true, u64::MAX, 1), Background);
}

/// REQ-8884: an unjoined prefetch runs beside analysis, so it must not be
/// cancelled before analysis returns; a joined one finishes first.
#[test]
fn the_prefetch_is_joined_first_or_runs_beside_analysis() {
    use std::sync::mpsc;
    use std::time::Duration;

    for policy in [PrefetchPolicy::Join, PrefetchPolicy::Background] {
        let (warmed, finished) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let gate = parking_lot::Mutex::new(gate);
        let mut prefetch = vlie_library_index::Prefetch::with_warm(move |_| {
            // Held until the gate closes, which lets everything through.
            let _ = gate.lock().recv();
            let _ = warmed.send(());
        });
        let archives = ["a.jar", "b.jar", "c.jar"]
            .map(|name| vlie_salsa::JarEntry::new(PathBuf::from(name), [0; 16]));
        // One worker: the other two archives wait in the queue, which a
        // cancel would empty.
        prefetch.replace(archives.to_vec(), 1);

        // A join needs the gate open before it can return.
        let release = (policy == PrefetchPolicy::Background).then_some(release);
        let ((), waited) = analyze_beside_prefetch(Some(prefetch), policy, || {
            let already = if release.is_none() { 3 } else { 0 };
            assert_eq!(finished.try_iter().count(), already, "{policy:?}");
            drop(release);
            for archive in already..3 {
                finished
                    .recv_timeout(Duration::from_secs(30))
                    .unwrap_or_else(|e| panic!("{policy:?}: archive {archive} not warmed: {e}"));
            }
        });
        assert_eq!(waited.is_some(), policy == PrefetchPolicy::Join);
    }
}

/// REQ-9907: completed class-file findings (`ClassFileBigMajorVersion`) and
/// compilation diagnostics in `run_check_scoped`, `Session::diagnostics`,
/// Starlark `workspace.diagnostics`, and staged overlay checks are scoped
/// to working-set modules, without `--file` widening the module set.

#[test]
fn load_effective_baseline_handles_ignore_override_and_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config_path = dir.path().join(".vlie.toml");
    std::fs::write(&config_path, "[lint]\nbaseline = \"missing.jsonl\"\n").expect("write toml");
    let config = vlie_sync_dispatch::load(&config_path).expect("load config");

    assert!(
        load_effective_baseline(
            dir.path(),
            Some(&config_path),
            &config,
            BaselineLoad::Ignore
        )
        .expect("ignore")
        .is_none()
    );

    let empty = Arc::new(vlie_workspace::Baseline::new(dir.path(), dir.path()));
    let overridden = load_effective_baseline(
        dir.path(),
        Some(&config_path),
        &config,
        BaselineLoad::Override(Arc::clone(&empty)),
    )
    .expect("override");
    assert!(overridden.is_some());

    let err = load_effective_baseline(
        dir.path(),
        Some(&config_path),
        &config,
        BaselineLoad::Configured,
    )
    .expect_err("missing configured baseline must error");
    assert!(
        err.to_string().contains("missing.jsonl"),
        "expected missing baseline path in error: {err}"
    );
}

#[test]
fn load_until_returns_cancelled_when_already_cancelled() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A {}\n").expect("write java");
    let call = Arc::new(CallCancellation::default());
    call.cancel();
    let result = load_until(&call, dir.path(), None, &mut |_| {});
    assert!(
        matches!(
            result,
            Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
        ),
        "expected Cancelled error"
    );
}
