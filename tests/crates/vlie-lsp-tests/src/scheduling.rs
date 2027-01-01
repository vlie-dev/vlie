// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared fixtures for queued snapshots and revision changes.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use salsa::Durability;
use vlie_core::{FileId, Language};
use vlie_salsa::{VfsChange, VlieDatabase, apply_vfs_changes};

/// Occupy every analysis worker so a submitted claim stays queued.
pub fn occupied() -> (vlie_runtime::scheduler::Scheduler, mpsc::Sender<()>) {
    use vlie_runtime::scheduler::{Lane, Scheduler};
    let scheduler = Scheduler::new(1, 1).expect("a test scheduler");
    let barrier = Arc::new(std::sync::Barrier::new(scheduler.threads()));
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let first = entered.clone();
    let first_barrier = barrier.clone();
    drop(scheduler.submit(Lane::Interactive, move || {
        let _ = first.send(());
        let _ = wait_release.recv();
        first_barrier.wait();
    }));
    for _ in 1..scheduler.threads() {
        let entered = entered.clone();
        let barrier = barrier.clone();
        drop(scheduler.submit(Lane::Interactive, move || {
            let _ = entered.send(());
            barrier.wait();
        }));
    }
    for _ in 0..scheduler.threads() {
        wait_entered.recv().expect("all analysis workers entered");
    }
    (scheduler, release)
}

/// `db` holding `file` with `text`.
pub fn holding(mut db: VlieDatabase, file: FileId, text: &str) -> VlieDatabase {
    let create = VfsChange::create(
        file,
        text.into(),
        Language::Java,
        "/w/A.java".into(),
        Durability::LOW,
    );
    apply_vfs_changes(&mut db, &[create]);
    db
}

/// Give `file` `text` in `db` on another thread, failing the test when
/// the write waits on a snapshot for 10 seconds.
pub fn write_within(mut db: VlieDatabase, file: FileId, text: &str) -> VlieDatabase {
    let modify = VfsChange::modify(file, text.into(), Durability::LOW);
    let (written, wait_written) = mpsc::channel();
    std::thread::spawn(move || {
        apply_vfs_changes(&mut db, &[modify]);
        let _ = written.send(db);
    });
    wait_written
        .recv_timeout(Duration::from_secs(10))
        .expect("the write waited on a snapshot")
}
