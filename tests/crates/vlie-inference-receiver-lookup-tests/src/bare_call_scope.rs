// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin};
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::bare_call_scope::{is_local, scope_of};
use vlie_name_resolution::ResolvedName;

#[test]
fn scope_lookup_uses_expression_scope_and_root_for_synthetic_ids() {
    let (fixture, file) = kotlin("fun f() { val x = 1; run { x } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let (expr, scope) = ctx
        .bwsm
        .scopes
        .expr_scopes
        .iter()
        .find(|(_, scope)| **scope != ctx.bwsm.scopes.root)
        .map(|(expr, scope)| (*expr, *scope))
        .expect("nested scope");
    assert_eq!(scope_of(&ctx, expr), scope);
    let synthetic = std::sync::Arc::make_mut(&mut ctx.bwsm)
        .body
        .exprs
        .alloc(Expr::Missing);
    assert_eq!(scope_of(&ctx, synthetic), ctx.bwsm.scopes.root);
}

#[test]
fn captured_bindings_are_local_but_types_and_errors_are_not() {
    let (fixture, file) = kotlin("fun f(x: Int) = x");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .expect("parameter binding")
        .0;
    assert!(is_local(&ResolvedName::Local(binding)));
    assert!(is_local(&ResolvedName::Captured {
        owner: ctx.func,
        binding
    }));
    assert!(!is_local(&ResolvedName::Error));
    assert!(!is_local(&ResolvedName::TopLevelFn {
        file,
        item_index: 0
    }));
}
