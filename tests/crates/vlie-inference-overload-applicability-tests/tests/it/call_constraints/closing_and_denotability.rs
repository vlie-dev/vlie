// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `close`, `Closing`, `Kept`, and denotability via `solve` across all
//! `TypeKind` shapes, inference variable chains and cycles, captured type
//! retention/projection/cycles, compound types, and memoized DAG sharing.

use vlie_declaration_index::declared_nested_type_id;
use vlie_inference_constraints::{CompletionMode, InferenceSession};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_inference_overload_applicability::call_constraints::{
    Closing, Kept, Problem, close, solve,
};
use vlie_salsa::Db;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind,
};

use super::{
    body_exprs, cap_ty, contra, cov, ext_fn_ty, flex_ty, fn_ty, inter_ty, inv, japp, java_ctx,
    java_db, jcls, kapp, kcls, kotlin_ctx, kotlin_db, tparam,
};
use crate::common::{applied_ty, array_ty, prim_ty, resolve_class, unit_ty};

fn kept_default<'a, 'db>(object: Type<'db>) -> Kept<'a, 'db> {
    Kept {
        object,
        captures: &[],
        expressions: true,
        all: false,
    }
}

fn close_fresh<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    kept: &Kept<'_, 'db>,
    ty: Type<'db>,
) -> Type<'db> {
    close(db, sess, kept, ty, &mut Closing::default())
}

#[test]
fn close_returns_ground_leaf_types_unchanged() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let owner = resolve_class(db, "test", "Helper");
    let kept = kept_default(obj);

    let leaves = [
        jcls(db, "java.lang", "String"),
        prim_ty(db, PrimitiveType::Int),
        unit_ty(db),
        Type::new_error(db),
        Type::null_type(db),
        Type::new_never(db, Nullability::NotNull),
        tparam(db, owner, 0, Nullability::Unknown),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(7),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
    ];
    for leaf in leaves {
        assert_eq!(close_fresh(db, &sess, &kept, leaf), leaf);
    }
}

#[test]
fn close_infer_var_fixed_chained_compound_and_occurrence_nullability() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s_nn = applied_ty(
        db,
        resolve_class(db, "java.lang", "String"),
        &[],
        Nullability::NotNull,
    );
    let s_null = s_nn.or_null(db);
    let s_plat = s_nn.with_top_nullability(db, Nullability::Unknown);
    let never_nn = Type::new_never(db, Nullability::NotNull);

    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    let c = sess.new_var(InferVarFlavour::Invocation);
    let d = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb, vc, vd) = (
        sess.var_type(db, a),
        sess.var_type(db, b),
        sess.var_type(db, c),
        sess.var_type(db, d),
    );
    sess.fix(db, &JavaPolicy, a, vb);
    sess.fix(db, &JavaPolicy, b, s_nn);
    sess.fix(db, &JavaPolicy, c, japp(db, "test", "Box", &[inv(va)]));
    sess.fix(db, &JavaPolicy, d, never_nn);

    let kept = kept_default(obj);
    assert_eq!(close_fresh(db, &sess, &kept, va), s_nn);
    assert_eq!(close_fresh(db, &sess, &kept, va.or_null(db)), s_null);
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            va.with_top_nullability(db, Nullability::Unknown)
        ),
        s_plat
    );
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            vd.with_top_nullability(db, Nullability::Unknown)
        ),
        never_nn
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, vc),
        japp(db, "test", "Box", &[inv(s_nn)])
    );
}

#[test]
fn close_infer_var_unfixed_foreign_and_cyclic() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let err = Type::new_error(db);
    let kept = kept_default(obj);

    let open = sess.new_var(InferVarFlavour::Invocation);
    let open_ty = sess.var_type(db, open);
    assert_eq!(close_fresh(db, &sess, &kept, open_ty), err);
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(open_ty)])),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[cov(open_ty)])),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            japp(db, "test", "Box", &[contra(open_ty)])
        ),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(err)])),
        japp(db, "test", "Box", &[inv(err)])
    );

    let foreign = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(999),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    assert_eq!(close_fresh(db, &sess, &kept, foreign), foreign);

    let cyc_a = sess.new_var(InferVarFlavour::Invocation);
    let cyc_b = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb) = (sess.var_type(db, cyc_a), sess.var_type(db, cyc_b));
    sess.fix(db, &JavaPolicy, cyc_a, vb);
    sess.fix(db, &JavaPolicy, cyc_b, va);
    assert_eq!(close_fresh(db, &sess, &kept, va), err);

    let self_box = sess.new_var(InferVarFlavour::Invocation);
    let vs = sess.var_type(db, self_box);
    sess.fix(
        db,
        &JavaPolicy,
        self_box,
        japp(db, "test", "Box", &[inv(vs)]),
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, vs),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
}

