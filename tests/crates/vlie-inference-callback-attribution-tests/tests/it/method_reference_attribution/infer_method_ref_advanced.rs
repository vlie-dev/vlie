// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Advanced unit tests for `infer_method_ref_combine`: parameterized unbound qualifiers,
//! raw receiver erasure, generic joining (`nested_method_refs`), explicit type arguments,
//! static vs unbound ambiguity, arity recovery, and J08010 diagnostics.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_context::context::Expected;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, applied_ty, context_for, find_all_exprs_sorted, find_expr, prim_ty,
    resolve_class,
};
use crate::method_reference_attribution::{
    applied_base, bind_type_qualifier, bind_value_receiver, expect_fn_sig, expect_resolved,
    invoke_combine, unsolved_var,
};

// ── Parameterized unbound qualifiers & raw receiver erasure ────────────────

#[test]
fn infer_method_ref_combine_parameterized_unbound_and_raw_receiver_erasure() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             T get() { return null; }\n\
         }\n\
         class Use {\n\
             void m() {\n\
                 Object a = Box<String>::get;\n\
                 Object b = Box::get;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    let box_id = resolve_class(ctx.db, "", "Box");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let obj_id = resolve_class(ctx.db, "java.lang", "Object");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let raw_box = applied_ty(ctx.db, box_id, &[], Nullability::Unknown);
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    bind_type_qualifier(&mut ctx, refs[1], box_id, raw_box);

    // 1. Parameterized unbound `Box<String>::get` against SOLVED `Function<Box<String>, String>`:
    //    `searched.is_some()` triggers by-signature and returns `(Box<String>) -> String`.
    let solved_fn = applied_ty(
        ctx.db,
        func_id,
        &[TypeArg::Invariant(box_str), TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(solved_fn)));
    let res_param = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, p_params, p_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_param));
    assert_eq!(p_params.len(), 1);
    assert_eq!(applied_base(ctx.db, p_params[0]), Some(box_id));
    assert_eq!(applied_base(ctx.db, p_ret), Some(str_id));
    assert_eq!(
        ctx.in_progress.raw_method_ref_qualifiers.get(&refs[0]),
        Some(&false)
    );

    // 2. Raw `Box::get` against `Function<Box, R>` (raw receiver in SAM):
    //    records `raw_method_ref_qualifiers = true` and erases `T` to `Object`.
    let raw_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(raw_box),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(raw_sam)));
    let res_raw = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    assert_eq!(
        ctx.in_progress.raw_method_ref_qualifiers.get(&refs[1]),
        Some(&true)
    );
    let (_, r_params, r_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_raw));
    assert_eq!(r_params.len(), 1);
    assert_eq!(applied_base(ctx.db, r_params[0]), Some(box_id));
    assert_eq!(applied_base(ctx.db, r_ret), Some(obj_id));

    // 3. Raw `Box::get` against `Function<Box<String>, R>` (parameterized receiver in SAM):
    //    records `raw_method_ref_qualifiers = false` and substitutes `T = String` from SAM receiver.
    let param_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(box_str),
            TypeArg::Invariant(unsolved_var(ctx.db, 1)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(param_sam)));
    let res_unraw = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    assert_eq!(
        ctx.in_progress.raw_method_ref_qualifiers.get(&refs[1]),
        Some(&false)
    );
    let (_, u_params, u_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_unraw));
    assert_eq!(u_params.len(), 1);
    assert_eq!(applied_base(ctx.db, u_ret), Some(str_id));
}

// ── Generic methods, nested_method_refs, and explicit type arguments ───────

