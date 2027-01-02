// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`KotlinCandidate::equivalent_generic_parameters`],
//! [`KotlinCandidate::at_least_as_specific`], and [`signature_types_at_least_as_specific`].

use vlie_inference_candidate_mapping::kotlin_call_candidate::{
    KotlinCandidate, signature_types_at_least_as_specific,
};
use vlie_inference_candidate_preparation::kotlin_receiver_members::ConvertedParameters;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, TypeArg};
use vlie_type_relations::SubtypeChecker;

use super::{
    KtCandidateOpts, applied1, kotlin_db, kt_ty, make_kt_candidate, mixed_db, top_level_fn_context,
    tp_ty,
};
use crate::common::{applied_ty, fn_ty, make_own_type_params, member_index_named, resolve_class};

#[test]
fn equivalent_generic_parameters_handles_recursive_bounds_receivers_arity_and_order() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class OwnerA\n\
         class OwnerB\n\
         class Box<T>\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, 3);
    let owner_a = resolve_class(db.db(), "p", "OwnerA");
    let owner_b = resolve_class(db.db(), "p", "OwnerB");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let comp_tid = resolve_class(db.db(), "kotlin", "Comparable");
    let num_ty = kt_ty(db.db(), "Number", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);

    let ta0 = tp_ty(db.db(), owner_a, 0);
    let ta1 = tp_ty(db.db(), owner_a, 1);
    let tb0 = tp_ty(db.db(), owner_b, 0);
    let tb1 = tp_ty(db.db(), owner_b, 1);

    let comp_ta0 = applied1(
        db.db(),
        comp_tid,
        TypeArg::Invariant(ta0),
        Nullability::NotNull,
    );
    let comp_tb0 = applied1(
        db.db(),
        comp_tid,
        TypeArg::Invariant(tb0),
        Nullability::NotNull,
    );
    let box_ta0 = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(ta0),
        Nullability::NotNull,
    );
    let box_tb0 = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(tb0),
        Nullability::NotNull,
    );

    // 1. Non-generic vs generic -> false.
    let c_plain = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![str_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_gen_a = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![ta0],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(owner_a, &["T"], vec![vec![comp_ta0]])),
                extended: Some(box_ta0),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(!c_plain.equivalent_generic_parameters(&ctx, &c_gen_a, &[str_ty], &[ta0]));
    assert!(!c_gen_a.equivalent_generic_parameters(&ctx, &c_plain, &[ta0], &[str_ty]));

    // 2. Two independently owned recursive F-bounded `T : Comparable<T>` signatures with matching extension receiver -> true!
    let c_gen_b = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "g",
            vec![tb0],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(owner_b, &["U"], vec![vec![comp_tb0]])),
                extended: Some(box_tb0),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(c_gen_a.equivalent_generic_parameters(&ctx, &c_gen_b, &[ta0], &[tb0]));
    assert!(c_gen_b.equivalent_generic_parameters(&ctx, &c_gen_a, &[tb0], &[ta0]));

    // 3. Mismatched extension receiver (None vs Some) -> false.
    let c_no_recv = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "g",
            vec![tb0],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(owner_b, &["U"], vec![vec![comp_tb0]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(!c_gen_a.equivalent_generic_parameters(&ctx, &c_no_recv, &[ta0], &[tb0]));

    // 4. Different bounds (`Comparable<T>` vs `Number`) -> false.
    let c_diff_bound = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "g",
            vec![tb0],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(owner_b, &["U"], vec![vec![num_ty]])),
                extended: Some(box_tb0),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(!c_gen_a.equivalent_generic_parameters(&ctx, &c_diff_bound, &[ta0], &[tb0]));

    // 5. Different type-parameter count -> false.
    let c_two_a = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "p",
            vec![ta0, ta1],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(
                    owner_a,
                    &["A", "B"],
                    vec![vec![], vec![]],
                )),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        2,
        &[],
    );
    assert!(!c_gen_a.equivalent_generic_parameters(&ctx, &c_two_a, &[ta0], &[ta0, ta1]));

    // 6. Multi-parameter signatures: matching order -> true, swapped order `(X, Y)` vs `(Y, X)` -> false.
    let c_two_b = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "q",
            vec![tb0, tb1],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(
                    owner_b,
                    &["X", "Y"],
                    vec![vec![], vec![]],
                )),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        2,
        &[],
    );
    assert!(c_two_a.equivalent_generic_parameters(&ctx, &c_two_b, &[ta0, ta1], &[tb0, tb1]));
    assert!(!c_two_a.equivalent_generic_parameters(&ctx, &c_two_b, &[ta0, ta1], &[tb1, tb0]));

    // 7. Mismatched `bounds.len()` -> false.
    let c_bad_bounds = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "bad",
            vec![tb0, tb1],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(owner_b, &["X", "Y"], vec![vec![]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        2,
        &[],
    );
    assert!(!c_two_a.equivalent_generic_parameters(&ctx, &c_bad_bounds, &[ta0, ta1], &[tb0, tb1]));
}

