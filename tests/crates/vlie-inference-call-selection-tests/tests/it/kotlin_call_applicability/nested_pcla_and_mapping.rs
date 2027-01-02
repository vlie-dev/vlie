// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for nested-call solving (concrete, generic joined, branching `if` /
//! Elvis `?:`, joined lambda results) and PCLA postponed-variable conflict
//! detection (`extract_postponed_bindings`, `extract_postponed_from_expected`,
//! `ctx.pcla.argument_conflicts`) in `kotlin_call_applicability`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::state::NestedCall;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use crate::common::{StubWalk, find_expr, fn_ty, make_candidate, resolve_class};

use super::{
    class_method_context, error_ty, find_call, find_lambda, kotlin_db, kt_applied, kt_int,
    kt_nullable, kt_number, kt_string, kt_ty, kt_unit, top_level_candidates, top_level_fn_context,
    type_param_ty,
};

fn build_nested_box_call<'db>(
    db: &'db dyn vlie_salsa::Db,
    nested_expr: ExprId<'db>,
    owner: vlie_salsa::TypeId<'db>,
    bounds: Vec<Vec<Type<'db>>>,
) -> NestedCall<'db> {
    let t_var = type_param_ty(db, owner, 0, Nullability::NotNull);
    let box_t = kt_applied(db, "app", "Box", &[TypeArg::Invariant(t_var)]);
    NestedCall {
        call: nested_expr,
        owner,
        declared_bounds: bounds,
        pairs: Vec::new(),
        joined: Vec::new(),
        ret: box_t,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}

#[test]
fn concrete_parameter_solves_nested_generic_call_against_target_and_bounds() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T> anyBox(): Box<T> = Box()\n\
         fun <T : Number> numBox(): Box<T> = Box()\n\
         fun takeStrBox(b: Box<String>) {}\n\
         fun takeIntBox(b: Box<Int>) {}\n\
         fun caller() {\n\
             takeStrBox(anyBox())\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (outer_call, outer_args) = find_call(&ctx, "takeStrBox");
    let nested_expr = outer_args[0];
    let any_box_owner = top_level_candidates(&ctx, sf, "anyBox")[0]
        .type_params
        .as_ref()
        .expect("anyBox type_params")
        .owner;
    let num_box_owner = top_level_candidates(&ctx, sf, "numBox")[0]
        .type_params
        .as_ref()
        .expect("numBox type_params")
        .owner;
    let err = error_ty(d);
    let num_ty = kt_number(d);

    // 1. Unbounded nested call anyBox() fits concrete Box<String>.
    ctx.nested_calls.insert(
        nested_expr,
        build_nested_box_call(d, nested_expr, any_box_owner, vec![vec![]]),
    );
    let sel_any = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeStrBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_any.applicable().len(), 1);

    // 2. Bounded nested call numBox() (T : Number) fails concrete Box<String>, fits Box<Int>!
    ctx.nested_calls.insert(
        nested_expr,
        build_nested_box_call(d, nested_expr, num_box_owner, vec![vec![num_ty]]),
    );
    let sel_str_fail = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeStrBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert!(sel_str_fail.applicable().is_empty());

    let sel_int_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_int_ok.applicable().len(), 1);
}

#[test]
fn generic_parameter_joins_nested_call_and_enforces_inner_declared_bounds() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T : Number> numBox(): Box<T> = Box()\n\
         fun <R> combine(b: Box<R>, elem: R) {}\n\
         fun caller() {\n\
             combine(numBox(), 1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (outer_call, outer_args) = find_call(&ctx, "combine");
    let nested_expr = outer_args[0];
    let num_box_owner = top_level_candidates(&ctx, sf, "numBox")[0]
        .type_params
        .as_ref()
        .expect("numBox type_params")
        .owner;
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let num_ty = kt_number(d);
    let err = error_ty(d);

    ctx.nested_calls.insert(
        nested_expr,
        build_nested_box_call(d, nested_expr, num_box_owner, vec![vec![num_ty]]),
    );

    // elem = Int => R = Int => inner T = Int satisfies T : Number -> applicable!
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "combine"),
        outer_call,
        &[InferTy::Resolved(err), InferTy::Resolved(int_ty)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    // elem = String => R = String => inner T = String violates T : Number -> rejected!
    let sel_fail = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "combine"),
        outer_call,
        &[InferTy::Resolved(err), InferTy::Resolved(str_ty)],
        &outer_args,
        &[],
    );
    assert!(sel_fail.applicable().is_empty());
}

