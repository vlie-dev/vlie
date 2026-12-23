// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Measured cost: what a body or a file took to analyze last time, so the next
//! batch can claim the most expensive work first.
//!
//! The driver knows nothing about where a cost is kept. A [`CostLedger`] hands
//! back what an earlier run measured and takes what this one measured, and
//! [`StoreCosts`] keeps both in the workspace store. The LSP and the MCP
//! server schedule without a ledger, so the driver is not forked to give
//! `vlie check` a memory.
//!
//! A cost is only worth keeping if it is the cost of the work itself. Salsa
//! charges a shared query to whichever unit forces it first, so
//! [`warm_shared_queries`] forces the workspace-wide ones before any cost is
//! measured, and a measured batch is not run without it.

use std::sync::Arc;
use std::time::Duration;

use vlie_common::ContentHash;
use vlie_salsa::{Db, SourceFile};
use vlie_store::{Store, StoreError, Table};

/// The version of the cost table's values: a little-endian `u64` of
/// nanoseconds under a one-byte kind and a 16-byte content hash.
const COST_FORMAT_VERSION: u32 = 1;

/// What a cost is of, named by the content it was measured on.
///
/// A body is named by the text of its body expression and a file by its
/// content, so an edit leaves every cost it did not touch where it was.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CostKey {
    /// One function body: inference on it, in the batch's forcing phase.
    Body(ContentHash),
    /// One file: all of its bodies and its collection.
    File(ContentHash),
}

impl CostKey {
    fn bytes(self) -> [u8; 17] {
        let (kind, hash) = match self {
            CostKey::Body(hash) => (0, hash),
            CostKey::File(hash) => (1, hash),
        };
        let mut key = [kind; 17];
        key[1..].copy_from_slice(hash.as_bytes());
        key
    }
}

/// Where measured costs are kept between runs.
pub trait CostLedger: Sync {
    /// What each of `keys` cost when last recorded, in the order given.
    fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>>;

    /// Keep what this run measured, replacing any earlier cost of a key.
    fn record(&self, measured: &[(CostKey, Duration)]);
}

/// A [`CostLedger`] in the workspace store's cost table.
pub struct StoreCosts {
    store: Arc<Store>,
}

impl StoreCosts {
    /// The ledger of `store`, whose cost table is brought to this build.
    ///
    /// # Errors
    ///
    /// Returns an error when the store can't declare the table version.
    pub fn new(store: Arc<Store>) -> Result<Self, StoreError> {
        store.use_table_version(Table::BodyCost, COST_FORMAT_VERSION)?;
        Ok(Self { store })
    }
}

impl CostLedger for StoreCosts {
    fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
        let keys: Vec<[u8; 17]> = keys.iter().map(|key| key.bytes()).collect();
        self.store
            .get_each_with(Table::BodyCost, &keys, |bytes| {
                let nanos = u64::from_le_bytes(bytes.try_into().ok()?);
                Some(Duration::from_nanos(nanos))
            })
            .into_iter()
            .map(Option::flatten)
            .collect()
    }

    fn record(&self, measured: &[(CostKey, Duration)]) {
        if measured.is_empty() {
            return;
        }
        let written = self.store.write(|writer| {
            for (key, cost) in measured {
                let nanos = u64::try_from(cost.as_nanos()).unwrap_or(u64::MAX);
                writer.put_raw(Table::BodyCost, &key.bytes(), &nanos.to_le_bytes())?;
            }
            Ok(())
        });
        // A cost that isn't kept only costs the next run its ordering, and a
        // store another process holds open for writing is not a fault.
        match written {
            Ok(()) => {}
            Err(e @ StoreError::ReadOnly { .. }) => {
                tracing::debug!("measured costs not recorded: {e}");
            }
            Err(e) => tracing::warn!("could not record measured costs: {e}"),
        }
    }
}

/// Force the workspace-wide queries every unit's analysis reads, so no unit
/// is charged for them: the module graph, the workspace type index and the
/// classpath module names. A memo hit when they are already warm.
pub fn warm_shared_queries(db: &dyn Db) {
    crate::module_graph::module_graph(db);
    vlie_def::workspace_type_index(db);
    crate::module_graph::classpath_module_names(db);
}

/// One scheduling priority per item, in nanoseconds, most expensive first
/// when sorted descending.
///
/// An item with a recalled cost takes it. An item without one is priced from
/// its static `size` (a body's expression count, a file's byte length) at the
/// rate the recalled items imply, so the two kinds sort on one scale: a new
/// body that is as large as a recalled slow one is as slow as it. With nothing
/// recalled the rate is one, and the priority is the size itself.
pub(super) fn priorities(sizes: &[u64], recalled: &[Option<Duration>]) -> Vec<u64> {
    let nanos = |cost: Duration| u64::try_from(cost.as_nanos()).unwrap_or(u64::MAX);
    let (mut seen_nanos, mut seen_size) = (0u64, 0u64);
    for (&size, cost) in sizes.iter().zip(recalled) {
        if let Some(cost) = cost {
            seen_nanos = seen_nanos.saturating_add(nanos(*cost));
            seen_size = seen_size.saturating_add(size);
        }
    }
    let rate = if seen_size == 0 {
        1
    } else {
        seen_nanos.div_ceil(seen_size).max(1)
    };
    sizes
        .iter()
        .zip(recalled)
        .map(|(&size, cost)| match cost {
            Some(cost) => nanos(*cost),
            None => size.saturating_mul(rate),
        })
        .collect()
}

