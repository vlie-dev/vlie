// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java, nominal};
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::lint_denotes_type::denotes_type;
use vlie_name_resolution::ResolvedName;

#[test]
fn type_names_and_type_resolutions_are_distinct_from_values() {
    let (fixture, file) = java("class X { void f() { g(); } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .unwrap()
        .0;
    let owner = nominal(db, "p", "X");
    assert!(!denotes_type(&ctx, id));
    ctx.in_progress.path_resolutions.insert(
        id,
        ResolvedName::Member {
            owner,
            member_index: 0,
        },
    );
    assert!(!denotes_type(&ctx, id));
    ctx.in_progress
        .path_resolutions
        .insert(id, ResolvedName::Type(owner));
    assert!(denotes_type(&ctx, id));
    ctx.in_progress
        .path_resolutions
        .insert(id, ResolvedName::Error);
    assert!(!denotes_type(&ctx, id));
    ctx.in_progress.record_type_name(id, owner);
    assert!(denotes_type(&ctx, id));
}

#[test]
fn package_resolution_denotes_a_type_qualifier_before_member_selection() {
    use vlie_item_tree::{Name, PackageName};
    let (fixture, file) = java("class X { void f() { p.q.C.call(); } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .unwrap()
        .0;
    ctx.in_progress.path_resolutions.insert(
        id,
        ResolvedName::Package(PackageName(Box::new([Name::new("p")]))),
    );
    assert!(denotes_type(&ctx, id));
    ctx.in_progress
        .path_resolutions
        .insert(id, ResolvedName::Error);
    assert!(!denotes_type(&ctx, id));
}
