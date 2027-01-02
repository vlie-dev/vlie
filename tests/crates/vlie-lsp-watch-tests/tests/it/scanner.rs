// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background scanner and the trust monitor of a watch generation,
//! isolated behind [`MockWatchRuntime`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use vlie_lsp_watch::ConfigWatch;
use vlie_lsp_watch::session_watch::{DEFAULT_SCANNER_INTERVAL, Watch, snapshot_requested};
use vlie_test_mocks::lsp_watch::MockWatchRuntime;
use vlie_vfs::{ChangeKind, FileLanguage, ScanTrigger, Vfs};

use crate::support::{Editor, Event, mock_watch, paths};

/// How often the trust list is read (SPC-0266).
const SECOND: Duration = Duration::from_secs(1);

/// Virtual workspace root for scanner and trust unit tests.
fn virtual_root() -> PathBuf {
    PathBuf::from("/virtual/watch/app")
}

/// A watch backed by [`MockWatchRuntime`] whose scanner walks on every pass.
fn triggered() -> (Watch, Arc<MockWatchRuntime>) {
    let (mut watch, runtime) = mock_watch();
    watch.set_trigger(ScanTrigger::new());
    watch.set_walk_every_n_cycles(1);
    (watch, runtime)
}

/// Run one deterministic scanner pass over what `vfs` holds.
async fn pass(editor: &mut Editor, watch: &Watch, runtime: &MockWatchRuntime, vfs: &Vfs) -> usize {
    let scan = runtime
        .request_scanner_snapshot()
        .expect("scanner must be running");
    let requested = editor.snapshot().await;
    snapshot_requested(watch, vfs, requested);
    scan.finish()
}

/// REQ-1095: the scanner asks for what the VFS holds under the generation it
/// was started in, and reports what the workspace lacks beside it.
#[tokio::test]
async fn the_scanner_reports_sources_the_workspace_does_not_hold() {
    let root = virtual_root();
    let roots = vec![root.clone()];
    let known = root.join("Known.java");
    let missed = root.join("Missed.kt");
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(&known, FileLanguage::Java);
    vfs.set_overlay(file, "class Known {}");

    let mut editor = Editor::new();
    let (mut watch, runtime) = triggered();
    runtime.add_virtual_source(&known);
    runtime.add_virtual_source(&missed);
    watch.invalidate();
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    watch.start_scanner(&roots, &editor.client, &vfs);

    let scan = runtime.request_scanner_snapshot().unwrap();
    let requested = editor.snapshot().await;
    assert_eq!(requested.generation, watch.generation());
    snapshot_requested(&watch, &vfs, requested);
    assert_eq!(scan.finish(), 1);

    let seen = editor.reported(&missed).await;
    assert_eq!(paths(&seen), [missed.as_path()].into());
    assert_eq!(seen[0].kind, ChangeKind::Created);
}

/// The scanner feeds the sink of a started generation, over the folders
/// there are, so without either it doesn't run.
#[tokio::test]
async fn the_scanner_needs_coverage_and_a_folder() {
    let roots = vec![virtual_root()];
    let editor = Editor::new();
    let (mut watch, runtime) = triggered();
    let vfs = Vfs::new();
    watch.start_scanner(&roots, &editor.client, &vfs);
    assert!(!runtime.is_scanner_active(), "no generation was started");
    watch.start_coverage(1, &editor.client, &[], ConfigWatch::default());
    watch.start_scanner(&[], &editor.client, &vfs);
    assert!(!runtime.is_scanner_active(), "there is no folder");
}

/// The passes between two walks look at known files only, so a file no one
/// reported waits for the pass that walks.
#[tokio::test]
async fn the_scanner_walks_on_the_configured_pass() {
    let root = virtual_root();
    let roots = vec![root.clone()];
    let early = root.join("Early.java");
    let mut editor = Editor::new();
    let (mut watch, runtime) = triggered();
    watch.set_walk_every_n_cycles(2);
    runtime.add_virtual_source(&early);
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    let vfs = Vfs::new();
    watch.start_scanner(&roots, &editor.client, &vfs);
    assert_eq!(runtime.scanner_settings().unwrap().walk_every_n_cycles, 2);

    // First pass: does not walk, emits nothing.
    assert_eq!(pass(&mut editor, &watch, &runtime, &vfs).await, 0);
    // Second pass: walks and discovers `early`.
    assert_eq!(pass(&mut editor, &watch, &runtime, &vfs).await, 1);
    editor.reported(&early).await;
}

/// Zero passes between walks would divide by nothing, so each pass walks.
#[tokio::test]
async fn a_walk_cadence_of_zero_walks_on_every_pass() {
    let root = virtual_root();
    let roots = vec![root.clone()];
    let source = root.join("A.java");
    let mut editor = Editor::new();
    let (mut watch, runtime) = triggered();
    watch.set_walk_every_n_cycles(0);
    runtime.add_virtual_source(&source);
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    let vfs = Vfs::new();
    watch.start_scanner(&roots, &editor.client, &vfs);
    assert_eq!(runtime.scanner_settings().unwrap().walk_every_n_cycles, 1);
    assert_eq!(pass(&mut editor, &watch, &runtime, &vfs).await, 1);
    editor.reported(&source).await;
}