#[test]
fn branching_if_argument_with_nested_call_checks_all_leaves_against_concrete_target() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T : Number> numBox(): Box<T> = Box()\n\
         fun takeIntBox(b: Box<Int>) {}\n\
         fun takeStrBox(b: Box<String>) {}\n\
         fun caller(cond: Boolean, other: Box<Int>) {\n\
             takeIntBox(if (cond) numBox() else other)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (outer_call, outer_args) = find_call(&ctx, "takeIntBox");
    let if_expr = outer_args[0];
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[if_expr]
    else {
        panic!("expected if-else expression");
    };
    let num_box_owner = top_level_candidates(&ctx, sf, "numBox")[0]
        .type_params
        .as_ref()
        .expect("numBox owner")
        .owner;
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let num_ty = kt_number(d);
    let box_int = kt_applied(d, "app", "Box", &[TypeArg::Invariant(int_ty)]);
    let box_str = kt_applied(d, "app", "Box", &[TypeArg::Invariant(str_ty)]);
    let err = error_ty(d);

    ctx.nested_calls.insert(
        then_branch,
        build_nested_box_call(d, then_branch, num_box_owner, vec![vec![num_ty]]),
    );

    // 1. Both leaves fit Box<Int> (numBox() solves T = Int, `other` is Box<Int>) -> applicable!
    ctx.in_progress
        .record_expr(else_branch, InferTy::Resolved(box_int));
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    // 2. Non-nested `else` leaf has incompatible Box<String> -> rejected for takeIntBox!
    ctx.in_progress
        .record_expr(else_branch, InferTy::Resolved(box_str));
    let sel_bad_else = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert!(sel_bad_else.applicable().is_empty());

    // 3. Nested `then` leaf fails T : Number for Box<String> even though `else` is Box<String> -> rejected!
    let sel_bad_then = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeStrBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert!(sel_bad_then.applicable().is_empty());

    // 4. Non-nested `else` leaf with Error type recovers while valid nested leaf passes!
    ctx.in_progress
        .record_expr(else_branch, InferTy::Resolved(err));
    let sel_err_leaf = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_err_leaf.applicable().len(), 1);
}

#[test]
fn elvis_branch_argument_widens_lhs_target_to_nullable_and_checks_rhs_nested_call() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T : Number> numBox(): Box<T> = Box()\n\
         fun takeIntBox(b: Box<Int>) {}\n\
         fun caller(maybe: Box<Int>?) {\n\
             takeIntBox(maybe ?: numBox())\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (outer_call, outer_args) = find_call(&ctx, "takeIntBox");
    let elvis_expr = outer_args[0];
    let Expr::Elvis {
        expr: lhs,
        fallback: rhs,
    } = ctx.bwsm.body.exprs[elvis_expr]
    else {
        panic!("expected Elvis expression");
    };
    let num_box_owner = top_level_candidates(&ctx, sf, "numBox")[0]
        .type_params
        .as_ref()
        .expect("numBox owner")
        .owner;
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let num_ty = kt_number(d);
    let box_tid = resolve_class(d, "app", "Box");
    let nullable_box_int = Type::new(
        d,
        TypeKind::Applied {
            base: box_tid,
            args: [TypeArg::Invariant(int_ty)].into(),
            outer: None,
        },
        Nullability::Nullable,
    );
    let nullable_box_str = Type::new(
        d,
        TypeKind::Applied {
            base: box_tid,
            args: [TypeArg::Invariant(str_ty)].into(),
            outer: None,
        },
        Nullability::Nullable,
    );
    let err = error_ty(d);

    ctx.nested_calls.insert(
        rhs,
        build_nested_box_call(d, rhs, num_box_owner, vec![vec![num_ty]]),
    );

    // Elvis LHS is Box<Int>? and `nullable_target == true` widens formal Box<Int> to Box<Int>? -> applicable!
    ctx.in_progress
        .record_expr(lhs, InferTy::Resolved(nullable_box_int));
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    // Elvis LHS is Box<String>? which is NOT assignable to Box<Int>? -> rejected!
    ctx.in_progress
        .record_expr(lhs, InferTy::Resolved(nullable_box_str));
    let sel_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntBox"),
        outer_call,
        &[InferTy::Resolved(err)],
        &outer_args,
        &[],
    );
    assert!(sel_bad.applicable().is_empty());
}