#[test]
fn close_captured_kept_by_all_captures_and_expressions_flags() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let num = jcls(db, "java.lang", "Number");
    let box_cls = resolve_class(db, "test", "Box");

    let arg_cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );
    let recv_cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Receiver,
        Nullability::Unknown,
    );
    let expr_cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Expression(1),
        Nullability::Unknown,
    );

    let keep_all = Kept {
        object: obj,
        captures: &[],
        expressions: false,
        all: true,
    };
    assert_eq!(close_fresh(db, &sess, &keep_all, arg_cap), arg_cap);
    assert_eq!(close_fresh(db, &sess, &keep_all, recv_cap), recv_cap);
    assert_eq!(close_fresh(db, &sess, &keep_all, expr_cap), expr_cap);

    let keep_explicit = Kept {
        object: obj,
        captures: &[recv_cap],
        expressions: false,
        all: false,
    };
    assert_eq!(close_fresh(db, &sess, &keep_explicit, recv_cap), recv_cap);
    assert_eq!(close_fresh(db, &sess, &keep_explicit, arg_cap), num);
    assert_eq!(close_fresh(db, &sess, &keep_explicit, expr_cap), num);

    let keep_expr = kept_default(obj);
    assert_eq!(close_fresh(db, &sess, &keep_expr, expr_cap), expr_cap);
    assert_eq!(close_fresh(db, &sess, &keep_expr, arg_cap), num);

    let kept_in_applied = Kept {
        object: obj,
        captures: &[arg_cap],
        expressions: true,
        all: false,
    };
    let pair_caps = japp(db, "test", "Pair", &[inv(expr_cap), inv(arg_cap)]);
    assert_eq!(
        close_fresh(db, &sess, &kept_in_applied, pair_caps),
        pair_caps
    );
}

#[test]
fn close_kept_capture_with_infer_var_closes_bounds_and_breaks_cycles() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_cls = resolve_class(db, "test", "Box");

    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb) = (sess.var_type(db, a), sess.var_type(db, b));
    sess.fix(db, &JavaPolicy, a, s);
    sess.fix(db, &JavaPolicy, b, i);

    let cap_with_vars = cap_ty(
        db,
        box_cls,
        0,
        japp(db, "test", "Box", &[inv(va)]),
        Some(vb),
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );
    let expected_cap = cap_ty(
        db,
        box_cls,
        0,
        japp(db, "test", "Box", &[inv(s)]),
        Some(i),
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );
    let keep_all = Kept {
        object: obj,
        captures: &[],
        expressions: true,
        all: true,
    };
    assert_eq!(
        close_fresh(db, &sess, &keep_all, cap_with_vars),
        expected_cap
    );
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &keep_all,
            japp(db, "test", "Box", &[inv(cap_with_vars)])
        ),
        japp(db, "test", "Box", &[inv(expected_cap)])
    );

    let mut cyclic_closing = Closing::default();
    cyclic_closing.captures.push(cap_with_vars);
    assert_eq!(
        close(db, &sess, &keep_all, cap_with_vars, &mut cyclic_closing),
        obj
    );
}

#[test]
fn close_non_kept_capture_projects_to_star_covariant_contravariant_and_error() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let num = jcls(db, "java.lang", "Number");
    let i = jcls(db, "java.lang", "Integer");
    let box_cls = resolve_class(db, "test", "Box");
    let kept = kept_default(obj);

    let cap_obj = cap_ty(
        db,
        box_cls,
        0,
        obj,
        None,
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );
    let cap_num = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Argument(1),
        Nullability::Unknown,
    );
    let cap_super = cap_ty(
        db,
        box_cls,
        0,
        obj,
        Some(i),
        CaptureSite::Argument(2),
        Nullability::Unknown,
    );
    let open = sess.new_var(InferVarFlavour::Invocation);
    let cap_unfixed = cap_ty(
        db,
        box_cls,
        0,
        sess.var_type(db, open),
        None,
        CaptureSite::Argument(3),
        Nullability::Unknown,
    );

    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(cap_obj)])),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(cap_num)])),
        japp(db, "test", "Box", &[cov(num)])
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(cap_super)])),
        japp(db, "test", "Box", &[contra(i)])
    );
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            japp(db, "test", "Box", &[inv(cap_unfixed)])
        ),
        japp(db, "test", "Box", &[inv(Type::new_error(db))])
    );

    let holder = sess.new_var(InferVarFlavour::Invocation);
    sess.fix(db, &JavaPolicy, holder, cap_num);
    let v_holder = sess.var_type(db, holder);
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(v_holder)])),
        japp(db, "test", "Box", &[cov(num)])
    );
}

