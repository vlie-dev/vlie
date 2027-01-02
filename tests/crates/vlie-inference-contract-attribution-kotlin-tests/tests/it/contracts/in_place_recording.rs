// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_contract_attribution_kotlin::contracts::record_in_place_lambda_args`].

use vlie_binary_declarations::InvocationKind;
use vlie_hir_queries::Expr;
use vlie_inference_contract_attribution_kotlin::contracts::record_in_place_lambda_args;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};
use crate::contracts::{
    add_java_lang_stubs, add_stdlib_contract_functions, call_lambda_args, call_receiver_expr,
    call_single_lambda, context_for_top_level_named, find_call_named, find_calls_named,
};

#[test]
fn all_four_invocation_kinds_and_omitted_default_record_expected_maps() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun runOnce(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun runAtLeast(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun runAtMost(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun runUnknown(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.UNKNOWN) }\n\
         }\n\
         fun runDefaultKind(f: () -> Unit) {\n\
             contract { callsInPlace(f) }\n\
         }\n\
         fun caller() {\n\
             runOnce { }\n\
             runAtLeast { }\n\
             runAtMost { }\n\
             runUnknown { }\n\
             runDefaultKind { }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");

    let cases = [
        ("runOnce", Some(InvocationKind::ExactlyOnce)),
        ("runAtLeast", Some(InvocationKind::AtLeastOnce)),
        ("runAtMost", Some(InvocationKind::Optional)),
        ("runUnknown", None),
        ("runDefaultKind", None),
    ];

    for (name, expected_kind) in cases {
        let call_id = find_call_named(&ctx, name);
        let lambda_id = call_single_lambda(&ctx, call_id);
        ctx.unclassified_closures.insert(lambda_id);

        record_in_place_lambda_args(&mut ctx, call_id, None);

        assert!(
            !ctx.unclassified_closures.contains(&lambda_id),
            "`{name}` must clear unclassified_closures"
        );
        assert_eq!(
            ctx.in_place_lambdas.get(&lambda_id).copied(),
            expected_kind,
            "unexpected invocation kind for `{name}`"
        );
        assert!(
            ctx.in_place_closures.contains(&lambda_id),
            "`{name}` must be marked in_place_closures"
        );
    }
}

#[test]
fn inline_noinline_crossinline_and_non_inline_functions_classify_closures_accurately() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         inline fun plainInline(f: () -> Unit) { f() }\n\
         inline fun withNoinline(noinline f: () -> Unit) { f() }\n\
         inline fun withCrossinline(crossinline f: () -> Unit) { f() }\n\
         fun nonInlineNoContract(f: () -> Unit) { f() }\n\
         inline fun crossinlineWithContract(crossinline f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         inline fun noinlineWithContract(noinline f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         inline fun mixedInline(\n\
             inlined: () -> Unit,\n\
             noinline kept: () -> Unit,\n\
             crossinline crossed: () -> Unit,\n\
         ) {\n\
             inlined()\n\
         }\n\
         fun caller() {\n\
             plainInline { }\n\
             withNoinline { }\n\
             withCrossinline { }\n\
             nonInlineNoContract { }\n\
             crossinlineWithContract { }\n\
             noinlineWithContract { }\n\
             mixedInline({ }, { }, { })\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");

    // Plain `inline fun` without contract: in `in_place_closures`, not in `in_place_lambdas`.
    let plain_call = find_call_named(&ctx, "plainInline");
    let plain_lam = call_single_lambda(&ctx, plain_call);
    ctx.unclassified_closures.insert(plain_lam);
    record_in_place_lambda_args(&mut ctx, plain_call, None);
    assert!(!ctx.unclassified_closures.contains(&plain_lam));
    assert_eq!(ctx.in_place_lambdas.get(&plain_lam), None);
    assert!(ctx.in_place_closures.contains(&plain_lam));

    // `noinline`, `crossinline`, and non-inline without contract: neither map.
    for escaping_name in ["withNoinline", "withCrossinline", "nonInlineNoContract"] {
        let call_id = find_call_named(&ctx, escaping_name);
        let lam = call_single_lambda(&ctx, call_id);
        ctx.unclassified_closures.insert(lam);
        ctx.in_place_lambdas
            .insert(lam, InvocationKind::ExactlyOnce);
        ctx.in_place_closures.insert(lam);

        record_in_place_lambda_args(&mut ctx, call_id, None);

        assert!(!ctx.unclassified_closures.contains(&lam));
        assert_eq!(
            ctx.in_place_lambdas.get(&lam),
            None,
            "`{escaping_name}` must clear stale in_place_lambdas"
        );
        assert!(
            !ctx.in_place_closures.contains(&lam),
            "`{escaping_name}` must clear stale in_place_closures"
        );
    }

    // Explicit `callsInPlace` contract wins even on `crossinline` or `noinline` params.
    let cross_contract_call = find_call_named(&ctx, "crossinlineWithContract");
    let cross_lam = call_single_lambda(&ctx, cross_contract_call);
    record_in_place_lambda_args(&mut ctx, cross_contract_call, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&cross_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&cross_lam));

    let noinline_contract_call = find_call_named(&ctx, "noinlineWithContract");
    let noinline_lam = call_single_lambda(&ctx, noinline_contract_call);
    record_in_place_lambda_args(&mut ctx, noinline_contract_call, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&noinline_lam),
        Some(&InvocationKind::Optional)
    );
    assert!(ctx.in_place_closures.contains(&noinline_lam));

    // Mixed inline parameter list: only parameter 0 is inlined.
    let mixed_call = find_call_named(&ctx, "mixedInline");
    let mixed_lams = call_lambda_args(&ctx, mixed_call);
    assert_eq!(mixed_lams.len(), 3);
    record_in_place_lambda_args(&mut ctx, mixed_call, None);
    assert!(ctx.in_place_closures.contains(&mixed_lams[0]));
    assert!(!ctx.in_place_closures.contains(&mixed_lams[1]));
    assert!(!ctx.in_place_closures.contains(&mixed_lams[2]));
    for lam in &mixed_lams {
        assert_eq!(ctx.in_place_lambdas.get(lam), None);
    }
}

#[test]
fn trailing_positional_named_defaulted_and_vararg_argument_mappings() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun twoBlocks(first: () -> Unit, second: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(first, InvocationKind.EXACTLY_ONCE)\n\
                 callsInPlace(second, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
             first()\n\
         }\n\
         fun withDefault(tag: Int, flag: Boolean = true, action: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(action, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             action()\n\
         }\n\
         fun varargBlocks(vararg blocks: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(blocks, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
         }\n\
         fun afterVararg(vararg xs: Int, action: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(action, InvocationKind.AT_LEAST_ONCE)\n\
             }\n\
             action()\n\
         }\n\
         fun caller() {\n\
             twoBlocks({ }, { })\n\
             twoBlocks(second = { }, first = { })\n\
             twoBlocks({ }) { }\n\
             withDefault(1) { }\n\
             varargBlocks({ }, { })\n\
             afterVararg(1, 2) { }\n\
             afterVararg(1, 2, action = { })\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");

    let two_calls = find_calls_named(&ctx, "twoBlocks");
    assert_eq!(two_calls.len(), 3);

    // 1. Positional: arg 0 -> first (ExactlyOnce), arg 1 -> second (Optional).
    let pos_lams = call_lambda_args(&ctx, two_calls[0]);
    record_in_place_lambda_args(&mut ctx, two_calls[0], None);
    assert_eq!(
        ctx.in_place_lambdas.get(&pos_lams[0]),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&pos_lams[1]),
        Some(&InvocationKind::Optional)
    );

    // 2. Named in reversed order: arg 0 -> second (Optional), arg 1 -> first (ExactlyOnce).
    let named_lams = call_lambda_args(&ctx, two_calls[1]);
    record_in_place_lambda_args(&mut ctx, two_calls[1], None);
    assert_eq!(
        ctx.in_place_lambdas.get(&named_lams[0]),
        Some(&InvocationKind::Optional)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&named_lams[1]),
        Some(&InvocationKind::ExactlyOnce)
    );

    // 3. First positional + trailing lambda: arg 0 -> first, arg 1 -> second.
    let trail_lams = call_lambda_args(&ctx, two_calls[2]);
    record_in_place_lambda_args(&mut ctx, two_calls[2], None);
    assert_eq!(
        ctx.in_place_lambdas.get(&trail_lams[0]),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&trail_lams[1]),
        Some(&InvocationKind::Optional)
    );

    // 4. Skipped defaulted middle parameter with trailing lambda attaches to `action`.
    let def_call = find_call_named(&ctx, "withDefault");
    let def_lam = call_single_lambda(&ctx, def_call);
    record_in_place_lambda_args(&mut ctx, def_call, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&def_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&def_lam));

    // 5. Vararg lambda parameters map to `None`, so neither map records them.
    let vararg_call = find_call_named(&ctx, "varargBlocks");
    let vararg_lams = call_lambda_args(&ctx, vararg_call);
    assert_eq!(vararg_lams.len(), 2);
    record_in_place_lambda_args(&mut ctx, vararg_call, None);
    for lam in vararg_lams {
        assert_eq!(ctx.in_place_lambdas.get(&lam), None);
        assert!(!ctx.in_place_closures.contains(&lam));
    }

    // 6. Regular lambda parameter following a `vararg` parameter (trailing & named).
    let after_calls = find_calls_named(&ctx, "afterVararg");
    assert_eq!(after_calls.len(), 2);
    for call_id in after_calls {
        let lam = call_single_lambda(&ctx, call_id);
        record_in_place_lambda_args(&mut ctx, call_id, None);
        assert_eq!(
            ctx.in_place_lambdas.get(&lam),
            Some(&InvocationKind::AtLeastOnce)
        );
        assert!(ctx.in_place_closures.contains(&lam));
    }
}

