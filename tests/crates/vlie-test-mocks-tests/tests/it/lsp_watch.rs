// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests verifying that [`SystemWatchRuntime`] and [`MockWatchRuntime`]
//! satisfy the [`WatchRuntime`] port contract.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use vlie_lsp_watch::session_watch::{
    DEFAULT_SCANNER_INTERVAL, NativeFilter, ScannerSettings, SystemWatchRuntime, WatchRuntime,
};
use vlie_sync_dispatch::{revoke_workspace_in, trust_workspace_in};
use vlie_test_mocks::lsp_watch::MockWatchRuntime;
use vlie_vfs::{ChangeKind, Debouncer, RawFileEvent, ScanTrigger, Vfs, disk_channel};

fn assert_batcher_contract(runtime: &dyn WatchRuntime) {
    let (tx, rx) = disk_channel(8);
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let short = Duration::from_millis(1);
    runtime
        .start_batcher(
            rx,
            Debouncer::new(short, 0, short, short),
            Box::new(move |events| out_tx.send(events).is_ok()),
        )
        .expect("batcher starts");
    let path = Path::new("/virtual/watch/A.java").to_path_buf();
    assert!(tx.send(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Created,
    }));
    let batch = out_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("batcher delivers event");
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].path, path);
    drop(tx);
}

#[test]
fn watch_runtime_contract_holds_for_system_and_mock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let trust_dir = tempfile::tempdir().unwrap();

    // Production adapter: batcher + native watcher + scanner + trust store.
    assert_batcher_contract(&SystemWatchRuntime);
    assert!(!SystemWatchRuntime.is_workspace_trusted(&root, Some(trust_dir.path())));
    trust_workspace_in(&root, Some(trust_dir.path())).unwrap();
    assert!(SystemWatchRuntime.is_workspace_trusted(&root, Some(trust_dir.path())));
    assert!(revoke_workspace_in(&root, Some(trust_dir.path())).unwrap());
    assert!(!SystemWatchRuntime.is_workspace_trusted(&root, Some(trust_dir.path())));

    let (tx, _rx) = disk_channel(8);
    let keep: NativeFilter = Arc::new(|_, _| true);
    let mut native = SystemWatchRuntime
        .start_native_watcher(tx.clone(), keep)
        .expect("native watcher starts");
    native.watch_tree(&root).expect("watch tree succeeds");
    drop(native);

    let vfs = Vfs::new();
    let trigger = ScanTrigger::new();
    let scanner = SystemWatchRuntime
        .start_scanner(
            &vfs,
            tx,
            ScannerSettings {
                roots: vec![root],
                interval: DEFAULT_SCANNER_INTERVAL,
                walk_every_n_cycles: 1,
                trigger: Some(trigger),
            },
            Arc::new(|_| true),
        )
        .expect("scanner starts");
    drop(scanner);

    // Mock substitute: same contract without filesystem or OS watchers.
    let mock = MockWatchRuntime::new();
    assert_batcher_contract(&mock);
    let virtual_root = Path::new("/virtual/watch/app");
    assert!(!mock.is_workspace_trusted(virtual_root, None));
    mock.set_trusted(virtual_root, true);
    assert!(mock.is_workspace_trusted(virtual_root, None));
    mock.set_trusted(virtual_root, false);
    assert!(!mock.is_workspace_trusted(virtual_root, None));

    let (tx, rx) = disk_channel(8);
    let keep: NativeFilter = Arc::new(|path, kind| {
        kind == ChangeKind::Deleted || path.extension().is_some_and(|ext| ext == "java")
    });
    let mut native = mock
        .start_native_watcher(tx, keep)
        .expect("mock native starts");
    native.watch_tree(virtual_root).expect("mock watch tree");
    assert!(mock.is_native_active());
    assert!(!mock.emit_native(&virtual_root.join("notes.txt"), ChangeKind::Modified));
    assert!(mock.emit_native(&virtual_root.join("com.example"), ChangeKind::Deleted));
    let event = rx.try_recv_event().expect("deleted event forwarded");
    assert_eq!(event.kind, ChangeKind::Deleted);
    drop(native);
    assert!(!mock.is_native_active());
    assert!(!mock.emit_native(&virtual_root.join("A.java"), ChangeKind::Created));
}