#[test]
fn close_kotlin_any_nullable_vs_non_null_capture_projection() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let sess = InferenceSession::new(ctx.view);
    let any_nn = kcls(db, "kotlin", "Any");
    let any_null = any_nn.or_null(db);
    let box_cls = resolve_class(db, "test", "Box");
    let kept = kept_default(any_null);

    let cap_any_null = cap_ty(
        db,
        box_cls,
        0,
        any_null,
        None,
        CaptureSite::Argument(0),
        Nullability::NotNull,
    );
    let cap_any_nn = cap_ty(
        db,
        box_cls,
        0,
        any_nn,
        None,
        CaptureSite::Argument(1),
        Nullability::NotNull,
    );

    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            kapp(db, "test", "Box", &[inv(cap_any_null)])
        ),
        kapp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            kapp(db, "test", "Box", &[inv(cap_any_nn)])
        ),
        kapp(db, "test", "Box", &[cov(any_nn)])
    );
}

#[test]
fn close_cyclic_captures_break_to_object_nullable_object_and_star() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let num = jcls(db, "java.lang", "Number");
    let self_cls = resolve_class(db, "test", "SelfBuilder");
    let pair_cls = resolve_class(db, "test", "Pair");
    let kept = kept_default(obj);

    let self_ph = Type::capture_self_placeholder(db, self_cls, 0);
    let self_upper = japp(db, "test", "SelfBuilder", &[inv(self_ph)]);
    let self_cap = Type::capture_group(
        db,
        self_cls,
        CaptureSite::Argument(0),
        &[CaptureBounds {
            index: 0,
            upper: self_upper,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];

    let expected_self = japp(db, "test", "SelfBuilder", &[TypeArg::Star]);
    assert_eq!(close_fresh(db, &sess, &kept, self_cap), expected_self);
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(self_cap)])),
        japp(db, "test", "Box", &[cov(expected_self)])
    );

    let null_cap = cap_ty(
        db,
        self_cls,
        0,
        num,
        None,
        CaptureSite::Argument(1),
        Nullability::Nullable,
    );
    assert_eq!(close_fresh(db, &sess, &kept, null_cap), num.or_null(db));
    let mut closing_active = Closing::default();
    closing_active.captures.push(null_cap);
    assert_eq!(
        close(db, &sess, &kept, null_cap, &mut closing_active),
        obj.or_null(db)
    );

    let nn_cap = cap_ty(
        db,
        self_cls,
        0,
        num,
        None,
        CaptureSite::Argument(2),
        Nullability::NotNull,
    );
    let mut closing_nn = Closing::default();
    closing_nn.captures.push(nn_cap);
    assert_eq!(close(db, &sess, &kept, nn_cap, &mut closing_nn), obj);
    assert_eq!(
        close(
            db,
            &sess,
            &kept,
            japp(db, "test", "Box", &[cov(nn_cap)]),
            &mut closing_nn
        ),
        japp(db, "test", "Box", &[TypeArg::Star])
    );
    assert_eq!(
        close(
            db,
            &sess,
            &kept,
            japp(
                db,
                "test",
                "Box",
                &[contra(japp(db, "test", "Box", &[inv(nn_cap)]))]
            ),
            &mut closing_nn
        ),
        japp(db, "test", "Box", &[TypeArg::Star])
    );

    let ph0 = Type::capture_self_placeholder(db, pair_cls, 0);
    let ph1 = Type::capture_self_placeholder(db, pair_cls, 1);
    let mutual = Type::capture_group(
        db,
        pair_cls,
        CaptureSite::Argument(3),
        &[
            CaptureBounds {
                index: 0,
                upper: japp(db, "test", "Box", &[inv(ph1)]),
                lower: None,
            },
            CaptureBounds {
                index: 1,
                upper: japp(db, "test", "Box", &[inv(ph0)]),
                lower: None,
            },
        ],
        Nullability::Unknown,
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, mutual[0]),
        japp(
            db,
            "test",
            "Box",
            &[cov(japp(db, "test", "Box", &[TypeArg::Star]))]
        )
    );
}

