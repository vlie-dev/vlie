// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `diamond_applicability_fails`, `made_diamond_selection`, and
//! `typing_diamond_selection` (exercising private `select_diamond`).

use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_preparation::{
    diamond_applicability_fails, made_diamond_selection, typing_diamond_selection,
};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use super::{applied_ty, ctx_for_member_named, find_new_anon_expr, find_new_expr, java_db, raw_ty};
use crate::common::{add_java_lang_stubs, find_all_exprs_sorted, resolve_class};

#[test]
fn diamond_applicability_fails_when_argument_violates_declared_bound() {
    let (db, sf) = java_db(
        "package p;\n\
         public class NumBox<T extends Number> {\n\
             public NumBox(T v) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s, Integer i) {\n\
                 new NumBox<>(s);\n\
                 new NumBox<>(i);\n\
             }\n\
         }\n",
    );
    let num_box = resolve_class(db.db(), "p", "NumBox");
    let caller = resolve_class(db.db(), "p", "Caller");
    let string_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let integer_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { diamond: true, .. }));
    assert_eq!(news.len(), 2);

    let bad_args = match &ctx.bwsm.body.exprs[news[0]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let good_args = match &ctx.bwsm.body.exprs[news[1]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(bad_args[0], InferTy::Resolved(string_ty));
    ctx.in_progress
        .record_expr(good_args[0], InferTy::Resolved(integer_ty));

    assert!(diamond_applicability_fails(
        &mut ctx, news[0], num_box, &bad_args
    ));
    assert!(!diamond_applicability_fails(
        &mut ctx, news[1], num_box, &good_args
    ));
}

#[test]
fn diamond_applicability_fails_on_contradictory_invariant_equality_bounds() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class SamePair<T> {\n\
             public SamePair(List<T> a, List<T> b) {}\n\
         }\n\
         public class Caller {\n\
             void use(List<Integer> ints, List<String> strs) {\n\
                 new SamePair<>(ints, strs);\n\
             }\n\
         }\n",
    );
    let same_pair = resolve_class(db.db(), "p", "SamePair");
    let caller = resolve_class(db.db(), "p", "Caller");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let list_int = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let list_str = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");
    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(list_int));
    ctx.in_progress
        .record_expr(args[1], InferTy::Resolved(list_str));

    assert!(diamond_applicability_fails(
        &mut ctx, new_id, same_pair, &args
    ));
}

#[test]
fn diamond_applicability_skips_poly_lambda_method_ref_conditional_and_error_args() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.ArrayList;\n\
         public class NumBox<T extends Number> {\n\
             public NumBox(T v) {}\n\
         }\n\
         public class Caller {\n\
             void use(boolean flag, String s) {\n\
                 new NumBox<>(new ArrayList<>());\n\
                 new NumBox<>(() -> {});\n\
                 new NumBox<>(String::length);\n\
                 new NumBox<>(flag ? s : s);\n\
                 new NumBox<>(s);\n\
             }\n\
         }\n",
    );
    let num_box = resolve_class(db.db(), "p", "NumBox");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { diamond: true, .. }));
    // news[0] is outer `new NumBox<>(new ArrayList<>())`, news[1] is inner `new ArrayList<>()`,
    // news[2] is lambda, news[3] is method ref, news[4] is conditional, news[5] is error-typed `s`.
    assert_eq!(news.len(), 6);
    for &idx in &[0usize, 2, 3, 4, 5] {
        let args = match &ctx.bwsm.body.exprs[news[idx]] {
            Expr::New { args, .. } => args.clone(),
            _ => panic!("expected New"),
        };
        if idx == 5 {
            ctx.in_progress
                .record_expr(args[0], InferTy::Resolved(Type::new_error(db.db())));
        } else {
            ctx.in_progress
                .record_expr(args[0], InferTy::Resolved(str_ty));
        }
        assert!(
            !diamond_applicability_fails(&mut ctx, news[idx], num_box, &args),
            "poly/error arg at index {idx} must not fail applicability"
        );
    }
}