#[test]
fn at_least_as_specific_covers_subtypes_numbers_platform_primitives_and_converted_sam() {
    let (db, _java_sf, kt_sf) = mixed_db(
        "package p;\n\
         @FunctionalInterface public interface JFunc { String apply(int x); }\n",
        "package p\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), kt_sf, 0);
    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);
    let num_ty = kt_ty(db.db(), "Number", Nullability::NotNull);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let int_null = kt_ty(db.db(), "Int", Nullability::Nullable);
    let int_flex = kt_ty(db.db(), "Int", Nullability::Unknown);
    let long_ty = kt_ty(db.db(), "Long", Nullability::NotNull);
    let short_ty = kt_ty(db.db(), "Short", Nullability::NotNull);
    let byte_ty = kt_ty(db.db(), "Byte", Nullability::NotNull);
    let double_ty = kt_ty(db.db(), "Double", Nullability::NotNull);
    let float_ty = kt_ty(db.db(), "Float", Nullability::NotNull);
    let uint_ty = kt_ty(db.db(), "UInt", Nullability::NotNull);
    let ulong_ty = kt_ty(db.db(), "ULong", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let jfunc_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "JFunc"),
        &[],
        Nullability::NotNull,
    );
    let fn_int_str = fn_ty(db.db(), None, &[int_ty], str_ty, false);
    let fn_any_any = fn_ty(db.db(), None, &[any_ty], any_ty, false);

    let single = |param| {
        KotlinCandidate::new(
            &ctx,
            make_kt_candidate(
                ResolvedName::Error,
                "f",
                vec![param],
                unit_ty,
                KtCandidateOpts::default(),
            ),
            None,
            &[],
            1,
            &[],
        )
    };

    // Missing `effective_params` or mismatched arity -> false.
    let c_missing = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        2,
        &[],
    );
    let c_int = single(int_ty);
    assert!(!c_missing.at_least_as_specific(&ctx, &c_int, false));
    assert!(!c_int.at_least_as_specific(&ctx, &c_missing, false));

    let c_two = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![int_ty, int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        2,
        &[],
    );
    assert!(!c_int.at_least_as_specific(&ctx, &c_two, false));

    // Subtyping: String <: Any, Int <: Number, Int <: Int?.
    let c_str = single(str_ty);
    let c_any = single(any_ty);
    let c_num = single(num_ty);
    let c_int_null = single(int_null);
    assert!(c_str.at_least_as_specific(&ctx, &c_any, false));
    assert!(!c_any.at_least_as_specific(&ctx, &c_str, false));
    assert!(c_int.at_least_as_specific(&ctx, &c_num, false));
    assert!(!c_num.at_least_as_specific(&ctx, &c_int, false));
    assert!(c_int.at_least_as_specific(&ctx, &c_int_null, false));
    assert!(!c_int_null.at_least_as_specific(&ctx, &c_int, false));

    // Preferred numbers: Int > Long/Short/Byte, Short > Byte, Double > Float, UInt > ULong; Long vs Short neither.
    let c_long = single(long_ty);
    let c_short = single(short_ty);
    let c_byte = single(byte_ty);
    let c_double = single(double_ty);
    let c_float = single(float_ty);
    let c_uint = single(uint_ty);
    let c_ulong = single(ulong_ty);
    assert!(c_int.at_least_as_specific(&ctx, &c_long, false));
    assert!(!c_long.at_least_as_specific(&ctx, &c_int, false));
    assert!(c_short.at_least_as_specific(&ctx, &c_byte, false));
    assert!(!c_byte.at_least_as_specific(&ctx, &c_short, false));
    assert!(c_double.at_least_as_specific(&ctx, &c_float, false));
    assert!(!c_float.at_least_as_specific(&ctx, &c_double, false));
    assert!(c_uint.at_least_as_specific(&ctx, &c_ulong, false));
    assert!(!c_ulong.at_least_as_specific(&ctx, &c_uint, false));
    assert!(!c_long.at_least_as_specific(&ctx, &c_short, false));
    assert!(!c_short.at_least_as_specific(&ctx, &c_long, false));

    // JVM platform primitive rule: flexible `Int!` is strictly less specific than rigid `Int`,
    // while `Int!` IS at least as specific as `Int?`.
    let c_int_flex = single(int_flex);
    assert!(!c_int_flex.at_least_as_specific(&ctx, &c_int, false));
    assert!(c_int.at_least_as_specific(&ctx, &c_int_flex, false));
    assert!(c_int_flex.at_least_as_specific(&ctx, &c_int_null, false));

    // `compare_converted = false` vs `true` for SAM parameter vs structural function type.
    // Function parameters are contravariant and returns covariant: `(Any) -> String <: (Int) -> Any`.
    let fn_any_str = fn_ty(db.db(), None, &[any_ty], str_ty, false);
    let fn_int_any = fn_ty(db.db(), None, &[int_ty], any_ty, false);
    let mut c_sam = single(jfunc_ty);
    c_sam.converted_params = Some(ConvertedParameters {
        types: vec![fn_any_str],
        sam: true,
        java_sam: true,
    });
    let c_fn_general = single(fn_int_any);
    assert!(!c_sam.at_least_as_specific(&ctx, &c_fn_general, false));
    assert!(c_sam.at_least_as_specific(&ctx, &c_fn_general, true));
    let _ = (fn_int_str, fn_any_any);
}

