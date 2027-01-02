// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::kotlin_candidate_members`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate;
use vlie_inference_candidate_mapping::kotlin_candidate_members::{
    members_of_classes, with_explicit_type_args,
};
use vlie_inference_candidate_preparation::kotlin_receiver_members::ConvertedParameters;
use vlie_inference_context::state::{Candidate, Site, TypeArgFit};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, fn_ty, make_candidate, make_own_type_params, member_index_named, prim_ty,
    resolve_class,
};

fn call_expr<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    name: &str,
) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

fn nth_call_and_args<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    name: &str,
    nth: usize,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let calls = find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    );
    let call_id = calls[nth];
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (call_id, args)
}

#[test]
fn members_of_classes_returns_empty_for_empty_and_non_applied_types() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box { fun get(): Int = 1 }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let err_ty = Type::new_error(db.db());
    let prim = prim_ty(db.db(), PrimitiveType::Int);

    assert!(members_of_classes(&ctx, &[], "get", false).is_empty());
    assert!(members_of_classes(&ctx, &[err_ty, prim], "get", false).is_empty());
}

#[test]
fn members_of_classes_resolves_own_inherited_overridden_and_overloaded_methods() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Base<T> {\n\
             open fun work(x: T): T = x\n\
             fun inherited(x: T): T = x\n\
             fun overloaded(a: Int): Int = a\n\
         }\n\
         class Sub : Base<String>() {\n\
             override fun work(x: String): String = x\n\
             fun overloaded(a: String): String = a\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let base_tid = resolve_class(db.db(), "demo", "Base");
    let sub_tid = resolve_class(db.db(), "demo", "Sub");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let sub_ty = applied_ty(db.db(), sub_tid, &[], Nullability::NotNull);

    // Overridden method: only `Sub.work` is returned, not `Base.work`.
    let work = members_of_classes(&ctx, &[sub_ty], "work", false);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].0, sub_ty);
    assert_eq!(
        work[0].1.candidate.name,
        ResolvedName::Member {
            owner: sub_tid,
            member_index: member_index_named(db.db(), sub_tid, "work"),
        }
    );

    // Inherited generic method has `T` substituted with `String`.
    let inherited = members_of_classes(&ctx, &[sub_ty], "inherited", false);
    assert_eq!(inherited.len(), 1);
    assert_eq!(inherited[0].0, sub_ty);
    assert_eq!(inherited[0].1.candidate.params, vec![str_ty]);
    assert_eq!(inherited[0].1.candidate.result.probe(), str_ty);
    assert_eq!(
        inherited[0].1.candidate.name,
        ResolvedName::Member {
            owner: base_tid,
            member_index: member_index_named(db.db(), base_tid, "inherited"),
        }
    );

    // Overloaded methods across `Sub` and `Base` are both returned.
    let overloaded = members_of_classes(&ctx, &[sub_ty], "overloaded", false);
    assert_eq!(overloaded.len(), 2);

    // Unknown method name returns empty.
    assert!(members_of_classes(&ctx, &[sub_ty], "doesNotExist", false).is_empty());
}

#[test]
fn members_of_classes_deduplicates_shared_ancestors_and_applies_overrides_across_multiple_bounds() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         interface Root {\n\
             fun shared(): Int\n\
             fun over(): String\n\
         }\n\
         interface Left : Root\n\
         interface Right : Root {\n\
             override fun over(): String\n\
         }\n\
         interface Extra {\n\
             fun distinct(a: Int): Int\n\
         }\n\
         interface Other {\n\
             fun distinct(a: String): String\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 5, 0);
    let root_tid = resolve_class(db.db(), "demo", "Root");
    let left_tid = resolve_class(db.db(), "demo", "Left");
    let right_tid = resolve_class(db.db(), "demo", "Right");
    let extra_tid = resolve_class(db.db(), "demo", "Extra");
    let other_tid = resolve_class(db.db(), "demo", "Other");

    let left_ty = applied_ty(db.db(), left_tid, &[], Nullability::NotNull);
    let right_ty = applied_ty(db.db(), right_tid, &[], Nullability::NotNull);
    let extra_ty = applied_ty(db.db(), extra_tid, &[], Nullability::NotNull);
    let other_ty = applied_ty(db.db(), other_tid, &[], Nullability::NotNull);

    // `shared` inherited by both `Left` and `Right` appears once, attributed to first root (`Left`).
    let shared = members_of_classes(&ctx, &[left_ty, right_ty], "shared", false);
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].0, left_ty);
    assert_eq!(
        shared[0].1.candidate.name,
        ResolvedName::Member {
            owner: root_tid,
            member_index: member_index_named(db.db(), root_tid, "shared"),
        }
    );

    // `over` overridden by `Right` eliminates `Root.over` even though `Left` comes first.
    let over = members_of_classes(&ctx, &[left_ty, right_ty], "over", false);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].0, right_ty);
    assert_eq!(
        over[0].1.candidate.name,
        ResolvedName::Member {
            owner: right_tid,
            member_index: member_index_named(db.db(), right_tid, "over"),
        }
    );

    // Unrelated interfaces with same name and distinct parameters both survive with their own reaching class.
    let distinct = members_of_classes(&ctx, &[extra_ty, other_ty], "distinct", false);
    assert_eq!(distinct.len(), 2);
    assert!(distinct.iter().any(|(c, _)| *c == extra_ty));
    assert!(distinct.iter().any(|(c, _)| *c == other_ty));
}

