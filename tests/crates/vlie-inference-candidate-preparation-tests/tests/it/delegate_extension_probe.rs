// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::delegate_extension_probe`.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_candidate_preparation::delegate_extension_probe::{
    captured_extension_result, extension_probe, extension_result,
};
use vlie_inference_context::state::CandidateResult;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, make_candidate,
    make_own_type_params, resolve_class,
};

// ── Non-generic extension_probe and extension_result ───────────────────────

#[test]
fn extension_probe_and_result_match_exact_subtype_and_reject_unrelated_or_empty() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Sub : Base()\n\
         class Unrelated\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let base_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Base"),
        &[],
        Nullability::NotNull,
    );
    let sub_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Sub"),
        &[],
        Nullability::NotNull,
    );
    let unrelated_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Unrelated"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let ext = make_candidate(ResolvedName::Error, "getValue", vec![base_ty], str_ty);
    assert_eq!(extension_result(&ctx, &ext, base_ty), Some(str_ty));
    assert_eq!(extension_result(&ctx, &ext, sub_ty), Some(str_ty));
    assert_eq!(
        extension_probe(&ctx, &ext, sub_ty).map(CandidateResult::probe),
        Some(str_ty),
    );
    assert!(extension_probe(&ctx, &ext, unrelated_ty).is_none());
    assert!(extension_result(&ctx, &ext, unrelated_ty).is_none());

    // Empty params has no receiver parameter -> always None.
    let no_params = make_candidate(ResolvedName::Error, "getValue", vec![], str_ty);
    assert!(extension_probe(&ctx, &no_params, base_ty).is_none());
    assert!(extension_result(&ctx, &no_params, base_ty).is_none());
}

#[test]
fn extension_result_enforces_receiver_nullability_and_allows_flexible_platform_receivers() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let box_id = resolve_class(ctx.db, "", "Box");
    let box_nn = applied_ty(ctx.db, box_id, &[], Nullability::NotNull);
    let box_null = applied_ty(ctx.db, box_id, &[], Nullability::Nullable);
    let box_flex = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: box_nn,
            upper: box_null,
        },
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    let nn_ext = make_candidate(ResolvedName::Error, "size", vec![box_nn], int_ty);
    assert_eq!(extension_result(&ctx, &nn_ext, box_nn), Some(int_ty));
    assert!(extension_result(&ctx, &nn_ext, box_null).is_none());
    assert_eq!(extension_result(&ctx, &nn_ext, box_flex), Some(int_ty));

    let nullable_ext = make_candidate(ResolvedName::Error, "size", vec![box_null], int_ty);
    assert_eq!(extension_result(&ctx, &nullable_ext, box_nn), Some(int_ty));
    assert_eq!(
        extension_result(&ctx, &nullable_ext, box_null),
        Some(int_ty)
    );
    assert_eq!(
        extension_result(&ctx, &nullable_ext, box_flex),
        Some(int_ty)
    );
}

// ── Generic extension solving and substitution ─────────────────────────────