#[test]
fn at_least_as_specific_breaks_equal_converted_sam_ties_by_dispatch_receiver() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun interface SamA { fun run(x: Int): String }\n\
         fun interface SamB { fun run(x: Int): String }\n\
         open class Base { fun f(a: SamA) {} }\n\
         class Sub : Base() { fun f(b: SamB) {} }\n\
         class Unrelated { fun f(b: SamB) {} }\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, 5);
    let base_tid = resolve_class(db.db(), "p", "Base");
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let unrelated_tid = resolve_class(db.db(), "p", "Unrelated");
    let sam_a = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "SamA"),
        &[],
        Nullability::NotNull,
    );
    let sam_b = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "SamB"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let converted_fn = fn_ty(db.db(), None, &[int_ty], str_ty, false);

    let mut c_base = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: base_tid,
                member_index: member_index_named(db.db(), base_tid, "f"),
            },
            "f",
            vec![sam_a],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_base.converted_params = Some(ConvertedParameters {
        types: vec![converted_fn],
        sam: true,
        java_sam: false,
    });

    let mut c_sub = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: sub_tid,
                member_index: member_index_named(db.db(), sub_tid, "f"),
            },
            "f",
            vec![sam_b],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_sub.converted_params = Some(ConvertedParameters {
        types: vec![converted_fn],
        sam: true,
        java_sam: false,
    });

    let mut c_unrelated = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: unrelated_tid,
                member_index: member_index_named(db.db(), unrelated_tid, "f"),
            },
            "f",
            vec![sam_b],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_unrelated.converted_params = Some(ConvertedParameters {
        types: vec![converted_fn],
        sam: true,
        java_sam: false,
    });

    // Under `compare_converted = true`, active slices `a == b` (`[(Int) -> String]`) even though
    // `effective_params` differ (`[SamA]` vs `[SamB]`): dispatch receiver `Sub <: Base` breaks tie,
    // while unrelated dispatch receivers remain incomparable in both directions.
    assert!(c_sub.at_least_as_specific(&ctx, &c_base, true));
    assert!(!c_base.at_least_as_specific(&ctx, &c_sub, true));
    assert!(!c_sub.at_least_as_specific(&ctx, &c_unrelated, true));
    assert!(!c_unrelated.at_least_as_specific(&ctx, &c_sub, true));
    assert!(!c_base.at_least_as_specific(&ctx, &c_unrelated, true));
    assert!(!c_unrelated.at_least_as_specific(&ctx, &c_base, true));
    assert!(!c_sub.at_least_as_specific(&ctx, &c_base, false));
    assert!(!c_base.at_least_as_specific(&ctx, &c_sub, false));
    assert!(!c_sub.at_least_as_specific(&ctx, &c_unrelated, false));
    assert!(!c_unrelated.at_least_as_specific(&ctx, &c_sub, false));
}

