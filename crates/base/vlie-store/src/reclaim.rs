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

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use heed::RoTxn;
use rustc_hash::FxHashSet;

use crate::references::{
    META_CHECKOUT, META_REFERENCE, META_TOUCH, checkout_key, millis, now, path_reference, time,
    touch_key,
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

/// The most entries one reclaim step collects in memory and then writes in
/// one transaction, unless the store's options say otherwise, so a peer never
/// waits for the whole pass.
pub(crate) const RECLAIM_BATCH: usize = 4096;

/// Maximum keys inspected in one read step as a multiple of the step size,
/// bounding read-transaction duration even across mostly live tables.
pub(crate) const SCAN_LIMIT_MULTIPLIER: usize = 16;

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

/// When a pass started, how old it lets unreferenced content get, and how
/// many entries one of its steps collects.
#[derive(Copy, Clone)]
struct Pass {
    started: u64,
    age: u64,
    batch: NonZeroUsize,
}

impl Pass {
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

/// What one bounded read step found.
struct Step<T> {
    found: T,
    /// The last key it inspected, when a further step has to go on after it.
    next: Option<Vec<u8>>,
}

/// The entries of one table that a pass may change.
#[derive(Default)]
struct Candidates {
    /// Keys of old entries that no checkout holds.
    unreferenced: Vec<Vec<u8>>,
    /// Keys of old entries with claims that no checkout makes any more.
    reducible: Vec<Vec<u8>>,
    /// Whether some entry that no checkout holds has no recorded time.
    untimed: bool,
}

/// What a file-keyed entry says about its content.
struct Use {
    content: [u8; 16],
    /// Whether a checkout holds it.
    held: bool,
    /// When a checkout last took it up or gave it up.
    touched: Option<u64>,
}

/// The tables whose keys name the file content that decides how long an
/// entry stays.
fn file_tables() -> impl Iterator<Item = Table> {
    Table::ALL
        .into_iter()
        .filter(|table| table.keying() != Keying::Other)
}

/// The part of a reclaim pass a bounded step works on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReclaimPhase {
    /// Scan the checkout records.
    Checkouts,
    /// Release one bounded batch of a gone checkout's references.
    CheckoutRelease,
    /// Scan a file-keyed table for old entries and claims.
    Table(Table),
    /// Scan the timestamps of content that might be unreferenced.
    Touched,
    /// Start retention for entries that had no timestamp.
    Untimed(Table),
    /// Record the completed pass.
    Finish,
}

/// The cursor step's result and optional last examined key. When the
/// cursor ends, its continuation key is `None`.
///
/// The caller supplies the cursor and candidate decision; the same bounds
/// apply to every scan in a reclaim pass.
///
/// # Errors
/// Returns the first cursor or candidate error without producing a step.
pub fn scan_bounded<K, V, A, E>(
    batch: std::num::NonZeroUsize,
    mut found: A,
    mut next: impl FnMut() -> Result<Option<(K, V)>, E>,
    mut consider: impl FnMut(&mut A, &K, V) -> Result<usize, E>,
) -> Result<(A, Option<K>), E> {
    let keys = batch.get().saturating_mul(SCAN_LIMIT_MULTIPLIER);
    for scanned in 1..=keys {
        let Some((key, value)) = next()? else {
            return Ok((found, None));
        };
        let candidates = consider(&mut found, &key, value)?;
        if candidates >= batch.get() || scanned == keys {
            return Ok((found, Some(key)));
        }
    }
    Ok((found, None))
}

/// A reclaim pass that can be paused between read and write transactions.
/// Dropping the pass leaves completed steps committed and records no
/// completion timestamp. A later pass starts from the beginning. A scheduled
/// pass holds its claim until completion, explicit cancellation or expiry.
pub struct ReclaimPass<'store> {
    store: &'store Store,
    pass: Pass,
    claim: Option<u64>,
    phase: ReclaimPhase,
    after: Option<Vec<u8>>,
    gone: std::collections::VecDeque<CheckoutId>,
    untimed: bool,
    removed: usize,
    done: bool,
}

/// One bounded step prepared from the store. Its read transaction is already
/// closed. Committing it rechecks the candidates in a write transaction;
/// dropping it leaves the pass at the same cursor.
pub struct ReclaimStep<'pass, 'store> {
    reclaim: &'pass mut ReclaimPass<'store>,
    work: Work,
}