#[test]
fn diamond_applicability_returns_false_for_non_generic_or_arity_mismatch() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Plain {\n\
             public Plain(String s) {}\n\
         }\n\
         public class NumBox<T extends Number> {\n\
             public NumBox(T a, T b) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s) {\n\
                 new Plain(s);\n\
                 new NumBox<>(s);\n\
             }\n\
         }\n",
    );
    let plain = resolve_class(db.db(), "p", "Plain");
    let num_box = resolve_class(db.db(), "p", "NumBox");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { .. }));
    assert_eq!(news.len(), 2);
    let plain_args = match &ctx.bwsm.body.exprs[news[0]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let box_args = match &ctx.bwsm.body.exprs[news[1]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(plain_args[0], InferTy::Resolved(str_ty));
    ctx.in_progress
        .record_expr(box_args[0], InferTy::Resolved(str_ty));

    assert!(!diamond_applicability_fails(
        &mut ctx,
        news[0],
        plain,
        &plain_args
    ));
    assert!(!diamond_applicability_fails(
        &mut ctx, news[1], num_box, &box_args
    ));
}

#[test]
fn diamond_applicability_succeeds_if_any_overloaded_constructor_is_consistent() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Flex<T extends Number> {\n\
             public Flex(T n) {}\n\
             public Flex(String s) {}\n\
         }\n\
         public class Strict<T extends Number> {\n\
             public Strict(T n) {}\n\
             public Strict(java.util.List<T> xs) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s) {\n\
                 new Flex<>(s);\n\
                 new Strict<>(s);\n\
             }\n\
         }\n",
    );
    let flex = resolve_class(db.db(), "p", "Flex");
    let strict = resolve_class(db.db(), "p", "Strict");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { diamond: true, .. }));
    assert_eq!(news.len(), 2);
    let flex_args = match &ctx.bwsm.body.exprs[news[0]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let strict_args = match &ctx.bwsm.body.exprs[news[1]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(flex_args[0], InferTy::Resolved(str_ty));
    ctx.in_progress
        .record_expr(strict_args[0], InferTy::Resolved(str_ty));

    assert!(!diamond_applicability_fails(
        &mut ctx, news[0], flex, &flex_args
    ));
    assert!(diamond_applicability_fails(
        &mut ctx,
        news[1],
        strict,
        &strict_args
    ));
}

#[test]
fn diamond_applicability_handles_varargs_constructor_bound_check() {
    let (db, sf) = java_db(
        "package p;\n\
         public class VarBox<T extends Number> {\n\
             public VarBox(T... items) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s, Integer i) {\n\
                 new VarBox<>(s, s);\n\
                 new VarBox<>(i, i);\n\
                 new VarBox<>();\n\
             }\n\
         }\n",
    );
    let var_box = resolve_class(db.db(), "p", "VarBox");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { diamond: true, .. }));
    assert_eq!(news.len(), 3);
    let bad_args = match &ctx.bwsm.body.exprs[news[0]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let good_args = match &ctx.bwsm.body.exprs[news[1]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let empty_args = match &ctx.bwsm.body.exprs[news[2]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    for &a in bad_args.iter() {
        ctx.in_progress.record_expr(a, InferTy::Resolved(str_ty));
    }
    for &a in good_args.iter() {
        ctx.in_progress.record_expr(a, InferTy::Resolved(int_ty));
    }

    assert!(diamond_applicability_fails(
        &mut ctx, news[0], var_box, &bad_args
    ));
    assert!(!diamond_applicability_fails(
        &mut ctx, news[1], var_box, &good_args
    ));
    assert!(!diamond_applicability_fails(
        &mut ctx,
        news[2],
        var_box,
        &empty_args
    ));
}

#[test]
fn diamond_applicability_reuses_cached_selection_when_tid_matches() {
    let (db, sf) = java_db(
        "package p;\n\
         public class NumBox<T extends Number> {\n\
             public NumBox(T v) {}\n\
         }\n\
         public class Other<T> {\n\
             public Other(T v) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s) {\n\
                 new NumBox<>(s);\n\
             }\n\
         }\n",
    );
    let num_box = resolve_class(db.db(), "p", "NumBox");
    let other = resolve_class(db.db(), "p", "Other");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, caller, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    // Cache a selection for `num_box` first.
    let sel = typing_diamond_selection(&mut ctx, new_id, num_box, &args).expect("selection");
    ctx.diamond_selections.insert(new_id, sel);
    assert!(diamond_applicability_fails(
        &mut ctx, new_id, num_box, &args
    ));

    // Cache for `other` should be ignored when querying `num_box`.
    let other_sel = typing_diamond_selection(&mut ctx, new_id, other, &args).expect("other sel");
    ctx.diamond_selections.insert(new_id, other_sel);
    assert!(diamond_applicability_fails(
        &mut ctx, new_id, num_box, &args
    ));
    assert!(!diamond_applicability_fails(&mut ctx, new_id, other, &args));
}

#[test]
fn diamond_applicability_respects_protected_visibility_for_new_vs_anonymous() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_base, _) = db.add_java(
        "package a;\n\
         public class ProtBox<T extends Number> {\n\
             protected ProtBox(String s) {}\n\
             public ProtBox(T n) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.ProtBox;\n\
         public class Outside {\n\
             void use(String s) {\n\
                 new ProtBox<>(s);\n\
                 new ProtBox<>(s) {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let prot_box = resolve_class(db.db(), "a", "ProtBox");
    let outside = resolve_class(db.db(), "b", "Outside");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf_caller, 0, outside, "use");

    let new_id = find_new_expr(&ctx);
    let anon_id = find_new_anon_expr(&ctx);
    let new_args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let anon_args = match &ctx.bwsm.body.exprs[anon_id] {
        Expr::NewAnonymous { args, .. } => args.clone(),
        _ => panic!("expected NewAnonymous"),
    };
    ctx.in_progress
        .record_expr(new_args[0], InferTy::Resolved(str_ty));
    ctx.in_progress
        .record_expr(anon_args[0], InferTy::Resolved(str_ty));

    // `new ProtBox<>(s)` outside package `a` sees only `public ProtBox(T n)` -> fails bound.
    assert!(diamond_applicability_fails(
        &mut ctx, new_id, prot_box, &new_args
    ));
    // `new ProtBox<>(s) {}` (anonymous subclass) CAN reach `protected ProtBox(String)` -> passes!
    assert!(!diamond_applicability_fails(
        &mut ctx, anon_id, prot_box, &anon_args
    ));
}

