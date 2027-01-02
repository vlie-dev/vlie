// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `local_property_instability`, `resolve_value_path`, and `unresolved_read`
//! in `value_member_lookup`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{BindingId, Expr};
use vlie_inference_candidate_preparation::value_member_lookup::{
    local_property_instability, resolve_value_path, unresolved_read,
};
use vlie_inference_context::context::LambdaReceiver;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::Nullability;

use crate::common::{
    applied_ty, context_for, find_all_exprs_sorted, find_expr, member_index_named, resolve_class,
};

use super::{class_init_ctx, setup_db};

fn binding_named<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    name: &str,
) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

#[test]
fn local_property_instability_flags_delegated_locals_in_same_and_enclosing_bodies() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class BoxDelegate {\n\
             operator fun getValue(thisRef: Any?, prop: Any?): String = \"\"\n\
         }\n\
         fun host() {\n\
             val delegated by BoxDelegate()\n\
             var ordinary = \"x\"\n\
             val r1 = delegated\n\
             val r2 = ordinary\n\
         }\n\
         fun otherBody() {\n\
             val z = 1\n\
         }\n",
    );
    db.seal_workspace();

    let host_ctx = context_for(db.db(), kt_sf, 1, 0);
    let other_ctx = context_for(db.db(), kt_sf, 2, 0);

    let delegated_id = binding_named(&host_ctx, "delegated");
    let ordinary_id = binding_named(&host_ctx, "ordinary");
    let read_delegated = find_expr(
        &host_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "delegated"),
    );
    let read_ordinary = find_expr(
        &host_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "ordinary"),
    );

    assert_eq!(
        local_property_instability(&host_ctx, host_ctx.func, delegated_id, read_delegated),
        Some(DiagnosticKind::KDelegatedPropertySmartcastImpossible)
    );
    assert_eq!(
        local_property_instability(&host_ctx, host_ctx.func, ordinary_id, read_ordinary),
        None
    );

    // Delegated local declared in another body (`owner != ctx.func`) is still unstable.
    let other_expr = find_expr(&other_ctx, |_| true);
    assert_eq!(
        local_property_instability(&other_ctx, host_ctx.func, delegated_id, other_expr),
        Some(DiagnosticKind::KDelegatedPropertySmartcastImpossible)
    );
    // Ordinary local declared in another body (`owner != ctx.func`) returns `None`.
    assert_eq!(
        local_property_instability(&other_ctx, host_ctx.func, ordinary_id, other_expr),
        None
    );
}

#[test]
fn local_property_instability_distinguishes_constructor_header_from_init_and_property_initializers()
{
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         open class Base(val seed: Any?)\n\
         class Sample(var mutProp: Any?, val immutProp: Any?, plainParam: Any?) : Base(mutProp) {\n\
             val copied = mutProp\n\
             init {\n\
                 val a = mutProp\n\
                 val b = immutProp\n\
                 val c = plainParam\n\
             }\n\
         }\n\
         class HeaderOnly(var x: Any?) : Base(x)\n",
    );
    db.seal_workspace();

    let ctx = class_init_ctx(db.db(), kt_sf, 1);
    let mut_binding = binding_named(&ctx, "mutProp");
    let immut_binding = binding_named(&ctx, "immutProp");
    let plain_binding = binding_named(&ctx, "plainParam");

    let mut_reads = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "mutProp"),
    );
    // Reads in source order: `Base(mutProp)` header, `val copied = mutProp`, `init { val a = mutProp }`.
    assert_eq!(mut_reads.len(), 3);

    // Super-constructor argument precedes the first member property / `init` block -> stable parameter.
    assert_eq!(
        local_property_instability(&ctx, ctx.func, mut_binding, mut_reads[0]),
        None
    );
    // Property initializer read -> mutable property smartcast impossible.
    assert_eq!(
        local_property_instability(&ctx, ctx.func, mut_binding, mut_reads[1]),
        Some(DiagnosticKind::KMutablePropertySmartcastImpossible)
    );
    // `init` block read -> mutable property smartcast impossible.
    assert_eq!(
        local_property_instability(&ctx, ctx.func, mut_binding, mut_reads[2]),
        Some(DiagnosticKind::KMutablePropertySmartcastImpossible)
    );

    // Immutable `val` constructor property and ordinary non-property parameter stay stable in `init`.
    let immut_read = find_expr(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "immutProp"),
    );
    let plain_read = find_expr(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "plainParam"),
    );
    assert_eq!(
        local_property_instability(&ctx, ctx.func, immut_binding, immut_read),
        None
    );
    assert_eq!(
        local_property_instability(&ctx, ctx.func, plain_binding, plain_read),
        None
    );

    // Class with no `init` block or member property declaration has no `member_start` -> `None`.
    let header_ctx = class_init_ctx(db.db(), kt_sf, 2);
    let x_binding = binding_named(&header_ctx, "x");
    let x_read = find_expr(
        &header_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "x"),
    );
    assert_eq!(
        local_property_instability(&header_ctx, header_ctx.func, x_binding, x_read),
        None
    );
}

