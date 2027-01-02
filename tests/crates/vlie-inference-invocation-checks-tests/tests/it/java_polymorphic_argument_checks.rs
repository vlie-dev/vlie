// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_invocation_checks::java_polymorphic_argument_checks`.

use std::cell::RefCell;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::ExprWalk;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_flow_facts::NarrowingVec;
use vlie_inference_invocation_checks::java_polymorphic_argument_checks::check_polymorphic_arguments;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{add_java_lang_stubs, applied_ty, context_for, find_expr, resolve_class};

thread_local! {
    static RETYPED_CALLS: RefCell<Vec<(u32, bool)>> = const { RefCell::new(Vec::new()) };
    static RETURN_NONE: RefCell<bool> = const { RefCell::new(false) };
}

#[derive(Copy, Clone)]
struct RecordingWalk;

impl<'db> ExprWalk<'db> for RecordingWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        ctx.error_ty()
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {}

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg_id: ExprId<'db>,
        target: Type<'db>,
    ) -> Option<Type<'db>> {
        let is_object = matches!(
            target.kind(ctx.db),
            TypeKind::Applied { base, .. }
                if base.fqn(ctx.db).package.as_str() == "java.lang"
                    && base.fqn(ctx.db).class_path.as_ref() == ["Object"]
        );
        RETYPED_CALLS.with(|log| {
            log.borrow_mut()
                .push((arg_id.into_raw().into_u32(), is_object));
        });
        if RETURN_NONE.with(|flag| *flag.borrow()) {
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

fn reset_walk_log(return_none: bool) {
    RETYPED_CALLS.with(|log| log.borrow_mut().clear());
    RETURN_NONE.with(|flag| *flag.borrow_mut() = return_none);
}

fn take_walk_log() -> Vec<(u32, bool)> {
    RETYPED_CALLS.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

#[test]
fn empty_args_and_non_poly_arguments_do_not_invoke_retyping() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m(String s) {\n\
                 s;\n\
                 42;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let path = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    reset_walk_log(false);
    check_polymorphic_arguments::<RecordingWalk>(&mut ctx, &[]);
    check_polymorphic_arguments::<RecordingWalk>(&mut ctx, &[path, lit]);
    assert!(
        take_walk_log().is_empty(),
        "standalone non-poly arguments must not be retyped"
    );
}

#[test]
fn direct_diamond_poly_argument_is_closed_against_object_and_recorded() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {}\n\
         class C {\n\
             void m() {\n\
                 new Box<>();\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let diamond = find_expr(&ctx, |e| matches!(e, Expr::New { .. }));
    let object_ty = vlie_inference_context::utils::object_type(ctx.db, ctx.view);

    reset_walk_log(false);
    check_polymorphic_arguments::<RecordingWalk>(&mut ctx, &[diamond]);
    assert_eq!(take_walk_log(), vec![(diamond.into_raw().into_u32(), true)]);
    assert_eq!(ctx.expr_ty(diamond), InferTy::Resolved(object_ty));
}

#[test]
fn split_conditional_argument_retypes_each_poly_leaf_and_records_object_on_outer_conditional() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {}\n\
         class C {\n\
             void m(boolean c, String s) {\n\
                 c ? new Box<>() : s;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let cond = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    let diamond = find_expr(&ctx, |e| matches!(e, Expr::New { .. }));
    let path_s = find_expr(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "s"),
    );
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let object_ty = vlie_inference_context::utils::object_type(ctx.db, ctx.view);
    ctx.in_progress
        .record_expr(path_s, InferTy::Resolved(string_ty));
    let box_id = resolve_class(ctx.db, "", "Box");
    ctx.nested_calls.insert(
        diamond,
        vlie_inference_context::state::NestedCall {
            call: diamond,
            owner: box_id,
            declared_bounds: vec![vec![]],
            pairs: Vec::new(),
            recorded: Vec::new(),
            exact: Vec::new(),
            ret: object_ty,
            throws: Vec::new(),
            joined: Vec::new(),
            pending: Vec::new(),
        },
    );

    reset_walk_log(false);
    check_polymorphic_arguments::<RecordingWalk>(&mut ctx, &[cond]);
    assert_eq!(take_walk_log(), vec![(diamond.into_raw().into_u32(), true)]);
    assert_eq!(ctx.expr_ty(diamond), InferTy::Resolved(object_ty));
    assert_eq!(
        ctx.expr_ty(cond),
        InferTy::Resolved(object_ty),
        "split reference conditional with poly arm must record Object"
    );
}

#[test]
fn split_conditional_does_not_record_error_when_java_lang_object_is_unavailable() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {}\n\
         class C {\n\
             void m(boolean c) {\n\
                 c ? new Box<>() : new Box<>();\n\
             }\n\
         }",
    );
    // Deliberately omit java.lang.Object so object_type returns Error.
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let cond = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    let box_id = resolve_class(ctx.db, "", "Box");
    let err_ty = Type::new_error(ctx.db);
    for diamond in crate::common::find_all_exprs(&ctx, |e| matches!(e, Expr::New { .. })) {
        ctx.nested_calls.insert(
            diamond,
            vlie_inference_context::state::NestedCall {
                call: diamond,
                owner: box_id,
                declared_bounds: vec![vec![]],
                pairs: Vec::new(),
                recorded: Vec::new(),
                exact: Vec::new(),
                ret: err_ty,
                throws: Vec::new(),
                joined: Vec::new(),
                pending: Vec::new(),
            },
        );
    }

    reset_walk_log(true);
    check_polymorphic_arguments::<RecordingWalk>(&mut ctx, &[cond]);
    assert_eq!(
        take_walk_log().len(),
        2,
        "both diamond leaves should still be offered to retyping"
    );
    assert!(
        matches!(ctx.expr_ty(cond), InferTy::Resolved(t) if t.has_error(ctx.db)),
        "outer split conditional must not record an Error Object type"
    );
}
