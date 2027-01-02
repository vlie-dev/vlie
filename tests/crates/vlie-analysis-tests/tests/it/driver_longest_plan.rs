// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use vlie_analysis::driver::DriverError;
use vlie_analysis::driver::longest_first::plan::{Plan, Task, file_bodies};
use vlie_salsa::SourceFile;

fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let units = sources.iter().map(|src| db.add_java(src).0).collect();
    db.seal_workspace();
    (db, units)
}

/// Work is claimed most expensive body first, then body-less files,
/// with ties kept in enumeration order, so two runs over one input
/// claim work in the same sequence.
#[test]
fn the_work_list_is_a_function_of_the_input() {
    let (db, units) = files(&[
        "interface A { default int a() { return 1; } }",
        "interface B {}",
        concat!(
            "interface C { default int c(int x) { int y = x + 1; return x + y; } ",
            "default int d() { return 2; } }"
        ),
    ]);
    let plan = Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
    let order = |plan: &Plan| {
        (0..plan.steps())
            .map(|step| match plan.task(step) {
                Some(Task::Force(body)) => format!("force {}", body.slot),
                Some(Task::Collect(slot)) => format!("collect {slot}"),
                None => "none".to_owned(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(&plan),
        ["force 2", "force 0", "force 2", "collect 1"],
        "costliest first, ties in enumeration order, body-less files last"
    );
    let again = Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
    assert_eq!(order(&again), order(&plan));
    assert!(plan.task(plan.steps()).is_none());
}

/// A recalled cost orders a body against its static size, and a body no
/// run measured is priced at the measured rate: the small body that was
/// slow goes first, ahead of the large one that was fast, and the unseen
/// body is priced by its expression count at the rate those imply.
#[test]
fn recalled_cost_outranks_expression_count() {
    use super::driver_test_support::MemoryCosts;

    let (db, units) = files(&[
        concat!(
            "interface Big { default int big(int x) { int a = x + 1; int b = a + 2; ",
            "int c = b + 3; return a + b + c; } }"
        ),
        "interface Small { default int small() { return 1; } }",
        concat!(
            "interface Unseen { default int unseen(int x) { int a = x + 1; ",
            "return a + x; } }"
        ),
    ]);
    let order = |plan: &Plan| {
        plan.bodies()
            .iter()
            .map(|body| body.slot)
            .collect::<Vec<_>>()
    };
    let plain = Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
    assert_eq!(
        order(&plain)[0],
        0,
        "the largest body is first without a ledger"
    );

    let key = |slot: usize| {
        plain
            .bodies()
            .iter()
            .find(|b| b.slot == slot)
            .unwrap()
            .key
            .unwrap()
    };
    let ledger = MemoryCosts::default();
    ledger
        .0
        .lock()
        .insert(key(0), std::time::Duration::from_nanos(10));
    ledger
        .0
        .lock()
        .insert(key(1), std::time::Duration::from_micros(500));
    let plan = Plan::estimate(
        db.db(),
        &units,
        |unit| file_bodies(db.db(), unit),
        Some(&ledger),
    )
    .unwrap();
    assert_eq!(
        order(&plan),
        [1, 2, 0],
        "slow small body, then the unseen one at the measured rate, then the fast large one"
    );
}

/// A file named twice is one slot holding both of its indices.
#[test]
fn a_repeated_file_is_one_slot() {
    let (db, units) = files(&["interface A { default void f() {} }", "interface B {}"]);
    let batch = [units[0], units[1], units[0]];
    let plan = Plan::estimate(db.db(), &batch, |unit| file_bodies(db.db(), unit), None).unwrap();
    assert_eq!(plan.unit_count(), 3);
    assert_eq!(plan.slots().len(), 2);
    assert_eq!(plan.slots()[0].indices, [0, 2]);
    assert_eq!(plan.body_counts(), [1, 0]);
}

/// A file whose costing panics is planned with no bodies and marked,
/// and every other file keeps its bodies.
#[test]
fn a_panicking_estimate_plans_its_file_with_no_bodies() {
    let (db, units) = files(&[
        "interface A { default int a() { return 1; } }",
        "interface B { default int b() { return 2; } }",
    ]);
    let plan = Plan::estimate(
        db.db(),
        &units,
        |unit| {
            if unit == units[0] {
                panic!("costing broke");
            }
            file_bodies(db.db(), unit)
        },
        None,
    )
    .unwrap();
    assert_eq!(plan.body_counts(), [0, 1]);
    assert_eq!(plan.costing_panicked(), [true, false]);
    assert_eq!(plan.steps(), 2);
}

/// A cancellation while costing abandons the batch before any work
/// runs. Costing is serial at every job count, so one case covers both.
#[test]
fn a_cancelled_estimate_abandons_the_batch() {
    let (db, units) = files(&["class A {}", "class B {}"]);
    let result = Plan::estimate(
        db.db(),
        &units,
        |unit| {
            if unit == units[1] {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
            }
            file_bodies(db.db(), unit)
        },
        None,
    );
    assert!(matches!(result, Err(DriverError::Cancelled)));
}
