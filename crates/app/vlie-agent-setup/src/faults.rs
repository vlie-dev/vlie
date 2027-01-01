// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic filesystem failures for downstream integration tests.

use std::cell::RefCell;
use std::io;
use std::path::Path;

/// The operation about to change the filesystem.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// A file snapshot has been checked and the edit is ready to publish.
    BeforePublish,
    /// A locked file snapshot has been checked and is ready to delete.
    BeforeRemove,
    /// The approved preview has been checked under its directory lock.
    AfterPreview,
}

type Fault = Box<dyn FnMut(Point, &Path) -> io::Result<()>>;
thread_local! {
    static HOOK: RefCell<Option<Fault>> = const { RefCell::new(None) };
}

/// Install a scoped failure or competing filesystem writer on this thread.
/// Restores the preceding hook even if `run` unwinds.
pub fn with_fault<T>(
    fault: impl FnMut(Point, &Path) -> io::Result<()> + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Fault>);
    impl Drop for Restore {
        fn drop(&mut self) {
            drop(HOOK.with(|hook| hook.replace(self.0.take())));
        }
    }
    let _restore = Restore(HOOK.with(|hook| hook.replace(Some(Box::new(fault)))));
    run()
}

pub(crate) fn at(point: Point, path: &Path) -> io::Result<()> {
    HOOK.with(|hook| {
        hook.borrow_mut()
            .as_mut()
            .map_or(Ok(()), |fault| fault(point, path))
    })
}