/// The indices of `units` in the order a batch should analyze them, most
/// expensive file first.
///
/// A file's cost is what the ledger recalls for its content, or its byte
/// length priced at the recalled rate. Ties keep input order. Splitting a
/// large batch into waves in this order keeps the files that dominate the run
/// out of its last waves, where nothing remains to overlap them.
pub fn order_by_cost(db: &dyn Db, units: &[SourceFile], ledger: &dyn CostLedger) -> Vec<usize> {
    let keys: Vec<CostKey> = units
        .iter()
        .map(|unit| CostKey::File(unit.content_hash(db)))
        .collect();
    let sizes: Vec<u64> = units
        .iter()
        .map(|unit| unit.content(db).len() as u64)
        .collect();
    let costs = priorities(&sizes, &ledger.recall(&keys));
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(costs[index]));
    order
}

/// A ledger that keeps its costs in memory, for tests that look at what a
/// batch recalls and records.
#[cfg(test)]
#[derive(Default)]
pub(super) struct MemoryCosts(
    pub(super) parking_lot::Mutex<rustc_hash::FxHashMap<CostKey, Duration>>,
);

#[cfg(test)]
impl CostLedger for MemoryCosts {
    fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
        let costs = self.0.lock();
        keys.iter().map(|key| costs.get(key).copied()).collect()
    }

    fn record(&self, measured: &[(CostKey, Duration)]) {
        self.0.lock().extend(measured.iter().copied());
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    const fn ns(nanos: u64) -> Option<Duration> {
        Some(Duration::from_nanos(nanos))
    }

    /// With nothing recalled the priority is the static size, which is the
    /// ordering a first run has always had.
    #[test]
    fn without_recalled_costs_the_size_is_the_priority() {
        assert_eq!(priorities(&[3, 9, 1], &[None, None, None]), [3, 9, 1]);
    }

    /// A recalled cost wins over size, and an unseen body is priced at the
    /// rate the recalled ones imply: 1000 ns over 10 expressions is 100 ns per
    /// expression, so 4 and 7 unseen expressions are worth 400 and 700 ns.
    #[test]
    fn an_unseen_item_is_priced_at_the_recalled_rate() {
        assert_eq!(
            priorities(&[10, 4, 7], &[ns(1000), None, None]),
            [1000, 400, 700]
        );
    }

    /// A measured cost orders bodies against their static size: a small body
    /// that was slow outranks a large one that was fast.
    #[test]
    fn a_slow_small_item_outranks_a_fast_large_one() {
        let costs = priorities(&[2, 50], &[ns(9_000), ns(100)]);
        assert!(costs[0] > costs[1]);
    }

    struct Fixed(Vec<Option<Duration>>);

    impl CostLedger for Fixed {
        fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
            assert_eq!(keys.len(), self.0.len());
            self.0.clone()
        }
        fn record(&self, _: &[(CostKey, Duration)]) {}
    }

    /// Files are ordered by recalled cost, and unseen files by their size at the
    /// recalled rate.
    #[test]
    fn files_are_ordered_across_a_batch_by_recalled_then_predicted_cost() {
        let mut db = TestDb::new();
        let small = db.add_java("class A {}").0;
        let big = db
            .add_java("class B { int f() { return 1 + 2 + 3 + 4; } }")
            .0;
        let slow = db.add_java("class C {}").0;
        let units = [small, big, slow];
        // `big` is the largest file but recalled as nearly free, and `slow`
        // is tiny but recalled as slow; the unseen `small` is priced between
        // them by the rate those two imply.
        let ledger = Fixed(vec![None, ns(1), ns(1_000_000_000)]);
        assert_eq!(order_by_cost(db.db(), &units, &ledger), [2, 0, 1]);
    }

    /// The ledger round-trips costs through the store and ignores another
    /// kind's key for the same content.
    #[test]
    fn the_store_ledger_recalls_what_it_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let costs = StoreCosts::new(store).unwrap();
        let hash = ContentHash::of("body");
        costs.record(&[(CostKey::Body(hash), Duration::from_micros(7))]);
        assert_eq!(
            costs.recall(&[CostKey::Body(hash), CostKey::File(hash)]),
            [Some(Duration::from_micros(7)), None]
        );
        costs.record(&[(CostKey::Body(hash), Duration::from_micros(9))]);
        assert_eq!(
            costs.recall(&[CostKey::Body(hash)]),
            [Some(Duration::from_micros(9))]
        );
    }
}