#[test]
fn branching_argument_with_type_param_leaf_uses_lenient_checker() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T> anyBox(): Box<T> = Box()\n\
         class Scope<U, V> {\n\
             fun takeV(x: V) {}\n\
             fun caller(cond: Boolean, u: U) {\n\
                 takeV(if (cond) anyBox() else u)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = class_method_context(d, sf, "app", "Scope", "caller");
    let scope_tid = resolve_class(d, "app", "Scope");
    let u_ty = type_param_ty(d, scope_tid, 0, Nullability::NotNull);
    let v_ty = type_param_ty(d, scope_tid, 1, Nullability::NotNull);
    let (outer_call, outer_args) = find_call(&ctx, "takeV");
    let if_expr = outer_args[0];
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[if_expr]
    else {
        panic!("expected if-else");
    };
    let unwrap_block = |expr| match &ctx.bwsm.body.exprs[expr] {
        Expr::Block {
            tail: Some(tail), ..
        } => *tail,
        _ => expr,
    };
    let then_leaf = unwrap_block(then_branch);
    let else_leaf = unwrap_block(else_branch);
    let any_box_owner = top_level_candidates(&ctx, sf, "anyBox")[0]
        .type_params
        .as_ref()
        .expect("owner")
        .owner;
    let t_var = type_param_ty(d, any_box_owner, 0, Nullability::NotNull);
    // Nested call returns bare T so it can match V.
    ctx.nested_calls.insert(
        then_leaf,
        NestedCall {
            call: then_leaf,
            owner: any_box_owner,
            declared_bounds: vec![vec![]],
            pairs: Vec::new(),
            joined: Vec::new(),
            ret: t_var,
            throws: Vec::new(),
            exact: Vec::new(),
            recorded: Vec::new(),
            pending: Vec::new(),
        },
    );
    ctx.in_progress
        .record_expr(else_leaf, InferTy::Resolved(u_ty));

    let take_v = make_candidate(ResolvedName::Error, "takeV", vec![v_ty], kt_unit(d));
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![take_v],
        outer_call,
        &[InferTy::Resolved(error_ty(d))],
        &outer_args,
        &[],
    );
    // TypeParam leaf `u` uses lenient checker and passes against `V` alongside nested call leaf.
    assert_eq!(sel.applicable().len(), 1);
}

#[test]
fn generic_parameter_joins_branching_and_lambda_nested_calls() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T : Number> numBox(): Box<T> = Box()\n\
         fun <R> takeBranch(b: Box<R>, witness: R) {}\n\
         fun <R> takeProducer(f: () -> Box<R>, witness: R) {}\n\
         fun caller(cond: Boolean, other: Box<Int>) {\n\
             takeBranch(if (cond) numBox() else other, 1)\n\
             takeProducer({ numBox() }, 1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let num_box_owner = top_level_candidates(&ctx, sf, "numBox")[0]
        .type_params
        .as_ref()
        .expect("numBox owner")
        .owner;
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let num_ty = kt_number(d);
    let box_int = kt_applied(d, "app", "Box", &[TypeArg::Invariant(int_ty)]);
    let err = error_ty(d);

    // 1. Joined branching argument in generic parameter.
    let (branch_call, branch_args) = find_call(&ctx, "takeBranch");
    let if_expr = branch_args[0];
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[if_expr]
    else {
        panic!("expected if-else");
    };
    ctx.nested_calls.insert(
        then_branch,
        build_nested_box_call(d, then_branch, num_box_owner, vec![vec![num_ty]]),
    );
    ctx.in_progress
        .record_expr(else_branch, InferTy::Resolved(box_int));

    let sel_branch_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeBranch"),
        branch_call,
        &[InferTy::Resolved(err), InferTy::Resolved(int_ty)],
        &branch_args,
        &[],
    );
    assert_eq!(sel_branch_ok.applicable().len(), 1);

    let sel_branch_fail = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeBranch"),
        branch_call,
        &[InferTy::Resolved(err), InferTy::Resolved(str_ty)],
        &branch_args,
        &[],
    );
    assert!(sel_branch_fail.applicable().is_empty());

    // 2. Joined lambda result containing a nested call in generic parameter.
    let (prod_call, prod_args) = find_call(&ctx, "takeProducer");
    let lambda_expr = find_lambda(&ctx);
    let inner_num_box = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "numBox"),
    );
    // Ensure we grab the numBox inside the lambda (second numBox in source order).
    let num_boxes = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "numBox"),
    );
    let lambda_inner_call = *num_boxes.last().unwrap_or(&inner_num_box);
    ctx.nested_calls.insert(
        lambda_inner_call,
        build_nested_box_call(d, lambda_inner_call, num_box_owner, vec![vec![num_ty]]),
    );
    ctx.kotlin_joined_lambda_results
        .insert(lambda_expr, vec![Some(lambda_inner_call)]);
    let fn_err = fn_ty(d, None, &[], err, false);

    let sel_lambda_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeProducer"),
        prod_call,
        &[InferTy::Resolved(fn_err), InferTy::Resolved(int_ty)],
        &prod_args,
        &[],
    );
    assert_eq!(sel_lambda_ok.applicable().len(), 1);

    let sel_lambda_fail = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeProducer"),
        prod_call,
        &[InferTy::Resolved(fn_err), InferTy::Resolved(str_ty)],
        &prod_args,
        &[],
    );
    assert!(sel_lambda_fail.applicable().is_empty());
}

