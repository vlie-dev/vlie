// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-declared inline functions, modifiers, non-functional parameters,
//! generics, and out-of-bounds argument indices.

use vlie_declaration_index::{
    ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view, source_facade,
};
use vlie_declaration_types::{InlineParamKind, ItemLoc};
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_salsa::TestDb;
use vlie_type_relations::inline_argument::InlineCallee;

use super::{
    InlineChecker, applied_type, class_method_index, find_call, find_nth_call, lower_top_level_fn,
    top_level_fn_index,
};

// ── Migrated nested-class receiver fallback test ─────────────────────────────

#[test]
fn method_inline_param_kind_resolves_nested_class_inline_method() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Outer {\n\
             class Inner {\n\
                 inline fun run(x: Int = 0, block: () -> Unit) {\n\
                     block()\n\
                 }\n\
                 inline fun <T> takeNonFn(value: T) {}\n\
             }\n\
         }\n\
         fun use(inner: Outer.Inner) {\n\
             inner.run { }\n\
             inner.takeNonFn { }\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let outer = resolve_type_id_in_view(db, view, "", "Outer").expect("Outer");
    let inner = declared_nested_type_id_in(db, view, outer, "Inner").expect("Outer.Inner");
    let inner_ty = applied_type(db, inner);

    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(1), 0);
    let bwsm = function_body(db, func);
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    checker.check(
        find_call(&bwsm, "run"),
        0,
        None,
        Some(inner_ty),
        Some(InlineParamKind::Inline),
        "Outer.Inner.run trailing lambda",
    );
    checker.check(
        find_call(&bwsm, "takeNonFn"),
        0,
        None,
        Some(inner_ty),
        Some(InlineParamKind::NonInline),
        "Outer.Inner.takeNonFn generic T",
    );
}

// ── Top-level and member inline/noinline/crossinline/non-inline ──────────────

