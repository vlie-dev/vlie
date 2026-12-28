// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The pass that removes what no checkout sharing a store needs.
//!
//! An entry no checkout references stays for a while, since switching
//! branches brings content back, and [`Store::reclaim`] removes it once its
//! content was last taken up or given up longer ago than the limit.
//!
//! The pass finds its candidates in a read transaction, so no writer waits
//! while it scans, and decides each again in the write transaction that
//! removes it, so an entry a checkout took up since then stays.

use std::path::PathBuf;
use std::time::Duration;

use heed::RoTxn;
use heed::types::DecodeIgnore;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::references::{
    META_CHECKOUT, META_REFERENCE, META_TOUCH, checkout_key, millis, now, time, touch_key,
};
use crate::table::Keying;
use crate::{CheckoutId, FileReference, Store, StoreError, Table, Writer};

/// How long an entry no checkout references stays before
/// [`Store::reclaim_if_due`] removes it. A week keeps a branch warm over a
/// few days on another one, and bounds what a week of saved edits leaves.
pub const UNREFERENCED_RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often [`Store::reclaim_if_due`] runs the pass on one store.
const RECLAIM_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a process that started a scheduled pass keeps the others from
/// starting one, after which it counts as dead.
const RECLAIM_LEASE: Duration = Duration::from_secs(60 * 60);

/// The entries one write transaction of a pass removes, so a peer never waits
/// for the whole pass.
const RECLAIM_BATCH: usize = 4096;

/// The bytes of a table's version in front of each of its keys.
const VERSION_LEN: usize = 4;

/// The meta key naming the time of the last complete pass.
const META_RECLAIMED: &[u8] = b"reclaimed";
/// The meta key naming the time a scheduled pass started that hasn't ended.
const META_RECLAIMING: &[u8] = b"reclaiming";

/// Drop from a stored value what only checkouts outside the given ones
/// claimed, and return what is left, or `None` when nothing is.
///
/// A table whose values hold one part per checkout state names such a
/// function with [`Store::retire_claims_with`]. The value of an unchanged
/// claim set must encode to the bytes it was stored as.
pub type RetireClaims = fn(&[u8], &FxHashSet<CheckoutId>) -> Result<Option<Vec<u8>>, StoreError>;

/// Every reference of the store: the contents some checkout holds, and which
/// file holds which.
#[derive(Default)]
struct Live {
    contents: FxHashSet<[u8; 16]>,
    files: FxHashSet<FileReference>,
}

/// The file an entry of a path-keyed table is of, from its key without the
/// version.
fn path_reference(key: &[u8]) -> Option<FileReference> {
    Some(FileReference {
        identity: *key.first_chunk()?,
        content: *key.last_chunk()?,
    })
}

impl Live {
    /// Whether a checkout references the entry of `table` under `key`, a key
    /// without its version, and the content hash the entry is of. `None` for
    /// a table whose entries belong to no file.
    fn holds(&self, table: Table, key: &[u8]) -> Option<(bool, [u8; 16])> {
        match table.keying() {
            Keying::Content => {
                let content = *key.first_chunk()?;
                Some((self.contents.contains(&content), content))
            }
            Keying::Path => {
                let file = path_reference(key)?;
                Some((self.files.contains(&file), file.content))
            }
            Keying::Other => None,
        }
    }
}

/// When a pass started, and how old it lets unreferenced content get.
#[derive(Copy, Clone)]
struct Limit {
    started: u64,
    age: u64,
}

impl Limit {
    fn new(age: Duration) -> Self {
        Self {
            started: now(),
            age: millis(age),
        }
    }

    /// Whether content last touched at `touched` is past the limit. Content
    /// of unknown age isn't.
    fn passed(self, touched: Option<u64>) -> bool {
        touched
            .and_then(|touched| self.started.checked_sub(touched))
            .is_some_and(|age| age >= self.age)
    }
}

/// What is left of a value whose claims are checked against the checkouts
/// that hold its file.
enum Claimed {
    /// Every claim holds, or the table records none.
    All,
    /// The value without the claims that don't.
    Part(Vec<u8>),
    /// No claim holds.
    Nothing,
}

