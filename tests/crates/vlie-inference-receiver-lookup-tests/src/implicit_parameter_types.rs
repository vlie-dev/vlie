// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_hir_queries::{Expr, FunctionLoc, Literal, LiteralKind};
use vlie_test_mocks::TestDb;

use vlie_inference_context::context::InferenceContext;
use vlie_inference_receiver_lookup::implicit_parameter_types::informs_target;

#[test]
fn informs_target_handles_2000_nested_blocks_without_stack_overflow() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin("fun f() {}");
    db.seal_workspace();
    let db_ref = db.db();
    let func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*vlie_hir_queries::function_body(db_ref, func)).clone();

    let mut literal_cur = bwsm.body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(1),
    }));
    let mut expr_cur = bwsm.body.exprs.alloc(Expr::This { qualifier: None });
    for _ in 0..2000 {
        literal_cur = bwsm.body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(literal_cur),
            label: None,
        });
        expr_cur = bwsm.body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(expr_cur),
            label: None,
        });
    }

    let ctx = InferenceContext::new(
        db_ref,
        func,
        Arc::new(bwsm),
        vlie_name_resolution::file_import_map(db_ref, sf),
    );
    assert!(!informs_target(&ctx, literal_cur));
    assert!(informs_target(&ctx, expr_cur));
}

#[test]
fn implicit_parameter_distinguishes_absent_unknown_and_typed() {
    use vlie_hir_queries::{ImplicitParam, ParameterlessLambda};
    use vlie_inference_receiver_lookup::implicit_parameter_types::of;
    use vlie_type_model::Type;
    let fixture = TestDb::new();
    let lambda = ParameterlessLambda::Enclosing;
    let value = Type::new_unit(fixture.db());
    assert!(of(lambda, ImplicitParam::Absent).is_none());
    let unknown = of(lambda, ImplicitParam::Unknown).expect("implicit parameter may exist");
    assert_eq!(unknown.lambda, lambda);
    assert_eq!(unknown.ty, None);
    let typed = of(lambda, ImplicitParam::Typed(value)).expect("implicit parameter known");
    assert_eq!(typed.lambda, lambda);
    assert_eq!(typed.ty, Some(value));
}

#[test]
fn known_parameter_types_follow_narrowing_and_unknown_stays_absent() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_hir_queries::{ImplicitParam, NarrowTarget, Narrowing, ParameterlessLambda};
    use vlie_inference_receiver_lookup::implicit_parameter_types::{
        callee_type, implicit_it_type, of,
    };
    let (fixture, file) = kotlin("class R\nfun f() { call() }");
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 0);
    let call = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    let lambda = ParameterlessLambda::Enclosing;
    let r = vlie_declaration_index::resolve_type_id(db, "", "R").unwrap();
    let ty = applied(db, r, &[]);
    let nullable = ty.or_null(db);
    let it = of(lambda, ImplicitParam::Typed(nullable)).unwrap();
    assert_eq!(implicit_it_type(&ctx, it), Some(nullable));
    assert_eq!(callee_type(&ctx, call, it), Some(nullable));
    ctx.refinements
        .narrow_target(&NarrowTarget::ImplicitIt(lambda), Narrowing::NotNull);
    assert_eq!(implicit_it_type(&ctx, it), Some(ty));
    let unknown = of(lambda, ImplicitParam::Unknown).unwrap();
    assert_eq!(implicit_it_type(&ctx, unknown), None);
    assert_eq!(callee_type(&ctx, call, unknown), None);
}

#[test]
fn open_builder_variable_maps_back_to_original_call_only() {
    use crate::fixture::{context, kotlin};
    use vlie_inference_receiver_lookup::implicit_parameter_types::open_call;
    use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeKind};
    let (fixture, file) = kotlin("fun f() { a(); b() }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    let variable =
        |id, flavour| Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull);
    for call in calls {
        let id = ctx.pcla.variable(call, 0);
        assert_eq!(
            open_call(&ctx, variable(id, InferVarFlavour::BuilderReceiver)),
            Some(call)
        );
        assert_eq!(
            open_call(&ctx, variable(id, InferVarFlavour::Invocation)),
            None
        );
    }
    assert_eq!(
        open_call(
            &ctx,
            variable(InferVarId::new(u32::MAX), InferVarFlavour::BuilderReceiver)
        ),
        None
    );
    assert_eq!(open_call(&ctx, Type::new_unit(db)), None);
}

#[test]
fn parameterless_lambda_distinguishes_empty_arrow_and_implicit_parameter() {
    use crate::fixture::{context, kotlin};
    use vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param;
    let (fixture, file) = kotlin("fun f() { call { it }; call { -> 1 }; call { x -> x } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let lambdas = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    assert_eq!(
        lambdas
            .iter()
            .filter(|id| takes_implicit_param(&ctx, **id))
            .count(),
        1
    );
    assert_eq!(
        lambdas
            .iter()
            .filter(|id| informs_target(&ctx, **id))
            .count(),
        1
    );
}
