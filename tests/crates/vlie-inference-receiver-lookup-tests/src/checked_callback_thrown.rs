// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java};
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::checked_callback_thrown::callback_thrown;

#[test]
fn unscripted_callback_provider_defers_checked_exception_attribution() {
    let (fixture, file) = java("class X { void f() { call(() -> 1); } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let lambda = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .unwrap()
        .0;
    assert_eq!(callback_thrown(&ctx, lambda), None);
}

inventory::submit! {
    vlie_test_mocks::body_inference::CALLBACK_THROWN_PROVIDER
}

#[test]
fn checked_callback_port_forwards_the_argument_identity_and_owned_types() {
    use crate::fixture::{applied, nominal};
    let (fixture, file) = java(
        "class X { void f() { g(() -> 1); g(() -> 2); } void h() { g(() -> 3); g(() -> 4); } }",
    );
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let other = context(db, file, 0, 1);
    let other_arg = crate::fixture::exprs(&other, |e| matches!(e, Expr::Lambda { .. }))[0];
    let args = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(args[0].into_raw(), other_arg.into_raw());
    assert_eq!(args.len(), 2);
    let thrown = nominal(db, "java.io", "IOException");
    let expected = applied(db, thrown, &[]);
    vlie_test_mocks::body_inference::with_callback_thrown(&ctx, args[0], &[thrown], || {
        assert_eq!(callback_thrown(&ctx, args[0]), Some(vec![expected]));
        assert_eq!(callback_thrown(&ctx, args[1]), None);
        assert_eq!(callback_thrown(&other, other_arg), None);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vlie_test_mocks::body_inference::with_callback_thrown(&other, other_arg, &[], || {
                assert_eq!(callback_thrown(&other, other_arg), Some(vec![]));
                assert_eq!(callback_thrown(&ctx, args[0]), None);
                std::panic::panic_any("restore previous callback script");
            });
        }));
        assert_eq!(
            unwind.unwrap_err().downcast_ref::<&str>(),
            Some(&"restore previous callback script")
        );
        assert_eq!(callback_thrown(&ctx, args[0]), Some(vec![expected]));
        assert_eq!(callback_thrown(&other, other_arg), None);
        vlie_test_mocks::body_inference::with_callback_thrown(&ctx, args[1], &[], || {
            assert_eq!(callback_thrown(&ctx, args[0]), None);
            assert_eq!(callback_thrown(&ctx, args[1]), Some(vec![]));
        });
        assert_eq!(callback_thrown(&ctx, args[0]), Some(vec![expected]));
    });
    assert_eq!(callback_thrown(&ctx, args[0]), None);
}
