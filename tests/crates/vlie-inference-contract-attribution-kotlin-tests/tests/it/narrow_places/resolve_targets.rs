// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `resolve_narrow_target` on locals, captures, `it`, `this`, and classifiers.

use smol_str::SmolStr;
use vlie_declaration_index::{companion_type_id_in, declared_nested_type_id_in};
use vlie_hir_queries::{Expr, InnerClass, NarrowTarget, ParameterlessLambda, PropertyReceiver};
use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::Nullability;

use super::{
    StubWalk, add_kotlin_and_java_stubs, attach_implicit_it, attach_lambda_receiver, binding_named,
    class_method_context, class_ty, find_all_lambdas, find_all_paths, find_field_access, find_path,
    find_this, inner_class_method_context, kotlin_fixture, top_level_fn_context,
};
use crate::common::{find_expr, resolve_class};

#[test]
fn java_body_resolves_only_locals_and_rejects_fields_this_and_calls() {
    let mut db = TestDb::new();
    add_kotlin_and_java_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package demo;\n\
         public class Box {\n\
             public String text;\n\
             public String read(String param) {\n\
                 String local = param;\n\
                 Object a = this;\n\
                 String b = this.text;\n\
                 String c = local;\n\
                 int n = 1;\n\
                 return c;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = class_method_context(db.db(), sf, "demo", "Box", "read");

    let local_binding = binding_named(&ctx, "local");
    let param_binding = binding_named(&ctx, "param");
    let local_use = find_expr(&ctx, |e| {
        matches!(e, Expr::LocalRef(b) if *b == local_binding)
            || matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "local")
    });
    let param_use = find_expr(&ctx, |e| {
        matches!(e, Expr::LocalRef(b) if *b == param_binding)
            || matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "param")
    });
    let this_expr = find_this(&ctx, None);
    let field_expr = find_field_access(&ctx, "text");
    let lit_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, local_use),
        Some(NarrowTarget::Local(local_binding))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, param_use),
        Some(NarrowTarget::Local(param_binding))
    );
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, this_expr), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, field_expr), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, lit_expr), None);
}

#[test]
fn kotlin_locals_parameters_and_local_function_exclusions() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun inspect(param: Any?) {\n\
             val imm: Any? = param\n\
             var mut: Any? = imm\n\
             fun helper() {}\n\
             val r1 = param\n\
             val r2 = imm\n\
             val r3 = mut\n\
             val r4 = helper\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "inspect");

    let param_b = binding_named(&ctx, "param");
    let imm_b = binding_named(&ctx, "imm");
    let mut_b = binding_named(&ctx, "mut");
    let helper_b = binding_named(&ctx, "helper");

    let param_expr = find_path(&ctx, "param");
    let imm_expr = find_path(&ctx, "imm");
    let mut_expr = find_path(&ctx, "mut");
    let helper_expr = find_path(&ctx, "helper");

    // Prepass resolution without cached path_resolutions.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, param_expr),
        Some(NarrowTarget::Local(param_b))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, imm_expr),
        Some(NarrowTarget::Local(imm_b))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, mut_expr),
        Some(NarrowTarget::Local(mut_b))
    );
    // A local function binding is not a readable value target.
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, helper_expr), None);

    // Cached path_resolutions take the fast match arm directly.
    ctx.in_progress
        .path_resolutions
        .insert(imm_expr, ResolvedName::Local(imm_b));
    ctx.in_progress
        .path_resolutions
        .insert(helper_expr, ResolvedName::Local(helper_b));
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, imm_expr),
        Some(NarrowTarget::Local(imm_b))
    );
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, helper_expr), None);
}

#[test]
fn captured_locals_in_local_and_anonymous_class_methods() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun outer(arg: Any?) {\n\
             val outerVal: Any? = arg\n\
             class Local {\n\
                 fun useLocal(): Any? = outerVal\n\
             }\n\
             val obj = object {\n\
                 fun useAnon(): Any? = arg\n\
             }\n\
         }\n",
    );
    let outer_ctx = top_level_fn_context(db.db(), sf, "outer");
    let outer_val_b = binding_named(&outer_ctx, "outerVal");
    let arg_b = binding_named(&outer_ctx, "arg");

    let local_ctx =
        inner_class_method_context(db.db(), sf, outer_ctx.func, InnerClass::Local(0), 0);
    let outer_val_ref = find_path(&local_ctx, "outerVal");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&local_ctx, outer_val_ref),
        Some(NarrowTarget::Captured {
            owner: outer_ctx.func,
            binding: outer_val_b,
        })
    );

    let anon_ctx =
        inner_class_method_context(db.db(), sf, outer_ctx.func, InnerClass::Anonymous(0), 0);
    let arg_ref = find_path(&anon_ctx, "arg");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&anon_ctx, arg_ref),
        Some(NarrowTarget::Captured {
            owner: outer_ctx.func,
            binding: arg_b,
        })
    );
}