#[test]
fn resolve_value_path_finds_locals_members_top_level_properties_and_reports_unresolved() {
    let mut db = setup_db();
    db.add_java(
        "package defs;\n\
         public class Constants {\n\
             public static final int LIMIT = 10;\n\
         }\n",
    );
    let (java_sf, _) = db.add_java(
        "package app;\n\
         import static defs.Constants.LIMIT;\n\
         public class JavaUser {\n\
             int fieldVal;\n\
             void check(int paramVal) {\n\
                 int localVal = 1;\n\
                 int r = localVal + paramVal + fieldVal + LIMIT;\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         val topProp: Int = 5\n\
         class KtUser {\n\
             val memberProp: String = \"ok\"\n\
             fun check(paramVal: Int) {\n\
                 val localVal = 2\n\
                 val a = localVal\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let java_user = resolve_class(db.db(), "app", "JavaUser");
    let constants = resolve_class(db.db(), "defs", "Constants");
    let j_ctx = context_for(
        db.db(),
        java_sf,
        0,
        member_index_named(db.db(), java_user, "check"),
    );
    let j_expr = find_expr(
        &j_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "localVal"),
    );

    assert!(matches!(
        resolve_value_path(&j_ctx, j_expr, "localVal"),
        ResolvedName::Local(_)
    ));
    assert!(matches!(
        resolve_value_path(&j_ctx, j_expr, "paramVal"),
        ResolvedName::Local(_)
    ));
    assert_eq!(
        resolve_value_path(&j_ctx, j_expr, "fieldVal"),
        ResolvedName::Member {
            owner: java_user,
            member_index: member_index_named(db.db(), java_user, "fieldVal"),
        }
    );
    assert_eq!(
        resolve_value_path(&j_ctx, j_expr, "LIMIT"),
        ResolvedName::Member {
            owner: constants,
            member_index: member_index_named(db.db(), constants, "LIMIT"),
        }
    );
    assert_eq!(
        resolve_value_path(&j_ctx, j_expr, "doesNotExist"),
        ResolvedName::Error
    );

    let kt_user = resolve_class(db.db(), "app", "KtUser");
    let k_ctx = context_for(
        db.db(),
        kt_sf,
        1,
        member_index_named(db.db(), kt_user, "check"),
    );
    let k_expr = find_expr(
        &k_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "localVal"),
    );

    assert!(matches!(
        resolve_value_path(&k_ctx, k_expr, "localVal"),
        ResolvedName::Local(_)
    ));
    assert!(matches!(
        resolve_value_path(&k_ctx, k_expr, "paramVal"),
        ResolvedName::Local(_)
    ));
    assert_eq!(
        resolve_value_path(&k_ctx, k_expr, "memberProp"),
        ResolvedName::Member {
            owner: kt_user,
            member_index: member_index_named(db.db(), kt_user, "memberProp"),
        }
    );
    assert!(matches!(
        resolve_value_path(&k_ctx, k_expr, "topProp"),
        ResolvedName::Member { .. }
    ));
    assert_eq!(
        resolve_value_path(&k_ctx, k_expr, "missingName"),
        ResolvedName::Error
    );
}