enum Work {
    Checkouts(Step<Vec<CheckoutId>>),
    Release(CheckoutId),
    Table(Step<Candidates>),
    Touched(Step<Vec<[u8; 16]>>),
    Untimed(Step<FxHashSet<[u8; 16]>>),
    Finish,
}

impl<'store> ReclaimPass<'store> {
    /// The number of entries this pass has removed in committed steps. Claim
    /// reductions and timestamp changes do not count as removed entries.
    pub fn removed(&self) -> usize {
        self.removed
    }

    /// Cancel an unfinished pass, releasing its scheduling claim if it has
    /// one. Previously committed steps remain intact. Dropping the pass
    /// instead does no I/O, and its claim expires through the usual lease.
    ///
    /// # Errors
    /// Returns an error if releasing the claim fails. The claim then expires.
    pub fn cancel(self) -> Result<(), StoreError> {
        if !self.done
            && let Some(claim) = self.claim
        {
            self.store.release_pass(claim)?;
        }
        Ok(())
    }

    /// Prepare the next step without leaving a read transaction open. Returns
    /// `None` after the completion record was committed.
    ///
    /// # Errors
    /// Returns an error if the bounded scan cannot read its records.
    pub fn prepare(&mut self) -> Result<Option<ReclaimStep<'_, 'store>>, StoreError> {
        if self.done {
            return Ok(None);
        }
        let store = self.store;
        let pass = self.pass;
        let after = self.after.as_deref();
        let work = if let Some(checkout) = self.gone.front() {
            Work::Release(*checkout)
        } else {
            match self.phase {
                ReclaimPhase::Checkouts => {
                    Work::Checkouts(store.read(|txn| store.scan_checkouts(txn, after, pass))?)
                }
                ReclaimPhase::Table(table) => {
                    Work::Table(store.read(|txn| store.scan_table(txn, table, after, pass))?)
                }
                ReclaimPhase::Touched => {
                    Work::Touched(store.read(|txn| store.scan_touched(txn, after, pass))?)
                }
                ReclaimPhase::Untimed(table) => {
                    Work::Untimed(store.read(|txn| store.scan_untimed(txn, table, after, pass))?)
                }
                ReclaimPhase::Finish => Work::Finish,
                ReclaimPhase::CheckoutRelease => unreachable!("checkout releases are queued"),
            }
        };
        Ok(Some(ReclaimStep {
            reclaim: self,
            work,
        }))
    }

    fn advance(&mut self, next: Option<Vec<u8>>) {
        self.after = next;
        if self.after.is_some() {
            return;
        }
        let first = || file_tables().next();
        let following = |table| {
            file_tables()
                .skip_while(|candidate| *candidate != table)
                .nth(1)
        };
        self.phase = match self.phase {
            ReclaimPhase::Checkouts => first().map_or(ReclaimPhase::Touched, ReclaimPhase::Table),
            ReclaimPhase::Table(table) => {
                following(table).map_or(ReclaimPhase::Touched, ReclaimPhase::Table)
            }
            ReclaimPhase::Touched if self.untimed => {
                first().map_or(ReclaimPhase::Finish, ReclaimPhase::Untimed)
            }
            ReclaimPhase::Untimed(table) => {
                following(table).map_or(ReclaimPhase::Finish, ReclaimPhase::Untimed)
            }
            _ => ReclaimPhase::Finish,
        };
    }
}

impl ReclaimStep<'_, '_> {
    /// The kind of pending work, for callers coordinating reclaim and
    /// inspecting its progress between transactions.
    pub fn phase(&self) -> ReclaimPhase {
        if matches!(&self.work, Work::Release(_)) {
            ReclaimPhase::CheckoutRelease
        } else {
            self.reclaim.phase
        }
    }

