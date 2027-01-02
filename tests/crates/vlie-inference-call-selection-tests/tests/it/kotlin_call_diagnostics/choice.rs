// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`kotlin_choice`] across `None`, `One`, `Several`, and `Undecided` outcomes.

use vlie_inference_call_selection::kotlin_call_diagnostics::{KotlinChoice, kotlin_choice};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    StubWalk, applied_ty, context_for, make_candidate, make_own_type_params, member_index_named,
    resolve_class,
};

use super::{
    find_call_named, kt_any, kt_db, kt_generic_ty, kt_int, kt_string, kt_ty, kt_unit,
    member_candidates, top_fn_candidate,
};

#[test]
fn choice_returns_none_for_empty_candidates() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test() { f(1) }\n");
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::None
    ));
}

#[test]
fn choice_returns_none_when_all_candidates_inapplicable() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: String) {}\n\
         fun f(x: Boolean) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::None
    ));
}

#[test]
fn choice_returns_one_for_single_applicable_candidate() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Int) {}\n\
         fun f(x: String) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    match kotlin_choice(&ctx, &sel, &arg_tys, None) {
        KotlinChoice::One(cand) => {
            assert_eq!(
                cand.name,
                ResolvedName::TopLevelFn {
                    file,
                    item_index: 0
                }
            );
        }
        _ => panic!("expected KotlinChoice::One"),
    }
}

#[test]
fn choice_returns_one_when_more_specific_overload_wins() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Any) {}\n\
         fun f(x: String) {}\n\
         fun test(s: String) { f(s) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_string(db.db(), Nullability::NotNull))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert_eq!(sel.applicable().len(), 2);
    match kotlin_choice(&ctx, &sel, &arg_tys, None) {
        KotlinChoice::One(cand) => {
            assert_eq!(
                cand.name,
                ResolvedName::TopLevelFn {
                    file,
                    item_index: 1
                }
            );
        }
        _ => panic!("expected KotlinChoice::One for more specific String overload"),
    }
}

#[test]
fn choice_returns_one_when_non_generic_beats_generic() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T> f(x: T) {}\n\
         fun f(x: Any) {}\n\
         fun test(s: String) { f(s) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_string(db.db(), Nullability::NotNull))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    match kotlin_choice(&ctx, &sel, &arg_tys, None) {
        KotlinChoice::One(cand) => {
            assert_eq!(
                cand.name,
                ResolvedName::TopLevelFn {
                    file,
                    item_index: 1
                }
            );
        }
        _ => panic!("expected non-generic overload to win"),
    }
}

#[test]
fn choice_returns_one_when_fixed_arity_beats_vararg() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(vararg xs: Int) {}\n\
         fun f(x: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    match kotlin_choice(&ctx, &sel, &arg_tys, None) {
        KotlinChoice::One(cand) => {
            assert_eq!(
                cand.name,
                ResolvedName::TopLevelFn {
                    file,
                    item_index: 1
                }
            );
        }
        _ => panic!("expected fixed-arity overload to win over vararg"),
    }
}

#[test]
fn choice_returns_one_when_non_default_beats_default() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Int, y: Int = 0) {}\n\
         fun f(x: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    match kotlin_choice(&ctx, &sel, &arg_tys, None) {
        KotlinChoice::One(cand) => {
            assert_eq!(
                cand.name,
                ResolvedName::TopLevelFn {
                    file,
                    item_index: 1
                }
            );
        }
        _ => panic!("expected non-default overload to win"),
    }
}

#[test]
fn choice_returns_several_for_incomparable_two_parameter_overloads() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Several
    ));
}

#[test]
fn choice_returns_several_for_identical_interface_overloads() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface A { fun ping(x: Int) }\n\
         interface B { fun ping(x: Int) }\n\
         fun test() { ping(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "ping");
    let a = resolve_class(db.db(), "p", "A");
    let b = resolve_class(db.db(), "p", "B");
    let mut cands = member_candidates(&ctx, a, "ping");
    cands.extend(member_candidates(&ctx, b, "ping"));
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Several
    ));
}

#[test]
fn choice_returns_several_when_bound_references_different_owner_not_sibling() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host<E : Any> {\n\
             fun <T : E> pick(a: T, b: Any) {}\n\
             fun <U : E> pick(a: Any, b: U) {}\n\
             fun test(e: E) { pick(e, e) }\n\
         }\n",
    );
    db.seal_workspace();
    let host = resolve_class(db.db(), "p", "Host");
    let test_idx = member_index_named(db.db(), host, "test");
    let ctx = context_for(db.db(), sf, 0, test_idx);
    let (call, args) = find_call_named(&ctx, "pick");
    let cands = member_candidates(&ctx, host, "pick");
    assert_eq!(cands.len(), 2);
    let e_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: host,
            index: 0,
        },
        Nullability::NotNull,
    );
    let arg_tys = [InferTy::Resolved(e_ty), InferTy::Resolved(e_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Several
    ));
}

#[test]
fn choice_returns_undecided_when_applicable_param_has_error() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: MissingType) {}\n\
         fun f(x: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Undecided
    ));
}