#[test]
fn unresolved_read_classifies_unknown_ordinary_function_and_extension_receivers() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class Target\n\
         class Other\n\
         fun plainFn(): Int = 1\n\
         fun Target.onlyTarget(): Int = 2\n\
         fun Target.overloadedExt(): Int = 3\n\
         fun Other.overloadedExt(): Int = 4\n\
         fun topLevelCaller() {\n\
             val x = plainFn\n\
         }\n\
         class InsideOther {\n\
             fun methodCaller() {\n\
                 val x = onlyTarget\n\
             }\n\
         }\n\
         class InsideTarget : Target() {\n\
             fun methodCaller() {\n\
                 val x = onlyTarget\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    // Top-level caller has no implicit receivers.
    let top_ctx = context_for(db.db(), kt_sf, 6, 0);
    let top_expr = find_expr(&top_ctx, |e| matches!(e, Expr::Path(_)));
    let top_scope = top_ctx.bwsm.scopes.expr_scopes[&top_expr];

    assert_eq!(
        unresolved_read(&top_ctx, top_expr, top_scope, "completelyMissing"),
        Some(DiagnosticKind::KUnresolvedReference)
    );
    // Ordinary function in scope: not an unresolved reference (`None`).
    assert_eq!(
        unresolved_read(&top_ctx, top_expr, top_scope, "plainFn"),
        None
    );
    // Extension function with no implicit receiver in scope -> `KUnresolvedReference`.
    assert_eq!(
        unresolved_read(&top_ctx, top_expr, top_scope, "onlyTarget"),
        Some(DiagnosticKind::KUnresolvedReference)
    );

    // Inside `InsideOther` (unrelated implicit receiver): extension reports `KUnresolvedReferenceWrongReceiver`.
    let inside_other = resolve_class(db.db(), "p", "InsideOther");
    let other_ctx = context_for(
        db.db(),
        kt_sf,
        7,
        member_index_named(db.db(), inside_other, "methodCaller"),
    );
    let other_expr = find_expr(&other_ctx, |e| matches!(e, Expr::Path(_)));
    let other_scope = other_ctx.bwsm.scopes.expr_scopes[&other_expr];

    assert_eq!(
        unresolved_read(&other_ctx, other_expr, other_scope, "onlyTarget"),
        Some(DiagnosticKind::KUnresolvedReferenceWrongReceiver)
    );
    assert_eq!(
        unresolved_read(&other_ctx, other_expr, other_scope, "overloadedExt"),
        Some(DiagnosticKind::KUnresolvedReferenceWrongReceiver)
    );
    assert_eq!(
        unresolved_read(&other_ctx, other_expr, other_scope, "plainFn"),
        None
    );
}

#[test]
fn unresolved_read_recognizes_fitting_lambda_and_class_implicit_receivers() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         open class Target\n\
         class Other\n\
         fun Target.onlyTarget(): Int = 1\n\
         fun Other.onlyOther(): Int = 2\n\
         class ChildTarget : Target() {\n\
             fun insideChild() {\n\
                 val r = onlyTarget\n\
             }\n\
         }\n\
         fun lambdaHost() {\n\
             val fn = { onlyTarget }\n\
         }\n",
    );
    db.seal_workspace();

    let child = resolve_class(db.db(), "p", "ChildTarget");
    let child_ctx = context_for(
        db.db(),
        kt_sf,
        4,
        member_index_named(db.db(), child, "insideChild"),
    );
    let child_expr = find_expr(&child_ctx, |e| matches!(e, Expr::Path(_)));
    let child_scope = child_ctx.bwsm.scopes.expr_scopes[&child_expr];

    // `ChildTarget : Target` fits `Target.onlyTarget`, does not fit `Other.onlyOther`.
    assert_eq!(
        unresolved_read(&child_ctx, child_expr, child_scope, "onlyTarget"),
        None
    );
    assert_eq!(
        unresolved_read(&child_ctx, child_expr, child_scope, "onlyOther"),
        Some(DiagnosticKind::KUnresolvedReferenceWrongReceiver)
    );

    // Lambda with implicit receiver `Target` fits `Target.onlyTarget` and rejects `Other.onlyOther`.
    let mut lambda_ctx = context_for(db.db(), kt_sf, 5, 0);
    let lambda_expr = find_expr(&lambda_ctx, |e| matches!(e, Expr::Lambda { .. }));
    let inner_path = find_expr(
        &lambda_ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "onlyTarget"),
    );
    let inner_scope = lambda_ctx.bwsm.scopes.expr_scopes[&inner_path];
    let target_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Target"),
        &[],
        Nullability::NotNull,
    );
    let lambda_scope = lambda_ctx
        .bwsm
        .scopes
        .lambda_scopes(inner_scope)
        .next()
        .expect("enclosing lambda scope");
    lambda_ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        LambdaReceiver {
            lambda: lambda_expr,
            ty: target_ty,
        },
    );

    assert_eq!(
        unresolved_read(&lambda_ctx, inner_path, inner_scope, "onlyTarget"),
        None
    );
    assert_eq!(
        unresolved_read(&lambda_ctx, inner_path, inner_scope, "onlyOther"),
        Some(DiagnosticKind::KUnresolvedReferenceWrongReceiver)
    );
}