#[test]
fn infer_method_ref_combine_generic_joining_and_explicit_method_type_args() {
    let (mut db, sf) = TestDb::single_java(
        "class Helper {\n\
             static <T> T id(T x) { return x; }\n\
             static <T> int count(T x) { return 1; }\n\
         }\n\
         class Use {\n\
             static void sink(Object f) {}\n\
             void m() {\n\
                 sink(Helper::id);\n\
                 Object standalone = Helper::id;\n\
                 sink(Helper::<String>id);\n\
                 sink(Helper::count);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 1);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 4);

    let helper_id = resolve_class(ctx.db, "", "Helper");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let helper_ty = applied_ty(ctx.db, helper_id, &[], Nullability::Unknown);
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);

    for &mref in &refs {
        bind_type_qualifier(&mut ctx, mref, helper_id, helper_ty);
    }
    ctx.record_lowering_facts = true;

    let unsolved_fn = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );

    // 1. Generic `Helper::id` in `call_arguments` with elided type args:
    //    joins `nested_method_refs`, returns `(String) -> String`, skips intrinsic_signatures.
    assert!(ctx.call_arguments.contains(&refs[0]));
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_arg = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, a_params, a_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_arg));
    assert_eq!(a_params.len(), 1);
    assert_eq!(applied_base(ctx.db, a_ret), Some(str_id));
    assert!(
        ctx.nested_method_refs.contains_key(&refs[0]),
        "inexact generic ref in argument position must join nested_method_refs"
    );
    assert!(
        !ctx.intrinsic_signatures.contains_key(&refs[0]),
        "elided generic method ref must not record intrinsic signature"
    );

    // 2. Generic `Helper::id` NOT in `call_arguments`: does NOT join `nested_method_refs`.
    assert!(!ctx.call_arguments.contains(&refs[1]));
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_local = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, _, l_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_local));
    assert_eq!(applied_base(ctx.db, l_ret), Some(str_id));
    assert!(!ctx.nested_method_refs.contains_key(&refs[1]));

    // 3. Explicit type arg `Helper::<String>id` in `call_arguments`:
    //    does NOT join `nested_method_refs`, and DOES record `intrinsic_signatures`.
    assert!(ctx.call_arguments.contains(&refs[2]));
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_explicit = invoke_combine(&mut ctx, refs[2]);
    ctx.pop_expected();
    let (_, e_params, e_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_explicit));
    assert_eq!(e_params.len(), 1);
    assert_eq!(applied_base(ctx.db, e_ret), Some(str_id));
    assert!(
        !ctx.nested_method_refs.contains_key(&refs[2]),
        "explicit type args prevent joining nested_method_refs"
    );
    let explicit_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[2])
        .expect("explicit generic method ref must record intrinsic signature");
    let (_, ei_params, ei_ret, _) = expect_fn_sig(ctx.db, explicit_intrinsic);
    assert_eq!(ei_params.len(), 1);
    assert_eq!(applied_base(ctx.db, ei_ret), Some(str_id));

    // 4. Generic `Helper::count` whose return `int` doesn't name `<T>`:
    //    `joins()` is false -> does NOT join `nested_method_refs`.
    assert!(ctx.call_arguments.contains(&refs[3]));
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_count = invoke_combine(&mut ctx, refs[3]);
    ctx.pop_expected();
    let (_, _, c_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_count));
    assert_eq!(c_ret, int_ty);
    assert!(!ctx.nested_method_refs.contains_key(&refs[3]));
}

// ── Unbound ambiguity, recovery, and J08010 diagnostics ────────────────────