#[test]
fn implicit_it_resolves_when_typed_and_respects_shadowing_and_absence() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun applyAll(f: (Any?) -> Any?) {}\n\
         fun check() {\n\
             val outer = { it }\n\
             val shadowed = {\n\
                 val it: Any? = null\n\
                 it\n\
             }\n\
             val absent = { it }\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 3);
    let any_ty = class_ty(db.db(), "kotlin", "Any", Nullability::Nullable);

    attach_implicit_it(&mut ctx, lambdas[0], Some(any_ty));
    attach_implicit_it(&mut ctx, lambdas[1], Some(any_ty));
    ctx.implicit_its.insert(lambdas[2], None);

    let it_paths = find_all_paths(&ctx, "it");
    assert_eq!(it_paths.len(), 3);

    // First lambda: resolves to ImplicitIt.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, it_paths[0]),
        Some(NarrowTarget::ImplicitIt(ParameterlessLambda::Own(
            lambdas[0]
        )))
    );

    // Second lambda: inner `val it` shadows the implicit parameter.
    let shadow_binding = binding_named(&ctx, "it");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, it_paths[1]),
        Some(NarrowTarget::Local(shadow_binding))
    );

    // Third lambda: explicitly marked as having no implicit `it`.
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, it_paths[2]), None);
}

#[test]
fn this_and_labeled_this_distinguish_dispatch_extension_and_lambda_receivers() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Host {\n\
             fun Host.ext() {\n\
                 val a = this\n\
                 val b = this@Host\n\
                 val c = this@ext\n\
                 val d = this@Unknown\n\
             }\n\
         }\n\
         fun Host.topExt() {\n\
             val a = this\n\
             val b = this@topExt\n\
         }\n\
         fun topPlain() {\n\
             val a = this\n\
         }\n",
    );
    let host_tid = resolve_class(db.db(), "demo", "Host");

    // Member extension `fun Host.ext()` inside `class Host`: same type, distinct receivers.
    let member_ctx = class_method_context(db.db(), sf, "demo", "Host", "ext");
    let bare_this = find_this(&member_ctx, None);
    let host_this = find_this(&member_ctx, Some("Host"));
    let ext_this = find_this(&member_ctx, Some("ext"));
    let bad_this = find_this(&member_ctx, Some("Unknown"));

    assert_eq!(
        resolve_narrow_target::<StubWalk>(&member_ctx, bare_this),
        Some(NarrowTarget::Receiver(PropertyReceiver::Extension(
            member_ctx.func
        )))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&member_ctx, host_this),
        Some(NarrowTarget::Receiver(PropertyReceiver::Dispatch(host_tid)))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&member_ctx, ext_this),
        Some(NarrowTarget::Receiver(PropertyReceiver::Extension(
            member_ctx.func
        )))
    );
    assert_ne!(
        resolve_narrow_target::<StubWalk>(&member_ctx, host_this),
        resolve_narrow_target::<StubWalk>(&member_ctx, ext_this)
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&member_ctx, bad_this),
        None
    );

    // Top-level extension function.
    let top_ext_ctx = top_level_fn_context(db.db(), sf, "topExt");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&top_ext_ctx, find_this(&top_ext_ctx, None)),
        Some(NarrowTarget::Receiver(PropertyReceiver::Extension(
            top_ext_ctx.func
        )))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&top_ext_ctx, find_this(&top_ext_ctx, Some("topExt"))),
        Some(NarrowTarget::Receiver(PropertyReceiver::Extension(
            top_ext_ctx.func
        )))
    );

    // Plain top-level function has no `this`.
    let plain_ctx = top_level_fn_context(db.db(), sf, "topPlain");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&plain_ctx, find_this(&plain_ctx, None)),
        None
    );
}

