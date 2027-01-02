// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for extension-receiver checks (concrete, nullable mismatch, flexible,
//! error recovery, generic, rigid type param) and open generic solving (shared
//! type params, declared bounds, F-bounds, multiple bounds, explicit witnesses)
//! in `kotlin_call_applicability`.

use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_type_model::{InferTy, Nullability, TypeArg};

use crate::common::{StubWalk, resolve_class};

use super::{
    class_method_context, error_ty, extension_candidates, find_call, kotlin_db, kt_applied,
    kt_flexible, kt_int, kt_nullable, kt_string, kt_ty, top_level_candidates, top_level_fn_context,
    type_param_ty,
};

#[test]
fn concrete_extension_receiver_matches_subtype_and_rejects_unrelated_receiver() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         class Sub : Base()\n\
         class Other\n\
         fun Base.describe(x: Int): String = \"\"\n\
         fun Sub.onlySub(x: Int): String = \"\"\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let base = kt_ty(d, "app", "Base");
    let sub = kt_ty(d, "app", "Sub");
    let other = kt_ty(d, "app", "Other");
    let int_ty = kt_int(d);

    // Sub <: Base fits Base.describe.
    let sel_sub = KotlinSelection::among::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "describe", sub),
        &[int_ty],
        &[],
    );
    assert_eq!(sel_sub.applicable().len(), 1);

    // Unrelated receiver rejected for Base.describe.
    let sel_other = KotlinSelection::among::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "describe", other),
        &[int_ty],
        &[],
    );
    assert!(sel_other.applicable().is_empty());

    // Supertype Base rejected for Sub.onlySub.
    let sel_super = KotlinSelection::among::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "onlySub", base),
        &[int_ty],
        &[],
    );
    assert!(sel_super.applicable().is_empty());
}

#[test]
fn nullable_extension_receiver_mismatch_rejects_and_suppresses_k11003() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun String.shout(x: Int): String = \"\"\n\
         fun caller(s: String?) {\n\
             s.shout(1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, args) = find_call(&ctx, "shout");
    let str_null = kt_nullable(d, "kotlin", "String");
    let int_ty = kt_int(d);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "shout", str_null),
        call_id,
        &[InferTy::Resolved(int_ty)],
        &args,
        &[],
    );
    // Calling non-null String.shout on String? is inapplicable.
    assert!(sel.applicable().is_empty());
    // `nullable_extension_receiver_mismatch` was recorded, so `diagnose_kt_call_application`
    // defers to K12004 (`KUnsafeCall`) and does NOT emit a duplicate K11003!
    let reported = diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_id,
        "shout",
        &sel,
        &args,
        &[InferTy::Resolved(int_ty)],
    );
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Contrast: calling String.shout on completely unrelated Int? does NOT set
    // nullable_extension_receiver_mismatch, so K11003 IS emitted.
    let int_null = kt_nullable(d, "kotlin", "Int");
    let sel_unrelated = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "shout", int_null),
        call_id,
        &[InferTy::Resolved(int_ty)],
        &args,
        &[],
    );
    assert!(sel_unrelated.applicable().is_empty());
    let reported_unrelated = diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_id,
        "shout",
        &sel_unrelated,
        &args,
        &[InferTy::Resolved(int_ty)],
    );
    assert!(reported_unrelated);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        vlie_diagnostics::DiagnosticKind::KInapplicableCandidate
    );
}