#[test]
fn infer_method_ref_combine_detects_static_vs_unbound_instance_ambiguity() {
    let (mut db, sf) = TestDb::single_java(
        "class Amb {\n\
             static String dup(Amb a) { return null; }\n\
             String dup() { return null; }\n\
             void m() {\n\
                 Object a = Amb::dup;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 2);

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let amb_id = resolve_class(ctx.db, "", "Amb");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let amb_ty = applied_ty(ctx.db, amb_id, &[], Nullability::Unknown);
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    bind_type_qualifier(&mut ctx, mref, amb_id, amb_ty);

    // Function<Amb, String> matches both static `dup(Amb)` and unbound instance `dup()` -> Ambiguous.
    let fn_amb = applied_ty(
        ctx.db,
        func_id,
        &[TypeArg::Invariant(amb_ty), TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_amb)));
    let res = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();

    // Ambiguous reference records no resolution, emits no J08010, and falls through to Error.
    assert!(ctx.in_progress.method_ref_resolutions.get(mref).is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(matches!(
        expect_resolved(&res).kind(ctx.db),
        TypeKind::Error
    ));
}

#[test]
fn infer_method_ref_combine_recovers_by_arity_without_recording_intrinsic_signature() {
    let (mut db, sf) = TestDb::single_java(
        "class Ops {\n\
             static void takeInt(int x) {}\n\
             void m() {\n\
                 Object a = Ops::takeInt;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let ops_id = resolve_class(ctx.db, "", "Ops");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let consumer_id = resolve_class(ctx.db, "java.util.function", "Consumer");
    let ops_ty = applied_ty(ctx.db, ops_id, &[], Nullability::Unknown);
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    bind_type_qualifier(&mut ctx, mref, ops_id, ops_ty);
    ctx.record_lowering_facts = true;

    // `Ops::takeInt(int)` against `Consumer<String>`: arity 1 matches (declarable_arity == true),
    // but `String` is not convertible to `int` so declaration is Missing and recovery supplies it.
    let consumer_str = applied_ty(
        ctx.db,
        consumer_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(consumer_str)));
    let res = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();

    assert_eq!(expect_resolved(&res), consumer_str);
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(mref),
        Some(&Some((ops_id, 0)))
    );
    assert!(
        !ctx.intrinsic_signatures.contains_key(&mref),
        "arity recovery has selected == false and must not record an intrinsic signature"
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn infer_method_ref_combine_emits_j08010_only_when_no_declarable_arity_and_guards_hold() {
    let (mut db, sf) = TestDb::single_java(
        "class Ops {\n\
             void pair(int a, int b) {}\n\
         }\n\
         class VarOps {\n\
             static void take(String... xs) {}\n\
         }\n\
         class BadSub extends MissingSuper {\n\
             void only(int x) {}\n\
         }\n\
         class Secret {\n\
             private static void hidden(int x) {}\n\
         }\n\
         class Use {\n\
             void m(String s) {\n\
                 Object a = String::length;\n\
                 Object b = Ops::pair;\n\
                 Object c = s::length;\n\
                 Object d = VarOps::take;\n\
                 Object e = BadSub::only;\n\
                 Object f = Secret::hidden;\n\
                 Object g = String::noSuchMethod;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 4, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 7);

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let ops_id = resolve_class(ctx.db, "", "Ops");
    let var_id = resolve_class(ctx.db, "", "VarOps");
    let bad_id = resolve_class(ctx.db, "", "BadSub");
    let secret_id = resolve_class(ctx.db, "", "Secret");
    let runnable_id = resolve_class(ctx.db, "java.lang", "Runnable");
    let consumer_id = resolve_class(ctx.db, "java.util.function", "Consumer");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let ops_ty = applied_ty(ctx.db, ops_id, &[], Nullability::Unknown);
    let var_ty = applied_ty(ctx.db, var_id, &[], Nullability::Unknown);
    let bad_ty = applied_ty(ctx.db, bad_id, &[], Nullability::Unknown);
    let secret_ty = applied_ty(ctx.db, secret_id, &[], Nullability::Unknown);
    let runnable_ty = applied_ty(ctx.db, runnable_id, &[], Nullability::Unknown);
    let consumer_ops = applied_ty(
        ctx.db,
        consumer_id,
        &[TypeArg::Invariant(ops_ty)],
        Nullability::Unknown,
    );
    let fn_str_str = applied_ty(
        ctx.db,
        func_id,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );

    bind_type_qualifier(&mut ctx, refs[0], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[1], ops_id, ops_ty);
    bind_value_receiver(&mut ctx, refs[2], str_ty);
    bind_type_qualifier(&mut ctx, refs[3], var_id, var_ty);
    bind_type_qualifier(&mut ctx, refs[4], bad_id, bad_ty);
    bind_type_qualifier(&mut ctx, refs[5], secret_id, secret_ty);
    bind_type_qualifier(&mut ctx, refs[6], str_id, str_ty);

    // 1. Unbound `String::length` against `Runnable` (0 params) -> emits J08010 ("length", "String").
    ctx.push_expected(Expected::Type(InferTy::Resolved(runnable_ty)));
    let res_a = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_a), runnable_ty);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::MethodReferenceNotApplicable
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "length");
    assert_eq!(ctx.in_progress.diagnostics[0].args[1].as_str(), "String");

    // 2. Unbound `Ops::pair(int, int)` against `Consumer<Ops>` (1 param) -> emits J08010 ("pair", "Ops").
    ctx.push_expected(Expected::Type(InferTy::Resolved(consumer_ops)));
    let res_b = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_b), consumer_ops);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::MethodReferenceNotApplicable
    );
    assert_eq!(ctx.in_progress.diagnostics[1].args[0].as_str(), "pair");
    assert_eq!(ctx.in_progress.diagnostics[1].args[1].as_str(), "Ops");

    let count_after_valid_j08010 = ctx.in_progress.diagnostics.len();

    // 3. Bound `s::length` against `Function<String, String>` -> suppressed (qualifier_ty is None).
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_str_str)));
    let _ = invoke_combine(&mut ctx, refs[2]);
    ctx.pop_expected();
    assert_eq!(ctx.in_progress.diagnostics.len(), count_after_valid_j08010);

    // 4. Vararg `VarOps::take(String...)` against `Runnable` -> suppressed (`any_variable_arity`).
    ctx.push_expected(Expected::Type(InferTy::Resolved(runnable_ty)));
    let _ = invoke_combine(&mut ctx, refs[3]);
    ctx.pop_expected();
    assert_eq!(ctx.in_progress.diagnostics.len(), count_after_valid_j08010);

    // 5. Unresolved supertype `BadSub::only` against `Runnable` -> suppressed (`!supertypes_fully_resolved`).
    ctx.push_expected(Expected::Type(InferTy::Resolved(runnable_ty)));
    let _ = invoke_combine(&mut ctx, refs[4]);
    ctx.pop_expected();
    assert_eq!(ctx.in_progress.diagnostics.len(), count_after_valid_j08010);

    // 6. Private-only `Secret::hidden` and missing `String::noSuchMethod` -> suppressed (`!any_accessible`).
    ctx.push_expected(Expected::Type(InferTy::Resolved(runnable_ty)));
    let _ = invoke_combine(&mut ctx, refs[5]);
    let _ = invoke_combine(&mut ctx, refs[6]);
    ctx.pop_expected();
    assert_eq!(ctx.in_progress.diagnostics.len(), count_after_valid_j08010);
}

