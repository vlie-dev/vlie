// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::mapped_members`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::mapped_members::takes_shape;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, member_index_named, resolve_class,
};

fn call_and_args<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    method_name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let call_id = find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name: name, .. } if name.as_str() == method_name),
    );
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (call_id, args)
}

fn nth_call_and_args<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    method_name: &str,
    nth: usize,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let calls = find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name: name, .. } if name.as_str() == method_name),
    );
    let call_id = calls[nth];
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (call_id, args)
}

#[test]
fn empty_candidates_slice_returns_false() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box {\n\
             fun run(f: (Int) -> Unit) {}\n\
         }\n\
         fun caller(b: Box) {\n\
             b.run { x -> x }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let box_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Box"),
        &[],
        Nullability::NotNull,
    );
    let (call, args) = call_and_args(&ctx, "run");

    assert!(!takes_shape(&ctx, box_ty, &[], call, &args));
}

#[test]
fn java_two_param_sam_member_vs_kotlin_one_param_extension_distinguished_by_lambda_arity() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         @FunctionalInterface\n\
         public interface BiConsumer<A, B> {\n\
             void accept(A a, B b);\n\
         }\n\
         public class JMap<K, V> {\n\
             public void forEach(BiConsumer<K, V> action) {}\n\
         }\n",
    );
    let (kt_sf, kt_file_id) = db.add_kotlin(
        "package demo\n\
         class Entry<K, V>(val key: K, val value: V)\n\
         fun <K, V> JMap<K, V>.forEach(action: (Entry<K, V>) -> Unit) {}\n\
         fun caller(m: JMap<String, Int>) {\n\
             m.forEach { k, v -> }\n\
             m.forEach { e -> }\n\
             m.forEach { }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 2, 0);
    let jmap_tid = resolve_class(db.db(), "demo", "JMap");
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
    let receiver = applied_ty(
        db.db(),
        jmap_tid,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let java_member = ResolvedName::Member {
        owner: jmap_tid,
        member_index: member_index_named(db.db(), jmap_tid, "forEach"),
    };
    let kt_ext = ResolvedName::TopLevelFn {
        file: kt_file_id,
        item_index: 1,
    };

    // Call 0: two-parameter lambda `{ k, v -> }` fits Java BiConsumer member, not 1-param extension.
    let (call_two, args_two) = nth_call_and_args(&ctx, "forEach", 0);
    assert!(takes_shape(
        &ctx,
        receiver,
        std::slice::from_ref(&java_member),
        call_two,
        &args_two
    ));
    assert!(!takes_shape(
        &ctx,
        receiver,
        std::slice::from_ref(&kt_ext),
        call_two,
        &args_two
    ));

    // Call 1: one-parameter lambda `{ e -> }` fits 1-param extension, not 2-param Java BiConsumer.
    let (call_one, args_one) = nth_call_and_args(&ctx, "forEach", 1);
    assert!(takes_shape(
        &ctx,
        receiver,
        std::slice::from_ref(&kt_ext),
        call_one,
        &args_one
    ));
    assert!(!takes_shape(
        &ctx,
        receiver,
        std::slice::from_ref(&java_member),
        call_one,
        &args_one
    ));

    // Call 2: parameterless lambda `{ }` fits 1-param extension (implicit `it`), not 2-param BiConsumer.
    let (call_implicit, args_implicit) = nth_call_and_args(&ctx, "forEach", 2);
    assert!(takes_shape(
        &ctx,
        receiver,
        &[kt_ext],
        call_implicit,
        &args_implicit
    ));
    assert!(!takes_shape(
        &ctx,
        receiver,
        &[java_member],
        call_implicit,
        &args_implicit
    ));
}

#[test]
fn mixed_candidates_returns_true_when_any_candidate_matches_shape() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         class Pipe {\n\
             fun process(a: Int, b: Int) {}\n\
         }\n\
         fun Pipe.process(block: (Int) -> Unit) {}\n\
         fun caller(p: Pipe) {\n\
             p.process { x -> x }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let pipe_tid = resolve_class(db.db(), "demo", "Pipe");
    let pipe_ty = applied_ty(db.db(), pipe_tid, &[], Nullability::NotNull);
    let (call, args) = call_and_args(&ctx, "process");

    let member = ResolvedName::Member {
        owner: pipe_tid,
        member_index: member_index_named(db.db(), pipe_tid, "process"),
    };
    let ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };

    assert!(!takes_shape(
        &ctx,
        pipe_ty,
        std::slice::from_ref(&member),
        call,
        &args
    ));
    assert!(takes_shape(
        &ctx,
        pipe_ty,
        std::slice::from_ref(&ext),
        call,
        &args
    ));
    assert!(takes_shape(&ctx, pipe_ty, &[member, ext], call, &args));
}