#[test]
fn close_rewrites_outer_applied_array_intersection_function_and_flexible() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let kept = kept_default(obj);

    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    let c = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb, vc) = (
        sess.var_type(db, a),
        sess.var_type(db, b),
        sess.var_type(db, c),
    );
    sess.fix(db, &JavaPolicy, a, s);
    sess.fix(db, &JavaPolicy, b, i);
    sess.fix(db, &JavaPolicy, c, n);

    let outer_cls = resolve_class(db, "test", "Outer");
    let inner_cls = declared_nested_type_id(db, outer_cls, "Inner").expect("nested Inner");
    let nested_inner = Type::new(
        db,
        TypeKind::Applied {
            base: inner_cls,
            args: Box::new([inv(vb), TypeArg::Star]),
            outer: Some(applied_ty(db, outer_cls, &[inv(va)], Nullability::Unknown)),
        },
        Nullability::Nullable,
    );
    let expected_inner = Type::new(
        db,
        TypeKind::Applied {
            base: inner_cls,
            args: Box::new([inv(i), TypeArg::Star]),
            outer: Some(applied_ty(db, outer_cls, &[inv(s)], Nullability::Unknown)),
        },
        Nullability::Nullable,
    );
    assert_eq!(close_fresh(db, &sess, &kept, nested_inner), expected_inner);

    let arr = Type::new(db, TypeKind::Array(va), Nullability::Nullable);
    assert_eq!(
        close_fresh(db, &sess, &kept, arr),
        Type::new(db, TypeKind::Array(s), Nullability::Nullable)
    );

    let inter = inter_ty(
        db,
        &[
            japp(db, "test", "Box", &[inv(va)]),
            japp(db, "test", "Box", &[inv(vb)]),
        ],
        Nullability::NotNull,
    );
    let expected_inter = inter_ty(
        db,
        &[
            japp(db, "test", "Box", &[inv(s)]),
            japp(db, "test", "Box", &[inv(i)]),
        ],
        Nullability::NotNull,
    );
    assert_eq!(close_fresh(db, &sess, &kept, inter), expected_inter);

    let ext_fn = ext_fn_ty(db, Some(va), &[vb, vc], va, true);
    assert_eq!(
        close_fresh(db, &sess, &kept, ext_fn),
        ext_fn_ty(db, Some(s), &[i, n], s, true)
    );

    assert_eq!(
        close_fresh(db, &sess, &kept, flex_ty(db, va, vb)),
        flex_ty(db, s, i)
    );
}

#[test]
fn close_memoizes_deep_shared_dag_and_reuses_closing_cleanly() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s = jcls(db, "java.lang", "String");
    let kept = kept_default(obj);

    let a = sess.new_var(InferVarFlavour::Invocation);
    let va = sess.var_type(db, a);
    sess.fix(db, &JavaPolicy, a, s);

    let mut dag = va;
    let mut expected = s;
    for _ in 0..30 {
        dag = japp(db, "test", "Pair", &[inv(dag), inv(dag)]);
        expected = japp(db, "test", "Pair", &[inv(expected), inv(expected)]);
    }

    let mut closing = Closing::default();
    assert_eq!(close(db, &sess, &kept, dag, &mut closing), expected);
    assert!(closing.memos[0].len() <= 35);
    assert!(closing.vars.is_empty());
    assert!(closing.captures.is_empty());
    assert_eq!(closing.memos.len(), 1);
    assert_eq!(close(db, &sess, &kept, dag, &mut closing), expected);
}

