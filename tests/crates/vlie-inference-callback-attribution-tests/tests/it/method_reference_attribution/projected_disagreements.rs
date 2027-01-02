// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `projected_disagreements`.

use vlie_hir_queries::Expr;
use vlie_inference_callback_attribution::method_reference_attribution::projected_disagreements;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    find_all_exprs_sorted, find_expr, fn_ty, make_candidate, make_own_type_params, prim_ty,
    resolve_class, top_level_context,
};
use crate::method_reference_attribution::{type_param_ty, unsolved_var};

#[test]
fn projected_disagreements_returns_all_false_for_zero_or_one_candidate() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 int a = 1;\n\
                 String b = \"x\";\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lits = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(lits.len(), 2);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let c_id = resolve_class(ctx.db, "", "C");
    let cand = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 0,
        },
        "m",
        vec![int_ty, str_ty],
        Type::new_unit(ctx.db),
    );

    assert_eq!(
        projected_disagreements(&ctx, &[], &[], &[]),
        Vec::<bool>::new()
    );
    assert_eq!(
        projected_disagreements(&ctx, &lits, &[None, None], &[]),
        vec![false, false]
    );
    assert_eq!(
        projected_disagreements(&ctx, &lits, &[Some(int_ty), Some(str_ty)], &[cand]),
        vec![false, false]
    );
}

#[test]
fn projected_disagreements_flags_only_disagreeing_positions_for_two_candidates() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 int a = 1;\n\
                 int b = 2;\n\
                 String c = \"z\";\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lits = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(lits.len(), 3);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let long_ty = prim_ty(ctx.db, PrimitiveType::Long);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let c_id = resolve_class(ctx.db, "", "C");

    let c1 = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 0,
        },
        "f",
        vec![int_ty, int_ty, str_ty],
        Type::new_unit(ctx.db),
    );
    let c2_same = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 1,
        },
        "f",
        vec![int_ty, int_ty, str_ty],
        Type::new_unit(ctx.db),
    );
    let c2_diff = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 2,
        },
        "f",
        vec![int_ty, long_ty, str_ty],
        Type::new_unit(ctx.db),
    );

    assert_eq!(
        projected_disagreements(&ctx, &lits, &[None, None, None], &[c1.clone(), c2_same]),
        vec![false, false, false]
    );
    assert_eq!(
        projected_disagreements(&ctx, &lits, &[None, None, None], &[c1, c2_diff]),
        vec![false, true, false]
    );
}

#[test]
fn projected_disagreements_kotlin_non_functional_targets_do_not_veto_lambda_functional_target() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun interface SamPred { fun test(x: Int): Boolean }\n\
         interface PlainIface { fun run(x: Int): Boolean }\n\
         fun demo() {\n\
             val lam = { x: Int -> x > 0 }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 2);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let sam_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "SamPred"),
        &[],
        Nullability::NotNull,
    );
    let plain_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "PlainIface"),
        &[],
        Nullability::NotNull,
    );
    let fn_int_bool = fn_ty(ctx.db, None, &[int_ty], bool_ty, false);
    let unit_ty = Type::new_unit(ctx.db);
    let owner = resolve_class(ctx.db, "", "SamPred");

    let mk = |idx, param| {
        make_candidate(
            ResolvedName::Member {
                owner,
                member_index: idx,
            },
            "use",
            vec![param],
            unit_ty,
        )
    };

    // Function target vs Any -> Any does not veto.
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lambda],
            &[None],
            &[mk(0, fn_int_bool), mk(1, any_ty)]
        ),
        vec![false]
    );

    // Kotlin `fun interface` SAM target vs Any, String, and plain non-`fun` interface -> none veto.
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lambda],
            &[None],
            &[mk(0, sam_ty), mk(1, any_ty), mk(2, str_ty), mk(3, plain_ty)],
        ),
        vec![false]
    );

    // Two agreeing functional targets plus Any -> still agrees.
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lambda],
            &[None],
            &[mk(0, fn_int_bool), mk(1, any_ty), mk(2, fn_int_bool)],
        ),
        vec![false]
    );

    // Two differing functional targets plus Any -> disagrees despite Any being filtered out.
    let fn_str_bool = fn_ty(ctx.db, None, &[str_ty], bool_ty, false);
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lambda],
            &[None],
            &[mk(0, fn_int_bool), mk(1, any_ty), mk(2, fn_str_bool)],
        ),
        vec![true]
    );
}

