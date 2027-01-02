// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `candidate`, `declarations`, `fits_receiver`,
//! `is_receiver_supplied`, and `implicit_receiver_of`.

use vlie_hir_queries::{BindingId, Expr, NarrowTarget, Narrowing, ScopeIdx};
use vlie_inference_candidate_preparation::bare_call_receiver_selection::{
    candidate, declarations, fits_receiver, implicit_receiver_of, is_receiver_supplied,
};
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, fn_ty, member_index_named,
    resolve_class,
};

fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

fn innermost_lambda_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
) -> ScopeIdx<'db> {
    let at = ctx.bwsm.scopes.expr_scopes[&expr];
    ctx.bwsm
        .scopes
        .lambda_scopes(at)
        .next()
        .expect("enclosing lambda scope")
}

// ── candidate ──────────────────────────────────────────────────────────────

#[test]
fn candidate_builds_implicit_self_member_top_level_and_dispatched_extension() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         fun topAction(x: Int): String = \"\"\n\
         class Host<T> {\n\
             fun own(v: T): T = v\n\
             fun Target.send(v: T): T = v\n\
             fun caller() { own(this as T) }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "", "Host");
    let own_idx = member_index_named(db.db(), host_id, "own");
    let send_idx = member_index_named(db.db(), host_id, "send");
    let caller_idx = member_index_named(db.db(), host_id, "caller");
    let ctx = context_for(db.db(), sf, 2, caller_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Non-dispatched member uses Site::ImplicitSelf.
    let own_reached = Reached::declared(ResolvedName::Member {
        owner: host_id,
        member_index: own_idx,
    });
    let own_cand = candidate(&ctx, call_expr, &own_reached).expect("own candidate");
    assert_eq!(own_cand.params.len(), 1);
    assert!(matches!(
        own_cand.params[0].kind(ctx.db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == host_id
    ));

    // Dispatched member extension uses `name.site(ctx)` substituting Host<String>.
    let host_str = applied_ty(
        ctx.db,
        host_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let send_reached = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: host_id,
            member_index: send_idx,
        },
        host_str,
    );
    assert!(send_reached.is_dispatched());
    let send_cand = candidate(&ctx, call_expr, &send_reached).expect("dispatched send");
    assert_eq!(send_cand.params, vec![str_ty]);
    assert_eq!(send_cand.result.probe(), str_ty);

    // Top-level Kotlin function.
    let top_reached = Reached::declared(ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 1,
    });
    let top_cand = candidate(&ctx, call_expr, &top_reached).expect("top-level candidate");
    assert_eq!(top_cand.params, vec![int_ty]);
    assert_eq!(top_cand.result.probe(), str_ty);
}