#[test]
fn named_and_default_arguments_are_validated_by_kotlin_argument_mapping() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Config {\n\
             fun setup(flag: Boolean = false, action: (Int) -> Unit) {}\n\
         }\n\
         fun caller(c: Config) {\n\
             c.setup(action = { x -> x })\n\
             c.setup(unknown = { x -> x })\n\
             c.setup(flag = true, action = { x, y -> })\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let config_tid = resolve_class(db.db(), "demo", "Config");
    let config_ty = applied_ty(db.db(), config_tid, &[], Nullability::NotNull);
    let member = ResolvedName::Member {
        owner: config_tid,
        member_index: member_index_named(db.db(), config_tid, "setup"),
    };

    // Call 0: omitted default + named lambda with matching arity -> true.
    let (c0, a0) = nth_call_and_args(&ctx, "setup", 0);
    assert!(takes_shape(
        &ctx,
        config_ty,
        std::slice::from_ref(&member),
        c0,
        &a0
    ));

    // Call 1: unknown named argument -> rejected by mapping -> false.
    let (c1, a1) = nth_call_and_args(&ctx, "setup", 1);
    assert!(!takes_shape(
        &ctx,
        config_ty,
        std::slice::from_ref(&member),
        c1,
        &a1
    ));

    // Call 2: named arguments map, but 2-param lambda violates 1-param function type -> false.
    let (c2, a2) = nth_call_and_args(&ctx, "setup", 2);
    assert!(!takes_shape(&ctx, config_ty, &[member], c2, &a2));
}

#[test]
fn non_lambda_value_argument_matches_plain_param_and_error_candidates_are_skipped() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Counter {\n\
             fun add(x: Int) {}\n\
         }\n\
         fun caller(c: Counter) {\n\
             c.add(42)\n\
             c.add { x -> x }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let counter_tid = resolve_class(db.db(), "demo", "Counter");
    let counter_ty = applied_ty(db.db(), counter_tid, &[], Nullability::NotNull);
    let member = ResolvedName::Member {
        owner: counter_tid,
        member_index: member_index_named(db.db(), counter_tid, "add"),
    };

    // Non-lambda arg fits plain Int parameter; Error candidate is ignored.
    let (c0, a0) = nth_call_and_args(&ctx, "add", 0);
    assert!(!takes_shape(
        &ctx,
        counter_ty,
        &[ResolvedName::Error],
        c0,
        &a0
    ));
    assert!(takes_shape(
        &ctx,
        counter_ty,
        &[ResolvedName::Error, member.clone()],
        c0,
        &a0
    ));

    // Lambda arg does not fit non-functional Int parameter.
    let (c1, a1) = nth_call_and_args(&ctx, "add", 1);
    assert!(!takes_shape(&ctx, counter_ty, &[member], c1, &a1));
}

#[test]
fn extension_with_receiver_lambda_matches_parameterless_and_rejects_two_params() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         class Scope\n\
         class Target\n\
         fun Target.configure(block: Scope.() -> Unit) {}\n\
         fun caller(t: Target) {\n\
             t.configure { }\n\
             t.configure { a -> a }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 3, 0);
    let target_tid = resolve_class(db.db(), "demo", "Target");
    let target_ty = applied_ty(db.db(), target_tid, &[], Nullability::NotNull);
    let ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };

    let (c0, a0) = nth_call_and_args(&ctx, "configure", 0);
    assert!(takes_shape(
        &ctx,
        target_ty,
        std::slice::from_ref(&ext),
        c0,
        &a0
    ));

    // `Scope.() -> Unit` takes 0 value parameters, so `{ a -> a }` does not fit.
    let (c1, a1) = nth_call_and_args(&ctx, "configure", 1);
    assert!(!takes_shape(&ctx, target_ty, &[ext], c1, &a1));
}

#[test]
fn vararg_member_takes_zero_one_or_multiple_arguments() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Collector {\n\
             fun emit(vararg items: Int) {}\n\
         }\n\
         fun caller(c: Collector) {\n\
             c.emit()\n\
             c.emit(1)\n\
             c.emit(1, 2, 3)\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let collector_tid = resolve_class(db.db(), "demo", "Collector");
    let collector_ty = applied_ty(db.db(), collector_tid, &[], Nullability::NotNull);
    let member = ResolvedName::Member {
        owner: collector_tid,
        member_index: member_index_named(db.db(), collector_tid, "emit"),
    };

    for idx in 0..3 {
        let (call, args) = nth_call_and_args(&ctx, "emit", idx);
        assert!(takes_shape(
            &ctx,
            collector_ty,
            std::slice::from_ref(&member),
            call,
            &args
        ));
    }
}
