// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `delegated_class_type`, `report_resource_not_auto_closeable`,
//! and `retype_and_record_poly_argument`.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::ExprWalk;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_flow_facts::NarrowingVec;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::{
    delegated_class_type, report_resource_not_auto_closeable, retype_and_record_poly_argument,
};
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, resolve_class,
};

#[derive(Copy, Clone)]
struct SpeculativeReturnWalk;

impl<'db> ExprWalk<'db> for SpeculativeReturnWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        ctx.error_ty()
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {}

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg_id: ExprId<'db>,
        target: Type<'db>,
    ) -> Option<Type<'db>> {
        // Emit a speculative diagnostic to prove retype_and_record_poly_argument discards it.
        ctx.in_progress.diagnostics.push(Diagnostic::new(
            DiagnosticKind::TypeMismatch,
            ctx.expr_diagnostic_range(arg_id),
        ));
        if target.has_error(ctx.db) {
            None
        } else {
            Some(target)
        }
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {}

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: vlie_name_resolution::ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        None
    }

    fn infer_kotlin_callable_ref(
        ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&vlie_item_tree::TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        ctx.error_ty()
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: vlie_hir_queries::InnerClass,
    ) -> Option<vlie_hir_queries::ParameterlessLambda<'db>> {
        None
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        _names: &[vlie_name_resolution::ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<vlie_name_resolution::ResolvedName<'db>> {
        None
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        CallCandidates::Functions(Vec::new())
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        (NarrowingVec::new(), NarrowingVec::new())
    }
}

// ── delegated_class_type ───────────────────────────────────────────────────

#[test]
fn delegated_class_type_returns_identity_args_for_this_and_resolved_super_for_super_delegation() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base<B>(b: B)\n\
         class Derived<T> : Base<String> {\n\
             constructor(x: T) : super(\"\")\n\
             constructor() : this(null as T)\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let base_id = resolve_class(db.db(), "", "Base");
    let derived_id = resolve_class(db.db(), "", "Derived");
    let string_id = resolve_class(db.db(), "kotlin", "String");

    // Constructor 0 delegates to `super("")` -> `Base<String>`.
    let ctx_super = context_for(db.db(), sf, 1, 0);
    let super_call = ctx_super
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| ctx_super.bwsm.body.delegated_class(id).map(|_| id))
        .expect("expected delegated super call");
    let super_ty =
        delegated_class_type(&ctx_super, super_call).expect("super delegation resolves to Base");
    assert!(matches!(
        super_ty.kind(ctx_super.db),
        TypeKind::Applied { base, args, .. }
            if *base == base_id
                && args.len() == 1
                && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(ctx_super.db), TypeKind::Applied { base, .. } if *base == string_id))
    ));

    // Constructor 1 delegates to `this(...)` -> `Derived<T>` with identity TypeParam argument.
    let ctx_this = context_for(db.db(), sf, 1, 1);
    let this_call = ctx_this
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| ctx_this.bwsm.body.delegated_class(id).map(|_| id))
        .expect("expected delegated this call");
    let this_ty =
        delegated_class_type(&ctx_this, this_call).expect("this delegation resolves to Derived<T>");
    assert!(matches!(
        this_ty.kind(ctx_this.db),
        TypeKind::Applied { base, args, .. }
            if *base == derived_id
                && args.len() == 1
                && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(ctx_this.db), TypeKind::TypeParam { owner, index: 0 } if *owner == derived_id))
    ));

    // Non-delegated expression yields None.
    let lit = find_expr(&ctx_super, |e| matches!(e, Expr::Literal(_)));
    assert!(delegated_class_type(&ctx_super, lit).is_none());
}

// ── report_resource_not_auto_closeable ─────────────────────────────────────

