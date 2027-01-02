// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::invoke_modifier_checks`.

use rowan::{TextRange, TextSize};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::invoke_modifier_checks::{
    check_invoke_modifier, report_missing_modifier,
};
use vlie_salsa::{SourceFile, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::common::{
    StubWalk, add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    find_expr, fn_ty, member_index_named, resolve_class,
};

fn build_invoke_fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package j;\n\
         public class JavaCallable {\n\
             public String invoke(int x) { return \"\"; }\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package inv\n\
         class Marked {\n\
             operator fun invoke(x: Int): String = \"\"\n\
             fun helper(x: Int): String = \"\"\n\
         }\n\
         class Unmarked {\n\
             fun invoke(x: Int): String = \"\"\n\
         }\n\
         open class BaseMarked {\n\
             open operator fun invoke(x: Int): String = \"\"\n\
         }\n\
         class SubOverridesMarked : BaseMarked() {\n\
             override fun invoke(x: Int): String = \"\"\n\
         }\n\
         open class BaseUnmarked {\n\
             open fun invoke(x: Int): String = \"\"\n\
         }\n\
         class SubInheritsUnmarked : BaseUnmarked()\n\
         class NoInvoke\n\
         class PropInvoke {\n\
             val invoke: Int = 0\n\
         }\n\
         class ExtUnmarkedTarget\n\
         fun ExtUnmarkedTarget.invoke(x: Int): String = \"\"\n\
         class MemberUnmarkedExtMarked {\n\
             fun invoke(x: Int): String = \"\"\n\
         }\n\
         operator fun MemberUnmarkedExtMarked.invoke(x: Int): String = \"\"\n\
         interface Left\n\
         interface Right\n\
         class BothSides : Left, Right\n\
         interface AmbigA { operator fun invoke(x: Left): String }\n\
         interface AmbigB { operator fun invoke(x: Right): Int }\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

fn host_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
) -> vlie_inference_context::context::InferenceContext<'db> {
    let host = resolve_class(db.db(), "inv", "Host");
    let test_idx = member_index_named(db.db(), host, "test");
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let host_top = tree
        .items
        .iter()
        .position(|item| {
            matches!(item, vlie_item_tree::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == "Host"))
        })
        .expect("Host class");
    context_for(db.db(), sf, u32::try_from(host_top).unwrap(), test_idx)
}

fn call_expr<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
) -> vlie_hir_queries::ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Call { .. }))
}

#[test]
fn report_missing_modifier_emits_diagnostic_only_for_non_empty_range() {
    let (db, sf) = build_invoke_fixture();
    let mut ctx = host_ctx(&db, sf);

    let empty = TextRange::empty(TextSize::from(4));
    report_missing_modifier(&mut ctx, empty, "invoke");
    assert!(ctx.in_progress.diagnostics.is_empty());

    let span = TextRange::new(TextSize::from(2), TextSize::from(10));
    report_missing_modifier(&mut ctx, span, "invoke");
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KOperatorModifierRequired);
    assert_eq!(diag.range, span);
    assert_eq!(diag.args.len(), 1);
    assert_eq!(diag.args[0].as_str(), "invoke");

    let span2 = TextRange::new(TextSize::from(12), TextSize::from(20));
    report_missing_modifier(&mut ctx, span2, "getValue");
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(ctx.in_progress.diagnostics[1].args.len(), 1);
    assert_eq!(ctx.in_progress.diagnostics[1].args[0].as_str(), "getValue");
}

#[test]
fn check_invoke_modifier_uses_call_resolution_for_marked_and_unmarked_members() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let unmarked_tid = resolve_class(db.db(), "inv", "Unmarked");
    let unmarked_idx = member_index_named(db.db(), unmarked_tid, "invoke");
    let marked_tid = resolve_class(db.db(), "inv", "Marked");
    let marked_idx = member_index_named(db.db(), marked_tid, "invoke");

    // Pre-resolved unmarked `invoke` emits KOperatorModifierRequired even when `value` is Error.
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    ctx.in_progress
        .call_resolutions
        .insert(at, Some((unmarked_tid, unmarked_idx)));
    check_invoke_modifier::<StubWalk>(&mut ctx, at, Type::new_error(db.db()), &[int_ty]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KOperatorModifierRequired
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.len(), 1);
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "invoke");
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(at)
    );

    // Pre-resolved `operator fun invoke` emits nothing and returns early.
    let mut ctx2 = host_ctx(&db, sf);
    let at2 = call_expr(&ctx2);
    ctx2.in_progress
        .call_resolutions
        .insert(at2, Some((marked_tid, marked_idx)));
    let unmarked_ty = applied_ty(db.db(), unmarked_tid, &[], Nullability::NotNull);
    check_invoke_modifier::<StubWalk>(&mut ctx2, at2, unmarked_ty, &[int_ty]);
    assert!(ctx2.in_progress.diagnostics.is_empty());
}

