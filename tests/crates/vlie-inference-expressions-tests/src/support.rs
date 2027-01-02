// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory contexts and resolved inputs shared by owner tests.

use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, LiteralKind};
use vlie_inference_context::InferenceContext;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_salsa::TestDb;
use vlie_test_mocks::inference::body_context;
use vlie_type_model::{Nullability, Type, TypeKind};

pub(super) fn kt(source: &str, check: impl for<'db> FnOnce(InferenceContext<'db>)) {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    check(body_context(db, func));
}

pub(super) fn java(source: &str, check: impl for<'db> FnOnce(InferenceContext<'db>)) {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    check(body_context(db, func));
}

pub(super) fn expr<'db>(
    ctx: &InferenceContext<'db>,
    matches: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches(e))
        .expect("expression")
        .0
}

pub(super) fn int_literal<'db>(ctx: &InferenceContext<'db>, n: i64) -> ExprId<'db> {
    expr(
        ctx,
        |e| matches!(e, Expr::Literal(lit) if lit.kind == LiteralKind::Int(n)),
    )
}

pub(super) fn call<'a, 'db>(id: ExprId<'db>, name: &'a str) -> ReceiverCall<'a, 'db> {
    ReceiverCall {
        expr_id: id,
        method_name: name,
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    }
}

pub(super) fn kinds(ctx: &InferenceContext<'_>) -> Vec<DiagnosticKind> {
    ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect()
}

pub(super) fn class_id<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
) -> vlie_salsa::TypeId<'db> {
    vlie_declaration_index::resolve_type_id_in_view(ctx.db, ctx.view, package, name)
        .expect("test class declaration")
}

pub(super) fn class<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class_id(ctx, package, name),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}