#[test]
fn report_resource_not_auto_closeable_emits_j08015_for_non_autocloseable_and_skips_valid() {
    let (mut db, sf) = TestDb::single_java(
        "class Good implements AutoCloseable { public void close() {} }\n\
         class Bad { public void close() {} }\n\
         class Use<T extends AutoCloseable, U> {\n\
             void m(Good g, Bad b) {\n\
                 try (Good r = g) {}\n\
                 g.close();\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);

    let close_expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| ctx.bwsm.source_map.resource_close(&id).map(|_| id))
        .expect("expected synthesized resource close expression");
    let normal_call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            (matches!(expr, Expr::Call { method_name, .. } if method_name == "close")
                && ctx.bwsm.source_map.resource_close(&id).is_none())
            .then_some(id)
        })
        .expect("expected non-resource close call");

    let good_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Good"),
        &[],
        Nullability::Unknown,
    );
    let bad_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Bad"),
        &[],
        Nullability::Unknown,
    );
    let use_id = resolve_class(ctx.db, "", "Use");
    let t_closeable = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: use_id,
            index: 0,
        },
        Nullability::Unknown,
    );
    let u_unbounded = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: use_id,
            index: 1,
        },
        Nullability::Unknown,
    );
    let int_ty = Type::new(
        ctx.db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );

    // Non-resource call returns false even for Bad.
    assert!(!report_resource_not_auto_closeable(
        &mut ctx,
        normal_call,
        bad_ty
    ));
    // AutoCloseable class, AutoCloseable-bounded type variable, and Error type return false.
    assert!(!report_resource_not_auto_closeable(
        &mut ctx, close_expr, good_ty
    ));
    assert!(!report_resource_not_auto_closeable(
        &mut ctx,
        close_expr,
        t_closeable
    ));
    let err_ty = Type::new_error(ctx.db);
    assert!(!report_resource_not_auto_closeable(
        &mut ctx, close_expr, err_ty
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Non-AutoCloseable class, primitive `int`, and unbounded type variable `U` emit J08015.
    assert!(report_resource_not_auto_closeable(
        &mut ctx, close_expr, bad_ty
    ));
    assert!(report_resource_not_auto_closeable(
        &mut ctx, close_expr, int_ty
    ));
    assert!(report_resource_not_auto_closeable(
        &mut ctx,
        close_expr,
        u_unbounded
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::ResourceNotAutoCloseable
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("Bad")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].args.as_ref(),
        &[SmolStr::new("int")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[2].args.as_ref(),
        &[SmolStr::new("U")]
    );
}

#[test]
fn report_resource_not_auto_closeable_returns_false_in_kotlin_or_when_autocloseable_missing() {
    let (mut jdb, jsf) = TestDb::single_java(
        "class Bad {}\n\
         class Use { void m(Bad b) { try (Bad r = b) {} } }",
    );
    // Deliberately omit java.lang.AutoCloseable.
    jdb.seal_workspace();
    let mut jctx = context_for(jdb.db(), jsf, 1, 0);
    let close_expr = jctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| jctx.bwsm.source_map.resource_close(&id).map(|_| id))
        .expect("expected resource close expr");
    let bad_ty = applied_ty(
        jctx.db,
        resolve_class(jctx.db, "", "Bad"),
        &[],
        Nullability::Unknown,
    );
    assert!(!report_resource_not_auto_closeable(
        &mut jctx, close_expr, bad_ty
    ));
    assert!(jctx.in_progress.diagnostics.is_empty());

    let (mut kdb, ksf) = TestDb::single_kotlin("fun f() { 1 }");
    add_kotlin_stdlib_stubs(&mut kdb);
    kdb.seal_workspace();
    let mut kctx = context_for(kdb.db(), ksf, 0, 0);
    let lit = find_expr(&kctx, |e| matches!(e, Expr::Literal(_)));
    let kt_int = applied_ty(
        kctx.db,
        resolve_class(kctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    assert!(!report_resource_not_auto_closeable(&mut kctx, lit, kt_int));
}

// ── retype_and_record_poly_argument ────────────────────────────────────────

#[test]
fn retype_and_record_poly_argument_discards_speculative_diags_and_skips_recording_if_expr() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {}\n\
         class C {\n\
             void m(boolean c) {\n\
                 new Box<>();\n\
                 c ? new Box<>() : new Box<>();\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let diamond = find_expr(&ctx, |e| matches!(e, Expr::New { .. }));
    let if_expr = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );

    // Preexisting diagnostic must survive truncation, while speculative diagnostic is discarded.
    ctx.in_progress.diagnostics.push(Diagnostic::new(
        DiagnosticKind::LossyConversion,
        ctx.expr_diagnostic_range(diamond),
    ));

    // When walk returns None, returns None and preserves only preexisting diagnostics.
    let err_ty = Type::new_error(ctx.db);
    let none_res =
        retype_and_record_poly_argument::<SpeculativeReturnWalk>(&mut ctx, diamond, err_ty);
    assert!(none_res.is_none());
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert!(matches!(ctx.expr_ty(diamond), InferTy::Resolved(t) if t.has_error(ctx.db)));

    // Non-If expression records retyped type and discards speculative diagnostic.
    let ok_res =
        retype_and_record_poly_argument::<SpeculativeReturnWalk>(&mut ctx, diamond, string_ty);
    assert_eq!(ok_res, Some(string_ty));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(ctx.expr_ty(diamond), InferTy::Resolved(string_ty));

    // Expr::If returns Some(target) without overwriting expr_ty via record_retyped_poly_arg.
    let if_res =
        retype_and_record_poly_argument::<SpeculativeReturnWalk>(&mut ctx, if_expr, string_ty);
    assert_eq!(if_res, Some(string_ty));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert!(matches!(ctx.expr_ty(if_expr), InferTy::Resolved(t) if t.has_error(ctx.db)));
}
