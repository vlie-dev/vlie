// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests verifying that [`DiskSourceScanner`] and [`HeldSourceScanner`]
//! satisfy the [`SourceScanner`] port contract.

use std::sync::Arc;
use std::time::Instant;

use vlie_lsp_delivery::window::Progress;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_workspace_indexing::{DiskSourceScanner, Scanned, SourceScanner};
use vlie_test_mocks::lsp_indexing::HeldSourceScanner;
use vlie_vfs::Vfs;

fn assert_scanner_contract(
    scanner: &dyn SourceScanner,
    root: &std::path::Path,
    cache: &std::path::Path,
) {
    let reader = Vfs::new().disk_reader();
    let progress = Progress::unreported(Client::closed(Arc::default()));
    let Scanned::Done(scan) = scanner.scan(
        vec![root.to_path_buf()],
        &reader,
        cache,
        None,
        progress,
        Instant::now(),
    ) else {
        panic!("expected Scanned::Done");
    };
    assert_eq!(scan.files, 1);

    let cancelled = Progress::unreported(Client::closed(Arc::default()));
    cancelled.cancel();
    assert!(matches!(
        scanner.scan(
            vec![root.to_path_buf()],
            &reader,
            cache,
            None,
            cancelled,
            Instant::now()
        ),
        Scanned::Cancelled(_)
    ));
}

#[test]
fn source_scanner_contract_holds_for_disk_and_held_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("app");
    let cache = dir.path().canonicalize().unwrap().join("cache");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();

    assert_scanner_contract(&DiskSourceScanner, &root, &cache);

    let held = HeldSourceScanner::new();
    held.release();
    assert_scanner_contract(held.as_ref(), &root, &cache);
    assert_eq!(held.scan_count(), 2);

    // Blocking hold path pauses until released.
    let gated = HeldSourceScanner::new();
    let reader = Vfs::new().disk_reader();
    let progress = Progress::unreported(Client::closed(Arc::default()));
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            gated.scan(
                vec![root.clone()],
                &reader,
                &cache,
                None,
                progress,
                Instant::now(),
            )
        });
        gated.wait_until_held();
        gated.release();
        assert!(matches!(worker.join().unwrap(), Scanned::Done(scan) if scan.files == 1));
    });
}