#[test]
fn nullable_extension_accepts_both_non_null_and_nullable_and_flexible_fits_non_null() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun String?.orEmpty(): String = \"\"\n\
         fun String.trimNonNull(): String = \"\"\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let s = kt_string(d);
    let s_null = kt_nullable(d, "kotlin", "String");
    let s_flex = kt_flexible(d, "kotlin", "String");

    // String?.orEmpty accepts String and String?.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "orEmpty", s),
            &[],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "orEmpty", s_null),
            &[],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // Flexible platform String! fits non-null String.trimNonNull via with_flexible_platform().
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "trimNonNull", s_flex),
            &[],
            &[],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn extension_receiver_error_and_missing_called_on_recover_as_applicable() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun String.ext(x: Int) {}\n\
         fun UnresolvedRecv.badExt(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let err = error_ty(d);

    // called_on = Error recovers.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "ext", err),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // called_on = None skips receiver check and applies when value params match.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "ext"),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // Unresolved extension receiver (`extension_receiver_has_error == true`) recovers on any called_on.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "badExt", int_ty),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn rigid_enclosing_type_parameter_cannot_match_concrete_extension_receiver() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun String.onlyStrings() {}\n\
         class Scope<U> {\n\
             fun run(u: U) {}\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = class_method_context(d, sf, "app", "Scope", "run");
    let scope_tid = resolve_class(d, "app", "Scope");
    let u_ty = type_param_ty(d, scope_tid, 0, Nullability::NotNull);

    // Rigid class type parameter U does not satisfy concrete String extension receiver.
    let sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "onlyStrings", u_ty),
        &[],
        &[],
    );
    assert!(sel.applicable().is_empty());
}

#[test]
fn generic_extension_receiver_joins_open_constraints_with_value_arguments() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         fun <T> Box<T>.put(value: T) {}\n\
         fun <T : Number> Box<T>.readNum(): T = throw kotlin.Nothing()\n\
         fun <T> String.tag(value: T): T = value\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);
    let box_str = kt_applied(d, "app", "Box", &[TypeArg::Invariant(str_ty)]);
    let box_int = kt_applied(d, "app", "Box", &[TypeArg::Invariant(int_ty)]);

    // Invariant Box<String>.put("ok") solves T = String consistently.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "put", box_str),
            &[str_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // Invariant Box<String>.put(42) has conflicting constraints T = String and Int <: T -> rejected!
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "put", box_str),
            &[int_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );

    // Bounded generic extension receiver Box<T : Number>.readNum(): Box<Int> fits, Box<String> fails.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "readNum", box_int),
            &[],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "readNum", box_str),
            &[],
            &[],
        )
        .applicable()
        .is_empty()
    );

    // Non-generic extension receiver on a generic function (`<T> String.tag(T)`):
    // concrete receiver check still rejects Int receiver even though function is generic!
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "tag", int_ty),
            &[str_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            extension_candidates(&ctx, sf, "tag", str_ty),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn open_generics_single_multi_and_shared_invariant_parameters() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Cell<T>\n\
         fun <T> id(x: T): T = x\n\
         fun <A, B> pair(a: A, b: B) {}\n\
         fun <T> syncCells(a: Cell<T>, b: Cell<T>) {}\n\
         fun <T> unusedTypeParam(x: Int): Int = x\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);
    let cell_str = kt_applied(d, "app", "Cell", &[TypeArg::Invariant(str_ty)]);
    let cell_int = kt_applied(d, "app", "Cell", &[TypeArg::Invariant(int_ty)]);

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "id"),
            &[str_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "pair"),
            &[str_ty, int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // Same invariant Cell<String> and Cell<String> succeed; Cell<String> and Cell<Int> conflict!
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "syncCells"),
            &[cell_str, cell_str],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "syncCells"),
            &[cell_str, cell_int],
            &[],
        )
        .applicable()
        .is_empty()
    );

    // Generic function whose type param T is not mentioned in any param has open.is_empty() -> true.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "unusedTypeParam"),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "unusedTypeParam"),
            &[str_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn open_generics_declared_upper_bound_violation_sets_violates_declared_bound() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun onlyInt(x: Int) {}\n\
         fun <T : Number> onlyNumber(x: T) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);

    // Int satisfies T : Number.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "onlyNumber"),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    // String violates T : Number and sets `violates_declared_bound`!
    // Put `onlyInt` first (plain arg mismatch) and `onlyNumber` second (bound violation):
    // `typed_candidate` prefers the bound-violating candidate over an arbitrary mapped failure.
    let mut cands = top_level_candidates(&ctx, sf, "onlyInt");
    cands.extend(top_level_candidates(&ctx, sf, "onlyNumber"));
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[str_ty], &[]);
    assert!(sel.applicable().is_empty());
    assert_eq!(
        sel.typed_candidate(1)
            .expect("recovery candidate")
            .method_name
            .as_str(),
        "onlyNumber"
    );
}