#[test]
fn check_invoke_modifier_accepts_inherited_operator_and_java_invoke_via_call_resolution() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    // Overriding `operator fun invoke` inherits the operator modifier.
    let sub_tid = resolve_class(db.db(), "inv", "SubOverridesMarked");
    let sub_idx = member_index_named(db.db(), sub_tid, "invoke");
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    ctx.in_progress
        .call_resolutions
        .insert(at, Some((sub_tid, sub_idx)));
    let sub_ty = applied_ty(db.db(), sub_tid, &[], Nullability::NotNull);
    check_invoke_modifier::<StubWalk>(&mut ctx, at, sub_ty, &[int_ty]);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Java `invoke` method needs no Kotlin `operator` modifier.
    let java_tid = resolve_class(db.db(), "j", "JavaCallable");
    let java_idx = member_index_named(db.db(), java_tid, "invoke");
    let mut ctx2 = host_ctx(&db, sf);
    let at2 = call_expr(&ctx2);
    ctx2.in_progress
        .call_resolutions
        .insert(at2, Some((java_tid, java_idx)));
    let java_ty = applied_ty(db.db(), java_tid, &[], Nullability::NotNull);
    check_invoke_modifier::<StubWalk>(&mut ctx2, at2, java_ty, &[int_ty]);
    assert!(ctx2.in_progress.diagnostics.is_empty());
}

#[test]
fn check_invoke_modifier_falls_through_when_call_resolution_is_not_invoke_method() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let unmarked_tid = resolve_class(db.db(), "inv", "Unmarked");
    let unmarked_ty = applied_ty(db.db(), unmarked_tid, &[], Nullability::NotNull);

    // Resolution points to a method named `helper` (not `invoke`) -> falls through to lookup.
    let marked_tid = resolve_class(db.db(), "inv", "Marked");
    let helper_idx = member_index_named(db.db(), marked_tid, "helper");
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    ctx.in_progress
        .call_resolutions
        .insert(at, Some((marked_tid, helper_idx)));
    check_invoke_modifier::<StubWalk>(&mut ctx, at, unmarked_ty, &[int_ty]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KOperatorModifierRequired
    );

    // Resolution points to a property named `invoke` (not a method) -> falls through to lookup.
    let prop_tid = resolve_class(db.db(), "inv", "PropInvoke");
    let prop_idx = member_index_named(db.db(), prop_tid, "invoke");
    let mut ctx2 = host_ctx(&db, sf);
    let at2 = call_expr(&ctx2);
    ctx2.in_progress
        .call_resolutions
        .insert(at2, Some((prop_tid, prop_idx)));
    check_invoke_modifier::<StubWalk>(&mut ctx2, at2, unmarked_ty, &[int_ty]);
    assert_eq!(ctx2.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx2.in_progress.diagnostics[0].kind,
        DiagnosticKind::KOperatorModifierRequired
    );

    // Explicit `None` call resolution also falls through to lookup.
    let mut ctx3 = host_ctx(&db, sf);
    let at3 = call_expr(&ctx3);
    ctx3.in_progress.call_resolutions.insert(at3, None);
    check_invoke_modifier::<StubWalk>(&mut ctx3, at3, unmarked_ty, &[int_ty]);
    assert_eq!(ctx3.in_progress.diagnostics.len(), 1);
}