#[test]
fn extension_result_substitutes_single_and_multiple_type_parameters_including_subtypes() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Lazy<out T>\n\
         class StringLazy : Lazy<String>\n\
         class Pair<A, B>\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let lazy_id = resolve_class(ctx.db, "", "Lazy");
    let str_lazy_id = resolve_class(ctx.db, "", "StringLazy");
    let pair_id = resolve_class(ctx.db, "", "Pair");
    let list_id = resolve_class(ctx.db, "kotlin.collections", "List");
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let any_q = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::Nullable,
    );

    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        sf.file_id(ctx.db),
        &ItemLoc::top_level(3),
        0,
        "getValue",
    );
    let t_var = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_var = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 1,
        },
        Nullability::NotNull,
    );

    // `fun <T> Lazy<T>.getValue(): T` on `Lazy<String>` and `StringLazy`.
    let formal_lazy = applied_ty(
        ctx.db,
        lazy_id,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let mut lazy_ext = make_candidate(ResolvedName::Error, "getValue", vec![formal_lazy], t_var);
    lazy_ext.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));

    let lazy_str = applied_ty(
        ctx.db,
        lazy_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let str_lazy = applied_ty(ctx.db, str_lazy_id, &[], Nullability::NotNull);
    assert_eq!(extension_result(&ctx, &lazy_ext, lazy_str), Some(str_ty));
    assert_eq!(extension_result(&ctx, &lazy_ext, str_lazy), Some(str_ty));

    // `fun <T> Lazy<T>.asList(): List<T>` on `Lazy<Int>` -> `List<Int>`.
    let list_t = applied_ty(
        ctx.db,
        list_id,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let mut list_ext = make_candidate(ResolvedName::Error, "asList", vec![formal_lazy], list_t);
    list_ext.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));
    let lazy_int = applied_ty(
        ctx.db,
        lazy_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let list_int = applied_ty(
        ctx.db,
        list_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(extension_result(&ctx, &list_ext, lazy_int), Some(list_int));

    // `fun <A, B> Pair<A, B>.second(): B` on `Pair<String, Int>` -> `Int`.
    let formal_pair = applied_ty(
        ctx.db,
        pair_id,
        &[TypeArg::Invariant(t_var), TypeArg::Invariant(u_var)],
        Nullability::NotNull,
    );
    let mut pair_ext = make_candidate(ResolvedName::Error, "second", vec![formal_pair], u_var);
    pair_ext.type_params = Some(make_own_type_params(
        tp_owner,
        &["A", "B"],
        vec![vec![any_q], vec![any_q]],
    ));
    let actual_pair = applied_ty(
        ctx.db,
        pair_id,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(extension_result(&ctx, &pair_ext, actual_pair), Some(int_ty));
}

#[test]
fn extension_result_enforces_type_param_bounds_nullability_bounds_and_non_mentioning_formal() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Animal\n\
         class Dog : Animal()\n\
         class Box<T>\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let animal_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Animal"),
        &[],
        Nullability::NotNull,
    );
    let dog_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Dog"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let str_q = str_ty.with_top_nullability(ctx.db, Nullability::Nullable);
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let any_nn = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let any_q = any_nn.with_top_nullability(ctx.db, Nullability::Nullable);
    let box_id = resolve_class(ctx.db, "", "Box");

    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        sf.file_id(ctx.db),
        &ItemLoc::top_level(3),
        0,
        "ext",
    );
    let t_var = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let formal_box_t = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );

    // Upper bound `<T : Animal>` accepts `Box<Dog>`, rejects `Box<String>`.
    let mut bounded = make_candidate(ResolvedName::Error, "ext", vec![formal_box_t], t_var);
    bounded.type_params = Some(make_own_type_params(
        tp_owner,
        &["T"],
        vec![vec![animal_ty]],
    ));
    let box_dog = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(dog_ty)],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(extension_result(&ctx, &bounded, box_dog), Some(dog_ty));
    assert!(extension_result(&ctx, &bounded, box_str).is_none());

    // Non-null bound `<T : Any>` rejects `Box<String?>`, while `<T : Any?>` accepts it.
    let box_str_q = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_q)],
        Nullability::NotNull,
    );
    let mut nn_bounded = make_candidate(ResolvedName::Error, "ext", vec![formal_box_t], t_var);
    nn_bounded.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_nn]]));
    assert!(extension_result(&ctx, &nn_bounded, box_str_q).is_none());
    assert_eq!(extension_result(&ctx, &nn_bounded, box_str), Some(str_ty));

    let mut null_bounded = make_candidate(ResolvedName::Error, "ext", vec![formal_box_t], t_var);
    null_bounded.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));
    assert_eq!(
        extension_result(&ctx, &null_bounded, box_str_q),
        Some(str_q)
    );

    // Formal receiver `Box<Boolean>` does not mention `<R>`, so `Box<String>` must be rejected.
    let box_bool = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(bool_ty)],
        Nullability::NotNull,
    );
    let mut non_mentioning = make_candidate(ResolvedName::Error, "ext", vec![box_bool], t_var);
    non_mentioning.type_params = Some(make_own_type_params(tp_owner, &["R"], vec![vec![any_q]]));
    assert!(extension_result(&ctx, &non_mentioning, box_str).is_none());
    assert!(extension_result(&ctx, &non_mentioning, box_bool).is_some());
}

// ── Implicit-return dependency tracking: probe vs result ───────────────────