#[test]
fn solve_denotable_is_true_for_all_ground_and_compound_non_capture_types() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let box_cls = resolve_class(db, "test", "Box");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let t0 = tparam(db, owner, 0, Nullability::Unknown);
    let foreign_tp = tparam(db, box_cls, 0, Nullability::Unknown);
    let foreign_var = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(999),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Unknown,
    );

    let outer_cls = resolve_class(db, "test", "Outer");
    let inner_cls = declared_nested_type_id(db, outer_cls, "Inner").expect("nested Inner");
    let with_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner_cls,
            args: Box::new([inv(i), cov(n), contra(i), TypeArg::Star]),
            outer: Some(applied_ty(db, outer_cls, &[inv(s)], Nullability::Unknown)),
        },
        Nullability::Unknown,
    );

    let denotable_types = [
        s,
        array_ty(db, prim_ty(db, PrimitiveType::Int)),
        unit_ty(db),
        japp(db, "test", "Box", &[inv(Type::null_type(db))]),
        japp(db, "test", "Box", &[inv(Type::new_error(db))]),
        foreign_tp,
        with_outer,
        array_ty(db, s),
        ext_fn_ty(db, Some(s), &[i], n, true),
        flex_ty(db, s, n),
    ];
    for ty in denotable_types {
        let sol = solve(
            &ctx,
            &Problem {
                call: None,
                owner,
                declared_bounds: vec![vec![]],
                pairs: vec![],
                return_target: None,
                recorded: Vec::new(),
                exact: vec![(0, ty)],
                mode: CompletionMode::Full,
                exceptions: Default::default(),
            },
        );
        assert!(
            !sol.unsettled,
            "expected settled solution for {:?}, got unsettled",
            ty.kind(db)
        );
        assert_eq!(
            sol.types[0].map(|t| t.kind(db)),
            Some(ty.kind(db)),
            "expected intended instantiation for {:?}, got {:?}",
            ty.kind(db),
            sol.types[0].map(|t| t.kind(db))
        );
        assert!(
            sol.denotable[0],
            "expected denotable solution for {:?}, got {:?}",
            ty.kind(db),
            sol.types
        );
    }

    // Direct primitive, Unit, null, and foreign-InferVar instantiations through Kotlin's solver.
    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let kowner = resolve_class(kdb, "test", "KtGenericMethods");
    let kcall = body_exprs(&kctx)[0];
    let kt0 = tparam(kdb, kowner, 0, Nullability::NotNull);
    for ty in [
        prim_ty(kdb, PrimitiveType::Int),
        unit_ty(kdb),
        Type::null_type(kdb),
        kcls(kdb, "kotlin", "String"),
    ] {
        let sol = solve(
            &kctx,
            &Problem {
                call: None,
                owner: kowner,
                declared_bounds: vec![vec![]],
                pairs: vec![],
                return_target: None,
                recorded: Vec::new(),
                exact: vec![(0, ty)],
                mode: CompletionMode::Full,
                exceptions: Default::default(),
            },
        );
        assert!(!sol.unsettled);
        assert_eq!(
            sol.types[0],
            Some(ty),
            "expected Kotlin instantiation for {:?}, got {:?}",
            ty.kind(kdb),
            sol.types[0].map(|t| t.kind(kdb))
        );
        assert!(sol.denotable[0]);
    }

    // Foreign inference variable (not registered in the solver's session) via Kotlin PCLA pair.
    let kforeign_var = Type::new(
        kdb,
        TypeKind::InferVar {
            id: InferVarId::new(999),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let sol_foreign = solve(
        &kctx,
        &Problem {
            call: Some(kcall),
            owner: kowner,
            declared_bounds: vec![vec![]],
            pairs: vec![(
                kapp(kdb, "test", "Box", &[inv(kt0)]),
                kapp(kdb, "test", "Box", &[inv(kforeign_var)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_foreign.unsettled);
    assert_eq!(sol_foreign.types[0], Some(kforeign_var));
    assert!(sol_foreign.denotable[0]);
    let _ = (t0, foreign_var);
}

#[test]
fn solve_denotable_covers_open_fixed_chains_cycles_and_nested_captures() {
    use vlie_inference_constraints::KotlinCompletionMode;

    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let box_cls = resolve_class(db, "test", "Box");
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");
    let t0 = tparam(db, owner, 0, Nullability::Unknown);
    let t1 = tparam(db, owner, 1, Nullability::Unknown);
    let t2 = tparam(db, owner, 2, Nullability::Unknown);
    let cap = cap_ty(
        db,
        box_cls,
        0,
        s,
        None,
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );

    // 1. Fixed-variable chain via invariant equality (`T0 <: Box<T1>`, `T1 <: Box<T2>`,
    //    `Box<Box<Box<X>>> <: Box<T0>` -> `T0 = Box<Box<X>>`, `T1 = Box<X>`, `T2 = X`).
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let box_box_s = japp(db, "test", "Box", &[inv(box_s)]);
    let sol_chain_ok = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![
                vec![japp(db, "test", "Box", &[inv(t1)])],
                vec![japp(db, "test", "Box", &[inv(t2)])],
                vec![],
            ],
            pairs: vec![(
                japp(db, "test", "Box", &[inv(t0)]),
                japp(db, "test", "Box", &[inv(box_box_s)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_chain_ok.unsettled);
    assert_eq!(
        sol_chain_ok.types,
        vec![Some(box_box_s), Some(box_s), Some(s)]
    );
    assert_eq!(sol_chain_ok.denotable, vec![true, true, true]);

    let box_cap = japp(db, "test", "Box", &[inv(cap)]);
    let box_box_cap = japp(db, "test", "Box", &[inv(box_cap)]);
    let sol_chain_cap = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![
                vec![japp(db, "test", "Box", &[inv(t1)])],
                vec![japp(db, "test", "Box", &[inv(t2)])],
                vec![],
            ],
            pairs: vec![(
                japp(db, "test", "Box", &[inv(t0)]),
                japp(db, "test", "Box", &[inv(box_box_cap)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_chain_cap.unsettled);
    assert_eq!(sol_chain_cap.denotable, vec![false, false, false]);

    // 2. Nested fixed-variable capture (`T0 <: Box<T1>`, `Box<Box<X>> <: Box<T0>`).
    let sol_nested_ok = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![japp(db, "test", "Box", &[inv(t1)])], vec![]],
            pairs: vec![(
                japp(db, "test", "Box", &[inv(t0)]),
                japp(db, "test", "Box", &[inv(box_s)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_nested_ok.unsettled);
    assert_eq!(sol_nested_ok.types, vec![Some(box_s), Some(s)]);
    assert_eq!(sol_nested_ok.denotable, vec![true, true]);

    let sol_nested_cap = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![japp(db, "test", "Box", &[inv(t1)])], vec![]],
            pairs: vec![(
                japp(db, "test", "Box", &[inv(t0)]),
                japp(db, "test", "Box", &[inv(box_cap)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_nested_cap.unsettled);
    assert_eq!(sol_nested_cap.denotable, vec![false, false]);

    // 3. Direct `InferVar` instantiation traversal in `is_denotable` (`α0 = Box<α1>`, `α1 = cap`
    //    and `α0 = Box<α1>`, `α1 = String` through Kotlin PCLA call-variable aliasing).
    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let kowner = resolve_class(kdb, "test", "KtGenericMethods");
    let kbox_cls = resolve_class(kdb, "test", "Box");
    let kcall = body_exprs(&kctx)[0];
    let ks = kcls(kdb, "kotlin", "String");
    let kt0 = tparam(kdb, kowner, 0, Nullability::NotNull);
    let kt1 = tparam(kdb, kowner, 1, Nullability::NotNull);
    let kcap = cap_ty(
        kdb,
        kbox_cls,
        0,
        ks,
        None,
        CaptureSite::Argument(0),
        Nullability::NotNull,
    );
    let kvar0 = Type::new(
        kdb,
        TypeKind::InferVar {
            id: kctx.pcla.variable(kcall, 0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let kvar1 = Type::new(
        kdb,
        TypeKind::InferVar {
            id: kctx.pcla.variable(kcall, 1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let kbox_var1 = kapp(kdb, "test", "Box", &[inv(kvar1)]);

    let sol_ivar_ok = solve(
        &kctx,
        &Problem {
            call: Some(kcall),
            owner: kowner,
            declared_bounds: vec![vec![], vec![]],
            pairs: vec![
                (
                    kapp(kdb, "test", "Box", &[inv(kt0)]),
                    kapp(kdb, "test", "Box", &[inv(kbox_var1)]),
                ),
                (
                    kapp(kdb, "test", "Box", &[inv(kt1)]),
                    kapp(kdb, "test", "Box", &[inv(ks)]),
                ),
            ],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_ivar_ok.unsettled);
    assert_eq!(
        sol_ivar_ok.types[0],
        Some(kapp(kdb, "test", "Box", &[inv(ks)])),
        "expected Box<String> through fixed InferVar, got {:?}",
        sol_ivar_ok.types[0].map(|t| t.kind(kdb))
    );
    assert_eq!(sol_ivar_ok.types[1], Some(ks));
    assert_eq!(sol_ivar_ok.denotable, vec![true, true]);

    let sol_ivar_cap = solve(
        &kctx,
        &Problem {
            call: Some(kcall),
            owner: kowner,
            declared_bounds: vec![vec![], vec![]],
            pairs: vec![
                (
                    kapp(kdb, "test", "Box", &[inv(kt0)]),
                    kapp(kdb, "test", "Box", &[inv(kbox_var1)]),
                ),
                (
                    kapp(kdb, "test", "Box", &[inv(kt1)]),
                    kapp(kdb, "test", "Box", &[inv(kcap)]),
                ),
            ],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_ivar_cap.unsettled);
    assert_eq!(sol_ivar_cap.denotable, vec![false, false]);

    // 4. Cyclic bounds (`T0 <: T1`, `T1 <: T0`) and mutual `InferVar` cycle (`α0 = α1`, `α1 = α0`)
    //    exercise termination and the `seen` cycle guard directly in `is_denotable`.
    let sol_cycle = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![t1], vec![t0]],
            pairs: vec![],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_cycle.unsettled);
    assert_eq!(sol_cycle.types, vec![Some(obj), Some(obj)]);
    assert_eq!(sol_cycle.denotable, vec![true, true]);

    let sol_ivar_cycle = solve(
        &kctx,
        &Problem {
            call: Some(kcall),
            owner: kowner,
            declared_bounds: vec![vec![], vec![]],
            pairs: vec![
                (
                    kapp(kdb, "test", "Box", &[inv(kt0)]),
                    kapp(kdb, "test", "Box", &[inv(kvar1)]),
                ),
                (
                    kapp(kdb, "test", "Box", &[inv(kt1)]),
                    kapp(kdb, "test", "Box", &[inv(kvar0)]),
                ),
            ],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_ivar_cycle.unsettled);
    assert_eq!(sol_ivar_cycle.denotable, vec![true, true]);

    // 5. Open (uninstantiated) inference variable referenced from a fixed variable under
    //    partial Kotlin completion stays denotable without failing.
    let sol_open = solve(
        &kctx,
        &Problem {
            call: Some(kcall),
            owner: kowner,
            declared_bounds: vec![vec![], vec![]],
            pairs: vec![(
                kapp(kdb, "test", "Box", &[inv(kt0)]),
                kapp(kdb, "test", "Box", &[inv(kbox_var1)]),
            )],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![],
            mode: CompletionMode::Kotlin(KotlinCompletionMode::Partial),
            exceptions: Default::default(),
        },
    );
    assert!(!sol_open.unsettled);
    assert!(sol_open.types[1].is_none());
    assert_eq!(sol_open.denotable, vec![true, true]);
}

#[test]
fn solve_denotable_is_false_for_direct_and_nested_captures_and_intersections() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let s = jcls(db, "java.lang", "String");
    let tag_a = jcls(db, "test", "TagA");
    let tag_b = jcls(db, "test", "TagB");
    let box_cls = resolve_class(db, "test", "Box");
    let outer_cls = resolve_class(db, "test", "Outer");
    let inner_cls = declared_nested_type_id(db, outer_cls, "Inner").expect("nested Inner");
    let t0 = tparam(db, owner, 0, Nullability::Unknown);

    let cap = cap_ty(
        db,
        box_cls,
        0,
        s,
        None,
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );
    let inter = inter_ty(db, &[tag_a, tag_b], Nullability::Unknown);

    for bad in [cap, inter] {
        let bad_outer = Type::new(
            db,
            TypeKind::Applied {
                base: inner_cls,
                args: Box::new([inv(s)]),
                outer: Some(applied_ty(db, outer_cls, &[inv(bad)], Nullability::Unknown)),
            },
            Nullability::Unknown,
        );
        let non_denotable_cases = [
            bad,
            japp(db, "test", "Box", &[inv(bad)]),
            japp(db, "test", "Box", &[cov(bad)]),
            japp(db, "test", "Box", &[contra(bad)]),
            array_ty(db, bad),
            fn_ty(db, &[bad], s),
            fn_ty(db, &[s], bad),
            ext_fn_ty(db, Some(bad), &[s], s, false),
            flex_ty(db, bad, s),
            flex_ty(db, s, bad),
            bad_outer,
        ];
        for case in non_denotable_cases {
            let sol = solve(
                &ctx,
                &Problem {
                    call: None,
                    owner,
                    declared_bounds: vec![vec![]],
                    pairs: vec![(t0, case)],
                    return_target: None,
                    recorded: Vec::new(),
                    exact: vec![(0, case)],
                    mode: CompletionMode::Full,
                    exceptions: Default::default(),
                },
            );
            assert!(
                !sol.unsettled,
                "expected settled solution for non-denotable {case:?}"
            );
            assert!(
                !sol.denotable[0],
                "expected non-denotable solution for {case:?}, got {:?}",
                sol.types
            );
        }
    }
}

#[test]
fn solve_denotable_handles_depth_28_shared_dag_without_exponential_blowup() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let s = jcls(db, "java.lang", "String");
    let box_cls = resolve_class(db, "test", "Box");
    let t0 = tparam(db, owner, 0, Nullability::Unknown);
    let cap = cap_ty(
        db,
        box_cls,
        0,
        s,
        None,
        CaptureSite::Argument(0),
        Nullability::Unknown,
    );

    // Relocated from `vlie-inference-tests/tests/restored/walk_solve.rs`: a depth-28
    // shared DAG instantiated on an inference variable checks denotability iteratively
    // in linear time without exponential blowup or stack overflow.
    let mut good_dag = s;
    let mut bad_dag = cap;
    for _ in 0..28 {
        good_dag = japp(db, "test", "Pair", &[inv(good_dag), inv(good_dag)]);
        bad_dag = japp(db, "test", "Pair", &[inv(bad_dag), inv(bad_dag)]);
    }

    let sol_good = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![(t0, good_dag)],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![(0, good_dag)],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_good.unsettled);
    assert!(!sol_good.inconsistent);
    assert_eq!(sol_good.types[0], Some(good_dag));
    assert!(sol_good.denotable[0]);

    let sol_bad = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![(t0, bad_dag)],
            return_target: None,
            recorded: Vec::new(),
            exact: vec![(0, bad_dag)],
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!sol_bad.unsettled);
    assert!(!sol_bad.denotable[0]);
}

#[test]
fn close_projects_all_non_expression_capture_sites_unless_kept_all() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let num = jcls(db, "java.lang", "Number");
    let box_cls = resolve_class(db, "test", "Box");

    let sites = [
        CaptureSite::Receiver,
        CaptureSite::ExtensionReceiver(0),
        CaptureSite::Argument(0),
        CaptureSite::MethodReference(0),
        CaptureSite::JoinedArgument(0),
        CaptureSite::Resolution(InferVarId::new(4)),
    ];
    let keep_expr = kept_default(obj);
    let keep_all = Kept {
        object: obj,
        captures: &[],
        expressions: false,
        all: true,
    };

    for site in sites {
        let cap = cap_ty(db, box_cls, 0, num, None, site, Nullability::Unknown);
        assert_eq!(close_fresh(db, &sess, &keep_expr, cap), num);
        assert_eq!(close_fresh(db, &sess, &keep_all, cap), cap);
        assert_eq!(
            close_fresh(db, &sess, &keep_expr, japp(db, "test", "Box", &[inv(cap)])),
            japp(db, "test", "Box", &[cov(num)])
        );
    }
}

#[test]
fn close_applied_preserves_variance_for_fixed_vars_and_keeps_capture_through_var() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let num = jcls(db, "java.lang", "Number");
    let box_cls = resolve_class(db, "test", "Box");

    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    let c = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb, vc) = (
        sess.var_type(db, a),
        sess.var_type(db, b),
        sess.var_type(db, c),
    );
    sess.fix(db, &JavaPolicy, a, s);
    sess.fix(db, &JavaPolicy, b, i);

    let cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Argument(5),
        Nullability::Unknown,
    );
    sess.fix(db, &JavaPolicy, c, cap);

    let kept = Kept {
        object: obj,
        captures: &[cap],
        expressions: true,
        all: false,
    };
    assert_eq!(
        close_fresh(
            db,
            &sess,
            &kept,
            japp(db, "test", "Pair", &[cov(va), contra(vb)])
        ),
        japp(db, "test", "Pair", &[cov(s), contra(i)])
    );
    assert_eq!(
        close_fresh(db, &sess, &kept, japp(db, "test", "Box", &[inv(vc)])),
        japp(db, "test", "Box", &[inv(cap)])
    );
}

#[test]
fn close_function_without_receiver_and_denotable_foreign_var_edge_cases() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let mut sess = InferenceSession::new(ctx.view);
    let obj = jcls(db, "java.lang", "Object");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_cls = resolve_class(db, "test", "Box");
    let kept = kept_default(obj);

    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    let (va, vb) = (sess.var_type(db, a), sess.var_type(db, b));
    sess.fix(db, &JavaPolicy, a, s);
    sess.fix(db, &JavaPolicy, b, i);

    let null_fn = fn_ty(db, &[va], vb).or_null(db);
    assert_eq!(
        close_fresh(db, &sess, &kept, null_fn),
        fn_ty(db, &[s], i).or_null(db)
    );

    let zero_param_fn = fn_ty(db, &[], va);
    assert_eq!(
        close_fresh(db, &sess, &kept, zero_param_fn),
        fn_ty(db, &[], s)
    );
    let _ = box_cls;
}