#[test]
fn diamond_applicability_falls_back_when_all_constructors_inaccessible() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_base, _) = db.add_java(
        "package a;\n\
         public class HiddenBox<T extends Number> {\n\
             private HiddenBox(T n) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.HiddenBox;\n\
         public class Outside {\n\
             void use(String s, Integer i) {\n\
                 new HiddenBox<>(s);\n\
                 new HiddenBox<>(i);\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let hidden_box = resolve_class(db.db(), "a", "HiddenBox");
    let outside = resolve_class(db.db(), "b", "Outside");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let mut ctx = ctx_for_member_named(db.db(), sf_caller, 0, outside, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { diamond: true, .. }));
    assert_eq!(news.len(), 2);
    let bad_args = match &ctx.bwsm.body.exprs[news[0]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    let good_args = match &ctx.bwsm.body.exprs[news[1]] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(bad_args[0], InferTy::Resolved(str_ty));
    ctx.in_progress
        .record_expr(good_args[0], InferTy::Resolved(int_ty));

    assert!(diamond_applicability_fails(
        &mut ctx, news[0], hidden_box, &bad_args
    ));
    assert!(!diamond_applicability_fails(
        &mut ctx, news[1], hidden_box, &good_args
    ));
}

#[test]
fn made_diamond_selection_returns_cached_selection_even_after_arg_types_change() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Box<T> {\n\
             public Box(T v) {}\n\
             public Box(Integer i) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s) {\n\
                 new Box<>(s);\n\
             }\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    let initial = typing_diamond_selection(&mut ctx, new_id, box_tid, &args).expect("initial sel");
    assert_eq!(initial.arg_types, vec![str_ty]);
    ctx.diamond_selections.insert(new_id, initial);

    // Mutate arg type to Integer, then call `made_diamond_selection`: it must keep the cached one.
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(int_ty));
    let reused = made_diamond_selection(&mut ctx, new_id, box_tid, &args).expect("cached sel");
    assert_eq!(reused.tid, box_tid);
    assert_eq!(reused.arg_types, vec![str_ty]);
    assert!(!ctx.diamond_selections.contains_key(&new_id));
}

