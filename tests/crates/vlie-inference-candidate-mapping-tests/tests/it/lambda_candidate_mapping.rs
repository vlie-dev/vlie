// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::lambda_candidate_mapping`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::lambda_candidate_mapping::{
    candidate_by_shape, explicit_witnesses, map_kotlin_candidate, receiver_member_candidates,
};
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    make_candidate, member_index_named, prim_ty, resolve_class,
};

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
fn map_kotlin_candidate_skips_mapping_in_java_and_projects_named_defaults_and_varargs_in_kotlin() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JHost {\n\
             void caller() { work(1); }\n\
             void work(int a, int b) {}\n\
         }\n",
    );
    let (kt_sf, kt_fid) = db.add_kotlin(
        "package demo\n\
         fun action(first: Int, second: String = \"\", third: Boolean = false) {}\n\
         fun caller() {\n\
             action(third = true, first = 1)\n\
             action(1)\n\
             action(bogus = 1)\n\
             action(first = 1, first = 2)\n\
         }\n",
    );
    db.seal_workspace();

    // Java context returns candidate untouched without running Kotlin argument mapping.
    let j_ctx = context_for(db.db(), java_sf, 0, 0);
    let (jcall, jargs) = nth_call_and_args(&j_ctx, "work", 0);
    let int_prim = prim_ty(db.db(), PrimitiveType::Int);
    let jcand = make_candidate(
        ResolvedName::Error,
        "work",
        vec![int_prim, int_prim],
        int_prim,
    );
    let jmapped = map_kotlin_candidate(&j_ctx, jcall, &jargs, jcand)
        .expect("Java context must bypass Kotlin mapping");
    assert_eq!(jmapped.params, vec![int_prim, int_prim]);
    assert!(jmapped.kotlin_mapping.is_none());

    // Kotlin context projects named arguments and defaults, and rejects invalid shapes.
    let k_ctx = context_for(db.db(), kt_sf, 1, 0);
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
    let kcand = Candidate::of(
        &k_ctx,
        &ResolvedName::TopLevelFn {
            file: kt_fid,
            item_index: 0,
        },
        Site::Declared,
    )
    .expect("expected action candidate");

    let (c0, a0) = nth_call_and_args(&k_ctx, "action", 0);
    let m0 = map_kotlin_candidate(&k_ctx, c0, &a0, kcand.clone())
        .expect("expected reordered named args to succeed");
    assert_eq!(m0.params, vec![bool_ty, int_ty]);
    assert_eq!(
        m0.kotlin_mapping.as_ref().map(|m| m.omitted_defaults),
        Some(1)
    );

    let (c1, a1) = nth_call_and_args(&k_ctx, "action", 1);
    let m1 = map_kotlin_candidate(&k_ctx, c1, &a1, kcand.clone())
        .expect("expected omitted defaults to succeed");
    assert_eq!(m1.params, vec![int_ty]);

    // Unknown named argument -> None.
    let (c2, a2) = nth_call_and_args(&k_ctx, "action", 2);
    assert!(map_kotlin_candidate(&k_ctx, c2, &a2, kcand.clone()).is_none());

    // Duplicate named argument -> None.
    let (c3, a3) = nth_call_and_args(&k_ctx, "action", 3);
    assert!(map_kotlin_candidate(&k_ctx, c3, &a3, kcand).is_none());
}