#[test]
fn annotated_labeled_and_anonymous_function_arguments_are_classified() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         annotation class Tag\n\
         annotation class Tag2\n\
         fun runOnce(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun caller() {\n\
             runOnce(@Tag { })\n\
             runOnce(@Tag @Tag2 { })\n\
             runOnce(lbl@{ })\n\
             runOnce(fun() { })\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");
    let calls = find_calls_named(&ctx, "runOnce");
    assert_eq!(calls.len(), 4);

    for call_id in calls {
        let lam = call_single_lambda(&ctx, call_id);
        ctx.unclassified_closures.insert(lam);
        record_in_place_lambda_args(&mut ctx, call_id, None);
        assert!(!ctx.unclassified_closures.contains(&lam));
        assert_eq!(
            ctx.in_place_lambdas.get(&lam),
            Some(&InvocationKind::ExactlyOnce)
        );
        assert!(ctx.in_place_closures.contains(&lam));
    }
}

#[test]
fn stdlib_scope_and_assertion_calls_record_contracts_while_shadowed_ones_do_not() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let _ = add_stdlib_contract_functions(&mut db);
    let (stdlib_caller_sf, _) = db.add_kotlin(
        "package caller\n\
         fun useStdlib(s: String, cond: Boolean) {\n\
             run { }\n\
             s.let { it }\n\
             s.run { this }\n\
             with(s) { this }\n\
             s.apply { }\n\
             s.also { }\n\
             s.takeIf { true }\n\
             s.takeUnless { false }\n\
             require(cond) { \"bad\" }\n\
             check(cond) { \"bad\" }\n\
             requireNotNull(s) { \"bad\" }\n\
             checkNotNull(s) { \"bad\" }\n\
             repeat(3) { }\n\
         }\n",
    );
    let (shadowed_sf, _) = db.add_kotlin(
        "package shadowed\n\
         fun <R> run(block: () -> R): R = block()\n\
         fun <T, R> T.let(block: (T) -> R): R = block(this)\n\
         fun require(value: Boolean, lazyMessage: () -> Any) {}\n\
         fun useShadowed(s: String, cond: Boolean) {\n\
             run { }\n\
             s.let { it }\n\
             require(cond) { \"bad\" }\n\
         }\n",
    );
    db.seal_workspace();

    let string_id = resolve_class(db.db(), "kotlin", "String");
    let string_ty = InferTy::Resolved(applied_ty(db.db(), string_id, &[], Nullability::NotNull));

    let mut ctx = context_for_top_level_named(db.db(), stdlib_caller_sf, "useStdlib");

    // Receiverless `run` + `with`.
    let run_calls = find_calls_named(&ctx, "run");
    assert_eq!(run_calls.len(), 2);
    let bare_run = run_calls[0];
    let recv_run = run_calls[1];
    let bare_run_lam = call_single_lambda(&ctx, bare_run);
    record_in_place_lambda_args(&mut ctx, bare_run, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&bare_run_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&bare_run_lam));

    let recv_run_lam = call_single_lambda(&ctx, recv_run);
    record_in_place_lambda_args(&mut ctx, recv_run, Some(&string_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&recv_run_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&recv_run_lam));

    for name in ["let", "apply", "also", "takeIf", "takeUnless"] {
        let call_id = find_call_named(&ctx, name);
        let lam = call_single_lambda(&ctx, call_id);
        record_in_place_lambda_args(&mut ctx, call_id, Some(&string_ty));
        assert_eq!(
            ctx.in_place_lambdas.get(&lam),
            Some(&InvocationKind::ExactlyOnce),
            "expected ExactlyOnce for `{name}`"
        );
        assert!(ctx.in_place_closures.contains(&lam));
    }

    let with_call = find_call_named(&ctx, "with");
    let with_lam = call_single_lambda(&ctx, with_call);
    record_in_place_lambda_args(&mut ctx, with_call, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&with_lam),
        Some(&InvocationKind::ExactlyOnce)
    );

    for name in ["require", "check", "requireNotNull", "checkNotNull"] {
        let call_id = find_call_named(&ctx, name);
        let lam = call_single_lambda(&ctx, call_id);
        record_in_place_lambda_args(&mut ctx, call_id, None);
        assert_eq!(
            ctx.in_place_lambdas.get(&lam),
            Some(&InvocationKind::Optional),
            "expected Optional (AT_MOST_ONCE) for `{name}`"
        );
        assert!(ctx.in_place_closures.contains(&lam));
    }

    let repeat_call = find_call_named(&ctx, "repeat");
    let repeat_lam = call_single_lambda(&ctx, repeat_call);
    record_in_place_lambda_args(&mut ctx, repeat_call, None);
    assert_eq!(ctx.in_place_lambdas.get(&repeat_lam), None);
    assert!(ctx.in_place_closures.contains(&repeat_lam));

    // Shadowed stdlib names in `package shadowed` get NO contract and are NOT in-place.
    let mut shadow_ctx = context_for_top_level_named(db.db(), shadowed_sf, "useShadowed");
    for (name, recv) in [("run", None), ("let", Some(&string_ty)), ("require", None)] {
        let call_id = find_call_named(&shadow_ctx, name);
        let lam = call_single_lambda(&shadow_ctx, call_id);
        record_in_place_lambda_args(&mut shadow_ctx, call_id, recv);
        assert_eq!(
            shadow_ctx.in_place_lambdas.get(&lam),
            None,
            "shadowed `{name}` must not record in_place_lambdas"
        );
        assert!(
            !shadow_ctx.in_place_closures.contains(&lam),
            "shadowed `{name}` must not record in_place_closures"
        );
    }
}

