// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for the LMDB-backed [`vlied_engine::store_costs::StoreCosts`] adapter.

use std::time::Duration;

use vlie_analysis::{CostKey, CostLedger};
use vlie_core::ContentHash;
use vlie_store::Store;
use vlied_engine::store_costs::StoreCosts;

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