#[test]
fn pcla_postponed_param_conflicts_reject_incompatible_concrete_argument() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun placeholder() {}\n\
         fun caller() { placeholder() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, _) = find_call(&ctx, "placeholder");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);
    let unit = kt_unit(d);

    // Register a PCLA builder-receiver inference variable fixed to `String` via an upper bound.
    let var_id = ctx.pcla.variable(call_id, 0);
    ctx.pcla.record(
        d,
        var_id,
        Bound::upper(str_ty, BoundSource::Receiver),
        call_id,
    );
    let pcla_ty = Type::new(
        d,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    // Candidate parameter contains the postponed variable: `add(x: T_pcla)`.
    let add_cand = make_candidate(ResolvedName::Error, "add", vec![pcla_ty], unit);

    // Passing String adds `String <: T_pcla` which is consistent with `T_pcla <: String`.
    let sel_ok = KotlinSelection::among::<StubWalk>(&ctx, vec![add_cand.clone()], &[str_ty], &[]);
    assert_eq!(sel_ok.applicable().len(), 1);

    // Passing Int adds `Int <: T_pcla`, conflicting with `T_pcla <: String` in `argument_conflicts`!
    let sel_conflict = KotlinSelection::among::<StubWalk>(&ctx, vec![add_cand], &[int_ty], &[]);
    assert!(sel_conflict.applicable().is_empty());
}

#[test]
fn pcla_postponed_argument_conflicts_with_concrete_expected_parameter() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         class Sub : Base()\n\
         class Other\n\
         fun takeBase(b: Base) {}\n\
         fun takeOther(o: Other) {}\n\
         fun caller() { takeBase(Sub()) }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, _) = find_call(&ctx, "takeBase");
    let sub_ty = kt_ty(d, "app", "Sub");

    // Register PCLA variable with lower bound `Sub <: T_pcla`.
    let var_id = ctx.pcla.variable(call_id, 0);
    ctx.pcla.record(
        d,
        var_id,
        Bound::lower(sub_ty, BoundSource::Receiver),
        call_id,
    );
    let pcla_ty = Type::new(
        d,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    // Passing `T_pcla` to `takeBase(Base)` extracts `T_pcla <: Base`; consistent with `Sub <: T_pcla`.
    let sel_ok = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeBase"),
        &[pcla_ty],
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    // Passing `T_pcla` to `takeOther(Other)` extracts `T_pcla <: Other`; conflicts with `Sub <: T_pcla`!
    let sel_conflict = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeOther"),
        &[pcla_ty],
        &[],
    );
    assert!(sel_conflict.applicable().is_empty());
}

#[test]
fn pcla_conflict_ignored_when_existing_body_system_is_already_inconsistent() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeInt(x: Int) {}\n\
         fun caller() { takeInt(1) }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, _) = find_call(&ctx, "takeInt");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);

    // Seed an already-inconsistent PCLA variable (String <: V and V <: Int).
    let var_id = ctx.pcla.variable(call_id, 0);
    ctx.pcla.record(
        d,
        var_id,
        Bound::lower(str_ty, BoundSource::Receiver),
        call_id,
    );
    ctx.pcla.record(
        d,
        var_id,
        Bound::upper(int_ty, BoundSource::Receiver),
        call_id,
    );
    let pcla_ty = Type::new(
        d,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    // An already-erroneous prior body statement must not make subsequent calls inapplicable.
    let sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeInt"),
        &[pcla_ty],
        &[],
    );
    assert_eq!(sel.applicable().len(), 1);
}

#[test]
fn pcla_skipped_for_nullable_mismatch_checked_before_postponed_extraction() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeNonNull(s: String) {}\n\
         fun caller() { takeNonNull(\"a\") }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let s_null = kt_nullable(d, "kotlin", "String");

    let sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeNonNull"),
        &[s_null],
        &[],
    );
    assert!(sel.applicable().is_empty());
}