/// What the scan of a pass found, each to be decided again when it goes.
#[derive(Default)]
struct Candidates {
    /// Entries no checkout references, by table and versioned key.
    unreferenced: Vec<(Table, Vec<u8>)>,
    /// Referenced entries that hold a part only checkouts claimed that gave
    /// the content up.
    reduced: Vec<(Table, Vec<u8>)>,
    /// Contents no checkout holds, whose touch time is past the limit.
    stale: Vec<[u8; 16]>,
    /// Contents of unreferenced entries that have no touch time.
    untimed: FxHashSet<[u8; 16]>,
}

impl Store {
    /// Have the reclaim pass drop what no checkout claims any more from the
    /// values of `table` in this process's version of it.
    pub fn retire_claims_with(&self, table: Table, retire: RetireClaims) {
        // Every opening of the store names the same function.
        self.retire[table.index()].get_or_init(|| retire);
    }

    /// Remove every entry that no checkout references and whose content was
    /// last taken up or given up at least `limit` ago, and return how many
    /// went. An entry that stays loses what only checkouts claimed that gave
    /// up its content, by the same limit.
    ///
    /// A checkout whose directory is gone gives up its references first, as
    /// of the time it last loaded. An entry with no recorded time counts from
    /// this pass on. Entries of every table version are covered, because all
    /// builds of one store format key a file alike.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a transaction fails. What earlier batches removed
    /// stays removed.
    pub fn reclaim(&self, limit: Duration) -> Result<usize, StoreError> {
        for checkout in self.read(|txn| self.gone_checkouts(txn))? {
            self.release_if_gone(&checkout)?;
        }
        let limit = Limit::new(limit);
        let found = self.read(|txn| self.candidates(txn, limit))?;
        self.remove(&found, limit)
    }

    /// Run only the read-transaction scans of [`Store::reclaim`], for testing
    /// concurrent truncation of reclaim reads without racing a write transaction.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a read transaction fails.
    #[doc(hidden)]
    pub fn scan_reclaim_for_test(&self, limit: Duration) -> Result<(), StoreError> {
        let _gone = self.read(|txn| self.gone_checkouts(txn))?;
        let limit = Limit::new(limit);
        let _found = self.read(|txn| self.candidates(txn, limit))?;
        Ok(())
    }

    /// Run [`Store::reclaim`] with [`UNREFERENCED_RETENTION`] unless a pass
    /// ran within the last day or a peer runs one now, so a store nobody
    /// compacts stays bounded. Returns how many entries went.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a transaction fails; the next call runs the pass
    /// again.
    pub fn reclaim_if_due(&self) -> Result<usize, StoreError> {
        let removed = self.run_if_due(|| self.reclaim(UNREFERENCED_RETENTION))?;
        Ok(removed.unwrap_or_default())
    }

