// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared walk-port contracts against both the substitute and the real driver.

use vlie_hir_queries::{Expr, ExprId, InnerClass, LiteralKind, file_functions};
use vlie_inference_bodies::worklist_walk::WorklistWalk;
use vlie_inference_context::{ExprWalk, InferenceContext, state::CallCandidates};
use vlie_name_resolution::ConventionName;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::{
    TestDb,
    inference::{PretypedWalk, WalkScript, body_context, with_walk_script},
};
use vlie_type_model::{InferTy, PrimitiveType, Type};

fn context(db: &dyn Db, file: SourceFile, index: usize) -> InferenceContext<'_> {
    body_context(db, file_functions(db, file)[index])
}

fn find<'db>(ctx: &InferenceContext<'db>, predicate: impl Fn(&Expr<'db>) -> bool) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| predicate(expr).then_some(id))
        .expect("fixture expression")
}

fn integer<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find(
        ctx,
        |expr| matches!(expr, Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(_))),
    )
}

fn literal_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>, id: ExprId<'db>) {
    assert_eq!(W::infer_expr(ctx, id), InferTy::IntLiteral);
    assert_eq!(ctx.expr_ty(id), InferTy::IntLiteral);
}

#[test]
fn walk_port_returns_and_records_the_expression_type() {
    let (mut fixture, file) = TestDb::single_java("class A { int f() { return 7; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut real = context(db, file, 0);
    let id = integer(&real);
    literal_contract::<WorklistWalk>(&mut real, id);
    let mut mock = context(db, file, 0);
    mock.in_progress.record_expr(id, InferTy::IntLiteral);
    literal_contract::<PretypedWalk>(&mut mock, id);
}

fn body_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>, id: ExprId<'db>) {
    W::walk_body(ctx);
    assert_eq!(
        ctx.expr_ty(id),
        InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
    );
}

#[test]
fn walk_port_records_child_body_expression_types() {
    let (mut fixture, file) = TestDb::single_java("class A { boolean f() { return true; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut real = context(db, file, 0);
    let id = find(
        &real,
        |expr| matches!(expr, Expr::Literal(l) if matches!(l.kind, LiteralKind::Bool(true))),
    );
    body_contract::<WorklistWalk>(&mut real, id);
    let mut mock = context(db, file, 0);
    with_walk_script(
        WalkScript {
            walk_body: Some(|ctx| {
                let literal = find(
                    ctx,
                    |expr| matches!(expr, Expr::Literal(l) if matches!(l.kind, LiteralKind::Bool(true))),
                );
                ctx.in_progress.record_expr(
                    literal,
                    InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean)),
                );
            }),
            ..Default::default()
        },
        || body_contract::<PretypedWalk>(&mut mock, id),
    );
}

fn call_contract<'db, W: ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    arg: ExprId<'db>,
) {
    W::post_call_args(ctx, arg);
    assert!(ctx.in_progress.call_resolutions.get(arg).is_none());
    W::post_call_args(ctx, call);
    assert_eq!(
        ctx.expr_ty(call),
        InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Long))
    );
    let (_, member) = ctx.in_progress.call_resolutions.get(call).unwrap().unwrap();
    assert_eq!(member, 0);
}

#[test]
fn walk_port_completes_calls_and_ignores_non_calls() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { long pick(int x) { return x; } long f() { return pick(1); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut real = context(db, file, 1);
    let call = find(
        &real,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "pick"),
    );
    let arg = integer(&real);
    real.in_progress.record_expr(arg, InferTy::IntLiteral);
    call_contract::<WorklistWalk>(&mut real, call, arg);
    let mut mock = context(db, file, 1);
    mock.in_progress.record_expr(arg, InferTy::IntLiteral);
    with_walk_script(
        WalkScript {
            complete_call: Some(|ctx, expr| {
                if matches!(ctx.bwsm.body.exprs[expr], Expr::Call { .. }) {
                    let owner = vlie_declaration_index::resolve_type_id_from(
                        ctx.db,
                        ctx.func.file(ctx.db),
                        "",
                        "A",
                    )
                    .unwrap();
                    ctx.in_progress
                        .call_resolutions
                        .insert(expr, Some((owner, 0)));
                    ctx.in_progress.record_expr(
                        expr,
                        InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Long)),
                    );
                }
            }),
            ..Default::default()
        },
        || call_contract::<PretypedWalk>(&mut mock, call, arg),
    );
}

fn retype_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>, arg: ExprId<'db>) {
    let target = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let old = ctx.expr_ty(arg);
    assert!(W::retype_poly_argument_in_place(ctx, arg, target).is_none());
    assert_eq!(ctx.expr_ty(arg), old);
}

#[test]
fn walk_port_refuses_to_retype_a_non_poly_argument() {
    let (mut fixture, file) = TestDb::single_java("class A { int f() { return 1; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut real = context(db, file, 0);
    let arg = integer(&real);
    real.in_progress.record_expr(arg, InferTy::IntLiteral);
    retype_contract::<WorklistWalk>(&mut real, arg);
    let mut mock = context(db, file, 0);
    mock.in_progress.record_expr(arg, InferTy::IntLiteral);
    with_walk_script(
        WalkScript {
            retype_argument: Some(|_, _, _| None),
            ..Default::default()
        },
        || retype_contract::<PretypedWalk>(&mut mock, arg),
    );
}

fn operator_contract<'db, W: ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
) {
    let unknown = ctx.error_ty();
    ctx.in_progress.record_expr(receiver, unknown.clone());
    assert!(W::infer_operator_call(ctx, receiver, receiver, ConventionName::Plus, &[]).is_none());
    assert!(
        matches!(W::operator_callback_candidates(ctx, receiver, "plus", &[], receiver, &unknown), CallCandidates::Functions(c) if c.is_empty())
    );
}