#[test]
fn with_explicit_type_args_passes_through_when_witnesses_empty() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun <T> id(x: T): T = x\n\
         fun caller() { id(1) }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let call = call_expr(&ctx, "id");
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let c1 = make_candidate(ResolvedName::Error, "id", vec![int_ty], int_ty);
    let out = with_explicit_type_args(&ctx, vec![c1], call, &[]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(out[0].params, vec![int_ty]);
}

#[test]
fn with_explicit_type_args_substitutes_matching_candidates_and_filters_mismatched_counts() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         fun <T> pick(x: T): T = x\n\
         fun <A, B> pick(a: A, b: B): B = b\n\
         fun pick(x: Int): Int = x\n\
         fun caller() {\n\
             pick<String>(\"a\")\n\
             pick<String, Int>(\"a\", 1)\n\
             pick<String, Int, Boolean>(\"a\")\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 3, 0);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let c_one = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
        Site::Declared,
    )
    .expect("expected 1-param generic candidate");
    let c_two = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        },
        Site::Declared,
    )
    .expect("expected 2-param generic candidate");
    let c_zero = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        Site::Declared,
    )
    .expect("expected non-generic candidate");

    let all = vec![c_one, c_two, c_zero];

    // 1 witness: keeps only `pick<T>` with `T = String`.
    let (call1, _) = nth_call_and_args(&ctx, "pick", 0);
    let res1 = with_explicit_type_args(&ctx, all.clone(), call1, &[str_ty]);
    assert_eq!(res1.len(), 1);
    assert_eq!(res1[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(res1[0].params, vec![str_ty]);
    assert_eq!(res1[0].result.probe(), str_ty);

    // 2 witnesses: keeps only `pick<A, B>` with `A = String, B = Int`.
    let (call2, _) = nth_call_and_args(&ctx, "pick", 1);
    let res2 = with_explicit_type_args(&ctx, all.clone(), call2, &[str_ty, int_ty]);
    assert_eq!(res2.len(), 1);
    assert_eq!(res2[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(res2[0].params, vec![str_ty, int_ty]);
    assert_eq!(res2[0].result.probe(), int_ty);

    // 3 witnesses: no candidate has 3 type parameters -> retains all 3 marked `WrongCount`.
    let (call3, _) = nth_call_and_args(&ctx, "pick", 2);
    let res3 = with_explicit_type_args(&ctx, all, call3, &[str_ty, int_ty, bool_ty]);
    assert_eq!(res3.len(), 3);
    assert!(
        res3.iter()
            .all(|c| c.type_arg_fit == TypeArgFit::WrongCount)
    );
}

#[test]
fn with_explicit_type_args_handles_kotlin_underscore_witness_and_java_callee() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         public class JUtil {\n\
             public static <T> T echo(T value) { return value; }\n\
         }\n",
    );
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         fun <A, B> pair(a: A, b: B): B = b\n\
         fun caller() {\n\
             pair<String, _>(\"a\", 1)\n\
             JUtil.echo<String>(\"a\")\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Underscore `_` witness keeps the second type parameter uninstantiated while substituting `A = String`.
    let (pair_call, _) = nth_call_and_args(&ctx, "pair", 0);
    let pair_cand = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
        Site::Declared,
    )
    .expect("expected pair candidate");
    let pair_out = with_explicit_type_args(
        &ctx,
        vec![pair_cand],
        pair_call,
        &[str_ty, Type::new_error(db.db())],
    );
    assert_eq!(pair_out.len(), 1);
    assert_eq!(pair_out[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(pair_out[0].params[0], str_ty);
    assert!(matches!(
        pair_out[0].params[1].kind(db.db()),
        TypeKind::TypeParam { index: 1, .. }
    ));

    // Explicit witness applied to Java generic method adapts nullability and substitutes `T`.
    let (echo_call, _) = nth_call_and_args(&ctx, "echo", 0);
    let jutil_tid = resolve_class(db.db(), "demo", "JUtil");
    let echo_name = ResolvedName::Member {
        owner: jutil_tid,
        member_index: member_index_named(db.db(), jutil_tid, "echo"),
    };
    let echo_cand =
        Candidate::of(&ctx, &echo_name, Site::Declared).expect("expected echo candidate");
    let echo_out = with_explicit_type_args(&ctx, vec![echo_cand], echo_call, &[str_ty]);
    assert_eq!(echo_out.len(), 1);
    assert_eq!(echo_out[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(
        echo_out[0].params[0].with_nullability_stripped(db.db()),
        str_ty.with_nullability_stripped(db.db())
    );
}

#[test]
fn with_explicit_type_args_marks_non_generic_only_pool_as_wrong_count() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun caller() { plain<Int>() }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let call = call_expr(&ctx, "plain");
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let non_generic = make_candidate(ResolvedName::Error, "plain", vec![], int_ty);
    let generic_owner = resolve_class(db.db(), "kotlin", "Int");
    let mut two_param = make_candidate(ResolvedName::Error, "plain", vec![], int_ty);
    two_param.type_params = Some(make_own_type_params(
        generic_owner,
        &["A", "B"],
        vec![vec![], vec![]],
    ));

    let out = with_explicit_type_args(&ctx, vec![non_generic, two_param], call, &[int_ty]);
    assert_eq!(out.len(), 2);
    assert!(out.iter().all(|c| c.type_arg_fit == TypeArgFit::WrongCount));
}

#[test]
fn overrides_java_method_distinguishes_java_sam_overrides_from_kotlin_only_and_static_methods() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         import java.lang.Runnable;\n\
         public class JBase {\n\
             public void execute(Runnable r) {}\n\
             public static void staticRun(Runnable r) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import java.lang.Runnable\n\
         open class KBase {\n\
             open fun kRun(r: Runnable) {}\n\
         }\n\
         class KChild : JBase() {\n\
             override fun execute(r: Runnable) {}\n\
             fun execute(r: Runnable, tag: Int) {}\n\
             fun staticRun(r: Runnable) {}\n\
             fun ownOnly(r: Runnable) {}\n\
         }\n\
         class KSub : KBase() {\n\
             override fun kRun(r: Runnable) {}\n\
         }\n\
         fun caller(c: KChild, s: KSub) {\n\
             c.execute { }\n\
             c.execute({ }, 1)\n\
             c.staticRun { }\n\
             c.ownOnly { }\n\
             s.kRun { }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 3, 0);
    let kchild_tid = resolve_class(db.db(), "demo", "KChild");
    let ksub_tid = resolve_class(db.db(), "demo", "KSub");
    let unit_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let lambda_ty = fn_ty(db.db(), None, &[], unit_ty, false);

    fn make_kc<'db>(
        ctx: &vlie_inference_context::context::InferenceContext<'db>,
        owner: vlie_salsa::TypeId<'db>,
        member_index: u32,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        arg_tys: &[Type<'db>],
    ) -> KotlinCandidate<'db> {
        let name = ResolvedName::Member {
            owner,
            member_index,
        };
        let sig = Candidate::of(ctx, &name, Site::Declared).expect("expected candidate");
        let mut kc = KotlinCandidate::new(ctx, sig, Some(call), args, args.len(), &[]);
        let eff = kc.effective_params.clone().unwrap_or_default();
        kc.converted_params = ConvertedParameters::for_call(ctx, &eff, arg_tys, args);
        assert!(
            kc.converted_params.as_ref().is_some_and(|p| p.java_sam),
            "expected java_sam conversion to be active"
        );
        kc
    }

    let exec_indices = crate::common::member_indices_named(db.db(), kchild_tid, "execute");
    // 1. `KChild.execute(Runnable)` overrides `JBase.execute(Runnable)` -> NOT low priority.
    let (c0, a0) = nth_call_and_args(&ctx, "execute", 0);
    let kc_override = make_kc(&ctx, kchild_tid, exec_indices[0], c0, &a0, &[lambda_ty]);
    assert!(!kc_override.has_low_priority_sam_conversion(&ctx));

    // 2. `KChild.execute(Runnable, Int)` is an overload (different arity/erasure), NOT an override -> low priority.
    let (c1, a1) = nth_call_and_args(&ctx, "execute", 1);
    let kc_overload = make_kc(
        &ctx,
        kchild_tid,
        exec_indices[1],
        c1,
        &a1,
        &[lambda_ty, int_ty],
    );
    assert!(kc_overload.has_low_priority_sam_conversion(&ctx));

    // 3. `KChild.staticRun(Runnable)` matches a `static` Java method name, which is NOT overridden -> low priority.
    let (c2, a2) = nth_call_and_args(&ctx, "staticRun", 0);
    let kc_static = make_kc(
        &ctx,
        kchild_tid,
        member_index_named(db.db(), kchild_tid, "staticRun"),
        c2,
        &a2,
        &[lambda_ty],
    );
    assert!(kc_static.has_low_priority_sam_conversion(&ctx));

    // 4. `KChild.ownOnly(Runnable)` has no matching inherited method -> low priority.
    let (c3, a3) = nth_call_and_args(&ctx, "ownOnly", 0);
    let kc_own = make_kc(
        &ctx,
        kchild_tid,
        member_index_named(db.db(), kchild_tid, "ownOnly"),
        c3,
        &a3,
        &[lambda_ty],
    );
    assert!(kc_own.has_low_priority_sam_conversion(&ctx));

    // 5. `KSub.kRun(Runnable)` overrides a Kotlin (non-Java) superclass method -> still low priority.
    let (c4, a4) = nth_call_and_args(&ctx, "kRun", 0);
    let kc_kotlin_override = make_kc(
        &ctx,
        ksub_tid,
        member_index_named(db.db(), ksub_tid, "kRun"),
        c4,
        &a4,
        &[lambda_ty],
    );
    assert!(kc_kotlin_override.has_low_priority_sam_conversion(&ctx));
}