    /// Run `pass` if a scheduled pass is due and no other caller, in this
    /// process or another, has one running.
    fn run_if_due<R>(
        &self,
        pass: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<Option<R>, StoreError> {
        if !self.read(|txn| self.pass_due(txn, now()))? {
            return Ok(None);
        }
        let claimed = self.write(|writer| {
            let at = now();
            let due = self.pass_due(writer.txn, at)?;
            if due {
                self.meta
                    .put(writer.txn, META_RECLAIMING, &at.to_le_bytes())?;
            }
            Ok(due.then_some(at))
        })?;
        let Some(claim) = claimed else {
            return Ok(None);
        };
        let result = pass();
        if result.is_err() {
            let released = self.write(|writer| {
                let held = self.meta.get(writer.txn, META_RECLAIMING)?.and_then(time);
                if held == Some(claim) {
                    self.meta.delete(writer.txn, META_RECLAIMING)?;
                }
                Ok(())
            });
            if let Err(error) = released {
                // The lease ends by itself.
                tracing::debug!(%error, "a failed reclaim pass stays claimed");
            }
        }
        result.map(Some)
    }

    /// Whether at `at` the last pass is a day old and no other one runs. A
    /// time in the future, left by a clock since set back, counts as none.
    fn pass_due(&self, txn: &RoTxn<'_>, at: u64) -> Result<bool, StoreError> {
        for (key, interval) in [
            (META_RECLAIMED, RECLAIM_INTERVAL),
            (META_RECLAIMING, RECLAIM_LEASE),
        ] {
            let since = self.db_get_u64_le(self.meta, txn, key)?;
            let age = since.and_then(|since| at.checked_sub(since));
            if age.is_some_and(|age| age < millis(interval)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The recorded checkouts whose directory no longer exists. One that
    /// can't be looked at counts as there.
    fn gone_checkouts(&self, txn: &RoTxn<'_>) -> Result<Vec<CheckoutId>, StoreError> {
        let mut gone = Vec::new();
        let mut iter = self.meta.prefix_iter(txn, META_CHECKOUT)?;
        while let Some((key, record)) = self.step_iter(&mut iter)? {
            let id = self.read_mapped(|| key.last_chunk::<16>().copied())?;
            let record = self.copy_mapped(record)?;
            if let Some(id) = id
                && gone_since(&record).is_some()
            {
                gone.push(id);
            }
        }
        Ok(gone)
    }

    /// Drop the record and the references of `checkout` if its directory is
    /// gone. A checkout that came back since the caller looked keeps them: it
    /// records its files under the write lock this transaction holds.
    fn release_if_gone(&self, checkout: &CheckoutId) -> Result<(), StoreError> {
        self.write(|writer| {
            let record = self.meta.get(writer.txn, &checkout_key(checkout))?;
            let Some(seen) = record.and_then(gone_since) else {
                return Ok(());
            };
            let prefix = [META_REFERENCE, checkout].concat();
            let keys: Vec<Vec<u8>> = self
                .meta
                .prefix_iter(writer.txn, &prefix)?
                .map(|entry| entry.map(|(key, _)| key.to_vec()))
                .collect::<Result<_, _>>()?;
            for key in keys {
                writer.give_up(&key, seen)?;
            }
            self.meta.delete(writer.txn, &checkout_key(checkout))?;
            Ok(())
        })
    }

    /// Scan every file-keyed table for what a pass with `limit` may remove.
    fn candidates(&self, txn: &RoTxn<'_>, limit: Limit) -> Result<Candidates, StoreError> {
        let live = self.live(txn)?;
        let checkouts = self.checkouts(txn)?;
        let mut touched = FxHashMap::default();
        let mut touch_iter = self.meta.prefix_iter(txn, META_TOUCH)?;
        while let Some((key, at)) = self.step_iter(&mut touch_iter)? {
            if let (Some(content), Some(at)) =
                self.read_mapped(|| (key.last_chunk::<16>().copied(), time(at)))?
            {
                touched.insert(content, at);
            }
        }
        let mut found = Candidates::default();
        for table in Table::ALL {
            if table.keying() == Keying::Other {
                continue;
            }
            // Only a value that records claims is read, so the pass faults in
            // no other payload page.
            let keys = self.tables[table.index()].remap_data_type::<DecodeIgnore>();
            let mut key_iter = keys.iter(txn)?;
            while let Some((key, ())) = self.step_iter(&mut key_iter)? {
                let key = self.copy_mapped(key)?;
                let Some((held, content)) = key
                    .get(VERSION_LEN..)
                    .and_then(|unversioned| live.holds(table, unversioned))
                else {
                    continue;
                };
                let at = touched.get(&content).copied();
                if held {
                    if limit.passed(at)
                        && !matches!(self.claimed(txn, &checkouts, table, &key)?, Claimed::All)
                    {
                        found.reduced.push((table, key));
                    }
                } else if at.is_none() {
                    found.untimed.insert(content);
                } else if limit.passed(at) {
                    found.unreferenced.push((table, key));
                }
            }
        }
        found.stale = touched
            .into_iter()
            .filter(|(content, at)| !live.contents.contains(content) && limit.passed(Some(*at)))
            .map(|(content, _)| content)
            .collect();
        Ok(found)
    }

    /// What is left of the value of `table` under the versioned `key` without
    /// the claims of checkouts that don't hold its file.
    fn claimed(
        &self,
        txn: &RoTxn<'_>,
        checkouts: &[CheckoutId],
        table: Table,
        key: &[u8],
    ) -> Result<Claimed, StoreError> {
        let Some(retire) = self.retire[table.index()].get() else {
            return Ok(Claimed::All);
        };
        // Another build's values are in a format only that build reads.
        let Some(file) = key
            .strip_prefix(self.versioned(table, &[]).as_slice())
            .and_then(path_reference)
        else {
            return Ok(Claimed::All);
        };
        let Some(payload) = self.db_get_verified(table, txn, key)? else {
            return Ok(Claimed::All);
        };
        let holders = self.holders_among(txn, checkouts, &file)?;
        Ok(match retire(&payload, &holders)? {
            None => Claimed::Nothing,
            Some(left) if left == payload => Claimed::All,
            Some(left) => Claimed::Part(left),
        })
    }

    /// Remove what of `found` is still unreferenced and past `limit`, and
    /// record the pass as complete.
    fn remove(&self, found: &Candidates, limit: Limit) -> Result<usize, StoreError> {
        let mut removed = 0;
        for batch in found.unreferenced.chunks(RECLAIM_BATCH) {
            removed += self.write(|writer| {
                let live = self.live(writer.txn)?;
                let mut removed = 0;
                for (table, key) in batch {
                    let Some((false, content)) = live.holds(*table, &key[VERSION_LEN..]) else {
                        continue;
                    };
                    // Content taken up and given up again starts a new wait.
                    if limit.passed(writer.touched(&content)?) {
                        let db = self.tables[table.index()];
                        removed += usize::from(db.delete(writer.txn, key)?);
                    }
                }
                Ok(removed)
            })?;
        }
        for batch in found.reduced.chunks(RECLAIM_BATCH) {
            removed += self.write(|writer| self.reduce(writer, batch, limit))?;
        }
        self.write(|writer| {
            let live = self.live(writer.txn)?;
            for content in &found.stale {
                if !live.contents.contains(content) && limit.passed(writer.touched(content)?) {
                    self.meta.delete(writer.txn, &touch_key(content))?;
                }
            }
            for content in &found.untimed {
                writer.touch(content, limit.started)?;
            }
            self.meta
                .put(writer.txn, META_RECLAIMED, &limit.started.to_le_bytes())?;
            self.meta.delete(writer.txn, META_RECLAIMING)?;
            Ok(())
        })?;
        Ok(removed)
    }

    /// Write back each entry of `batch` without the claims of checkouts that
    /// gave its content up, and return how many had none left and went.
    fn reduce(
        &self,
        writer: &mut Writer<'_, '_>,
        batch: &[(Table, Vec<u8>)],
        limit: Limit,
    ) -> Result<usize, StoreError> {
        let checkouts = self.checkouts(writer.txn)?;
        let mut removed = 0;
        for (table, key) in batch {
            let Some(content) = key.last_chunk() else {
                continue;
            };
            if !limit.passed(writer.touched(content)?) {
                continue;
            }
            match self.claimed(writer.txn, &checkouts, *table, key)? {
                Claimed::All => {}
                Claimed::Part(left) => writer.put_raw(*table, &key[VERSION_LEN..], &left)?,
                Claimed::Nothing => {
                    let db = self.tables[table.index()];
                    removed += usize::from(db.delete(writer.txn, key)?);
                }
            }
        }
        Ok(removed)
    }

    fn live(&self, txn: &RoTxn<'_>) -> Result<Live, StoreError> {
        let mut live = Live::default();
        let mut iter = self.meta.prefix_iter(txn, META_REFERENCE)?;
        while let Some((key, content)) = self.step_iter(&mut iter)? {
            let (Some(identity), Some(content)) = self.read_mapped(|| {
                (
                    key.last_chunk::<16>().copied(),
                    content.first_chunk::<16>().copied(),
                )
            })?
            else {
                continue;
            };
            live.contents.insert(content);
            live.files.insert(FileReference { identity, content });
        }
        Ok(live)
    }
}

/// When the checkout `record` describes was last seen, if its directory no
/// longer exists.
fn gone_since(record: &[u8]) -> Option<u64> {
    let (seen, root) = record.split_first_chunk()?;
    let root: PathBuf = vlie_common::path_from_bytes(root);
    (!root.try_exists().unwrap_or(true)).then(|| u64::from_le_bytes(*seen))
}

#[cfg(test)]
mod tests;