#[test]
fn made_diamond_selection_recomputes_on_cache_miss_or_tid_mismatch() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Box<T> {\n\
             public Box(T v) {}\n\
         }\n\
         public class Alt<A, B> {\n\
             public Alt(A a) {}\n\
         }\n\
         public class Caller {\n\
             void use(String s) {\n\
                 new Box<>(s);\n\
             }\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let alt_tid = resolve_class(db.db(), "p", "Alt");
    let caller = resolve_class(db.db(), "p", "Caller");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, caller, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    // Cache miss computes fresh selection.
    let fresh = made_diamond_selection(&mut ctx, new_id, box_tid, &args).expect("fresh sel");
    assert_eq!(fresh.tid, box_tid);
    assert_eq!(fresh.cls_count, 1);
    assert_eq!(fresh.arg_types, vec![str_ty]);
    assert!(fresh.selection.best().is_some());

    // Put `fresh` (for `box_tid`) into cache, then query `alt_tid`: mismatch forces recompute.
    ctx.diamond_selections.insert(new_id, fresh);
    let switched = made_diamond_selection(&mut ctx, new_id, alt_tid, &args).expect("switched sel");
    assert_eq!(switched.tid, alt_tid);
    assert_eq!(switched.cls_count, 2);
}

#[test]
fn typing_diamond_selection_reuses_cache_only_when_tid_and_arg_types_match() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Choice<T> {\n\
             public Choice(Object o) {}\n\
             public Choice(String s) {}\n\
         }\n\
         public class Caller {\n\
             void use(Object x) {\n\
                 new Choice<>(x);\n\
             }\n\
         }\n",
    );
    let choice = resolve_class(db.db(), "p", "Choice");
    let caller = resolve_class(db.db(), "p", "Caller");
    let obj_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Object"));
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(obj_ty));

    let sel1 = typing_diamond_selection(&mut ctx, new_id, choice, &args).expect("sel1");
    let first_best = sel1.selection.best().expect("best for Object").name.clone();
    ctx.diamond_selections.insert(new_id, sel1);

    // Same arg_types -> cache hit, removes entry and returns it.
    let sel_hit = typing_diamond_selection(&mut ctx, new_id, choice, &args).expect("sel_hit");
    assert_eq!(sel_hit.arg_types, vec![obj_ty]);
    assert_eq!(
        sel_hit.selection.best().expect("cached best").name,
        first_best
    );
    assert!(!ctx.diamond_selections.contains_key(&new_id));
    ctx.diamond_selections.insert(new_id, sel_hit);

    // Change arg type to String -> cache stale -> recomputes and picks more specific Choice(String)!
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));
    let sel2 = typing_diamond_selection(&mut ctx, new_id, choice, &args).expect("sel2");
    assert_eq!(sel2.arg_types, vec![str_ty]);
    let second_best = sel2.selection.best().expect("best for String").name.clone();
    assert_ne!(first_best, second_best);
}

