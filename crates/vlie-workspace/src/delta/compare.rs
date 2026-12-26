// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether each candidate path differs between the two sides.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use gix_index::hash::{Kind, ObjectId, hasher};
use vlie_vfs::read_bytes;

use super::UnchangedFileStats;
use super::index::Probe;
use super::{Side, threads};

/// How many paths a thread takes at once, so a thread the machine runs late
/// does not hold up a fixed share of the work.
const BATCH: usize = 128;

#[derive(Copy, Clone)]
pub(super) enum Change {
    Added,
    Modified,
    Deleted,
}

pub(super) enum Outcome {
    Changed(Change),
    Unchanged(UnchangedFileStats),
}

/// What settles whether two files of equal size hold the same bytes.
#[derive(Copy, Clone)]
pub(super) enum Evidence {
    /// The mtimes, and the content when they differ.
    Times,
    /// The content alone: the indexes' blob ids are not comparable because the
    /// worktrees convert files differently.
    Content,
    /// The indexes' blob ids. With `rewrites`, a file's bytes cannot be
    /// checked against a blob id.
    Blobs { rewrites: bool },
}

pub(super) struct Comparer<'a> {
    pub(super) old: &'a Side,
    pub(super) new: &'a Side,
    pub(super) evidence: Evidence,
    /// The files whose content was read.
    pub(super) reads: AtomicUsize,
}

pub(super) struct ComparedBatch<'p> {
    pub(super) changes: Vec<(&'p PathBuf, Change)>,
    pub(super) unchanged: Vec<(&'p PathBuf, UnchangedFileStats)>,
}

impl Comparer<'_> {
    /// The candidates that differ, and optionally the stats of unchanged ones,
    /// compared in parallel.
    pub(super) fn compare_all<'p>(
        &self,
        candidates: &'p [PathBuf],
        collect_unchanged: bool,
    ) -> io::Result<ComparedBatch<'p>> {
        let next = AtomicUsize::new(0);
        let work = || {
            let mut changes = Vec::new();
            let mut unchanged = Vec::new();
            loop {
                let start = next.fetch_add(BATCH, Ordering::Relaxed);
                let Some(rest) = candidates.get(start..).filter(|rest| !rest.is_empty()) else {
                    return Ok::<_, io::Error>((changes, unchanged));
                };
                for path in &rest[..rest.len().min(BATCH)] {
                    match self.compare(path)? {
                        Some(Outcome::Changed(change)) => changes.push((path, change)),
                        Some(Outcome::Unchanged(stats)) if collect_unchanged => {
                            unchanged.push((path, stats));
                        }
                        Some(Outcome::Unchanged(_)) | None => {}
                    }
                }
            }
        };
        thread::scope(|scope| {
            let helpers = threads().min(candidates.len().div_ceil(BATCH));
            let workers: Vec<_> = (1..helpers).map(|_| scope.spawn(work)).collect();
            let (mut changes, mut unchanged) = work()?;
            for worker in workers {
                let (w_changes, w_unchanged) = worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                changes.extend(w_changes);
                unchanged.extend(w_unchanged);
            }
            Ok(ComparedBatch { changes, unchanged })
        })
    }

    fn compare(&self, path: &Path) -> io::Result<Option<Outcome>> {
        Ok(match (self.old.probe(path)?, self.new.probe(path)?) {
            (None, None) => None,
            (None, Some(_)) => Some(Outcome::Changed(Change::Added)),
            (Some(_), None) => Some(Outcome::Changed(Change::Deleted)),
            (Some(before), Some(after)) => {
                if self.same(path, &before, &after) {
                    Some(Outcome::Unchanged(UnchangedFileStats {
                        base_mtime: before.mtime,
                        target_mtime: after.mtime,
                        len: after.len,
                        target_symlink: after.is_symlink,
                    }))
                } else {
                    Some(Outcome::Changed(Change::Modified))
                }
            }
        })
    }

    fn same(&self, path: &Path, before: &Probe, after: &Probe) -> bool {
        if before.len != after.len {
            return false;
        }
        match (self.evidence, before.blob, after.blob) {
            (Evidence::Times, ..) if before.mtime.is_some() && before.mtime == after.mtime => true,
            (Evidence::Blobs { .. }, Some(before), Some(after)) => before == after,
            (Evidence::Blobs { rewrites: false }, Some(blob), None) => {
                self.holds_blob(self.new, self.old, path, blob)
            }
            (Evidence::Blobs { rewrites: false }, None, Some(blob)) => {
                self.holds_blob(self.old, self.new, path, blob)
            }
            _ => self.same_content(path),
        }
    }

    /// Whether the stale file of `stale` holds what the file of `trusted`,
    /// whose index vouches for `blob`, holds. The two have one size, so a
    /// checkout that converted line endings would have shown in it, and only
    /// the stale file is read. The other is read when the stale one matches
    /// the blob only after such a conversion.
    fn holds_blob(&self, stale: &Side, trusted: &Side, path: &Path, blob: ObjectId) -> bool {
        let Some(bytes) = self.read(&stale.root.join(path)) else {
            return false;
        };
        if blob_id(&bytes) == Some(blob) {
            return true;
        }
        let converted = bytes.windows(2).any(|pair| pair == b"\r\n")
            && blob_id(&with_unix_endings(&bytes)) == Some(blob);
        converted && self.read(&trusted.root.join(path)).as_ref() == Some(&bytes)
    }

    /// Whether the two files hold the same bytes. A file that cannot be read
    /// is not known to be the same, so the caller reads it again.
    fn same_content(&self, path: &Path) -> bool {
        let before = self.read(&self.old.root.join(path));
        before.is_some() && before == self.read(&self.new.root.join(path))
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        read_bytes(path).ok()
    }
}

/// The id Git gives a blob holding `bytes`.
fn blob_id(bytes: &[u8]) -> Option<ObjectId> {
    let mut hasher = hasher(Kind::Sha1);
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    hasher.try_finalize().ok()
}

fn with_unix_endings(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (at, &byte) in bytes.iter().enumerate() {
        if byte != b'\r' || bytes.get(at + 1) != Some(&b'\n') {
            out.push(byte);
        }
    }
    out
}