#[test]
fn candidate_builds_function_values_strips_extension_receiver_and_unwraps_callable() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box\n\
         class Host {\n\
             val propCb: (Int) -> String = { \"\" }\n\
             fun caller(\n\
                 plain: (Int) -> String,\n\
                 extArg: Box.(Int) -> String,\n\
                 extZero: Box.() -> Int,\n\
                 ifaceFn: Function1<Int, String>,\n\
                 narrowed: Any,\n\
                 plainInt: Int,\n\
                 lit: Int,\n\
             ) {\n\
                 plain(1)\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "", "Host");
    let prop_idx = member_index_named(db.db(), host_id, "propCb");
    let caller_idx = member_index_named(db.db(), host_id, "caller");
    let mut ctx = context_for(db.db(), sf, 1, caller_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let box_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Box"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let fn1_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Function1"),
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let b_plain = binding_named(&ctx, "plain");
    let b_ext_arg = binding_named(&ctx, "extArg");
    let b_ext_zero = binding_named(&ctx, "extZero");
    let b_iface = binding_named(&ctx, "ifaceFn");
    let b_narrowed = binding_named(&ctx, "narrowed");
    let b_int = binding_named(&ctx, "plainInt");
    let b_lit = binding_named(&ctx, "lit");

    let plain_fn_ty = fn_ty(ctx.db, None, &[int_ty], str_ty, false);
    ctx.binding_types
        .insert(b_plain, InferTy::Resolved(plain_fn_ty));
    ctx.binding_types.insert(
        b_ext_arg,
        InferTy::Resolved(fn_ty(ctx.db, Some(box_ty), &[int_ty], str_ty, false)),
    );
    ctx.binding_types.insert(
        b_ext_zero,
        InferTy::Resolved(fn_ty(ctx.db, Some(box_ty), &[], int_ty, false)),
    );
    ctx.binding_types.insert(b_iface, InferTy::Resolved(fn1_ty));
    ctx.binding_types
        .insert(b_narrowed, InferTy::Resolved(any_ty));
    ctx.refinements.narrow_target(
        &NarrowTarget::Local(b_narrowed),
        Narrowing::IsType(plain_fn_ty),
    );
    ctx.binding_types.insert(b_int, InferTy::Resolved(int_ty));
    ctx.binding_types.insert(b_lit, InferTy::IntLiteral);

    // Plain function value keeps params and leaves extended = None.
    let c_plain = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_plain)),
    )
    .expect("plain fn value");
    assert_eq!(c_plain.method_name.as_str(), "invoke");
    assert_eq!(c_plain.params, vec![int_ty]);
    assert!(c_plain.extended.is_none());

    // Extension function value removes receiver from params and populates `extended`.
    let c_ext = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_ext_arg)),
    )
    .expect("ext fn value");
    assert_eq!(c_ext.params, vec![int_ty]);
    assert_eq!(c_ext.extended, Some(box_ty));
    assert_eq!(c_ext.result.probe(), str_ty);

    // Zero-arg extension function value removes its only param (the receiver).
    let c_ext_zero = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_ext_zero)),
    )
    .expect("zero-arg ext fn value");
    assert!(c_ext_zero.params.is_empty());
    assert_eq!(c_ext_zero.extended, Some(box_ty));

    // Flexible (platform) function type is unwrapped into a callable signature;
    // nominal `Function1<Int, String>` is not a `TypeKind::Function` so `candidate` returns None.
    let flex_fn_ty = vlie_type_model::Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: plain_fn_ty,
            upper: plain_fn_ty.with_top_nullability(ctx.db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    ctx.binding_types
        .insert(b_iface, InferTy::Resolved(flex_fn_ty));
    let c_flex = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_iface)),
    )
    .expect("flexible fn unwrapped");
    assert_eq!(c_flex.params, vec![int_ty]);
    assert_eq!(c_flex.result.probe(), str_ty);

    ctx.binding_types.insert(b_iface, InferTy::Resolved(fn1_ty));
    assert!(
        candidate(
            &ctx,
            call_expr,
            &Reached::declared(ResolvedName::Local(b_iface))
        )
        .is_none()
    );

    // Smart-cast local `Any` -> `(Int) -> String` becomes a callable candidate.
    let c_narrow = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_narrowed)),
    )
    .expect("smart-cast fn value");
    assert_eq!(c_narrow.params, vec![int_ty]);
    assert_eq!(c_narrow.result.probe(), str_ty);

    // Property member holding a function value.
    let c_prop = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Member {
            owner: host_id,
            member_index: prop_idx,
        }),
    )
    .expect("property function value");
    assert_eq!(c_prop.params, vec![int_ty]);
    assert_eq!(c_prop.result.probe(), str_ty);

    // Non-function type, non-Resolved InferTy, and ResolvedName::Error yield None.
    assert!(
        candidate(
            &ctx,
            call_expr,
            &Reached::declared(ResolvedName::Local(b_int))
        )
        .is_none()
    );
    assert!(
        candidate(
            &ctx,
            call_expr,
            &Reached::declared(ResolvedName::Local(b_lit))
        )
        .is_none()
    );
    assert!(candidate(&ctx, call_expr, &Reached::declared(ResolvedName::Error)).is_none());
}

// ── declarations ───────────────────────────────────────────────────────────

#[test]
fn declarations_extracts_resolved_names_in_order_dropping_dispatch_info() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         class Host<T> { fun Target.ext() {} }\n\
         fun plain() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let host_id = resolve_class(ctx.db, "", "Host");
    let ext_idx = member_index_named(ctx.db, host_id, "ext");
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let host_int = applied_ty(
        ctx.db,
        host_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    assert!(declarations(&[]).is_empty());

    let n1 = ResolvedName::Member {
        owner: host_id,
        member_index: ext_idx,
    };
    let n2 = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 2,
    };
    let r1 = Reached::through(&ctx, n1.clone(), host_int);
    let r2 = Reached::declared(n2.clone());
    let extracted = declarations(&[r1, r2]);
    assert_eq!(extracted.as_slice(), &[n1, n2]);
}

// ── fits_receiver, is_receiver_supplied, implicit_receiver_of ──────────────