#[test]
fn typing_diamond_selection_selects_default_constructor_and_handles_non_generic() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Empty<T> {}\n\
         public class Plain {}\n\
         public class Caller {\n\
             void use() {\n\
                 new Empty<>();\n\
                 new Plain();\n\
             }\n\
         }\n",
    );
    let empty = resolve_class(db.db(), "p", "Empty");
    let plain = resolve_class(db.db(), "p", "Plain");
    let caller = resolve_class(db.db(), "p", "Caller");
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, caller, "use");

    let news = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::New { .. }));
    assert_eq!(news.len(), 2);

    let sel = typing_diamond_selection(&mut ctx, news[0], empty, &[]).expect("default diamond");
    assert_eq!(sel.tid, empty);
    assert_eq!(sel.cls_count, 1);
    assert!(sel.arg_types.is_empty());
    let best = sel.selection.best().expect("default ctor selected");
    assert_eq!(best.name, ResolvedName::Type(empty));
    assert!(best.params.is_empty());

    assert!(typing_diamond_selection(&mut ctx, news[1], plain, &[]).is_none());
    assert!(made_diamond_selection(&mut ctx, news[1], plain, &[]).is_none());
}

#[test]
fn select_diamond_prefers_accessible_constructors_over_private_more_specific() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_cls, _) = db.add_java(
        "package a;\n\
         public class Guarded<T> {\n\
             private Guarded(String s) {}\n\
             public Guarded(Object o) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.Guarded;\n\
         public class Client {\n\
             void use(String s) {\n\
                 new Guarded<>(s);\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let guarded = resolve_class(db.db(), "a", "Guarded");
    let client = resolve_class(db.db(), "b", "Client");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let mut ctx = ctx_for_member_named(db.db(), sf_caller, 0, client, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    let sel = typing_diamond_selection(&mut ctx, new_id, guarded, &args).expect("Guarded sel");
    // Only the accessible public constructor should remain in candidates.
    assert_eq!(sel.selection.candidates().len(), 1);
    let best = sel.selection.best().expect("public Object ctor");
    assert!(best.accessible);
    assert!(matches!(
        best.params[0].kind(db.db()),
        vlie_type_model::TypeKind::Applied { base, .. } if *base == obj_tid
    ));
}

#[test]
fn select_diamond_keeps_all_constructors_when_none_are_accessible() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_cls, _) = db.add_java(
        "package a;\n\
         public class Locked<T> {\n\
             private Locked(T x) {}\n\
             private Locked(T x, T y) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.Locked;\n\
         public class Client {\n\
             void use(String s) {\n\
                 new Locked<>(s);\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let locked = resolve_class(db.db(), "a", "Locked");
    let client = resolve_class(db.db(), "b", "Client");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf_caller, 0, client, "use");

    let new_id = find_new_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[new_id] {
        Expr::New { args, .. } => args.clone(),
        _ => panic!("expected New"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    let sel = typing_diamond_selection(&mut ctx, new_id, locked, &args).expect("Locked sel");
    // Both private constructors kept so creation is still typed despite access error.
    assert_eq!(sel.selection.candidates().len(), 2);
    let best = sel.selection.best().expect("1-arg private ctor selected");
    assert_eq!(best.params.len(), 1);
    assert!(!best.accessible);
}

#[test]
fn select_diamond_allows_protected_constructor_for_anonymous_diamond_across_packages() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_base, _) = db.add_java(
        "package a;\n\
         public class Base<T> {\n\
             protected Base(String s) {}\n\
             public Base(Object o) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.Base;\n\
         public class Client {\n\
             void use(String s) {\n\
                 new Base<>(s) {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let base = resolve_class(db.db(), "a", "Base");
    let client = resolve_class(db.db(), "b", "Client");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let str_ty = raw_ty(db.db(), str_tid);
    let mut ctx = ctx_for_member_named(db.db(), sf_caller, 0, client, "use");

    let anon_id = find_new_anon_expr(&ctx);
    let args = match &ctx.bwsm.body.exprs[anon_id] {
        Expr::NewAnonymous { args, .. } => args.clone(),
        _ => panic!("expected NewAnonymous"),
    };
    ctx.in_progress
        .record_expr(args[0], InferTy::Resolved(str_ty));

    let sel = typing_diamond_selection(&mut ctx, anon_id, base, &args).expect("anon diamond sel");
    assert_eq!(sel.selection.candidates().len(), 2);
    let best = sel.selection.best().expect("protected String ctor wins");
    assert!(matches!(
        best.params[0].kind(db.db()),
        vlie_type_model::TypeKind::Applied { base, .. } if *base == str_tid
    ));
}