#[test]
fn check_invoke_modifier_fallback_lookup_covers_members_inheritance_and_arity() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    // Unmarked member found via fallback lookup -> emits diagnostic.
    let unmarked_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "Unmarked"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    check_invoke_modifier::<StubWalk>(&mut ctx, at, unmarked_ty, &[int_ty]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KOperatorModifierRequired
    );

    // Wrong arity on unmarked member -> NoneApplicable -> no diagnostic.
    let mut ctx_arity = host_ctx(&db, sf);
    let at_arity = call_expr(&ctx_arity);
    check_invoke_modifier::<StubWalk>(&mut ctx_arity, at_arity, unmarked_ty, &[]);
    assert!(ctx_arity.in_progress.diagnostics.is_empty());

    // Inherited unmarked `invoke` -> emits diagnostic.
    let sub_unmarked = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "SubInheritsUnmarked"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx_inh = host_ctx(&db, sf);
    let at_inh = call_expr(&ctx_inh);
    check_invoke_modifier::<StubWalk>(&mut ctx_inh, at_inh, sub_unmarked, &[int_ty]);
    assert_eq!(ctx_inh.in_progress.diagnostics.len(), 1);

    // Marked member -> no diagnostic.
    let marked_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "Marked"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx_ok = host_ctx(&db, sf);
    let at_ok = call_expr(&ctx_ok);
    check_invoke_modifier::<StubWalk>(&mut ctx_ok, at_ok, marked_ty, &[int_ty]);
    assert!(ctx_ok.in_progress.diagnostics.is_empty());

    // Class with no `invoke` member -> Missing -> no diagnostic.
    let no_invoke = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "NoInvoke"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx_miss = host_ctx(&db, sf);
    let at_miss = call_expr(&ctx_miss);
    check_invoke_modifier::<StubWalk>(&mut ctx_miss, at_miss, no_invoke, &[int_ty]);
    assert!(ctx_miss.in_progress.diagnostics.is_empty());
}

#[test]
fn check_invoke_modifier_handles_extensions_compound_receivers_and_non_class_types() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Unmarked top-level source extension `fun ExtUnmarkedTarget.invoke(x: Int)` is not
    // selected as an operator extension by `Candidate::operator_function` -> silent.
    let ext_target = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "ExtUnmarkedTarget"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    check_invoke_modifier::<StubWalk>(&mut ctx, at, ext_target, &[int_ty]);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Marked extension beats unmarked member -> no diagnostic.
    let ext_wins = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "MemberUnmarkedExtMarked"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx_ext_ok = host_ctx(&db, sf);
    let at_ext_ok = call_expr(&ctx_ext_ok);
    check_invoke_modifier::<StubWalk>(&mut ctx_ext_ok, at_ext_ok, ext_wins, &[int_ty]);
    assert!(ctx_ext_ok.in_progress.diagnostics.is_empty());

    // Intersection receiver containing an unmarked invoke class peels cleanly and reports.
    let unmarked_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "Unmarked"),
        &[],
        Nullability::NotNull,
    );
    let no_invoke_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "NoInvoke"),
        &[],
        Nullability::NotNull,
    );
    let inter_ty = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([unmarked_ty, no_invoke_ty])),
        Nullability::NotNull,
    );
    let mut ctx_inter = host_ctx(&db, sf);
    let at_inter = call_expr(&ctx_inter);
    check_invoke_modifier::<StubWalk>(&mut ctx_inter, at_inter, inter_ty, &[int_ty]);
    assert_eq!(ctx_inter.in_progress.diagnostics.len(), 1);

    // Non-class receivers (`Error`, `Never`, `Unit`, `Array`, `Function`, `Primitive`) skip lookup.
    let mut ctx_non_class = host_ctx(&db, sf);
    let at_nc = call_expr(&ctx_non_class);
    let non_classes = [
        Type::new_error(db.db()),
        Type::new_never(db.db(), Nullability::NotNull),
        Type::new_unit(db.db()),
        Type::new_primitive(db.db(), PrimitiveType::Int),
        array_ty(db.db(), str_ty),
        fn_ty(db.db(), None, &[int_ty], str_ty, false),
    ];
    for nc in non_classes {
        check_invoke_modifier::<StubWalk>(&mut ctx_non_class, at_nc, nc, &[int_ty]);
    }
    assert!(ctx_non_class.in_progress.diagnostics.is_empty());
}

#[test]
fn check_invoke_modifier_is_silent_on_ambiguous_invoke_lookup() {
    let (db, sf) = build_invoke_fixture();
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let both_sides = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "BothSides"),
        &[],
        Nullability::NotNull,
    );
    let ambig_a = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "AmbigA"),
        &[],
        Nullability::NotNull,
    );
    let ambig_b = applied_ty(
        db.db(),
        resolve_class(db.db(), "inv", "AmbigB"),
        &[],
        Nullability::NotNull,
    );
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([ambig_a, ambig_b])),
        Nullability::NotNull,
    );
    let mut ctx = host_ctx(&db, sf);
    let at = call_expr(&ctx);
    check_invoke_modifier::<StubWalk>(&mut ctx, at, inter, &[both_sides]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let _ = int_ty;
}
