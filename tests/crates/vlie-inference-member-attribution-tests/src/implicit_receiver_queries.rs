// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use vlie_inference_member_attribution::implicit_receiver_queries::ImplicitReceivers;
use vlie_test_mocks::TestDb;
use vlie_type_model::TypeKind;

#[test]
fn top_level_extension_receiver_precedes_body_class_receivers() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Ext\nclass Outer { fun Ext.f() {} }\nfun top() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let receivers = ImplicitReceivers::of_body(ctx.db, ctx.func).around;
    let names: Vec<_> = receivers
        .iter()
        .filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec![class(ctx.db, "Ext"), class(ctx.db, "Outer")]);
    let top = context(fixture.db(), file, 2, 0);
    assert!(
        ImplicitReceivers::of_body(top.db, top.func)
            .around
            .is_empty()
    );
}

#[test]
fn empty_lambda_inference_keeps_around_receivers_at_expression() {
    use vlie_hir_queries::{Expr, InferenceResult};
    use vlie_inference_member_attribution::implicit_receiver_queries::implicit_receivers_at;
    let (mut fixture, file) = TestDb::single_kotlin("class Outer { fun f() { g { 1 } } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .expect("lambda body literal");
    let scope = ctx.bwsm.scopes.scope_of(expr);
    let inferred = InferenceResult::empty();
    let receivers = ImplicitReceivers::of_body(ctx.db, ctx.func);
    assert_eq!(
        receivers.at(ctx.db, &ctx.bwsm.scopes, scope, &inferred),
        receivers.around
    );
    assert_eq!(
        implicit_receivers_at(ctx.db, ctx.func, scope, &inferred),
        receivers.around
    );
}

#[test]
fn lambda_receivers_precede_body_receivers_and_filter_error_types() {
    use crate::fixtures::applied;
    use vlie_hir_queries::{
        Expr, ExprTypeMap, InferenceExtras, InferenceResult, LambdaReceiverEntry, SparseMap,
    };
    use vlie_inference_member_attribution::implicit_receiver_queries::implicit_receivers_at;
    use vlie_type_model::Type;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class First\nclass Second\nclass Outer { fun f() { g { h { 1 } } } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .expect("inner literal");
    let scope = ctx.bwsm.scopes.scope_of(literal);
    let lambdas: Vec<_> = ctx.bwsm.scopes.lambda_scopes(scope).collect();
    assert_eq!(lambdas.len(), 2);
    let inner = applied(ctx.db, class(ctx.db, "First"), vec![]);
    let outer = applied(ctx.db, class(ctx.db, "Second"), vec![]);
    let around = applied(ctx.db, class(ctx.db, "Outer"), vec![]);
    let inferred = |first, second| {
        InferenceResult::new(
            ExprTypeMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            vec![],
            InferenceExtras {
                lambda_receivers: SparseMap::from_entries(vec![
                    (
                        lambdas[0],
                        LambdaReceiverEntry {
                            ty: first,
                            label: None,
                        },
                    ),
                    (
                        lambdas[1],
                        LambdaReceiverEntry {
                            ty: second,
                            label: None,
                        },
                    ),
                ]),
                ..InferenceExtras::default()
            },
        )
    };
    assert_eq!(
        implicit_receivers_at(ctx.db, ctx.func, scope, &inferred(inner, outer)),
        vec![inner, outer, around]
    );
    assert_eq!(
        implicit_receivers_at(
            ctx.db,
            ctx.func,
            scope,
            &inferred(Type::new_error(ctx.db), outer)
        ),
        vec![outer, around]
    );
}

#[test]
fn missing_extension_type_is_omitted_from_body_receivers() {
    let (mut fixture, file) = TestDb::single_kotlin("class Outer { fun Missing.f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let around = ImplicitReceivers::of_body(ctx.db, ctx.func).around;
    assert_eq!(around.len(), 1);
    assert!(
        matches!(around[0].kind(ctx.db),TypeKind::Applied{base,..} if *base==class(ctx.db,"Outer"))
    );
}