#[test]
fn extension_functions_honor_explicit_receiver_and_implicit_this_rules() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (ext_sf, _) = db.add_kotlin(
        "package extpkg\n\
         import kotlin.contracts.*\n\
         class Target\n\
         fun Target.extOnce(block: () -> Unit) {\n\
             contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
             block()\n\
         }\n\
         inline fun Target.extInline(block: () -> Unit) {\n\
             block()\n\
         }\n",
    );
    let (use_sf, _) = db.add_kotlin(
        "package usepkg\n\
         import extpkg.Target\n\
         import extpkg.extOnce\n\
         import extpkg.extInline\n\
         fun Target.insideExtension() {\n\
             extOnce { }\n\
             extInline { }\n\
         }\n\
         fun topLevelExplicit(t: Target) {\n\
             t.extOnce { }\n\
             t.extInline { }\n\
         }\n\
         fun topLevelBareInvalid() {\n\
             extOnce { }\n\
         }\n",
    );
    let _ = ext_sf;
    db.seal_workspace();

    let target_id = resolve_class(db.db(), "extpkg", "Target");
    let target_ty = InferTy::Resolved(applied_ty(db.db(), target_id, &[], Nullability::NotNull));

    // Inside `Target.insideExtension()`, implicit `this` enables bare extension calls.
    let mut ext_ctx = context_for_top_level_named(db.db(), use_sf, "insideExtension");
    let once_call = find_call_named(&ext_ctx, "extOnce");
    let once_lam = call_single_lambda(&ext_ctx, once_call);
    record_in_place_lambda_args(&mut ext_ctx, once_call, None);
    assert_eq!(
        ext_ctx.in_place_lambdas.get(&once_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ext_ctx.in_place_closures.contains(&once_lam));

    let inline_call = find_call_named(&ext_ctx, "extInline");
    let inline_lam = call_single_lambda(&ext_ctx, inline_call);
    record_in_place_lambda_args(&mut ext_ctx, inline_call, None);
    assert_eq!(ext_ctx.in_place_lambdas.get(&inline_lam), None);
    assert!(ext_ctx.in_place_closures.contains(&inline_lam));

    // With explicit receiver `t.extOnce { }`, cross-file facade extension matches.
    let mut expl_ctx = context_for_top_level_named(db.db(), use_sf, "topLevelExplicit");
    let expl_once = find_call_named(&expl_ctx, "extOnce");
    let expl_once_lam = call_single_lambda(&expl_ctx, expl_once);
    record_in_place_lambda_args(&mut expl_ctx, expl_once, Some(&target_ty));
    assert_eq!(
        expl_ctx.in_place_lambdas.get(&expl_once_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(expl_ctx.in_place_closures.contains(&expl_once_lam));

    // Even when receiver_ty is an unresolved `InferTy::Var`, scope fallback finds the extension.
    let expl_inline = find_call_named(&expl_ctx, "extInline");
    let expl_inline_lam = call_single_lambda(&expl_ctx, expl_inline);
    let open_var = expl_ctx.table.fresh_var();
    record_in_place_lambda_args(&mut expl_ctx, expl_inline, Some(&open_var));
    assert_eq!(expl_ctx.in_place_lambdas.get(&expl_inline_lam), None);
    assert!(expl_ctx.in_place_closures.contains(&expl_inline_lam));

    // At top-level with no implicit `this` and no explicit receiver, extension is rejected.
    let mut bare_ctx = context_for_top_level_named(db.db(), use_sf, "topLevelBareInvalid");
    let bare_call = find_call_named(&bare_ctx, "extOnce");
    let bare_lam = call_single_lambda(&bare_ctx, bare_call);
    bare_ctx.unclassified_closures.insert(bare_lam);
    record_in_place_lambda_args(&mut bare_ctx, bare_call, None);
    assert_eq!(bare_ctx.in_place_lambdas.get(&bare_lam), None);
    assert!(!bare_ctx.in_place_closures.contains(&bare_lam));
    assert!(!bare_ctx.unclassified_closures.contains(&bare_lam));
}

#[test]
fn companion_object_and_singleton_object_dispatch_via_class_qualifier() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class WithCompanion {\n\
             fun instanceRun(block: () -> Unit) {}\n\
             companion object {\n\
                 fun make(block: () -> Unit) {\n\
                     contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                     block()\n\
                 }\n\
             }\n\
         }\n\
         class WithoutCompanion {\n\
             fun make(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                 block()\n\
             }\n\
         }\n\
         object DirectObj {\n\
             fun make(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.AT_LEAST_ONCE) }\n\
                 block()\n\
             }\n\
         }\n\
         fun caller() {\n\
             WithCompanion.make { }\n\
             WithoutCompanion.make { }\n\
             DirectObj.make { }\n\
         }\n",
    );
    db.seal_workspace();

    let with_comp = resolve_class(db.db(), "demo", "WithCompanion");
    let without_comp = resolve_class(db.db(), "demo", "WithoutCompanion");
    let direct_obj = resolve_class(db.db(), "demo", "DirectObj");

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");
    let calls = find_calls_named(&ctx, "make");
    assert_eq!(calls.len(), 3);

    // 1. Class name qualifier redirects to companion object's `make`.
    let recv0 = call_receiver_expr(&ctx, calls[0]);
    ctx.in_progress.record_type_name(recv0, with_comp);
    let ty0 = InferTy::Resolved(applied_ty(db.db(), with_comp, &[], Nullability::NotNull));
    let lam0 = call_single_lambda(&ctx, calls[0]);
    record_in_place_lambda_args(&mut ctx, calls[0], Some(&ty0));
    assert_eq!(
        ctx.in_place_lambdas.get(&lam0),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&lam0));

    // 2. Class without companion must NOT match its instance method `make` through class name.
    let recv1 = call_receiver_expr(&ctx, calls[1]);
    ctx.in_progress.record_type_name(recv1, without_comp);
    let ty1 = InferTy::Resolved(applied_ty(db.db(), without_comp, &[], Nullability::NotNull));
    let lam1 = call_single_lambda(&ctx, calls[1]);
    ctx.unclassified_closures.insert(lam1);
    record_in_place_lambda_args(&mut ctx, calls[1], Some(&ty1));
    assert_eq!(ctx.in_place_lambdas.get(&lam1), None);
    assert!(!ctx.in_place_closures.contains(&lam1));
    // Explicit receiver with empty candidates preserves `unclassified_closures`.
    assert!(ctx.unclassified_closures.contains(&lam1));

    // 3. `object DirectObj` is NOT redirected to a companion; its own member matches directly.
    let recv2 = call_receiver_expr(&ctx, calls[2]);
    ctx.in_progress.record_type_name(recv2, direct_obj);
    let ty2 = InferTy::Resolved(applied_ty(db.db(), direct_obj, &[], Nullability::NotNull));
    let lam2 = call_single_lambda(&ctx, calls[2]);
    record_in_place_lambda_args(&mut ctx, calls[2], Some(&ty2));
    assert_eq!(
        ctx.in_place_lambdas.get(&lam2),
        Some(&InvocationKind::AtLeastOnce)
    );
    assert!(ctx.in_place_closures.contains(&lam2));
}