    /// Apply the step and advance the pass if it succeeded. A failed write
    /// leaves the cursor unchanged, so the step can be prepared again.
    ///
    /// # Errors
    /// Returns an error from the write transaction or its rechecks.
    pub fn commit(self) -> Result<(), StoreError> {
        let phase = self.phase();
        let reclaim = self.reclaim;
        let store = reclaim.store;
        let pass = reclaim.pass;
        let next = match self.work {
            Work::Checkouts(step) => {
                reclaim.gone.extend(step.found);
                step.next
            }
            Work::Release(checkout) => {
                let more = store.write(|writer| {
                    store.release_checkout_batch(writer, &checkout, pass.batch.get())
                })?;
                if !more {
                    reclaim.gone.pop_front();
                }
                return Ok(());
            }
            Work::Table(step) => {
                let ReclaimPhase::Table(table) = phase else {
                    unreachable!("table step owns a table")
                };
                reclaim.removed += store.remove_candidates(table, &step.found, pass)?;
                reclaim.untimed |= step.found.untimed;
                step.next
            }
            Work::Touched(step) => {
                store.remove_touched(&step.found, pass)?;
                step.next
            }
            Work::Untimed(step) => {
                store.start_waits(&step.found, pass)?;
                step.next
            }
            Work::Finish => {
                store.write(|writer| {
                    store
                        .meta()
                        .put(writer.txn, META_RECLAIMED, &pass.started.to_le_bytes())?;
                    if let Some(claim) = reclaim.claim {
                        store.release_claim(writer, claim)?;
                    }
                    Ok(())
                })?;
                reclaim.done = true;
                return Ok(());
            }
        };
        reclaim.advance(next);
        Ok(())
    }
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
    /// records, and untimed entries in bounded cursor steps of the
    /// `reclaim_batch` the store was opened with, running one bounded read
    /// step followed by one write transaction that rechecks ownership via the
    /// `cref:` reverse index and timestamps. A checkout whose directory is
    /// gone gives up its references first in bounded batches, as of the time
    /// it last loaded. An entry with no recorded time counts from this pass
    /// on. Entries of every table version are covered, because all builds of
    /// one store format key a file alike.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a step's transaction fails. Earlier committed steps
    /// remain consistent, the failed step rolls back atomically, and the next
    /// pass finishes the remaining entries.
    pub fn reclaim(&self, limit: Duration) -> Result<usize, StoreError> {
        let mut reclaim = self.reclaim_pass(limit);
        while let Some(step) = reclaim.prepare()? {
            step.commit()?;
        }
        Ok(reclaim.removed())
    }