#[test]
fn open_generics_multiple_bounds_and_recursive_f_bounded_polymorphism() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface Named\n\
         interface Ordered<T>\n\
         class Good : Named, Ordered<Good>\n\
         class OnlyNamed : Named\n\
         class OnlyOrdered : Ordered<OnlyOrdered>\n\
         fun <T> requireBoth(x: T) where T : Named, T : Ordered<T> {}\n\
         fun <T : Ordered<T>> requireOrdered(x: T) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let good = kt_ty(d, "app", "Good");
    let only_named = kt_ty(d, "app", "OnlyNamed");
    let only_ordered = kt_ty(d, "app", "OnlyOrdered");

    // Good satisfies both Named and Ordered<Good>.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireBoth"),
            &[good],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    // OnlyNamed fails Ordered<T>; OnlyOrdered fails Named.
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireBoth"),
            &[only_named],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireBoth"),
            &[only_ordered],
            &[],
        )
        .applicable()
        .is_empty()
    );

    // Recursive F-bound <T : Ordered<T>> accepts Good and OnlyOrdered, rejects OnlyNamed.
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireOrdered"),
            &[good],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireOrdered"),
            &[only_ordered],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "requireOrdered"),
            &[only_named],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn explicit_type_arguments_substitute_before_applicability_and_reject_mismatched_args() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun <T> boxOf(x: T): T = x\n\
         fun caller() {\n\
             boxOf<String>(\"ok\")\n\
             boxOf<String>(123)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);

    let calls = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "boxOf"),
    );
    assert_eq!(calls.len(), 2);

    let vlie_hir_queries::Expr::Call { args: args0, .. } = &ctx.bwsm.body.exprs[calls[0]] else {
        unreachable!();
    };
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "boxOf"),
        calls[0],
        &[InferTy::Resolved(str_ty)],
        args0,
        &[str_ty],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    let vlie_hir_queries::Expr::Call { args: args1, .. } = &ctx.bwsm.body.exprs[calls[1]] else {
        unreachable!();
    };
    let sel_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "boxOf"),
        calls[1],
        &[InferTy::Resolved(int_ty)],
        args1,
        &[str_ty],
    );
    assert!(sel_bad.applicable().is_empty());
    assert!(sel_bad.has_mapped_candidate());
}

#[test]
fn generic_extension_with_explicit_type_args_substitutes_extension_receiver() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Wrap<T>\n\
         fun <T> Wrap<T>.unpack(): T = throw kotlin.Nothing()\n\
         fun caller(w: Wrap<Int>) {\n\
             w.unpack<String>()\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, args) = find_call(&ctx, "unpack");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let wrap_int = kt_applied(d, "app", "Wrap", &[TypeArg::Invariant(int_ty)]);
    let wrap_str = kt_applied(d, "app", "Wrap", &[TypeArg::Invariant(str_ty)]);

    // Explicit witness <String> instantiates receiver to Wrap<String>, rejecting Wrap<Int>.
    let sel_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "unpack", wrap_int),
        call_id,
        &[],
        &args,
        &[str_ty],
    );
    assert!(sel_bad.applicable().is_empty());

    // Wrap<String> matches Wrap<String>.
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        extension_candidates(&ctx, sf, "unpack", wrap_str),
        call_id,
        &[],
        &args,
        &[str_ty],
    );
    assert_eq!(sel_ok.applicable().len(), 1);
}