#[test]
fn choice_returns_undecided_when_extension_receiver_has_error() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface I1\n\
         interface I2\n\
         fun test() { ext(1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "ext");
    let i1 = resolve_class(db.db(), "p", "I1");
    let i2 = resolve_class(db.db(), "p", "I2");
    let int_ty = kt_int(db.db());
    let unit_ty = kt_unit(db.db());
    let err_ty = Type::new_error(db.db());

    let mut c1 = make_candidate(
        ResolvedName::Extension {
            receiver: i1,
            member_index: 0,
        },
        "ext",
        vec![int_ty],
        unit_ty,
    );
    c1.extended = Some(err_ty);
    c1.called_on = Some(applied_ty(db.db(), i1, &[], Nullability::NotNull));

    let mut c2 = make_candidate(
        ResolvedName::Extension {
            receiver: i2,
            member_index: 0,
        },
        "ext",
        vec![int_ty],
        unit_ty,
    );
    c2.extended = Some(kt_any(db.db(), Nullability::NotNull));
    c2.called_on = Some(applied_ty(db.db(), i1, &[], Nullability::NotNull));

    let arg_tys = [InferTy::Resolved(int_ty)];
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![c1, c2], call, &arg_tys, &args, &[]);

    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Undecided
    ));
}

#[test]
fn choice_returns_undecided_when_explicit_receiver_has_error() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    let err_recv = Type::new_error(db.db());
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, Some(err_recv)),
        KotlinChoice::Undecided
    ));

    let nested_err_recv = kt_generic_ty(
        db.db(),
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(err_recv)],
        Nullability::NotNull,
    );
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, Some(nested_err_recv)),
        KotlinChoice::Undecided
    ));
}

#[test]
fn choice_returns_undecided_when_receiver_has_incomplete_members() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Incomplete : MissingSuper()\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 1),
        top_fn_candidate(&ctx, file, 2),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    let incomplete_recv = kt_ty(db.db(), "p", "Incomplete", Nullability::NotNull);
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, Some(incomplete_recv)),
        KotlinChoice::Undecided
    ));

    let complete_recv = kt_string(db.db(), Nullability::NotNull);
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, Some(complete_recv)),
        KotlinChoice::Several
    ));
}

#[test]
fn choice_returns_undecided_when_arg_has_direct_or_nested_error() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Any, b: Int) {}\n\
         fun f(a: List<Any>, b: Any) {}\n\
         fun test(xs: List<Int>) { f(xs, 1) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let err_ty = Type::new_error(db.db());
    let int_ty = kt_int(db.db());
    let direct_err = [InferTy::Resolved(err_ty), InferTy::Resolved(int_ty)];
    let sel1 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands.clone(),
        call,
        &direct_err,
        &args,
        &[],
    );
    assert!(matches!(
        kotlin_choice(&ctx, &sel1, &direct_err, None),
        KotlinChoice::Undecided
    ));

    let list_err = kt_generic_ty(
        db.db(),
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(err_ty)],
        Nullability::NotNull,
    );
    let nested_err = [InferTy::Resolved(list_err), InferTy::Resolved(int_ty)];
    let sel2 =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &nested_err, &args, &[]);
    assert!(matches!(
        kotlin_choice(&ctx, &sel2, &nested_err, None),
        KotlinChoice::Undecided
    ));
}

#[test]
fn choice_returns_undecided_when_arg_contains_postponed_infer_var() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let infer_var_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands,
        call,
        &[InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)],
        &args,
        &[],
    );

    let postponed_direct = [InferTy::Resolved(infer_var_ty), InferTy::Resolved(int_ty)];
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &postponed_direct, None),
        KotlinChoice::Undecided
    ));

    let list_of_postponed = kt_generic_ty(
        db.db(),
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(infer_var_ty)],
        Nullability::NotNull,
    );
    let postponed_nested = [
        InferTy::Resolved(list_of_postponed),
        InferTy::Resolved(int_ty),
    ];
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &postponed_nested, None),
        KotlinChoice::Undecided
    ));
}

#[test]
fn choice_returns_undecided_when_candidate_has_sibling_type_param_bound() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Owner1\n\
         class Owner2\n\
         fun test() { merge(1, 2) }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "merge");
    let owner1 = resolve_class(db.db(), "p", "Owner1");
    let owner2 = resolve_class(db.db(), "p", "Owner2");
    let int_ty = kt_int(db.db());
    let any_ty = kt_any(db.db(), Nullability::NotNull);
    let unit_ty = kt_unit(db.db());

    let t_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: owner1,
            index: 0,
        },
        Nullability::NotNull,
    );
    let s_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: owner1,
            index: 1,
        },
        Nullability::NotNull,
    );
    let t_nullable = t_param.or_null(db.db());

    let mut c1 = make_candidate(
        ResolvedName::Member {
            owner: owner1,
            member_index: 0,
        },
        "merge",
        vec![t_param, s_param],
        unit_ty,
    );
    c1.type_params = Some(make_own_type_params(
        owner1,
        &["T", "S"],
        vec![vec![any_ty], vec![t_nullable]],
    ));

    let u_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: owner2,
            index: 0,
        },
        Nullability::NotNull,
    );
    let v_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: owner2,
            index: 1,
        },
        Nullability::NotNull,
    );
    let v_nullable = v_param.or_null(db.db());
    let mut c2 = make_candidate(
        ResolvedName::Member {
            owner: owner2,
            member_index: 0,
        },
        "merge",
        vec![u_param, v_param],
        unit_ty,
    );
    c2.type_params = Some(make_own_type_params(
        owner2,
        &["U", "V"],
        vec![vec![v_nullable], vec![any_ty]],
    ));

    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![c1, c2], call, &arg_tys, &args, &[]);
    assert_eq!(sel.applicable().len(), 2);
    assert!(matches!(
        kotlin_choice(&ctx, &sel, &arg_tys, None),
        KotlinChoice::Undecided
    ));
}