#[test]
fn candidate_by_shape_filters_by_mapping_and_potential_applicability_for_lambdas() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (kt_sf, kt_fid) = db.add_kotlin(
        "package demo\n\
         fun applyOne(f: (Int) -> String) {}\n\
         fun applyNum(x: Int) {}\n\
         fun caller() {\n\
             applyOne { x -> \"\" }\n\
             applyOne { x, y -> \"\" }\n\
             applyOne(bad = { x -> \"\" })\n\
             applyNum { x -> x }\n\
             applyNum(42)\n\
         }\n",
    );
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         import java.util.function.Function;\n\
         public class JCheck {\n\
             void run() {\n\
                 accept(x -> \"ok\");\n\
                 accept((x, y) -> \"bad\");\n\
             }\n\
             void accept(Function<Integer, String> fn) {}\n\
         }\n",
    );
    db.seal_workspace();

    let k_ctx = context_for(db.db(), kt_sf, 2, 0);
    let c_one = Candidate::of(
        &k_ctx,
        &ResolvedName::TopLevelFn {
            file: kt_fid,
            item_index: 0,
        },
        Site::Declared,
    )
    .expect("expected applyOne");
    let c_num = Candidate::of(
        &k_ctx,
        &ResolvedName::TopLevelFn {
            file: kt_fid,
            item_index: 1,
        },
        Site::Declared,
    )
    .expect("expected applyNum");

    // Matching 1-param lambda -> Some.
    let (c0, a0) = nth_call_and_args(&k_ctx, "applyOne", 0);
    assert!(candidate_by_shape(&k_ctx, c0, &a0, c_one.clone()).is_some());

    // 2-param lambda against 1-param function -> rejected by `potentially_applicable`.
    let (c1, a1) = nth_call_and_args(&k_ctx, "applyOne", 1);
    assert!(candidate_by_shape(&k_ctx, c1, &a1, c_one.clone()).is_none());

    // Unknown named arg -> rejected by `map_kotlin_candidate`.
    let (c2, a2) = nth_call_and_args(&k_ctx, "applyOne", 2);
    assert!(candidate_by_shape(&k_ctx, c2, &a2, c_one).is_none());

    // Lambda passed to non-functional `Int` -> None.
    let (c3, a3) = nth_call_and_args(&k_ctx, "applyNum", 0);
    assert!(candidate_by_shape(&k_ctx, c3, &a3, c_num.clone()).is_none());

    // Plain integer passed to `Int` -> Some.
    let (c4, a4) = nth_call_and_args(&k_ctx, "applyNum", 1);
    assert!(candidate_by_shape(&k_ctx, c4, &a4, c_num).is_some());

    // Java context: 1-param lambda fits `Function<Integer, String>`, 2-param lambda does not.
    let j_ctx = context_for(db.db(), java_sf, 0, 0);
    let jcheck_tid = resolve_class(db.db(), "demo", "JCheck");
    let j_accept = Candidate::of(
        &j_ctx,
        &ResolvedName::Member {
            owner: jcheck_tid,
            member_index: member_index_named(db.db(), jcheck_tid, "accept"),
        },
        Site::Declared,
    )
    .expect("expected accept");
    let (ja0_call, ja0_args) = nth_call_and_args(&j_ctx, "accept", 0);
    let (ja1_call, ja1_args) = nth_call_and_args(&j_ctx, "accept", 1);
    assert!(candidate_by_shape(&j_ctx, ja0_call, &ja0_args, j_accept.clone()).is_some());
    assert!(candidate_by_shape(&j_ctx, ja1_call, &ja1_args, j_accept).is_none());
}

#[test]
fn explicit_witnesses_handles_java_kotlin_count_mismatch_and_underscore_placeholders() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JGeneric {\n\
             public <A, B> void pair(A a, B b) {}\n\
             void caller() {\n\
                 this.<String, Integer>pair(\"a\", 1);\n\
                 this.pair(\"a\", 1);\n\
             }\n\
         }\n",
    );
    let (kt_sf, kt_fid) = db.add_kotlin(
        "package demo\n\
         fun <A, B> kpair(a: A, b: B) {}\n\
         fun caller(j: JGeneric) {\n\
             kpair<String, Int>(\"a\", 1)\n\
             kpair<String, _>(\"a\", 1)\n\
             kpair(\"a\", 1)\n\
             j.pair<String, Int>(\"a\", 1)\n\
         }\n",
    );
    db.seal_workspace();

    // Java call with `<String, Integer>`: matches count 2, returns empty for wrong count or omitted args.
    let j_ctx = context_for(db.db(), java_sf, 0, 1);
    let jgen_tid = resolve_class(db.db(), "demo", "JGeneric");
    let j_cand = Candidate::of(
        &j_ctx,
        &ResolvedName::Member {
            owner: jgen_tid,
            member_index: member_index_named(db.db(), jgen_tid, "pair"),
        },
        Site::Declared,
    )
    .expect("expected JGeneric.pair");
    let j_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let j_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let (jc0, _) = nth_call_and_args(&j_ctx, "pair", 0);
    let (jc1, _) = nth_call_and_args(&j_ctx, "pair", 1);

    let jw = explicit_witnesses(&j_ctx, jc0, &j_cand, 2);
    assert_eq!(jw.len(), 2);
    assert_eq!(jw[0].0, 0);
    assert_eq!(
        jw[0].1.with_nullability_stripped(db.db()),
        j_str.with_nullability_stripped(db.db())
    );
    assert_eq!(jw[1].0, 1);
    assert_eq!(
        jw[1].1.with_nullability_stripped(db.db()),
        j_int.with_nullability_stripped(db.db())
    );
    assert!(explicit_witnesses(&j_ctx, jc0, &j_cand, 1).is_empty());
    assert!(explicit_witnesses(&j_ctx, jc1, &j_cand, 2).is_empty());

    // Kotlin call with `<String, Int>`, `<String, _>`, omitted args, and Java callee.
    let k_ctx = context_for(db.db(), kt_sf, 1, 0);
    let k_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let k_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let k_cand = Candidate::of(
        &k_ctx,
        &ResolvedName::TopLevelFn {
            file: kt_fid,
            item_index: 0,
        },
        Site::Declared,
    )
    .expect("expected kpair");

    let (kc0, _) = nth_call_and_args(&k_ctx, "kpair", 0);
    let kw0 = explicit_witnesses(&k_ctx, kc0, &k_cand, 2);
    assert_eq!(kw0, vec![(0, k_str), (1, k_int)]);

    // Underscore `_` at index 1 is filtered out, leaving only index 0.
    let (kc1, _) = nth_call_and_args(&k_ctx, "kpair", 1);
    let kw1 = explicit_witnesses(&k_ctx, kc1, &k_cand, 2);
    assert_eq!(kw1, vec![(0, k_str)]);

    // No explicit type arguments -> empty.
    let (kc2, _) = nth_call_and_args(&k_ctx, "kpair", 2);
    assert!(explicit_witnesses(&k_ctx, kc2, &k_cand, 2).is_empty());

    // Kotlin call to Java generic callee adapts explicit Java type args.
    let (kj_call, _) = nth_call_and_args(&k_ctx, "pair", 0);
    let kj_cand = Candidate::of(
        &k_ctx,
        &ResolvedName::Member {
            owner: jgen_tid,
            member_index: member_index_named(db.db(), jgen_tid, "pair"),
        },
        Site::Declared,
    )
    .expect("expected JGeneric.pair in Kotlin");
    let kjw = explicit_witnesses(&k_ctx, kj_call, &kj_cand, 2);
    assert_eq!(kjw.len(), 2);
    assert_eq!(kjw[0].0, 0);
    assert_eq!(kjw[1].0, 1);
}

#[test]
fn receiver_member_candidates_filters_interface_statics_overrides_and_arity() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         public interface JFace {\n\
             static void helper(int x) {}\n\
             void inst(int x);\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Base : JFace {\n\
             override fun inst(x: Int) {}\n\
             open fun work(x: Int) {}\n\
             fun inherited(a: Int, b: String = \"\") {}\n\
         }\n\
         class Child : Base() {\n\
             override fun work(x: Int) {}\n\
             fun work(x: Int, y: Int) {}\n\
             fun testSuper() {\n\
                 super.work(1)\n\
             }\n\
         }\n\
         fun caller(c: Child, f: JFace) {\n\
             c.helper(1)\n\
             c.work(1)\n\
             c.work(1, 2)\n\
             c.work(1, 2, 3)\n\
             c.inherited(1)\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let jface_tid = resolve_class(db.db(), "demo", "JFace");
    let base_tid = resolve_class(db.db(), "demo", "Base");
    let child_tid = resolve_class(db.db(), "demo", "Child");
    let jface_ty = applied_ty(db.db(), jface_tid, &[], Nullability::NotNull);
    let base_ty = applied_ty(db.db(), base_tid, &[], Nullability::NotNull);
    let child_ty = applied_ty(db.db(), child_tid, &[], Nullability::NotNull);

    // Static method of Java interface `JFace` is NOT inherited by `Child`, so it is filtered out
    // on `Child` while still present as an own member on `JFace` directly.
    let (c_helper, a_helper) = nth_call_and_args(&ctx, "helper", 0);
    assert!(receiver_member_candidates(&ctx, c_helper, child_ty, "helper", &a_helper).is_empty());
    assert_eq!(
        receiver_member_candidates(&ctx, c_helper, jface_ty, "helper", &a_helper).len(),
        1
    );

    // `c.work(1)` returns only `Child.work(Int)` (overriding `Base.work(Int)` and excluding 2-arg overload).
    let (c_w1, a_w1) = nth_call_and_args(&ctx, "work", 0);
    let w1 = receiver_member_candidates(&ctx, c_w1, child_ty, "work", &a_w1);
    assert_eq!(w1.len(), 1);
    assert!(matches!(
        w1[0].name,
        ResolvedName::Member { owner, .. } if owner == child_tid
    ));

    // `c.work(1, 2)` returns only the 2-arg overload.
    let (c_w2, a_w2) = nth_call_and_args(&ctx, "work", 1);
    let w2 = receiver_member_candidates(&ctx, c_w2, child_ty, "work", &a_w2);
    assert_eq!(w2.len(), 1);
    assert_eq!(w2[0].params.len(), 2);

    // `c.work(1, 2, 3)` matches no overload.
    let (c_w3, a_w3) = nth_call_and_args(&ctx, "work", 2);
    assert!(receiver_member_candidates(&ctx, c_w3, child_ty, "work", &a_w3).is_empty());

    // `c.inherited(1)` maps omitted default `b` on inherited `Base.inherited`.
    let (c_inh, a_inh) = nth_call_and_args(&ctx, "inherited", 0);
    let inh = receiver_member_candidates(&ctx, c_inh, child_ty, "inherited", &a_inh);
    assert_eq!(inh.len(), 1);
    assert_eq!(inh[0].params.len(), 1);

    // `super.work(1)` inside `Child.testSuper` sets `is_super_call = true` and finds `Base.work`.
    let super_ctx = context_for(db.db(), sf, 1, 2);
    let (c_sup, a_sup) = nth_call_and_args(&super_ctx, "work", 0);
    let sup_cands = receiver_member_candidates(&super_ctx, c_sup, base_ty, "work", &a_sup);
    assert_eq!(sup_cands.len(), 1);
    assert!(matches!(
        sup_cands[0].name,
        ResolvedName::Member { owner, .. } if owner == base_tid
    ));
}

#[test]
fn receiver_member_candidates_handles_intersection_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         interface Alpha { fun ping(x: Int) }\n\
         interface Beta { fun ping(x: String) }\n\
         fun caller(x: Any) {\n\
             x.ping(1)\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let alpha_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Alpha"),
        &[],
        Nullability::NotNull,
    );
    let beta_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Beta"),
        &[],
        Nullability::NotNull,
    );
    let both = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([alpha_ty, beta_ty])),
        Nullability::NotNull,
    );
    let (call, args) = nth_call_and_args(&ctx, "ping", 0);

    let cands = receiver_member_candidates(&ctx, call, both, "ping", &args);
    assert_eq!(cands.len(), 2);
}