#[test]
fn extension_probe_records_no_implicit_return_read_whereas_extension_result_records_it() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box<T>\n\
         fun inferredProp() = 1\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let inferred_loc = FunctionLoc::of_member(ctx.db, sf.file_id(ctx.db), ItemLoc::top_level(1), 0);
    let box_id = resolve_class(ctx.db, "", "Box");
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let any_q = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::Nullable,
    );

    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        sf.file_id(ctx.db),
        &ItemLoc::top_level(1),
        0,
        "inferredProp",
    );
    let t_var = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let formal = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let mut ext = make_candidate(ResolvedName::Error, "inferredProp", vec![formal], t_var);
    ext.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));
    ext.result = CandidateResult {
        ty: t_var,
        implicit_return: Some(inferred_loc),
    };

    let recv = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    // Probing substitutes the result type without touching `implicit_returns_read`.
    let probed = extension_probe(&ctx, &ext, recv).expect("probed result");
    assert_eq!(probed.probe(), int_ty);
    assert_eq!(probed.implicit_return, Some(inferred_loc));
    assert!(ctx.implicit_returns_read_snapshot().is_empty());

    // `extension_result` reads the result and records the implicit-return dependency.
    let read_ty = extension_result(&ctx, &ext, recv).expect("read result");
    assert_eq!(read_ty, int_ty);
    assert!(ctx.implicit_returns_read_snapshot().contains(&inferred_loc));
}

// ── captured_extension_result ──────────────────────────────────────────────

#[test]
fn captured_extension_result_returns_none_without_type_params_or_receiver_param() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box<T>\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let box_id = resolve_class(ctx.db, "", "Box");
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let any_q = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::Nullable,
    );
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    // Non-generic candidate -> None.
    let non_generic = make_candidate(ResolvedName::Error, "getValue", vec![box_str], str_ty);
    assert!(captured_extension_result(&ctx, &non_generic, box_str).is_none());

    // Generic candidate with empty params -> None.
    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        sf.file_id(ctx.db),
        &ItemLoc::top_level(1),
        0,
        "getValue",
    );
    let mut empty_params = make_candidate(ResolvedName::Error, "getValue", vec![], str_ty);
    empty_params.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));
    assert!(captured_extension_result(&ctx, &empty_params, box_str).is_none());
}

#[test]
fn captured_extension_result_substitutes_concrete_and_projected_receivers_and_records_read() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Box<T>\n\
         fun helper() = 1\n\
         fun host() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let helper_loc = FunctionLoc::of_member(ctx.db, sf.file_id(ctx.db), ItemLoc::top_level(2), 0);
    let base_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Base"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let any_q = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::Nullable,
    );
    let box_id = resolve_class(ctx.db, "", "Box");

    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        sf.file_id(ctx.db),
        &ItemLoc::top_level(3),
        0,
        "wrap",
    );
    let t_var = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let formal = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let mut ext = make_candidate(ResolvedName::Error, "wrap", vec![formal], formal);
    ext.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![any_q]]));
    ext.result = CandidateResult {
        ty: formal,
        implicit_return: Some(helper_loc),
    };

    // Concrete invariant receiver `Box<String>` -> `Box<String>`.
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let concrete = captured_extension_result(&ctx, &ext, box_str).expect("concrete captured");
    assert_eq!(concrete, box_str);
    assert!(ctx.implicit_returns_read_snapshot().contains(&helper_loc));

    // Projected receiver `Box<out Base>` preserves captured type inside `Box<Captured(...)>`.
    let box_out_base = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Covariant(base_ty)],
        Nullability::NotNull,
    );
    let captured = captured_extension_result(&ctx, &ext, box_out_base).expect("captured result");
    let TypeKind::Applied { base, args, .. } = captured.kind(ctx.db) else {
        panic!("expected Box<...>, got {captured:?}");
    };
    assert_eq!(*base, box_id);
    assert_eq!(args.len(), 1);
    match &args[0] {
        TypeArg::Invariant(inner) => {
            assert!(
                matches!(inner.kind(ctx.db), TypeKind::Captured { .. }) || *inner == base_ty,
                "expected captured type or Base inside Box, got {inner:?}",
            );
        }
        other => panic!("expected invariant arg carrying captured/solved T, got {other:?}"),
    }
}
