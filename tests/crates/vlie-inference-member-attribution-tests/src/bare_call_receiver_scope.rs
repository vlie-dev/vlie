// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use vlie_hir_queries::Expr;
use vlie_inference_member_attribution::bare_call_receiver_scope::receivers_before;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::TypeKind;

#[test]
fn bare_receiver_lookup_stops_before_already_selected_owner() {
    let (mut fixture, file) = TestDb::single_kotlin("class Outer { fun f() { g() } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "Outer");
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let receivers = receivers_before(&ctx, call, &[]);
    assert!(
        receivers
            .iter()
            .any(|ty| matches!(ty.kind(ctx.db), TypeKind::Applied {base,..} if *base == owner))
    );
    assert!(
        receivers_before(
            &ctx,
            call,
            &[ResolvedName::Member {
                owner,
                member_index: 0
            }]
        )
        .is_empty()
    );
}

#[test]
fn local_bindings_precede_every_implicit_receiver() {
    let (mut fixture, file) = TestDb::single_kotlin("class Outer { fun f(g: () -> Unit) { g() } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == "g").then_some(id))
        .expect("parameter");
    assert!(!receivers_before(&ctx, call, &[]).is_empty());
    assert!(receivers_before(&ctx, call, &[ResolvedName::Local(binding)]).is_empty());
}
