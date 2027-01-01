// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The pass that removes what no checkout sharing a store needs.
//!
//! An entry no checkout references stays for a while, since switching
//! branches brings content back, and [`Store::reclaim`] removes it once its
//! content was last taken up or given up longer ago than the limit.
//!
//! Reclaim walks gone checkouts, file-keyed tables, stale `touch:` records,
//! and untimed entries in bounded cursor steps rather than collecting every
//! candidate or live reference up front. Ownership checks use the `cref:`
//! reverse reference index in O(log N) time and O(1) memory, and every write
//! transaction rechecks ownership and touch timestamps before deleting or
//! rewriting any key, so an entry taken up since the read pass stays and a
//! failed step leaves the store consistent.

use std::path::PathBuf;
use std::time::Duration;

use heed::RoTxn;
use rustc_hash::FxHashSet;

use crate::references::{
    META_CHECKOUT, META_REFERENCE, META_TOUCH, checkout_key, millis, now, path_reference, time,
    touch_key,
};
use crate::table::Keying;
use crate::{CheckoutId, Store, StoreError, Table, Writer};

/// How long an entry no checkout references stays before
/// [`Store::reclaim_if_due`] removes it. A week keeps a branch warm over a
/// few days on another one, and bounds what a week of saved edits leaves.
pub const UNREFERENCED_RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often [`Store::reclaim_if_due`] runs the pass on one store.
const RECLAIM_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a process that started a scheduled pass keeps the others from
/// starting one, after which it counts as dead.
pub const RECLAIM_LEASE: Duration = Duration::from_secs(60 * 60);

/// Maximum candidates processed in one reclaim step (both in memory and in
/// each write transaction), so a peer never waits for the whole pass.
pub const RECLAIM_BATCH: usize = 4096;

/// Maximum keys inspected in one read step as a multiple of the step size,
/// bounding read-transaction duration even across mostly live tables.
pub const SCAN_LIMIT_MULTIPLIER: usize = 16;

/// The bytes of a table's version in front of each of its keys.
const VERSION_LEN: usize = 4;

/// Exact length of a `checkout:<id:16>` meta key.
const CHECKOUT_KEY_LEN: usize = META_CHECKOUT.len() + 16;

/// The meta key naming the time of the last complete pass.
pub const META_RECLAIMED: &[u8] = b"reclaimed";
/// The meta key naming the time a scheduled pass started that hasn't ended.
pub const META_RECLAIMING: &[u8] = b"reclaiming";

/// Drop from a stored value what only checkouts outside the given ones
/// claimed, and return what is left, or `None` when nothing is.
///
/// A table whose values hold one part per checkout state names such a
/// function with [`Store::retire_claims_with`]. The value of an unchanged
/// claim set must encode to the bytes it was stored as.
pub type RetireClaims = fn(&[u8], &FxHashSet<CheckoutId>) -> Result<Option<Vec<u8>>, StoreError>;

/// When a pass started, and how old it lets unreferenced content get.
#[derive(Copy, Clone)]
pub struct Limit {
    pub started: u64,
    pub age: u64,
}