    /// Start a resumable reclaim pass. Each prepared step can be applied
    /// independently, so a caller can yield between storage transactions.
    pub fn reclaim_pass(&self, limit: Duration) -> ReclaimPass<'_> {
        ReclaimPass {
            store: self,
            pass: Pass {
                started: now(),
                age: millis(limit),
                batch: NonZeroUsize::new(self.options.reclaim_batch)
                    .expect("store limits are validated before opening"),
            },
            claim: None,
            phase: ReclaimPhase::Checkouts,
            after: None,
            gone: std::collections::VecDeque::new(),
            untimed: false,
            removed: 0,
            done: false,
        }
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
        let Some(mut reclaim) = self.reclaim_pass_if_due()? else {
            return Ok(0);
        };
        let result = (|| {
            while let Some(step) = reclaim.prepare()? {
                step.commit()?;
            }
            Ok(reclaim.removed())
        })();
        if result.is_err()
            && let Err(error) = reclaim.cancel()
        {
            tracing::debug!(%error, "a failed reclaim pass stays claimed");
        }
        result
    }

    /// Claim a due scheduled pass for this caller and expose its resumable
    /// steps. An unfinished pass can explicitly release its claim with
    /// [`ReclaimPass::cancel`]; otherwise the scheduling lease expires.
    ///
    /// # Errors
    /// Returns an error when the claim transaction fails.
    pub fn reclaim_pass_if_due(&self) -> Result<Option<ReclaimPass<'_>>, StoreError> {
        let Some(claim) = self.claim_pass()? else {
            return Ok(None);
        };
        let mut pass = self.reclaim_pass(UNREFERENCED_RETENTION);
        pass.claim = Some(claim);
        Ok(Some(pass))
    }

    /// Claim a scheduled pass that is due for this caller, and return when it
    /// did, or `None` when another caller, in this process or another, has one
    /// running or finished one lately.
    fn claim_pass(&self) -> Result<Option<u64>, StoreError> {
        if !self.read(|txn| self.pass_due(txn, now()))? {
            return Ok(None);
        }
        self.write(|writer| {
            let at = now();
            let due = self.pass_due(writer.txn, at)?;
            if due {
                self.meta()
                    .put(writer.txn, META_RECLAIMING, &at.to_le_bytes())?;
            }
            Ok(due.then_some(at))
        })
    }

    /// Give up the claim made at `claim`, unless it ended and another caller
    /// made one since.
    fn release_pass(&self, claim: u64) -> Result<(), StoreError> {
        self.write(|writer| self.release_claim(writer, claim))
    }

    fn release_claim(&self, writer: &mut Writer<'_, '_>, claim: u64) -> Result<(), StoreError> {
        let held = self.meta().get(writer.txn, META_RECLAIMING)?.and_then(time);
        if held == Some(claim) {
            self.meta().delete(writer.txn, META_RECLAIMING)?;
        }
        Ok(())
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

    /// Read one step of the checkout records, and collect the checkouts whose
    /// directory is gone.
    fn scan_checkouts(
        &self,
        txn: &RoTxn<'_>,
        after: Option<&[u8]>,
        pass: Pass,
    ) -> Result<Step<Vec<CheckoutId>>, StoreError> {
        let mut iter = self.prefix_range_cursor(self.meta(), txn, META_CHECKOUT, after)?;
        let (found, next) = scan_bounded(
            pass.batch,
            Vec::new(),
            || {
                self.step_prefix_range(&mut iter, META_CHECKOUT)?
                    .map(|(key, record)| {
                        Ok::<_, StoreError>((self.copy_mapped(key)?, self.copy_mapped(record)?))
                    })
                    .transpose()
            },
            |gone, key, record| {
                let (Ok(id), true) = (
                    CheckoutId::try_from(&key[META_CHECKOUT.len()..]),
                    time(&record).is_some(),
                ) else {
                    return Err(StoreError::Corrupt { table: "meta" });
                };
                if gone_since(&record).is_some() {
                    gone.push(id);
                }
                Ok(gone.len())
            },
        )?;
        Ok(Step { found, next })
    }

    /// Release one bounded batch of `batch` references of `checkout` inside
    /// an active write transaction, rechecking absence first and deleting the
    /// checkout record only when no references remain. Returns `Ok(true)` if
    /// more references remain for subsequent batches.
    fn release_checkout_batch(
        &self,
        writer: &mut Writer<'_, '_>,
        checkout: &CheckoutId,
        batch: usize,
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
            if keys.len() == batch {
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

    /// How the content of the entry under `key` of a file-keyed `table` is
    /// used, or `None` for a key that is too short to name a content.
    fn usage(&self, txn: &RoTxn<'_>, table: Table, key: &[u8]) -> Result<Option<Use>, StoreError> {
        let file = key.get(VERSION_LEN..).and_then(path_reference);
        let Some(FileReference { identity, content }) = file else {
            return Ok(None);
        };
        // A content key starts with the hash, where a path key has the file.
        let (content, identity) = match table.keying() {
            Keying::Path => (content, Some(identity)),
            Keying::Content | Keying::Other => (identity, None),
        };
        Ok(Some(Use {
            content,
            held: self.is_held(txn, &content, identity.as_ref())?,
            touched: self.touched(txn, &content)?,
        }))
    }

    /// Read one step of `table`, and collect its expired and reducible
    /// entries.
    fn scan_table(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        after: Option<&[u8]>,
        pass: Pass,
    ) -> Result<Step<Candidates>, StoreError> {
        let mut keys = self.key_range_cursor(self.tables()[table.index()], txn, after)?;
        let (found, next) = scan_bounded(
            pass.batch,
            Candidates::default(),
            || {
                self.step_key_range(&mut keys)?
                    .map(|key| Ok::<_, StoreError>((self.copy_mapped(key)?, ())))
                    .transpose()
            },
            |found, key, ()| {
                if let Some(entry) = self.usage(txn, table, key)? {
                    let passed = pass.passed(entry.touched);
                    if !entry.held {
                        found.untimed |= entry.touched.is_none();
                        if passed {
                            found.unreferenced.push(key.clone());
                        }
                    } else if passed && !matches!(self.claimed(txn, table, key)?, Claimed::All) {
                        found.reducible.push(key.clone());
                    }
                }
                Ok(found.unreferenced.len() + found.reducible.len())
            },
        )?;
        Ok(Step { found, next })
    }

    /// Recheck ownership and touch timestamps of one step's candidates in one
    /// write transaction, apply the removals and claim reductions that still
    /// hold, and return how many entries went.
    fn remove_candidates(
        &self,
        table: Table,
        found: &Candidates,
        pass: Pass,
    ) -> Result<usize, StoreError> {
        if found.unreferenced.is_empty() && found.reducible.is_empty() {
            return Ok(0);
        }
        let db = self.tables()[table.index()];
        self.write(|writer| {
            let mut removed = 0;
            for key in &found.unreferenced {
                // Content taken up and given up again starts a new wait.
                let expired = self
                    .usage(writer.txn, table, key)?
                    .is_some_and(|entry| !entry.held && pass.passed(entry.touched));
                if expired {
                    removed += usize::from(db.delete(writer.txn, key)?);
                }
            }
            for key in &found.reducible {
                let expired = self
                    .usage(writer.txn, table, key)?
                    .is_some_and(|entry| pass.passed(entry.touched));
                if !expired {
                    continue;
                }
                match self.claimed(writer.txn, table, key)? {
                    Claimed::All => {}
                    Claimed::Part(left) => writer.put_raw(table, &key[VERSION_LEN..], &left)?,
                    Claimed::Nothing => removed += usize::from(db.delete(writer.txn, key)?),
                }
            }
            Ok(removed)
        })
    }

    /// Read one step of the `touch:` records, and collect the expired ones of
    /// content that no checkout holds.
    fn scan_touched(
        &self,
        txn: &RoTxn<'_>,
        after: Option<&[u8]>,
        pass: Pass,
    ) -> Result<Step<Vec<[u8; 16]>>, StoreError> {
        let mut iter = self.prefix_range_cursor(self.meta(), txn, META_TOUCH, after)?;
        let (found, next) = scan_bounded(
            pass.batch,
            Vec::new(),
            || {
                self.step_prefix_range(&mut iter, META_TOUCH)?
                    .map(|(key, at)| {
                        Ok::<_, StoreError>((self.copy_mapped(key)?, self.read_u64_le(at)?))
                    })
                    .transpose()
            },
            |stale, key, at| {
                if let Some(content) = key.last_chunk()
                    && pass.passed(at)
                    && !self.is_held(txn, content, None)?
                {
                    stale.push(*content);
                }
                Ok(stale.len())
            },
        )?;
        Ok(Step { found, next })
    }

    /// Recheck live references and touch timestamps in one write transaction
    /// and delete the stale `touch:` records of one step.
    fn remove_touched(&self, stale: &[[u8; 16]], pass: Pass) -> Result<(), StoreError> {
        if stale.is_empty() {
            return Ok(());
        }
        self.write(|writer| {
            for content in stale {
                if pass.passed(self.touched(writer.txn, content)?)
                    && !self.is_held(writer.txn, content, None)?
                {
                    self.meta().delete(writer.txn, &touch_key(content))?;
                }
            }
            Ok(())
        })
    }

    /// Read one step of `table`, and collect the distinct contents that no
    /// checkout holds and that have no recorded time.
    fn scan_untimed(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        after: Option<&[u8]>,
        pass: Pass,
    ) -> Result<Step<FxHashSet<[u8; 16]>>, StoreError> {
        let mut keys = self.key_range_cursor(self.tables()[table.index()], txn, after)?;
        let (found, next) = scan_bounded(
            pass.batch,
            FxHashSet::default(),
            || {
                self.step_key_range(&mut keys)?
                    .map(|key| Ok::<_, StoreError>((self.copy_mapped(key)?, ())))
                    .transpose()
            },
            |untimed, key, ()| {
                if let Some(entry) = self.usage(txn, table, key)?
                    && !entry.held
                    && entry.touched.is_none()
                {
                    untimed.insert(entry.content);
                }
                Ok(untimed.len())
            },
        )?;
        Ok(Step { found, next })
    }

    /// Record the start of the pass as the time of each of the `untimed`
    /// contents that still has none and that no checkout took up since.
    fn start_waits(&self, untimed: &FxHashSet<[u8; 16]>, pass: Pass) -> Result<(), StoreError> {
        if untimed.is_empty() {
            return Ok(());
        }
        self.write(|writer| {
            for content in untimed {
                if self.touched(writer.txn, content)?.is_none()
                    && !self.is_held(writer.txn, content, None)?
                {
                    writer.touch(content, pass.started)?;
                }
            }
            Ok(())
        })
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
}

/// When the checkout `record` describes was last seen, if its directory no
/// longer exists.
fn gone_since(record: &[u8]) -> Option<u64> {
    let (seen, root) = record.split_first_chunk()?;
    let root: PathBuf = vlie_core::path_from_bytes(root);
    (!root.try_exists().unwrap_or(true)).then(|| u64::from_le_bytes(*seen))
}