#[test]
fn projected_disagreements_java_keeps_comparison_between_sam_and_object() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object f = (java.util.function.Function<String, Integer>) (s -> 1);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let obj_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let func_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::Unknown,
    );
    let owner = resolve_class(ctx.db, "", "C");
    let unit_ty = Type::new_unit(ctx.db);

    let c_sam = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 0,
        },
        "f",
        vec![func_ty],
        unit_ty,
    );
    let c_obj = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 1,
        },
        "f",
        vec![obj_ty],
        unit_ty,
    );
    let c_sam2 = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 2,
        },
        "f",
        vec![func_ty],
        unit_ty,
    );

    // Java does not filter Object out against a SAM parameter.
    assert_eq!(
        projected_disagreements(&ctx, &[lambda], &[None], &[c_sam.clone(), c_obj]),
        vec![true]
    );
    // Two identical SAM parameters agree.
    assert_eq!(
        projected_disagreements(&ctx, &[lambda], &[None], &[c_sam, c_sam2]),
        vec![false]
    );
}

#[test]
fn projected_disagreements_unresolved_and_non_lambda_args_participate_in_comparison() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box\n\
         fun demo() {\n\
             val lam = { x: Int -> x }\n\
             val num = 1\n\
             val mref = String::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 1);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let fn_ty_val = fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let err_ty = Type::new_error(ctx.db);
    let infer_var = unsolved_var(ctx.db, 7);
    let owner = resolve_class(ctx.db, "", "Box");
    let unit_ty = Type::new_unit(ctx.db);

    let mk = |idx, param| {
        make_candidate(
            ResolvedName::Member {
                owner,
                member_index: idx,
            },
            "f",
            vec![param],
            unit_ty,
        )
    };

    // Unresolved Error and InferVar are Descriptor::Unknown, so they still participate and disagree.
    assert_eq!(
        projected_disagreements(&ctx, &[lambda], &[None], &[mk(0, fn_ty_val), mk(1, err_ty)]),
        vec![true]
    );
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lambda],
            &[None],
            &[mk(0, fn_ty_val), mk(1, infer_var)],
        ),
        vec![true]
    );

    // Non-lambda Kotlin arguments (literal and callable reference) do NOT suppress Any disagreement.
    assert_eq!(
        projected_disagreements(&ctx, &[lit], &[None], &[mk(0, fn_ty_val), mk(1, any_ty)]),
        vec![true]
    );
    assert_eq!(
        projected_disagreements(&ctx, &[mref], &[None], &[mk(0, fn_ty_val), mk(1, any_ty)]),
        vec![true]
    );
}