#[test]
fn infer_method_ref_combine_substitutes_enclosing_class_args_in_referenced_method_and_standalone() {
    use vlie_declaration_index::declared_nested_type_id;

    let (mut db, sf) = TestDb::single_java(
        "class Outer<T> {\n\
             class Inner {\n\
                 T echo(T x) { return x; }\n\
                 <V extends T> V bounded(V v) { return v; }\n\
             }\n\
         }\n\
         class Use {\n\
             void m(Outer<String>.Inner inner) {\n\
                 Object boundEcho = inner::echo;\n\
                 Object unboundEcho = Outer<String>.Inner::echo;\n\
                 Object boundGeneric = inner::bounded;\n\
                 Object standaloneEcho = inner::echo;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 4);

    let outer_id = resolve_class(ctx.db, "", "Outer");
    let inner_id = declared_nested_type_id(ctx.db, outer_id, "Inner").expect("Outer.Inner");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let bifunc_id = resolve_class(ctx.db, "java.util.function", "BiFunction");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let outer_str = applied_ty(
        ctx.db,
        outer_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    let inner_of_outer_str = vlie_type_model::Type::new(
        ctx.db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([]),
            outer: Some(outer_str),
        },
        Nullability::Unknown,
    );

    bind_value_receiver(&mut ctx, refs[0], inner_of_outer_str);
    bind_type_qualifier(&mut ctx, refs[1], inner_id, inner_of_outer_str);
    bind_value_receiver(&mut ctx, refs[2], inner_of_outer_str);
    bind_value_receiver(&mut ctx, refs[3], inner_of_outer_str);

    // 1. Bound `inner::echo` against `Function<String, ?ivar>` (unresolved SAM result):
    //    `referenced_method` substitutes enclosing `Outer<String>` into `T echo(T)` -> `(String) -> String`.
    let sam_bound = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(sam_bound)));
    let res_bound = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, b_params, b_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_bound));
    assert_eq!(b_params, vec![str_ty]);
    assert_eq!(b_ret, str_ty);

    // 2. Unbound `Outer<String>.Inner::echo` against `BiFunction<Outer<String>.Inner, String, ?ivar>`:
    //    projected receiver + parameter + return all reflect `T = String`.
    let sam_unbound = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(inner_of_outer_str),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 1)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(sam_unbound)));
    let res_unbound = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, u_params, u_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_unbound));
    assert_eq!(u_params.len(), 2);
    match u_params[0].kind(ctx.db) {
        TypeKind::Applied {
            base,
            args,
            outer: Some(outer_ty),
        } => {
            assert_eq!(*base, inner_id);
            assert!(args.is_empty());
            match outer_ty.kind(ctx.db) {
                TypeKind::Applied {
                    base: outer_base,
                    args: outer_args,
                    ..
                } => {
                    assert_eq!(*outer_base, outer_id);
                    assert_eq!(outer_args.len(), 1);
                    assert_eq!(
                        outer_args[0].inner().and_then(|t| applied_base(ctx.db, t)),
                        Some(str_id)
                    );
                }
                other => panic!("expected Applied Outer<String>, got {other:?}"),
            }
        }
        other => panic!("expected Applied Outer<String>.Inner, got {other:?}"),
    }
    assert_eq!(applied_base(ctx.db, u_params[1]), Some(str_id));
    assert_eq!(applied_base(ctx.db, u_ret), Some(str_id));

    // 3. Generic `inner::bounded` (`<V extends T> V bounded(V)`) in call-argument position
    //    against `Function<String, ?ivar>`: `referenced_method` substitutes enclosing `T -> String`
    //    into `declared_bounds` recorded in `ctx.nested_method_refs` as well as `(String) -> String`.
    ctx.call_arguments.insert(refs[2]);
    let sam_generic = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 2)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(sam_generic)));
    let res_generic = invoke_combine(&mut ctx, refs[2]);
    ctx.pop_expected();
    let (_, g_params, g_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_generic));
    assert_eq!(g_params, vec![str_ty]);
    assert_eq!(g_ret, str_ty);
    let nested = ctx
        .nested_method_refs
        .get(&refs[2])
        .expect("generic inner method ref should join nested_method_refs");
    assert_eq!(nested.declared_bounds, vec![vec![str_ty]]);

    // 4. Sibling: standalone `inner::echo` with NO expected SAM type also substitutes enclosing `T -> String`.
    let res_standalone = invoke_combine(&mut ctx, refs[3]);
    let (_, s_params, s_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_standalone));
    assert_eq!(s_params, vec![str_ty]);
    assert_eq!(s_ret, str_ty);
}