impl Limit {
    pub fn new(age: Duration) -> Self {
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

/// Bounded result of one gone-checkout read step.
pub struct GoneCheckoutStep {
    pub gone: Vec<CheckoutId>,
    pub next_cursor: Option<Vec<u8>>,
    pub exhausted: bool,
    #[cfg(feature = "test-utils")]
    pub scanned: usize,
}

/// Bounded result of one table read step.
pub struct TableStep {
    pub unreferenced: Vec<Vec<u8>>,
    pub reduced: Vec<Vec<u8>>,
    pub saw_untimed: bool,
    pub next_cursor: Option<Vec<u8>>,
    pub exhausted: bool,
    #[cfg(feature = "test-utils")]
    pub scanned: usize,
}

/// Bounded result of one stale-touch read step.
pub struct TouchStep {
    pub stale: Vec<[u8; 16]>,
    pub next_cursor: Option<Vec<u8>>,
    pub exhausted: bool,
    #[cfg(feature = "test-utils")]
    pub scanned: usize,
}

/// Bounded result of one untimed-entry read step.
pub struct UntimedStep {
    pub untimed: FxHashSet<[u8; 16]>,
    pub next_cursor: Option<Vec<u8>>,
    pub exhausted: bool,
    #[cfg(feature = "test-utils")]
    pub scanned: usize,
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
    /// Reclaim walks gone checkouts, file-keyed tables, stale `touch:`
    /// records, and untimed entries in bounded cursor steps of 4,096 entries,
    /// running one bounded read step followed by one write transaction that
    /// rechecks ownership via the `cref:` reverse index and timestamps. A
    /// checkout whose directory is gone gives up its references first in
    /// bounded batches, as of the time it last loaded. An entry with no
    /// recorded time counts from this pass on. Entries of every table version
    /// are covered, because all builds of one store format key a file alike.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a step's transaction fails. Earlier committed steps
    /// remain consistent, the failed step rolls back atomically, and the next
    /// pass finishes the remaining entries.
    pub fn reclaim(&self, limit: Duration) -> Result<usize, StoreError> {
        self.reclaim_core(Limit::new(limit), RECLAIM_BATCH)
    }

    pub fn reclaim_core(&self, limit: Limit, step_size: usize) -> Result<usize, StoreError> {
        let step_size = step_size.max(1);
        let mut checkout_cursor: Option<Vec<u8>> = None;
        loop {
            let step = self.read(|txn| {
                self.scan_gone_checkouts_step(txn, checkout_cursor.as_deref(), step_size)
            })?;
            for checkout in &step.gone {
                self.release_if_gone(checkout, step_size)?;
            }
            if step.exhausted {
                break;
            }
            checkout_cursor = step.next_cursor;
            if checkout_cursor.is_none() {
                break;
            }
        }

        let mut removed = 0;
        let mut saw_untimed = false;

        for table in Table::ALL {
            if table.keying() == Keying::Other {
                continue;
            }
            let mut cursor: Option<Vec<u8>> = None;
            loop {
                let step = self.read(|txn| {
                    self.scan_table_step(txn, table, cursor.as_deref(), limit, step_size)
                })?;
                saw_untimed |= step.saw_untimed;
                if !step.unreferenced.is_empty() || !step.reduced.is_empty() {
                    removed +=
                        self.apply_table_step(table, &step.unreferenced, &step.reduced, limit)?;
                }
                if step.exhausted {
                    break;
                }
                cursor = step.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
        }

        // Delete expired touch records before stamping newly found untimed
        // content so an untimed entry survives the pass that discovers it even
        // when `limit` is zero.
        let mut touch_cursor: Option<Vec<u8>> = None;
        loop {
            let step = self.read(|txn| {
                self.scan_stale_touch_step(txn, touch_cursor.as_deref(), limit, step_size)
            })?;
            if !step.stale.is_empty() {
                self.apply_stale_touch_step(&step.stale, limit)?;
            }
            if step.exhausted {
                break;
            }
            touch_cursor = step.next_cursor;
            if touch_cursor.is_none() {
                break;
            }
        }

        if saw_untimed {
            for table in Table::ALL {
                if table.keying() == Keying::Other {
                    continue;
                }
                let mut cursor: Option<Vec<u8>> = None;
                loop {
                    let step = self.read(|txn| {
                        self.scan_untimed_step(txn, table, cursor.as_deref(), step_size)
                    })?;
                    if !step.untimed.is_empty() {
                        self.apply_untimed_step(&step.untimed, limit)?;
                    }
                    if step.exhausted {
                        break;
                    }
                    cursor = step.next_cursor;
                    if cursor.is_none() {
                        break;
                    }
                }
            }
        }

        self.write(|writer| {
            self.meta()
                .put(writer.txn, META_RECLAIMED, &limit.started.to_le_bytes())?;
            self.meta().delete(writer.txn, META_RECLAIMING)?;
            Ok(())
        })?;
        Ok(removed)
    }

    /// Run only the read-transaction scans of [`Store::reclaim`], for testing
    /// concurrent truncation of reclaim reads without racing a write transaction.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a read transaction fails.
    #[doc(hidden)]
    pub fn scan_reclaim_for_test(&self, limit: Duration) -> Result<(), StoreError> {
        let mut checkout_cursor: Option<Vec<u8>> = None;
        loop {
            let step = self.read(|txn| {
                self.scan_gone_checkouts_step(txn, checkout_cursor.as_deref(), RECLAIM_BATCH)
            })?;
            if step.exhausted {
                break;
            }
            checkout_cursor = step.next_cursor;
            if checkout_cursor.is_none() {
                break;
            }
        }
        let limit = Limit::new(limit);
        for table in Table::ALL {
            if table.keying() == Keying::Other {
                continue;
            }
            let mut cursor: Option<Vec<u8>> = None;
            loop {
                let step = self.read(|txn| {
                    self.scan_table_step(txn, table, cursor.as_deref(), limit, RECLAIM_BATCH)
                })?;
                if step.exhausted {
                    break;
                }
                cursor = step.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
        }
        let mut touch_cursor: Option<Vec<u8>> = None;
        loop {
            let step = self.read(|txn| {
                self.scan_stale_touch_step(txn, touch_cursor.as_deref(), limit, RECLAIM_BATCH)
            })?;
            if step.exhausted {
                break;
            }
            touch_cursor = step.next_cursor;
            if touch_cursor.is_none() {
                break;
            }
        }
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
    pub fn run_if_due<R>(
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
                self.meta()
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
                let held = self.meta().get(writer.txn, META_RECLAIMING)?.and_then(time);
                if held == Some(claim) {
                    self.meta().delete(writer.txn, META_RECLAIMING)?;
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
            let since = self.db_get_u64_le(self.meta(), txn, key)?;
            let age = since.and_then(|since| at.checked_sub(since));
            if age.is_some_and(|age| age < millis(interval)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Scan at most `step_size` gone checkouts from `META_CHECKOUT` starting
    /// strictly after `after`, inspecting at most `step_size * SCAN_LIMIT_MULTIPLIER`
    /// records so memory and read duration stay bounded regardless of checkout count.
    pub fn scan_gone_checkouts_step(
        &self,
        txn: &RoTxn<'_>,
        after: Option<&[u8]>,
        step_size: usize,
    ) -> Result<GoneCheckoutStep, StoreError> {
        let max_scan = step_size.saturating_mul(SCAN_LIMIT_MULTIPLIER);
        let mut gone = Vec::new();
        let mut last_key = None;
        let mut scanned = 0usize;
        let mut exhausted = true;

        let mut iter = self.prefix_range_cursor(self.meta(), txn, META_CHECKOUT, after)?;
        while let Some((key, record)) = self.step_prefix_range(&mut iter)? {
            let key_copy = self.copy_mapped(key)?;
            let record = self.copy_mapped(record)?;
            if key_copy.len() != CHECKOUT_KEY_LEN || record.len() < 8 {
                return Err(StoreError::Corrupt { table: "meta" });
            }
            let id: CheckoutId = key_copy[META_CHECKOUT.len()..]
                .try_into()
                .map_err(|_| StoreError::Corrupt { table: "meta" })?;
            scanned += 1;
            last_key = Some(key_copy);
            if gone_since(&record).is_some() {
                gone.push(id);
            }
            if gone.len() >= step_size || scanned >= max_scan {
                exhausted = false;
                break;
            }
        }
        Ok(GoneCheckoutStep {
            gone,
            next_cursor: last_key,
            exhausted,
            #[cfg(feature = "test-utils")]
            scanned,
        })
    }

    /// Release one bounded batch of `step_size` references of `checkout` inside
    /// an active write transaction, rechecking absence first and deleting the
    /// checkout record only when no references remain. Returns `Ok(true)` if
    /// more references remain for subsequent batches.
    pub(crate) fn release_checkout_batch(
        &self,
        writer: &mut Writer<'_, '_>,
        checkout: &CheckoutId,
        step_size: usize,
    ) -> Result<bool, StoreError> {
        let record = self.meta().get(writer.txn, &checkout_key(checkout))?;
        let Some(seen) = record.and_then(gone_since) else {
            return Ok(false);
        };
        let prefix = [META_REFERENCE, checkout].concat();
        let mut keys = Vec::new();
        let mut has_more = false;
        for entry in self.meta().prefix_iter(writer.txn, &prefix)? {
            let (key, _) = entry?;
            if keys.len() == step_size {
                has_more = true;
                break;
            }
            keys.push(key.to_vec());
        }
        for key in &keys {
            writer.give_up(key, seen)?;
        }
        if !has_more {
            self.meta().delete(writer.txn, &checkout_key(checkout))?;
        }
        Ok(has_more)
    }

    /// Drop the references and record of `checkout` in bounded batches of
    /// `step_size` if its directory is gone. A checkout that came back since
    /// the caller looked keeps its remaining references: each write transaction
    /// rechecks the checkout record and directory before mutating anything.
    pub fn release_if_gone(
        &self,
        checkout: &CheckoutId,
        step_size: usize,
    ) -> Result<(), StoreError> {
        loop {
            let more =
                self.write(|writer| self.release_checkout_batch(writer, checkout, step_size))?;
            tracing::trace!(target: "vlie_store::reclaim_checkout", more, "committed checkout release batch");
            if !more {
                break;
            }
        }
        Ok(())
    }

    /// Scan at most `step_size` expired or reducible candidates from `table`
    /// starting strictly after `after`.
    pub fn scan_table_step(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        after: Option<&[u8]>,
        limit: Limit,
        step_size: usize,
    ) -> Result<TableStep, StoreError> {
        let max_scan = step_size.saturating_mul(SCAN_LIMIT_MULTIPLIER);
        let mut unreferenced = Vec::new();
        let mut reduced = Vec::new();
        let mut saw_untimed = false;
        let mut last_key = None;
        let mut scanned = 0usize;
        let mut exhausted = true;

        let mut key_iter = self.key_range_cursor(self.tables()[table.index()], txn, after)?;
        while let Some(key) = self.step_key_range(&mut key_iter)? {
            let key = self.copy_mapped(key)?;
            scanned += 1;
            let held_info = match key.get(VERSION_LEN..) {
                Some(unversioned) => self.holds_entry(txn, table, unversioned)?,
                None => None,
            };
            let Some((held, content)) = held_info else {
                last_key = Some(key);
                if scanned >= max_scan {
                    exhausted = false;
                    break;
                }
                continue;
            };
            let at = self.db_get_u64_le(self.meta(), txn, &touch_key(&content))?;
            if held {
                if limit.passed(at) && !matches!(self.claimed(txn, table, &key)?, Claimed::All) {
                    last_key = Some(key.clone());
                    reduced.push(key);
                } else {
                    last_key = Some(key);
                }
            } else if at.is_none() {
                saw_untimed = true;
                last_key = Some(key);
            } else if limit.passed(at) {
                last_key = Some(key.clone());
                unreferenced.push(key);
            } else {
                last_key = Some(key);
            }
            if unreferenced.len() + reduced.len() >= step_size || scanned >= max_scan {
                exhausted = false;
                break;
            }
        }
        Ok(TableStep {
            unreferenced,
            reduced,
            saw_untimed,
            next_cursor: last_key,
            exhausted,
            #[cfg(feature = "test-utils")]
            scanned,
        })
    }

    /// Transaction body for one table reclaim step: rechecks ownership via
    /// `cref:` and touch timestamps before deleting or reducing each key.
    pub fn apply_table_step_in_txn(
        &self,
        writer: &mut Writer<'_, '_>,
        table: Table,
        unreferenced: &[Vec<u8>],
        reduced: &[Vec<u8>],
        limit: Limit,
    ) -> Result<usize, StoreError> {
        let mut removed = 0;
        let db = self.tables()[table.index()];
        for key in unreferenced {
            let held_info = match key.get(VERSION_LEN..) {
                Some(unversioned) => self.holds_entry(writer.txn, table, unversioned)?,
                None => None,
            };
            let Some((false, content)) = held_info else {
                continue;
            };
            // Content taken up and given up again starts a new wait.
            if limit.passed(writer.touched(&content)?) {
                removed += usize::from(db.delete(writer.txn, key)?);
            }
        }
        if !reduced.is_empty() {
            removed += self.reduce_table(writer, table, reduced, limit)?;
        }
        Ok(removed)
    }

    /// Recheck ownership and touch timestamps in one write transaction for a
    /// single table step's candidates and apply removals and claim reductions.
    pub fn apply_table_step(
        &self,
        table: Table,
        unreferenced: &[Vec<u8>],
        reduced: &[Vec<u8>],
        limit: Limit,
    ) -> Result<usize, StoreError> {
        self.write(|writer| {
            self.apply_table_step_in_txn(writer, table, unreferenced, reduced, limit)
        })
    }

    /// Scan at most `step_size` expired unreferenced `touch:` records starting
    /// strictly after `after`.
    pub fn scan_stale_touch_step(
        &self,
        txn: &RoTxn<'_>,
        after: Option<&[u8]>,
        limit: Limit,
        step_size: usize,
    ) -> Result<TouchStep, StoreError> {
        let max_scan = step_size.saturating_mul(SCAN_LIMIT_MULTIPLIER);
        let mut stale = Vec::new();
        let mut last_key = None;
        let mut scanned = 0usize;
        let mut exhausted = true;

        let mut iter = self.prefix_range_cursor(self.meta(), txn, META_TOUCH, after)?;
        while let Some((key, at)) = self.step_prefix_range(&mut iter)? {
            let key_copy = self.copy_mapped(key)?;
            let content = self.last_chunk_16(key)?;
            let at = self.read_u64_le(at)?;
            scanned += 1;
            last_key = Some(key_copy);
            if let (Some(content), Some(at)) = (content, at)
                && !self.content_is_held(txn, &content)?
                && limit.passed(Some(at))
            {
                stale.push(content);
            }
            if stale.len() >= step_size || scanned >= max_scan {
                exhausted = false;
                break;
            }
        }
        Ok(TouchStep {
            stale,
            next_cursor: last_key,
            exhausted,
            #[cfg(feature = "test-utils")]
            scanned,
        })
    }

    /// Transaction body for one stale-touch step: rechecks ownership and touch
    /// timestamps before deleting each `touch:` record.
    fn apply_stale_touch_step_in_txn(
        &self,
        writer: &mut Writer<'_, '_>,
        stale: &[[u8; 16]],
        limit: Limit,
    ) -> Result<(), StoreError> {
        for content in stale {
            if !self.content_is_held(writer.txn, content)? && limit.passed(writer.touched(content)?)
            {
                self.meta().delete(writer.txn, &touch_key(content))?;
            }
        }
        Ok(())
    }

    /// Recheck live references and touch timestamps in one write transaction
    /// and delete stale `touch:` keys from one bounded step.
    pub fn apply_stale_touch_step(
        &self,
        stale: &[[u8; 16]],
        limit: Limit,
    ) -> Result<(), StoreError> {
        self.write(|writer| self.apply_stale_touch_step_in_txn(writer, stale, limit))
    }

    /// Scan at most `step_size` distinct unreferenced content hashes lacking a
    /// `touch:` record in `table`, starting strictly after `after`.
    pub fn scan_untimed_step(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        after: Option<&[u8]>,
        step_size: usize,
    ) -> Result<UntimedStep, StoreError> {
        let max_scan = step_size.saturating_mul(SCAN_LIMIT_MULTIPLIER);
        let mut untimed = FxHashSet::default();
        let mut last_key = None;
        let mut scanned = 0usize;
        let mut exhausted = true;

        let mut key_iter = self.key_range_cursor(self.tables()[table.index()], txn, after)?;
        while let Some(key) = self.step_key_range(&mut key_iter)? {
            let key = self.copy_mapped(key)?;
            scanned += 1;
            let held_info = match key.get(VERSION_LEN..) {
                Some(unversioned) => self.holds_entry(txn, table, unversioned)?,
                None => None,
            };
            if let Some((false, content)) = held_info
                && self
                    .db_get_u64_le(self.meta(), txn, &touch_key(&content))?
                    .is_none()
            {
                untimed.insert(content);
            }
            last_key = Some(key);
            if untimed.len() >= step_size || scanned >= max_scan {
                exhausted = false;
                break;
            }
        }
        Ok(UntimedStep {
            untimed,
            next_cursor: last_key,
            exhausted,
            #[cfg(feature = "test-utils")]
            scanned,
        })
    }

    /// Transaction body for stamping untimed content hashes from one bounded
    /// step, rechecking ownership and touch presence inside the write txn.
    fn apply_untimed_step_in_txn(
        &self,
        writer: &mut Writer<'_, '_>,
        untimed: &FxHashSet<[u8; 16]>,
        limit: Limit,
    ) -> Result<(), StoreError> {
        for content in untimed {
            if !self.content_is_held(writer.txn, content)? && writer.touched(content)?.is_none() {
                writer.touch(content, limit.started)?;
            }
        }
        Ok(())
    }

    /// Stamp `touch:` timestamps for untimed content hashes from one bounded
    /// step, rechecking inside the write transaction.
    pub fn apply_untimed_step(
        &self,
        untimed: &FxHashSet<[u8; 16]>,
        limit: Limit,
    ) -> Result<(), StoreError> {
        self.write(|writer| self.apply_untimed_step_in_txn(writer, untimed, limit))
    }

    /// What is left of the value of `table` under the versioned `key` without
    /// the claims of checkouts that don't hold its file.
    fn claimed(&self, txn: &RoTxn<'_>, table: Table, key: &[u8]) -> Result<Claimed, StoreError> {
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
        let holders = self.holders_of(txn, &file)?;
        Ok(match retire(&payload, &holders)? {
            None => Claimed::Nothing,
            Some(left) if left == payload => Claimed::All,
            Some(left) => Claimed::Part(left),
        })
    }

    /// Write back each entry of `batch` in `table` without the claims of
    /// checkouts that gave its content up, and return how many had none left
    /// and went.
    fn reduce_table(
        &self,
        writer: &mut Writer<'_, '_>,
        table: Table,
        batch: &[Vec<u8>],
        limit: Limit,
    ) -> Result<usize, StoreError> {
        let mut removed = 0;
        let db = self.tables()[table.index()];
        for key in batch {
            let Some(content) = key.last_chunk() else {
                continue;
            };
            if !limit.passed(writer.touched(content)?) {
                continue;
            }
            match self.claimed(writer.txn, table, key)? {
                Claimed::All => {}
                Claimed::Part(left) => writer.put_raw(table, &key[VERSION_LEN..], &left)?,
                Claimed::Nothing => {
                    removed += usize::from(db.delete(writer.txn, key)?);
                }
            }
        }
        Ok(removed)
    }
}

/// When the checkout `record` describes was last seen, if its directory no
/// longer exists.
fn gone_since(record: &[u8]) -> Option<u64> {
    let (seen, root) = record.split_first_chunk()?;
    let root: PathBuf = vlie_core::path_from_bytes(root);
    (!root.try_exists().unwrap_or(true)).then(|| u64::from_le_bytes(*seen))
}