#[test]
fn nested_lambda_receivers_of_same_class_have_distinct_identities() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val value: Any? = null }\n\
         fun withBox(b: Box, block: Box.() -> Unit) {}\n\
         fun nested(b1: Box, b2: Box) {\n\
             withBox(b1) outer@{\n\
                 val r1 = this\n\
                 withBox(b2) {\n\
                     val r2 = this\n\
                     val r3 = this@outer\n\
                     val r4 = this@withBox\n\
                 }\n\
             }\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "nested");
    let box_ty = class_ty(db.db(), "demo", "Box", Nullability::NotNull);
    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 2);

    let outer_scope = attach_lambda_receiver(&mut ctx, lambdas[0], box_ty);
    let inner_scope = attach_lambda_receiver(&mut ctx, lambdas[1], box_ty);
    assert_ne!(outer_scope, inner_scope);

    let bare_this_exprs =
        crate::common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::This { qualifier: None }));
    assert_eq!(bare_this_exprs.len(), 2);
    let outer_label = find_this(&ctx, Some("outer"));
    let call_label = find_this(&ctx, Some("withBox"));

    let expected_outer = NarrowTarget::Receiver(PropertyReceiver::Lambda {
        owner: ctx.func,
        scope: outer_scope,
    });
    let expected_inner = NarrowTarget::Receiver(PropertyReceiver::Lambda {
        owner: ctx.func,
        scope: inner_scope,
    });

    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, bare_this_exprs[0]),
        Some(expected_outer.clone())
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, bare_this_exprs[1]),
        Some(expected_inner.clone())
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, outer_label),
        Some(expected_outer)
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, call_label),
        Some(expected_inner)
    );
}

#[test]
fn classifier_targets_distinguish_object_companion_unit_and_normal_class() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         object Singleton { val x: Any? = null }\n\
         class Host {\n\
             companion object { val y: Any? = null }\n\
             class Nested { companion object { val z: Any? = null } }\n\
         }\n\
         fun inspect() {\n\
             val a = Singleton\n\
             val b = Host\n\
             val c = Companion\n\
             val d = Unit\n\
             val e = Host.Nested.z\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "inspect");
    let singleton_tid = resolve_class(db.db(), "demo", "Singleton");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let companion_tid =
        companion_type_id_in(db.db(), ctx.view, host_tid).expect("expected Host.Companion");
    let nested_tid =
        declared_nested_type_id_in(db.db(), ctx.view, host_tid, "Nested").expect("expected Nested");
    let unit_tid = resolve_class(db.db(), "kotlin", "Unit");

    let singleton_expr = find_path(&ctx, "Singleton");
    let host_expr = find_path(&ctx, "Host");
    let comp_expr = find_path(&ctx, "Companion");
    let unit_expr = find_path(&ctx, "Unit");
    let nested_access = find_field_access(&ctx, "Nested");
    let z_access = find_field_access(&ctx, "z");

    // Resolved classifier paths for `Singleton` (object -> Dispatch) and `Host` (class -> Classifier).
    ctx.in_progress
        .path_resolutions
        .insert(singleton_expr, ResolvedName::Type(singleton_tid));
    ctx.in_progress
        .path_resolutions
        .insert(host_expr, ResolvedName::Type(host_tid));
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, singleton_expr),
        Some(NarrowTarget::Receiver(PropertyReceiver::Dispatch(
            singleton_tid
        )))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, host_expr),
        Some(NarrowTarget::Receiver(PropertyReceiver::Classifier(
            host_tid
        )))
    );

    // Explicit `record_type_name` and `path_resolutions` for Companion, Unit, and qualified Nested.
    ctx.in_progress
        .path_resolutions
        .insert(comp_expr, ResolvedName::Type(companion_tid));
    ctx.in_progress.record_type_name(unit_expr, unit_tid);
    ctx.in_progress.record_type_name(nested_access, nested_tid);

    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, comp_expr),
        Some(NarrowTarget::Receiver(PropertyReceiver::Dispatch(
            companion_tid
        )))
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, unit_expr),
        Some(NarrowTarget::Receiver(PropertyReceiver::Dispatch(unit_tid)))
    );
    // `Host.Nested` resolved as a classifier stops `qualified_target` at `Nested`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, z_access),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Classifier(nested_tid),
            name: SmolStr::new("z"),
        })
    );
}