#[test]
fn top_level_inline_modifiers_classify_every_parameter_kind() {
    let (mut db, sf) = TestDb::single_kotlin(
        "typealias Action = () -> Unit\n\
         typealias Num = Int\n\
         inline fun runDefault(block: () -> Unit) { block() }\n\
         inline fun runNoinline(noinline block: () -> Unit) { block() }\n\
         inline fun runCrossinline(crossinline block: () -> Unit) { block() }\n\
         fun runNonInline(block: () -> Unit) { block() }\n\
         inline fun runMixed(\n\
             a: () -> Unit,\n\
             noinline b: () -> Unit,\n\
             crossinline c: () -> Unit,\n\
             d: Int,\n\
         ) {}\n\
         inline fun runSuspend(block: suspend () -> Unit) {}\n\
         inline fun runWithRecv(block: String.() -> Int) {}\n\
         inline fun runFunctionClass(block: kotlin.Function0<Unit>) {}\n\
         inline fun runSuspendFnClass(block: kotlin.coroutines.SuspendFunction1<Int, Unit>) {}\n\
         inline fun runActionAlias(block: Action) {}\n\
         inline fun runNullableAlias(block: Action?) {}\n\
         inline fun runNumAlias(x: Num) {}\n\
         fun caller() {\n\
             runDefault { }\n\
             runNoinline { }\n\
             runCrossinline { }\n\
             runNonInline { }\n\
             runMixed({ }, { }, { }, 1)\n\
             runSuspend { }\n\
             runWithRecv { 1 }\n\
             runFunctionClass { }\n\
             runSuspendFnClass { _ -> }\n\
             runActionAlias { }\n\
             runNullableAlias { }\n\
             runNumAlias(1)\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let facade = source_facade(db, sf).expect("file facade");
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    for &(fn_name, expected) in &[
        ("runDefault", InlineParamKind::Inline),
        ("runNoinline", InlineParamKind::Noinline),
        ("runCrossinline", InlineParamKind::Crossinline),
        ("runNonInline", InlineParamKind::NonInline),
        ("runSuspend", InlineParamKind::Inline),
        ("runWithRecv", InlineParamKind::Inline),
        ("runFunctionClass", InlineParamKind::Inline),
        ("runSuspendFnClass", InlineParamKind::Inline),
        ("runActionAlias", InlineParamKind::Inline),
        ("runNullableAlias", InlineParamKind::NonInline),
        ("runNumAlias", InlineParamKind::NonInline),
    ] {
        let member_idx = top_level_fn_index(db, sf, fn_name);
        checker.check(
            find_call(&bwsm, fn_name),
            0,
            Some(InlineCallee::Function(facade, member_idx)),
            None,
            Some(expected),
            fn_name,
        );
    }

    let mixed_idx = top_level_fn_index(db, sf, "runMixed");
    checker.check_args(
        find_call(&bwsm, "runMixed"),
        Some(InlineCallee::Function(facade, mixed_idx)),
        None,
        &[
            InlineParamKind::Inline,
            InlineParamKind::Noinline,
            InlineParamKind::Crossinline,
            InlineParamKind::NonInline,
        ],
        "runMixed",
    );
}

#[test]
fn member_inline_modifiers_classify_via_selected_callee_and_receiver_fallback() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Runner {\n\
             inline fun runInline(block: () -> Unit) { block() }\n\
             inline fun runNo(noinline block: () -> Unit) { block() }\n\
             inline fun runCross(crossinline block: () -> Unit) { block() }\n\
             fun runPlain(block: () -> Unit) { block() }\n\
         }\n\
         fun caller(r: Runner) {\n\
             r.runInline({ })\n\
             r.runInline { }\n\
             r.runNo({ })\n\
             r.runCross { }\n\
             r.runPlain { }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let runner = resolve_type_id_in_view(db, view, "", "Runner").expect("Runner");
    let runner_ty = applied_type(db, runner);
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    for &(method, nth, expected, label) in &[
        ("runInline", 0, InlineParamKind::Inline, "direct call"),
        ("runInline", 1, InlineParamKind::Inline, "trailing lambda"),
        ("runNo", 0, InlineParamKind::Noinline, "noinline member"),
        ("runCross", 0, InlineParamKind::Crossinline, "crossinline"),
        ("runPlain", 0, InlineParamKind::NonInline, "non-inline"),
    ] {
        let member_idx = class_method_index(db, sf, "Runner", method);
        let call = find_nth_call(&bwsm, method, nth);
        checker.check(
            call,
            0,
            Some(InlineCallee::Function(runner, member_idx)),
            None,
            Some(expected),
            &format!("selected {label}"),
        );
        checker.check(
            call,
            0,
            None,
            Some(runner_ty),
            Some(expected),
            &format!("fallback {label}"),
        );
    }
}

// ── Non-functional parameters in inline functions ────────────────────────────

#[test]
fn non_functional_and_nullable_function_parameters_demote_to_non_inline() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box\n\
         inline fun takeInt(x: Int) {}\n\
         inline fun takeString(s: String) {}\n\
         inline fun takeAny(a: Any) {}\n\
         inline fun takeNullableFn(block: (() -> Unit)?) {}\n\
         inline fun takeNullableFnClass(block: kotlin.Function0<Unit>?) {}\n\
         inline fun takeBox(b: Box) {}\n\
         inline fun takeIntArray(a: IntArray) {}\n\
         inline fun takeCrossNonFn(crossinline x: Int) {}\n\
         inline fun takeUnknownType(x: UnresolvedType) {}\n\
         fun caller(b: Box, arr: IntArray) {\n\
             takeInt(1)\n\
             takeString(\"hi\")\n\
             takeAny(1)\n\
             takeNullableFn { }\n\
             takeNullableFnClass { }\n\
             takeBox(b)\n\
             takeIntArray(arr)\n\
             takeCrossNonFn(1)\n\
             takeUnknownType { }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let facade = source_facade(db, sf).expect("file facade");
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    for fn_name in [
        "takeInt",
        "takeString",
        "takeAny",
        "takeNullableFn",
        "takeNullableFnClass",
        "takeBox",
        "takeIntArray",
        "takeCrossNonFn",
    ] {
        let member_idx = top_level_fn_index(db, sf, fn_name);
        checker.check(
            find_call(&bwsm, fn_name),
            0,
            Some(InlineCallee::Function(facade, member_idx)),
            None,
            Some(InlineParamKind::NonInline),
            fn_name,
        );
    }

    // An unresolved parameter type resolves to TypeKind::Error and preserves
    // the syntactic inline classification rather than falsely demoting it.
    let unknown_idx = top_level_fn_index(db, sf, "takeUnknownType");
    checker.check(
        find_call(&bwsm, "takeUnknownType"),
        0,
        Some(InlineCallee::Function(facade, unknown_idx)),
        None,
        Some(InlineParamKind::Inline),
        "takeUnknownType keeps Inline when type is Error",
    );
}

// ── REGRESSION 1: generic type parameter T demotes to NonInline ──────────────

#[test]
fn generic_type_parameter_on_top_level_and_member_inline_fun_demotes_to_non_inline() {
    let (mut db, sf) = TestDb::single_kotlin(
        "inline fun <T> runGeneric(x: T) {}\n\
         inline fun <T : () -> Unit> runBoundedGeneric(x: T) {}\n\
         inline fun <T> runGenericAndFn(x: T, block: (T) -> Unit) { block(x) }\n\
         class Holder<C> {\n\
             inline fun <T> m(x: T) {}\n\
             inline fun takeClassTp(c: C) {}\n\
             inline fun takeClassFn(block: (C) -> Unit) {}\n\
         }\n\
         fun caller(h: Holder<Int>) {\n\
             runGeneric { }\n\
             runBoundedGeneric { }\n\
             runGenericAndFn(1) { _ -> }\n\
             h.m { }\n\
             h.takeClassTp(1)\n\
             h.takeClassFn { _ -> }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let facade = source_facade(db, sf).expect("file facade");
    let holder = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");
    let holder_ty = applied_type(db, holder);
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    // Regression 1: top-level `inline fun <T> runGeneric(x: T)` and bounded `<T : () -> Unit>` demote.
    for fn_name in ["runGeneric", "runBoundedGeneric"] {
        let idx = top_level_fn_index(db, sf, fn_name);
        checker.check(
            find_call(&bwsm, fn_name),
            0,
            Some(InlineCallee::Function(facade, idx)),
            None,
            Some(InlineParamKind::NonInline),
            fn_name,
        );
    }

    // Adjacent function parameter `(T) -> Unit` stays Inline while `x: T` demotes.
    let gen_and_fn_idx = top_level_fn_index(db, sf, "runGenericAndFn");
    checker.check_args(
        find_call(&bwsm, "runGenericAndFn"),
        Some(InlineCallee::Function(facade, gen_and_fn_idx)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "runGenericAndFn",
    );

    // Member `inline fun <T> m(x: T)` demotes via both selected callee and fallback.
    let m_idx = class_method_index(db, sf, "Holder", "m");
    let m_call = find_call(&bwsm, "m");
    checker.check(
        m_call,
        0,
        Some(InlineCallee::Function(holder, m_idx)),
        None,
        Some(InlineParamKind::NonInline),
        "Holder.m selected",
    );
    checker.check(
        m_call,
        0,
        None,
        Some(holder_ty),
        Some(InlineParamKind::NonInline),
        "Holder.m fallback",
    );

    // Class-level type parameter `C` demotes via resolved member type ref, while `(C) -> Unit` stays Inline.
    let class_tp_idx = class_method_index(db, sf, "Holder", "takeClassTp");
    checker.check(
        find_call(&bwsm, "takeClassTp"),
        0,
        Some(InlineCallee::Function(holder, class_tp_idx)),
        None,
        Some(InlineParamKind::NonInline),
        "Holder.takeClassTp (class type param C)",
    );
    let class_fn_idx = class_method_index(db, sf, "Holder", "takeClassFn");
    checker.check(
        find_call(&bwsm, "takeClassFn"),
        0,
        Some(InlineCallee::Function(holder, class_fn_idx)),
        None,
        Some(InlineParamKind::Inline),
        "Holder.takeClassFn ((C) -> Unit)",
    );
}

// ── REGRESSION 2: out-of-bounds arg_index returns NonInline ──────────────────

#[test]
fn out_of_bounds_arg_index_returns_non_inline() {
    let (mut db, sf) = TestDb::single_kotlin(
        "inline fun zeroParams() {}\n\
         inline fun oneParam(block: () -> Unit) { block() }\n\
         class Target {\n\
             inline fun oneMethod(block: () -> Unit) { block() }\n\
         }\n\
         fun caller(t: Target) {\n\
             zeroParams()\n\
             oneParam({ })\n\
             t.oneMethod({ })\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let facade = source_facade(db, sf).expect("file facade");
    let target = resolve_type_id_in_view(db, view, "", "Target").expect("Target");
    let target_ty = applied_type(db, target);
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    let zero_idx = top_level_fn_index(db, sf, "zeroParams");
    let one_idx = top_level_fn_index(db, sf, "oneParam");
    let member_idx = class_method_index(db, sf, "Target", "oneMethod");

    checker.check(
        find_call(&bwsm, "zeroParams"),
        0,
        Some(InlineCallee::Function(facade, zero_idx)),
        None,
        Some(InlineParamKind::NonInline),
        "zeroParams arg 0 out of bounds",
    );

    let one_call = find_call(&bwsm, "oneParam");
    checker.check(
        one_call,
        0,
        Some(InlineCallee::Function(facade, one_idx)),
        None,
        Some(InlineParamKind::Inline),
        "oneParam arg 0 in bounds",
    );
    for oob in [1usize, 2, 10] {
        checker.check(
            one_call,
            oob,
            Some(InlineCallee::Function(facade, one_idx)),
            None,
            Some(InlineParamKind::NonInline),
            &format!("oneParam arg {oob} out of bounds"),
        );
    }

    let member_call = find_call(&bwsm, "oneMethod");
    checker.check(
        member_call,
        1,
        Some(InlineCallee::Function(target, member_idx)),
        None,
        Some(InlineParamKind::NonInline),
        "member out of bounds (selected)",
    );
    checker.check(
        member_call,
        1,
        None,
        Some(target_ty),
        Some(InlineParamKind::NonInline),
        "member out of bounds (fallback)",
    );
}