/// Without a trigger the scanner is configured with the default periodic
/// interval and runs snapshot passes deterministically through [`WatchRuntime`].
#[tokio::test]
async fn the_scanner_passes_on_its_interval() {
    let root = virtual_root();
    let roots = vec![root];
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    let vfs = Vfs::new();
    watch.start_scanner(&roots, &editor.client, &vfs);
    let settings = runtime.scanner_settings().expect("scanner started");
    assert_eq!(settings.interval, DEFAULT_SCANNER_INTERVAL);
    assert!(!settings.has_trigger);
    for _ in 0..2 {
        pass(&mut editor, &watch, &runtime, &vfs).await;
    }
}

/// Scanner start failures are logged via `window/logMessage`.
#[tokio::test]
async fn scanner_start_failure_is_logged() {
    let roots = vec![virtual_root()];
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    runtime.set_scanner_error(Some("scanner boom".to_owned()));
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    let vfs = Vfs::new();
    watch.start_scanner(&roots, &editor.client, &vfs);
    let (severity, text) = editor.logged().await;
    assert_eq!(severity, 1, "{text}");
    assert!(text.contains("scanner boom"), "{text}");
}

/// REQ-9862: a reload ends the scanner, and what it asked before gets no
/// answer. The next generation starts one of its own.
#[tokio::test]
async fn a_reload_ends_the_scanner_of_its_generation() {
    let root = virtual_root();
    let roots = vec![root.clone()];
    let source = root.join("A.java");
    let mut editor = Editor::new();
    let (mut watch, runtime) = triggered();
    runtime.add_virtual_source(&source);
    let vfs = Vfs::new();
    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    watch.start_scanner(&roots, &editor.client, &vfs);

    let stale_pass = runtime.request_scanner_snapshot().unwrap();
    let asked = editor.snapshot().await;
    watch.invalidate();
    assert!(!runtime.is_scanner_active());
    snapshot_requested(&watch, &vfs, asked);
    assert_eq!(stale_pass.finish(), 0, "stale scanner gets no snapshot");

    watch.start_coverage(1, &editor.client, &roots, ConfigWatch::default());
    watch.start_scanner(&roots, &editor.client, &vfs);
    assert_eq!(pass(&mut editor, &watch, &runtime, &vfs).await, 1);
    loop {
        if let Event::Disk(changed) = editor.event().await {
            assert_eq!(changed.generation, watch.generation());
            if changed.events.iter().any(|event| event.path == source) {
                break;
            }
        }
    }
}

async fn trust_change(editor: &mut Editor) -> u64 {
    match editor.event().await {
        Event::Trust(check) => check.generation,
        _ => panic!("nothing but the trust monitor runs"),
    }
}

/// The main loop is woken when the trust decision differs from what is
/// installed, by a grant and by a revocation, and not before.
#[tokio::test(start_paused = true)]
async fn a_changed_trust_decision_wakes_the_main_loop() {
    let root = virtual_root();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    watch.invalidate();
    assert!(!watch.extension_trust());
    watch.start_trust_checks(root.clone(), None, &editor.client);
    tokio::time::sleep(3 * SECOND).await;
    assert!(editor.waiting().is_none(), "the decisions agree");

    runtime.set_trusted(&root, true);
    assert_eq!(trust_change(&mut editor).await, watch.generation());
    watch.set_extension_trust(true);
    assert!(watch.extension_trust());
    // A check that had read the earlier decision can still be on its way.
    tokio::time::sleep(SECOND).await;
    while editor.waiting().is_some() {}
    tokio::time::sleep(3 * SECOND).await;
    assert!(editor.waiting().is_none(), "the grant is installed");

    runtime.set_trusted(&root, false);
    trust_change(&mut editor).await;
}

/// The monitor ends with its generation and with its watch. Nothing it would
/// have seen after that is asked of the main loop.
#[tokio::test(start_paused = true)]
async fn the_trust_monitor_ends_with_its_generation() {
    let root = virtual_root();
    let mut editor = Editor::new();
    for drops in [false, true] {
        let (mut watch, runtime) = mock_watch();
        watch.start_trust_checks(root.clone(), None, &editor.client);
        tokio::time::sleep(2 * SECOND).await;
        if drops {
            drop(watch);
        } else {
            watch.invalidate();
        }
        runtime.set_trusted(&root, true);
        tokio::time::sleep(3 * SECOND).await;
        assert!(editor.waiting().is_none(), "dropped: {drops}");
    }
}

/// One folder decides the trust of a workspace, so the monitor of the folder
/// that was first before ends when the next one starts.
#[tokio::test(start_paused = true)]
async fn a_second_trust_monitor_replaces_the_first() {
    let root = virtual_root();
    let untrusted = PathBuf::from("/virtual/watch/other");
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    runtime.set_trusted(&root, true);
    watch.start_trust_checks(root.clone(), None, &editor.client);
    watch.start_trust_checks(untrusted, None, &editor.client);
    tokio::time::sleep(3 * SECOND).await;
    assert!(editor.waiting().is_none());
    watch.start_trust_checks(root, None, &editor.client);
    trust_change(&mut editor).await;
}