#[test]
fn local_callable_opaque_unresolved_non_call_and_java_guards() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         class Box\n\
         fun host(fnParam: (() -> Unit) -> Unit, box: Box) {\n\
             fun localFn(f: () -> Unit) { f() }\n\
             fnParam { }\n\
             localFn { }\n\
             missingBare { }\n\
             box.missingOnRecv { }\n\
             noLambdaCall(1)\n\
         }\n\
         fun noLambdaCall(x: Int) {}\n",
    );
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JavaCaller {\n\
             void accept(Runnable r) { r.run(); }\n\
             void run() {\n\
                 accept(() -> {});\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let box_id = resolve_class(db.db(), "demo", "Box");
    let box_ty = InferTy::Resolved(applied_ty(db.db(), box_id, &[], Nullability::NotNull));

    let mut ctx = context_for_top_level_named(db.db(), kt_sf, "host");

    // Local parameter / local function resolve to Opaque -> not in-place, clears unclassified.
    for local_name in ["fnParam", "localFn"] {
        let call_id = find_call_named(&ctx, local_name);
        let lam = call_single_lambda(&ctx, call_id);
        ctx.unclassified_closures.insert(lam);
        ctx.in_place_lambdas
            .insert(lam, InvocationKind::ExactlyOnce);
        ctx.in_place_closures.insert(lam);

        record_in_place_lambda_args(&mut ctx, call_id, None);

        assert!(!ctx.unclassified_closures.contains(&lam));
        assert_eq!(ctx.in_place_lambdas.get(&lam), None);
        assert!(!ctx.in_place_closures.contains(&lam));
    }

    // Unresolved receiverless call clears stale in-place maps AND completes classification.
    let missing_bare = find_call_named(&ctx, "missingBare");
    let bare_lam = call_single_lambda(&ctx, missing_bare);
    ctx.unclassified_closures.insert(bare_lam);
    ctx.in_place_lambdas
        .insert(bare_lam, InvocationKind::ExactlyOnce);
    ctx.in_place_closures.insert(bare_lam);
    record_in_place_lambda_args(&mut ctx, missing_bare, None);
    assert!(!ctx.unclassified_closures.contains(&bare_lam));
    assert_eq!(ctx.in_place_lambdas.get(&bare_lam), None);
    assert!(!ctx.in_place_closures.contains(&bare_lam));

    // Unresolved receiver call clears stale in-place maps but leaves `unclassified_closures`.
    let missing_recv = find_call_named(&ctx, "missingOnRecv");
    let recv_lam = call_single_lambda(&ctx, missing_recv);
    ctx.unclassified_closures.insert(recv_lam);
    ctx.in_place_lambdas
        .insert(recv_lam, InvocationKind::ExactlyOnce);
    ctx.in_place_closures.insert(recv_lam);
    record_in_place_lambda_args(&mut ctx, missing_recv, Some(&box_ty));
    assert!(ctx.unclassified_closures.contains(&recv_lam));
    assert_eq!(ctx.in_place_lambdas.get(&recv_lam), None);
    assert!(!ctx.in_place_closures.contains(&recv_lam));

    // Call without lambda arguments and non-call ExprId are no-ops.
    let no_lam_call = find_call_named(&ctx, "noLambdaCall");
    record_in_place_lambda_args(&mut ctx, no_lam_call, None);
    let literal_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    record_in_place_lambda_args(&mut ctx, literal_expr, None);
    assert!(ctx.unclassified_closures.contains(&recv_lam));

    // Java context is an immediate no-op.
    let java_cls = resolve_class(db.db(), "demo", "JavaCaller");
    let run_idx = member_index_named(db.db(), java_cls, "run");
    let mut java_ctx = context_for(db.db(), java_sf, 0, run_idx);
    let accept_call = find_call_named(&java_ctx, "accept");
    let java_lam = call_single_lambda(&java_ctx, accept_call);
    java_ctx.unclassified_closures.insert(java_lam);
    record_in_place_lambda_args(&mut java_ctx, accept_call, None);
    assert!(java_ctx.unclassified_closures.contains(&java_lam));
    assert!(java_ctx.in_place_lambdas.is_empty());
    assert!(java_ctx.in_place_closures.is_empty());
}