#[test]
fn walk_port_unknown_receiver_has_no_operator_or_callback_candidate() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { missing } ");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut real = context(db, file, 0);
    let receiver = find(&real, |expr| matches!(expr, Expr::Path(_)));
    operator_contract::<WorklistWalk>(&mut real, receiver);
    let mut mock = context(db, file, 0);
    with_walk_script(
        WalkScript {
            operator_call: Some(|_, _, _, _, _| None),
            operator_candidates: Some(|_, _, _, _, _, _| CallCandidates::Functions(Vec::new())),
            ..Default::default()
        },
        || operator_contract::<PretypedWalk>(&mut mock, receiver),
    );
}

fn property_contract<'db, W: ExprWalk<'db>>(ctx: &InferenceContext<'db>) {
    assert!(W::most_specific_extension_property(ctx, &[], None, Type::new_error(ctx.db)).is_none());
}

#[test]
fn walk_port_empty_extension_candidates_select_nothing() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {} ");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0);
    property_contract::<WorklistWalk>(&ctx);
    with_walk_script(
        WalkScript {
            extension_property: Some(|_, candidates, _, _| {
                assert!(candidates.is_empty());
                None
            }),
            ..Default::default()
        },
        || property_contract::<PretypedWalk>(&ctx),
    );
}

fn implicit_parameter_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>) {
    let class = InnerClass::Local(0);
    assert!(W::record_implicit_it_at_class(ctx, class).is_none());
    assert!(!ctx.class_implicit_params.contains_key(&class));
}

#[test]
fn walk_port_outside_lambda_class_records_no_implicit_parameter() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { class Local }");
    fixture.seal_workspace();
    let db = fixture.db();
    implicit_parameter_contract::<WorklistWalk>(&mut context(db, file, 0));
    with_walk_script(
        WalkScript {
            implicit_parameter: Some(|_, _| None),
            ..Default::default()
        },
        || implicit_parameter_contract::<PretypedWalk>(&mut context(db, file, 0)),
    );
}

fn narrowing_contract<'db, W: ExprWalk<'db>>(ctx: &InferenceContext<'db>, id: ExprId<'db>) {
    let (positive, negative) = W::narrowings_of(ctx, id);
    assert!(positive.is_empty() && negative.is_empty());
}

#[test]
fn walk_port_literal_condition_has_no_local_narrowings() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() = true");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0);
    let id = find(
        &ctx,
        |expr| matches!(expr, Expr::Literal(l) if matches!(l.kind, LiteralKind::Bool(true))),
    );
    narrowing_contract::<WorklistWalk>(&ctx, id);
    with_walk_script(
        WalkScript {
            narrowings: Some(|_, _| (Vec::new(), Vec::new())),
            ..Default::default()
        },
        || narrowing_contract::<PretypedWalk>(&ctx, id),
    );
}

fn reference_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>, id: ExprId<'db>) {
    assert_eq!(
        W::infer_kotlin_callable_ref(ctx, id, None, None, "missing"),
        ctx.error_ty()
    );
}

#[test]
fn walk_port_unresolved_reference_has_error_type() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() = ::missing");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file, 0);
    let id = find(&ctx, |expr| matches!(expr, Expr::MethodRef { .. }));
    reference_contract::<WorklistWalk>(&mut ctx, id);
    let mut mock = context(db, file, 0);
    with_walk_script(
        WalkScript {
            callable_reference: Some(|ctx, _, _, _, name| {
                assert_eq!(name, "missing");
                ctx.error_ty()
            }),
            ..Default::default()
        },
        || reference_contract::<PretypedWalk>(&mut mock, id),
    );
}

#[test]
fn walk_script_restores_outer_response_after_nested_scope() {
    let (mut fixture, file) = TestDb::single_java("class A { int f() { return 7; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file, 0);
    let id = integer(&ctx);
    ctx.in_progress.record_expr(id, InferTy::IntLiteral);
    with_walk_script(
        WalkScript {
            infer_expr: Some(|_, _| InferTy::LongLiteral),
            ..Default::default()
        },
        || {
            assert_eq!(PretypedWalk::infer_expr(&mut ctx, id), InferTy::LongLiteral);
            let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_walk_script(
                    WalkScript {
                        infer_expr: Some(|_, _| InferTy::FloatLiteral),
                        ..Default::default()
                    },
                    || {
                        assert_eq!(
                            PretypedWalk::infer_expr(&mut ctx, id),
                            InferTy::FloatLiteral
                        );
                        panic!("interrupt nested script");
                    },
                )
            }));
            assert!(interrupted.is_err());
            assert_eq!(PretypedWalk::infer_expr(&mut ctx, id), InferTy::LongLiteral);
        },
    );
    literal_contract::<PretypedWalk>(&mut ctx, id);
}