#[test]
fn fits_receiver_checks_hierarchy_generic_arguments_and_rejects_plain_functions() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Sub : Base()\n\
         class Other\n\
         class Box<T>\n\
         fun plain() {}\n\
         fun Base.onBase() {}\n\
         fun Box<Int>.onIntBox() {}\n\
         fun Base?.onNullableBase() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 4, 0);

    let fid = sf.file_id(ctx.db);
    let base_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Base"),
        &[],
        Nullability::NotNull,
    );
    let base_q = base_ty.with_top_nullability(ctx.db, Nullability::Nullable);
    let sub_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Sub"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Other"),
        &[],
        Nullability::NotNull,
    );
    let box_id = resolve_class(ctx.db, "", "Box");
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let r_plain = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 4,
    });
    let r_base = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 5,
    });
    let r_int_box = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 6,
    });
    let r_null_base = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 7,
    });

    assert!(!fits_receiver(&ctx, &r_plain, base_ty));
    assert!(fits_receiver(&ctx, &r_base, base_ty));
    assert!(fits_receiver(&ctx, &r_base, sub_ty));
    assert!(!fits_receiver(&ctx, &r_base, other_ty));

    assert!(fits_receiver(&ctx, &r_int_box, box_int));
    assert!(!fits_receiver(&ctx, &r_int_box, box_str));

    assert!(fits_receiver(&ctx, &r_null_base, base_q));
    assert!(fits_receiver(&ctx, &r_null_base, base_ty));
    assert!(!fits_receiver(&ctx, &r_null_base, other_ty));
}

#[test]
fn is_receiver_supplied_and_implicit_receiver_of_walk_receiver_tower_innermost_first() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Sub : Base()\n\
         class Other\n\
         fun plain() {}\n\
         fun Base.extBase() {}\n\
         fun Other.extOther() {}\n\
         fun runBlock(f: Sub.() -> Unit) {}\n\
         class BaseHost : Base() {\n\
             fun inClass() {\n\
                 runBlock { extBase() }\n\
             }\n\
         }\n\
         fun topCaller() { plain() }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let fid = sf.file_id(db.db());
    let base_host_id = resolve_class(db.db(), "", "BaseHost");
    let sub_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Sub"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Other"),
        &[],
        Nullability::NotNull,
    );

    let n_plain = ResolvedName::TopLevelFn {
        file: fid,
        item_index: 3,
    };
    let n_ext_base = ResolvedName::TopLevelFn {
        file: fid,
        item_index: 4,
    };
    let n_ext_other = ResolvedName::TopLevelFn {
        file: fid,
        item_index: 5,
    };

    // Top-level caller has no implicit receiver.
    let top_ctx = context_for(db.db(), sf, 8, 0);
    let top_call = find_expr(&top_ctx, |e| matches!(e, Expr::Call { .. }));
    assert!(is_receiver_supplied(
        &top_ctx,
        top_call,
        &Reached::declared(n_plain.clone()),
    ));
    assert!(!is_receiver_supplied(
        &top_ctx,
        top_call,
        &Reached::declared(n_ext_base.clone()),
    ));
    assert!(implicit_receiver_of(&top_ctx, top_call, &n_plain).is_none());
    assert!(implicit_receiver_of(&top_ctx, top_call, &n_ext_base).is_none());

    // Inside `BaseHost.inClass { extBase() }` with inner lambda receiver `Sub`:
    // both `Sub` (inner) and `BaseHost` (outer) fit `Base.extBase`, so `Sub` wins!
    let mut cls_ctx = context_for(db.db(), sf, 7, 0);
    let lam_expr = find_expr(&cls_ctx, |e| matches!(e, Expr::Lambda { .. }));
    let inner_call = find_expr(
        &cls_ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "extBase"),
    );
    let lam_scope = innermost_lambda_scope(&cls_ctx, inner_call);
    cls_ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam_expr,
            ty: sub_ty,
        },
    );

    assert!(is_receiver_supplied(
        &cls_ctx,
        inner_call,
        &Reached::declared(n_ext_base.clone()),
    ));
    assert!(!is_receiver_supplied(
        &cls_ctx,
        inner_call,
        &Reached::declared(n_ext_other.clone()),
    ));
    assert_eq!(
        implicit_receiver_of(&cls_ctx, inner_call, &n_ext_base),
        Some(sub_ty),
    );
    assert!(implicit_receiver_of(&cls_ctx, inner_call, &n_ext_other).is_none());
    assert!(implicit_receiver_of(&cls_ctx, inner_call, &n_plain).is_none());

    // When inner lambda receiver is `Other`, `extBase` skips `Other` and finds outer `BaseHost`.
    cls_ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam_expr,
            ty: other_ty,
        },
    );
    let outer_found =
        implicit_receiver_of(&cls_ctx, inner_call, &n_ext_base).expect("outer BaseHost");
    assert!(matches!(
        outer_found.kind(cls_ctx.db),
        TypeKind::Applied { base, .. } if *base == base_host_id
    ));
    assert_eq!(
        implicit_receiver_of(&cls_ctx, inner_call, &n_ext_other),
        Some(other_ty),
    );
}