#[test]
fn equivalent_generic_parameters_matches_platform_recursive_bounds() {
    use smol_str::SmolStr;
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_type_model::{Type, TypeKind};

    let (db, sf) = kotlin_db("package p\nfun caller() {}\n");
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, 0);
    let unit_ty = kt_ty(d, "Unit", Nullability::NotNull);

    let a_owner = vlie_salsa::TypeId::new(
        d,
        vlie_salsa::DeclOrigin::Bytecode,
        vlie_salsa::FqName::new("p".into(), Box::new(["A".into()])),
    );
    let b_owner = vlie_salsa::TypeId::new(
        d,
        vlie_salsa::DeclOrigin::Bytecode,
        vlie_salsa::FqName::new("p".into(), Box::new(["B".into()])),
    );
    let comparable = vlie_salsa::TypeId::new(
        d,
        vlie_salsa::DeclOrigin::Bytecode,
        vlie_salsa::FqName::new("java.lang".into(), Box::new(["Comparable".into()])),
    );
    let a_plat = Type::new(
        d,
        TypeKind::TypeParam {
            owner: a_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let b_plat = Type::new(
        d,
        TypeKind::TypeParam {
            owner: b_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let b_non_null = Type::new(
        d,
        TypeKind::TypeParam {
            owner: b_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let bound = |param| {
        Type::new(
            d,
            TypeKind::Applied {
                base: comparable,
                args: Box::new([TypeArg::Invariant(param)]),
                outer: None,
            },
            Nullability::Unknown,
        )
    };
    let make_generic = |owner, param, bnd| {
        KotlinCandidate::new(
            &ctx,
            make_kt_candidate(
                ResolvedName::Error,
                "g",
                vec![param],
                unit_ty,
                KtCandidateOpts {
                    type_params: Some(OwnTypeParams {
                        owner,
                        names: Box::new([SmolStr::new_static("T")]),
                        bounds: vec![vec![bnd]],
                        rigid_params: Default::default(),
                    }),
                    ..KtCandidateOpts::default()
                },
            ),
            None,
            &[],
            1,
            &[],
        )
    };
    let cand_a = make_generic(a_owner, a_plat, bound(a_plat));
    let cand_b_plat = make_generic(b_owner, b_plat, bound(b_plat));
    let cand_b_nn = make_generic(b_owner, b_non_null, bound(b_non_null));

    assert!(cand_a.equivalent_generic_parameters(&ctx, &cand_b_plat, &[a_plat], &[b_plat]));
    assert!(!cand_a.equivalent_generic_parameters(&ctx, &cand_b_nn, &[a_plat], &[b_non_null]));
}

#[test]
fn at_least_as_specific_handles_dispatch_extension_and_generic_candidates() {
    let (db, sf) = kotlin_db(
        "package p\n\
         open class Base {\n\
             open fun m(x: Int) {}\n\
             open fun <T> gm(x: T) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun m(x: Int) {}\n\
             override fun <U> gm(x: U) {}\n\
         }\n\
         class Unrelated {\n\
             fun m(x: Int) {}\n\
         }\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, 3);
    let base_tid = resolve_class(db.db(), "p", "Base");
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let un_tid = resolve_class(db.db(), "p", "Unrelated");
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let num_ty = kt_ty(db.db(), "Number", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);

    // 1. Equal non-generic parameters: subclass dispatch receiver beats superclass; unrelated fails.
    let base_m = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: base_tid,
                member_index: member_index_named(db.db(), base_tid, "m"),
            },
            "m",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let sub_m = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: sub_tid,
                member_index: member_index_named(db.db(), sub_tid, "m"),
            },
            "m",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let un_m = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: un_tid,
                member_index: member_index_named(db.db(), un_tid, "m"),
            },
            "m",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(sub_m.at_least_as_specific(&ctx, &base_m, false));
    assert!(!base_m.at_least_as_specific(&ctx, &sub_m, false));
    assert!(!un_m.at_least_as_specific(&ctx, &base_m, false));

    // 2. Equivalent generics with dispatch receivers: `Sub.gm<U>(U)` beats `Base.gm<T>(T)`.
    let t_base = tp_ty(db.db(), base_tid, 0);
    let u_sub = tp_ty(db.db(), sub_tid, 0);
    let base_gm = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: base_tid,
                member_index: member_index_named(db.db(), base_tid, "gm"),
            },
            "gm",
            vec![t_base],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(base_tid, &["T"], vec![vec![]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let sub_gm = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: sub_tid,
                member_index: member_index_named(db.db(), sub_tid, "gm"),
            },
            "gm",
            vec![u_sub],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(sub_tid, &["U"], vec![vec![]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(sub_gm.at_least_as_specific(&ctx, &base_gm, false));
    assert!(!base_gm.at_least_as_specific(&ctx, &sub_gm, false));

    // 3. Concrete vs generic & bounded generic vs unbounded generic.
    let c_concrete = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_bounded = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![u_sub],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(sub_tid, &["T"], vec![vec![num_ty]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_unbounded = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "f",
            vec![t_base],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(base_tid, &["U"], vec![vec![]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(c_concrete.at_least_as_specific(&ctx, &c_bounded, false));
    assert!(!c_bounded.at_least_as_specific(&ctx, &c_concrete, false));
    assert!(c_bounded.at_least_as_specific(&ctx, &c_unbounded, false));
    assert!(!c_unbounded.at_least_as_specific(&ctx, &c_bounded, false));

    // 4. Extension receiver combinations:
    // (Some(String), Some(Any)) -> true; (Some(Any), Some(String)) -> false;
    // (None, Some(Any)) -> false; (Some(String), None) -> compares params only.
    let c_ext_str = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "ext",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts {
                extended: Some(str_ty),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_ext_any = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "ext",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts {
                extended: Some(any_ty),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_no_ext = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Error,
            "ext",
            vec![num_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(c_ext_str.at_least_as_specific(&ctx, &c_ext_any, false));
    assert!(!c_ext_any.at_least_as_specific(&ctx, &c_ext_str, false));
    assert!(!c_no_ext.at_least_as_specific(&ctx, &c_ext_any, false));
    assert!(c_ext_str.at_least_as_specific(&ctx, &c_no_ext, false));
}

#[test]
fn signature_types_at_least_as_specific_solves_open_variables_bounds_and_concrete_pairs() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Owner\n\
         class Box<T>\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, 2);
    let owner = resolve_class(db.db(), "p", "Owner");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let int_flex = kt_ty(db.db(), "Int", Nullability::Unknown);
    let long_ty = kt_ty(db.db(), "Long", Nullability::NotNull);
    let num_ty = kt_ty(db.db(), "Number", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);

    let t0 = tp_ty(db.db(), owner, 0);
    let box_int = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(int_ty),
        Nullability::NotNull,
    );
    let box_str = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(str_ty),
        Nullability::NotNull,
    );
    let box_t0 = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(t0),
        Nullability::NotNull,
    );

    let mut checker = SubtypeChecker::new(db.db(), ctx.view).with_flexible_platform();

    // Empty pairs -> true.
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        None,
        std::iter::empty(),
    ));

    // Concrete pairs all passing vs one failing.
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        None,
        [(str_ty, any_ty), (int_ty, long_ty)],
    ));
    assert!(!signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        None,
        [(str_ty, any_ty), (long_ty, int_ty)],
    ));

    // Platform primitive check directly through `signature_types_at_least_as_specific`.
    assert!(!signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        None,
        [(int_flex, int_ty)],
    ));
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        None,
        [(int_ty, int_flex)],
    ));

    // Open type param `other = Some(T : Number)`:
    let own_num = make_own_type_params(owner, &["T"], vec![vec![num_ty]]);
    // 1. No pair mentions `owner` (`open.is_empty()`) -> returns true without solving.
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        Some(&own_num),
        [(int_ty, num_ty)],
    ));
    // 2. Consistent binding `Int <: T : Number` -> true.
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        Some(&own_num),
        [(int_ty, t0)],
    ));
    // 3. Declared bound violated `String <: T : Number` -> false.
    assert!(!signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        Some(&own_num),
        [(str_ty, t0)],
    ));
    // 4. Conflicting invariant bindings `(Box<Int>, Box<T>)` and `(Box<String>, Box<T>)` -> inconsistent -> false.
    let own_unbounded = make_own_type_params(owner, &["T"], vec![vec![]]);
    assert!(!signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        Some(&own_unbounded),
        [(box_int, box_t0), (box_str, box_t0)],
    ));
    // 5. Consistent invariant bindings `(Box<Int>, Box<T>)` and `(Box<Int>, Box<T>)` -> true.
    assert!(signature_types_at_least_as_specific(
        &ctx,
        &mut checker,
        Some(&own_unbounded),
        [(box_int, box_t0), (box_int, box_t0)],
    ));
}
