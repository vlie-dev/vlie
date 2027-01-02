// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A rejected attempt leaves no trace in any saved table, and a snapshot
//! touches only the entries of the call's own expressions.

use vlie_hir_queries::ExprId;
use vlie_inference_call_snapshots::call_snapshot::try_call_attribution;
use vlie_inference_context::context::InferenceContext;

use super::values::{By, Row, rows};
use super::{Site, reject, site, site_source};
use crate::support::context;

/// Run `check` for each saved table, every time on a fresh context.
fn for_each_table(check: impl for<'db> Fn(&mut InferenceContext<'db>, &Row<'db>, &Site<'db>)) {
    let (db, file) = site_source();
    let count = rows(&context(db.db(), file)).len();
    for index in 0..count {
        let mut ctx = context(db.db(), file);
        let row = rows(&ctx).swap_remove(index);
        let site = site(&ctx);
        check(&mut ctx, &row, &site);
    }
}

/// The names of the tables that hold something for `expr`.
fn holding<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) -> Vec<&'static str> {
    rows(ctx)
        .iter()
        .filter(|row| (row.read)(ctx, expr).is_some())
        .map(|row| row.name)
        .collect()
}

#[test]
fn the_two_values_of_each_map_differ() {
    // The tests below tell a restored value from the attempt's by this. A
    // set has one value, its member.
    let (db, file) = site_source();
    let ctx = context(db.db(), file);
    let one_valued: Vec<_> = rows(&ctx)
        .iter()
        .filter(|row| row.shown(By::Earlier) == row.shown(By::Attempt))
        .map(|row| row.name)
        .collect();
    assert_eq!(
        one_valued,
        [
            "reported_calls",
            "self_recursive_calls",
            "java_property_calls",
            "smart_casts",
            "smart_cast_reads",
            "targeted_calls",
            "open_calls",
            "in_place_closures",
            "unclassified_closures",
            "inline_loop_lambdas",
            "postponed_consumed_args",
            "postponed_branch_results",
            "inferred_invocations",
        ]
    );
}

#[test]
fn an_entry_the_attempt_adds_is_gone_after_restore() {
    for_each_table(|ctx, row, site| {
        for expr in [site.call, site.argument] {
            reject(ctx, site.call, |ctx| (row.write)(ctx, expr, By::Attempt));
            assert_eq!((row.read)(ctx, expr), None, "{}", row.name);
        }
    });
}

#[test]
fn an_entry_the_attempt_overwrites_has_its_earlier_value_after_restore() {
    for_each_table(|ctx, row, site| {
        for expr in [site.call, site.argument] {
            (row.write)(ctx, expr, By::Earlier);
            reject(ctx, site.call, |ctx| (row.write)(ctx, expr, By::Attempt));
            assert_eq!(
                (row.read)(ctx, expr),
                row.shown(By::Earlier),
                "{}",
                row.name
            );
        }
    });
}

#[test]
fn an_entry_the_attempt_removes_is_back_after_restore() {
    for_each_table(|ctx, row, site| {
        for expr in [site.call, site.argument] {
            (row.write)(ctx, expr, By::Earlier);
            reject(ctx, site.call, |ctx| (row.erase)(ctx, expr));
            assert_eq!(
                (row.read)(ctx, expr),
                row.shown(By::Earlier),
                "{}",
                row.name
            );
        }
    });
}

#[test]
fn restore_gives_each_saved_entry_back_to_its_own_table() {
    for_each_table(|ctx, row, site| {
        (row.write)(ctx, site.call, By::Earlier);
        reject(ctx, site.call, |_| {});
        assert_eq!(holding(ctx, site.call), [row.name]);
    });
}

#[test]
fn an_accepted_attempt_retains_its_entries_and_leaves_other_entries_alone() {
    for_each_table(|ctx, row, site| {
        (row.write)(ctx, site.call, By::Earlier);
        (row.write)(ctx, site.outside, By::Earlier);
        assert!(try_call_attribution(ctx, site.call, |ctx| {
            (row.write)(ctx, site.call, By::Attempt);
            (row.write)(ctx, site.argument, By::Attempt);
            true
        }));
        for (expr, value) in [
            (site.call, By::Attempt),
            (site.argument, By::Attempt),
            (site.outside, By::Earlier),
        ] {
            assert_eq!(holding(ctx, expr), [row.name]);
            assert_eq!((row.read)(ctx, expr), row.shown(value), "{}", row.name);
        }
    });
}

#[test]
fn restore_neither_drops_nor_reverts_an_entry_outside_the_call() {
    for_each_table(|ctx, row, site| {
        (row.write)(ctx, site.outside, By::Earlier);
        reject(ctx, site.call, |_| {});
        assert_eq!(
            (row.read)(ctx, site.outside),
            row.shown(By::Earlier),
            "{}: an untouched entry",
            row.name
        );

        // A snapshot holds nothing of an expression outside the call, so
        // what happens to one since then stays.
        reject(ctx, site.call, |ctx| {
            (row.write)(ctx, site.outside, By::Attempt);
        });
        assert_eq!(
            (row.read)(ctx, site.outside),
            row.shown(By::Attempt),
            "{}: an entry changed since",
            row.name
        );
    });
}
