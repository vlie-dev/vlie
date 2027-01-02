// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `clear_call_state` drops before a call is attributed again.

use vlie_inference_call_snapshots::call_snapshot::clear_call_state;

use super::values::{By, rows};
use super::{reject, site, site_source};
use crate::support::context;

/// The tables that the attribution of a call fills for the call itself: its
/// type, what it resolves to, and what the selected candidate says of it.
const OF_THE_CALL: [&str; 24] = [
    "expr_tys",
    "dispatch_receivers",
    "dispatch_receiver_types",
    "captured_results",
    "intrinsic_signatures",
    "call_resolutions",
    "call_candidates",
    "refused_call_candidates",
    "reported_calls",
    "path_resolutions",
    "field_resolutions",
    "constructor_resolutions",
    "delegated_constructors",
    "invocations",
    "method_type_args",
    "self_recursive_calls",
    "operator_resolutions",
    "invoked_operators",
    "value_callees",
    "call_contract_narrowings",
    "schema_sources",
    "call_arg_targets",
    "kotlin_invocations",
    "inferred_invocations",
];

#[test]
fn clearing_drops_what_the_attribution_of_the_call_recorded_and_nothing_else() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let site = site(&ctx);
    let rows = rows(&ctx);
    for row in &rows {
        (row.write)(&mut ctx, site.call, By::Earlier);
    }
    clear_call_state(&mut ctx, site.call);
    let cleared: Vec<_> = rows
        .iter()
        .filter(|row| (row.read)(&mut ctx, site.call).is_none())
        .map(|row| row.name)
        .collect();
    assert_eq!(cleared, OF_THE_CALL);
    for row in rows.iter().filter(|row| !OF_THE_CALL.contains(&row.name)) {
        assert_eq!(
            (row.read)(&mut ctx, site.call),
            row.shown(By::Earlier),
            "{} keeps its value",
            row.name
        );
    }
}

#[test]
fn clearing_a_call_keeps_what_its_arguments_and_other_expressions_recorded() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let site = site(&ctx);
    let rows = rows(&ctx);
    for row in &rows {
        for expr in [site.argument, site.outside] {
            (row.write)(&mut ctx, expr, By::Earlier);
        }
    }
    clear_call_state(&mut ctx, site.call);
    for row in &rows {
        for expr in [site.argument, site.outside] {
            assert_eq!(
                (row.read)(&mut ctx, expr),
                row.shown(By::Earlier),
                "{}",
                row.name
            );
        }
    }
}

#[test]
fn a_call_cleared_for_an_attempt_has_its_state_again_when_the_attempt_is_dropped() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let site = site(&ctx);
    let rows = rows(&ctx);
    for row in &rows {
        (row.write)(&mut ctx, site.call, By::Earlier);
    }
    reject(&mut ctx, site.call, |ctx| {
        for row in rows.iter().filter(|row| OF_THE_CALL.contains(&row.name)) {
            assert_eq!((row.read)(ctx, site.call), None, "{}", row.name);
        }
    });
    for row in &rows {
        assert_eq!(
            (row.read)(&mut ctx, site.call),
            row.shown(By::Earlier),
            "{}",
            row.name
        );
    }
}
