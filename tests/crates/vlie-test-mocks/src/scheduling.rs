// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A busy analysis pool, and databases whose revision a test changes.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use vlie_core::{FileId, Language};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::{Durability, VfsChange, VlieDatabase, apply_vfs_changes};

/// How long a write or held work lasts at most, so a broken test fails
/// instead of hanging.
const PATIENCE: Duration = Duration::from_secs(30);

/// A scheduler whose every worker is occupied, so submitted work stays
/// queued until the test sends to or drops the sender.
///
/// # Panics
/// If the worker pool doesn't start.
pub fn occupied() -> (Scheduler, mpsc::Sender<()>) {
    let scheduler = Scheduler::new(1, 1).expect("a test scheduler");
    let release = occupy(&scheduler);
    (scheduler, release)
}

/// Occupy every idle worker of `scheduler` until the test sends to or drops
/// the sender.
///
/// # Panics
/// If a worker ends before it is occupied.
pub fn occupy(scheduler: &Scheduler) -> mpsc::Sender<()> {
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
    release
}

/// `db` holding the Java file `file` with `text`.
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

/// The text of `file` in `db`, or an empty one for a file it doesn't hold.
pub fn text_of(db: &VlieDatabase, file: FileId) -> String {
    db.lookup_file(file)
        .map(|source| source.content(db).to_string())
        .unwrap_or_default()
}

/// Give `file` `text` in `db` on another thread.
///
/// # Panics
/// If the write still waits on a snapshot after [`PATIENCE`].
pub fn write_within(mut db: VlieDatabase, file: FileId, text: &str) -> VlieDatabase {
    let modify = VfsChange::modify(file, text.into(), Durability::LOW);
    let (written, wait_written) = mpsc::channel();
    std::thread::spawn(move || {
        apply_vfs_changes(&mut db, &[modify]);
        let _ = written.send(db);
    });
    wait_written
        .recv_timeout(PATIENCE)
        .expect("the write waited on a snapshot")
}

/// Hold `db` until a write cancels its revision, telling `started` first.
/// Salsa's cancellation then unwinds from here. Work still holding `db`
/// after [`PATIENCE`] returns.
pub fn hold_until_cancelled(db: &dyn vlie_salsa::Db, started: &mpsc::Sender<()>) {
    let _ = started.send(());
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(Duration::from_millis(1));
    }
}