#[test]
fn projected_disagreements_treats_generic_candidates_own_type_params_equivalently() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class OwnerA\n\
         class OwnerB\n\
         fun demo() {\n\
             val lam = { x -> x }\n\
             val v = 1\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 2);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let owner_a = resolve_class(ctx.db, "", "OwnerA");
    let owner_b = resolve_class(ctx.db, "", "OwnerB");
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let unit_ty = Type::new_unit(ctx.db);

    let a_t0 = type_param_ty(ctx.db, owner_a, 0);
    let a_t1 = type_param_ty(ctx.db, owner_a, 1);
    let b_t0 = type_param_ty(ctx.db, owner_b, 0);
    let b_t1 = type_param_ty(ctx.db, owner_b, 1);

    let mut cand_a = make_candidate(
        ResolvedName::Member {
            owner: owner_a,
            member_index: 0,
        },
        "map",
        vec![a_t0, fn_ty(ctx.db, None, &[a_t0], a_t1, false)],
        unit_ty,
    );
    cand_a.type_params = Some(make_own_type_params(
        owner_a,
        &["T", "R"],
        vec![vec![], vec![]],
    ));

    let mut cand_b_equiv = make_candidate(
        ResolvedName::Member {
            owner: owner_b,
            member_index: 0,
        },
        "map",
        vec![b_t0, fn_ty(ctx.db, None, &[b_t0], b_t1, false)],
        unit_ty,
    );
    cand_b_equiv.type_params = Some(make_own_type_params(
        owner_b,
        &["U", "S"],
        vec![vec![], vec![]],
    ));

    // Own type params at matching indices agree across distinct candidate owners.
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lit, lambda],
            &[None, None],
            &[cand_a.clone(), cand_b_equiv],
        ),
        vec![false, false]
    );

    // Own type param index mismatch (`T` index 0 vs `S` index 1) disagrees.
    let mut cand_b_mismatch = make_candidate(
        ResolvedName::Member {
            owner: owner_b,
            member_index: 1,
        },
        "map",
        vec![b_t1, fn_ty(ctx.db, None, &[str_ty], b_t1, false)],
        unit_ty,
    );
    cand_b_mismatch.type_params = Some(make_own_type_params(
        owner_b,
        &["U", "S"],
        vec![vec![], vec![]],
    ));
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lit, lambda],
            &[None, None],
            &[cand_a, cand_b_mismatch]
        ),
        vec![true, true]
    );
}

#[test]
fn projected_disagreements_aligns_kotlin_trailing_lambda_and_handles_missing_slots_and_varargs() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Api\n\
         fun demo() {\n\
             val n = 1\n\
             val lam = { x: Int -> x }\n\
             val tail = 2\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 1);

    let lits = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Literal(_)));
    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let owner = resolve_class(ctx.db, "", "Api");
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
    let fn_int = fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let fn_str = fn_ty(ctx.db, None, &[str_ty], int_ty, false);
    let unit_ty = Type::new_unit(ctx.db);

    // Trailing lambda alignment: 3-param candidate with omitted middle default aligns last param.
    let c_three = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 0,
        },
        "call",
        vec![int_ty, str_ty, fn_int],
        unit_ty,
    );
    let c_two_same = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 1,
        },
        "call",
        vec![int_ty, fn_int],
        unit_ty,
    );
    let c_two_diff = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 2,
        },
        "call",
        vec![int_ty, fn_str],
        unit_ty,
    );

    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lits[0], lambda],
            &[None, None],
            &[c_three.clone(), c_two_same],
        ),
        vec![false, false]
    );
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lits[0], lambda],
            &[None, None],
            &[c_three, c_two_diff]
        ),
        vec![false, true]
    );

    // Missing slot comparison: Some vs None disagrees; None vs None agrees.
    let short_a = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 3,
        },
        "short",
        vec![int_ty],
        unit_ty,
    );
    let short_b = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 4,
        },
        "short",
        vec![int_ty],
        unit_ty,
    );
    let longer = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 5,
        },
        "short",
        vec![int_ty, str_ty],
        unit_ty,
    );
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lits[0], lits[1]],
            &[None, None],
            &[short_a.clone(), short_b]
        ),
        vec![false, false]
    );
    assert_eq!(
        projected_disagreements(&ctx, &[lits[0], lits[1]], &[None, None], &[short_a, longer]),
        vec![false, true]
    );

    // Varargs expansion in Kotlin: array-backed vararg expands to element type across tail args.
    let mut v_int = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 6,
        },
        "v",
        vec![array_ty(ctx.db, int_ty)],
        unit_ty,
    );
    v_int.varargs = true;
    let mut v_str = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 7,
        },
        "v",
        vec![array_ty(ctx.db, str_ty)],
        unit_ty,
    );
    v_str.varargs = true;
    assert_eq!(
        projected_disagreements(
            &ctx,
            &[lits[0], lits[1]],
            &[None, None],
            &[v_int.clone(), v_int.clone()]
        ),
        vec![false, false]
    );
    assert_eq!(
        projected_disagreements(&ctx, &[lits[0], lits[1]], &[None, None], &[v_int, v_str]),
        vec![true, true]
    );
}
