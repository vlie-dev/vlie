// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How costs are named, priced and ordered, and which queries are kept out
//! of them.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use vlie_analysis::driver::costs::priorities;
use vlie_analysis::driver::{CostKey, CostLedger, order_by_cost, warm_shared_queries};
use vlie_core::ContentHash;
use vlie_salsa::{SourceFile, TestDb};
use vlie_test_mocks::MemoryCostLedger;

const fn ns(nanos: u64) -> Option<Duration> {
    Some(Duration::from_nanos(nanos))
}

/// A stored key is a tag for the kind and the hash, so a body and a file of
/// one text have different keys.
#[test]
fn a_stored_key_holds_the_kind_and_the_hash() {
    let hash = ContentHash::of("return 1;");
    for (key, tag) in [(CostKey::Body(hash), 0), (CostKey::File(hash), 1)] {
        let stored = key.to_bytes();
        assert_eq!(stored[0], tag, "{key:?}");
        assert_eq!(&stored[1..], hash.as_bytes(), "{key:?}");
    }
}

/// The rate that prices an unseen item is the recalled time per unit of
/// size, rounded up and never below one, and no sum of it overflows.
#[test]
fn an_unseen_item_is_priced_within_its_limits() {
    type PricingCase<'a> = (&'a str, &'a [u64], &'a [Option<Duration>], &'a [u64]);
    let max = u64::MAX;
    let cases: [PricingCase<'_>; 9] = [
        ("nothing to price", &[], &[], &[]),
        (
            "10 ns over 4 is 3 each",
            &[4, 5],
            &[ns(10), None],
            &[10, 15],
        ),
        ("8 ns over 4 is 2 each", &[4, 5], &[ns(8), None], &[8, 10]),
        ("less than 1 ns each", &[100, 5], &[ns(1), None], &[1, 5]),
        ("a free item", &[4, 5], &[ns(0), None], &[0, 5]),
        (
            "a recalled item of no size",
            &[0, 5],
            &[ns(9), None],
            &[9, 5],
        ),
        (
            "the rate is over all that is recalled",
            &[1, 3, 2],
            &[ns(30), ns(10), None],
            &[30, 10, 20],
        ),
        (
            "a cost past the scale",
            &[1, 2],
            &[Some(Duration::MAX), None],
            &[max, max],
        ),
        (
            "sizes past the scale",
            &[max, max, 7],
            &[ns(5), ns(5), None],
            &[5, 5, 7],
        ),
    ];
    for (case, sizes, recalled, expected) in cases {
        assert_eq!(priorities(sizes, recalled), expected, "{case}");
    }
}

/// Files of one priority keep their order, an unseen one is priced by its
/// length, and the ledger is asked for each file by its content.
#[test]
fn files_of_one_cost_keep_their_order() {
    let texts = ["class A {}", "class B {}", "class Long { int f; }"];
    let mut db = TestDb::new();
    let units: Vec<SourceFile> = texts.iter().map(|text| db.add_java(text).0).collect();
    for (case, costs, expected) in [
        ("no cost is known", [None, None, None], [2, 0, 1]),
        ("all cost the same", [ns(5), ns(5), ns(5)], [0, 1, 2]),
        ("the last is cheapest", [ns(5), ns(5), ns(4)], [0, 1, 2]),
        ("the middle one is slow", [ns(5), ns(6), ns(4)], [1, 0, 2]),
    ] {
        let ledger = MemoryCostLedger::new();
        let keys = texts.map(|text| CostKey::File(ContentHash::of(text)));
        let known: Vec<_> = keys
            .into_iter()
            .zip(costs)
            .filter_map(|(key, cost)| cost.map(|duration| (key, duration)))
            .collect();
        ledger.record(&known);
        ledger.take_recorded_batches();
        assert_eq!(order_by_cost(db.db(), &units, &ledger), expected, "{case}");
        assert_eq!(ledger.take_recalled_batches(), [keys.to_vec()], "{case}");
        assert!(ledger.take_recorded_batches().is_empty(), "{case}");
    }
}

/// The queries every unit reads run once: a second batch finds them warm,
/// and each was computed by then.
#[test]
fn the_shared_queries_run_once() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    db.add_java("class A {}");
    db.seal_workspace();
    let ran = || {
        *logs.lock() = Some(Vec::new());
        warm_shared_queries(db.db());
        logs.lock().take().unwrap().join("\n")
    };
    let first = ran();
    for query in [
        "module_graph(",
        "workspace_type_index(",
        "classpath_module_names(",
    ] {
        assert!(first.contains(query), "{query} didn't run: {first}");
    }
    assert_eq!(ran(), "");
}
