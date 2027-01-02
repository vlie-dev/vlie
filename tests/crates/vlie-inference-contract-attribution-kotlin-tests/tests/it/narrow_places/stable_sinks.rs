// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `is_stable_sink`.

use vlie_hir_queries::{Expr, InnerClass};
use vlie_inference_contract_attribution_kotlin::narrow_places::is_stable_sink;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::Nullability;

use super::{
    StubWalk, attach_implicit_it, class_init_context, class_method_context, class_ty,
    find_all_field_accesses, find_all_lambdas, find_all_paths, find_call, find_field_access,
    find_path, find_this, inner_class_method_context, kotlin_fixture, kotlin_with_java_fixture,
    record_field, top_level_fn_context,
};
use crate::common::{find_all_exprs_sorted, find_expr, member_index_named, resolve_class};

#[test]
fn is_stable_sink_judges_locals_delegates_captures_and_constructor_properties() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Delegate { operator fun getValue(t: Any?, p: Any?): Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun locals(param: Any?) {\n\
             val imm: Any? = param\n\
             var mut: Any? = param\n\
             val del: Any? by Delegate()\n\
             defer { mut = \"changed\" }\n\
             val r1 = imm\n\
             val r2 = mut\n\
             val r3 = del\n\
             val r4 = imm!!\n\
             val r5 = del!!\n\
             class Inner {\n\
                 fun readOuter() {\n\
                     val c1 = imm\n\
                     val c2 = del\n\
                 }\n\
             }\n\
         }\n\
         class InitHost(val stableProp: Any?, var mutProp: Any?, plainParam: Any?) {\n\
             init {\n\
                 val a = stableProp\n\
                 val b = mutProp\n\
                 val c = plainParam\n\
             }\n\
         }\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, "locals");

    let r1 = find_all_paths(&ctx, "imm")[0];
    let r2 = *find_all_paths(&ctx, "mut")
        .last()
        .expect("expected read of mut");
    let r3 = find_all_paths(&ctx, "del")[0];
    let not_nulls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::NotNullAssert(_)));
    assert_eq!(not_nulls.len(), 2);

    // Plain `val` and closure-reassigned `var` locals are stable sinks (closure check is caller's).
    assert!(is_stable_sink::<StubWalk>(&ctx, r1));
    assert!(is_stable_sink::<StubWalk>(&ctx, r2));
    // Delegated local is NOT a stable sink, even through `!!`.
    assert!(!is_stable_sink::<StubWalk>(&ctx, r3));
    assert!(is_stable_sink::<StubWalk>(&ctx, not_nulls[0]));
    assert!(!is_stable_sink::<StubWalk>(&ctx, not_nulls[1]));

    // Captured locals in inner class: non-delegated is stable, delegated is not.
    let inner_ctx = inner_class_method_context(db.db(), sf, ctx.func, InnerClass::Local(0), 0);
    assert!(is_stable_sink::<StubWalk>(
        &inner_ctx,
        find_path(&inner_ctx, "imm")
    ));
    assert!(!is_stable_sink::<StubWalk>(
        &inner_ctx,
        find_path(&inner_ctx, "del")
    ));

    // In `ClassInit`: constructor `val` property and plain parameter are stable,
    // while constructor `var` property in an `init` block is unstable.
    let init_ctx = class_init_context(db.db(), sf, "InitHost");
    assert!(is_stable_sink::<StubWalk>(
        &init_ctx,
        find_path(&init_ctx, "stableProp")
    ));
    assert!(!is_stable_sink::<StubWalk>(
        &init_ctx,
        find_path(&init_ctx, "mutProp")
    ));
    assert!(is_stable_sink::<StubWalk>(
        &init_ctx,
        find_path(&init_ctx, "plainParam")
    ));
}

#[test]
fn is_stable_sink_judges_implicit_it_receivers_bare_properties_and_non_sinks() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Delegate { operator fun getValue(t: Any?, p: Any?): Any? = null }\n\
         object Singleton\n\
         open class OpenHost {\n\
             val finalVal: Any? = null\n\
             var mutVar: Any? = null\n\
             val customGet: Any?\n\
                 get() = null\n\
             val delegatedVal: Any? by Delegate()\n\
             open val openVal: Any? = null\n\
             fun check(x: Any?) {\n\
                 val a = finalVal\n\
                 val b = mutVar\n\
                 val c = customGet\n\
                 val d = delegatedVal\n\
                 val e = openVal\n\
                 val f = this\n\
                 val g = Singleton\n\
                 val h = { it }\n\
                 val i = 99\n\
                 val j = x as? Singleton\n\
                 val k = makeUnit()\n\
             }\n\
         }\n\
         class FinalHost : OpenHost() {\n\
             fun checkFinal() {\n\
                 val e = openVal\n\
             }\n\
         }\n\
         fun makeUnit() {}\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "OpenHost", "check");
    let open_tid = resolve_class(db.db(), "demo", "OpenHost");
    let any_ty = class_ty(db.db(), "kotlin", "Any", Nullability::Nullable);

    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 1);
    attach_implicit_it(&mut ctx, lambdas[0], Some(any_ty));

    let final_p = find_path(&ctx, "finalVal");
    let mut_p = find_path(&ctx, "mutVar");
    let custom_p = find_path(&ctx, "customGet");
    let del_p = find_path(&ctx, "delegatedVal");
    let open_p = find_path(&ctx, "openVal");

    // Without `path_resolutions`, bare member properties return false.
    assert!(!is_stable_sink::<StubWalk>(&ctx, final_p));

    for (expr, name) in [
        (final_p, "finalVal"),
        (mut_p, "mutVar"),
        (custom_p, "customGet"),
        (del_p, "delegatedVal"),
        (open_p, "openVal"),
    ] {
        ctx.in_progress.path_resolutions.insert(
            expr,
            ResolvedName::Member {
                owner: open_tid,
                member_index: member_index_named(db.db(), open_tid, name),
            },
        );
    }

    assert!(is_stable_sink::<StubWalk>(&ctx, final_p));
    assert!(!is_stable_sink::<StubWalk>(&ctx, mut_p));
    assert!(!is_stable_sink::<StubWalk>(&ctx, custom_p));
    assert!(!is_stable_sink::<StubWalk>(&ctx, del_p));
    assert!(!is_stable_sink::<StubWalk>(&ctx, open_p));

    // `this`, object classifier, and implicit `it` are stable sinks.
    let singleton_tid = resolve_class(db.db(), "demo", "Singleton");
    let singleton_path = find_path(&ctx, "Singleton");
    ctx.in_progress
        .path_resolutions
        .insert(singleton_path, ResolvedName::Type(singleton_tid));
    assert!(is_stable_sink::<StubWalk>(&ctx, find_this(&ctx, None)));
    assert!(is_stable_sink::<StubWalk>(&ctx, singleton_path));
    assert!(is_stable_sink::<StubWalk>(&ctx, find_path(&ctx, "it")));

    // Literals, safe casts, and calls are not stable sinks.
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let safe_cast = find_expr(&ctx, |e| matches!(e, Expr::Cast { safe: true, .. }));
    let call = find_call(&ctx, "makeUnit");
    assert!(!is_stable_sink::<StubWalk>(&ctx, lit));
    assert!(!is_stable_sink::<StubWalk>(&ctx, safe_cast));
    assert!(!is_stable_sink::<StubWalk>(&ctx, call));

    // In `FinalHost`, inherited `openVal` is a stable sink.
    let mut final_ctx = class_method_context(db.db(), sf, "demo", "FinalHost", "checkFinal");
    let final_open_p = find_path(&final_ctx, "openVal");
    final_ctx.in_progress.path_resolutions.insert(
        final_open_p,
        ResolvedName::Member {
            owner: open_tid,
            member_index: member_index_named(db.db(), open_tid, "openVal"),
        },
    );
    assert!(is_stable_sink::<StubWalk>(&final_ctx, final_open_p));
}

#[test]
fn is_stable_sink_handles_extension_receiver_properties_qualified_chains_and_java_fields() {
    let (db, _java_sf, kt_sf) = kotlin_with_java_fixture(
        "package interop;\n\
         public class JavaBase {\n\
             public String javaField;\n\
         }\n",
        "package app\n\
         import interop.JavaBase\n\
         open class OpenBox {\n\
             val stableLeaf: Any? = null\n\
             var mutLeaf: Any? = null\n\
             open val openLeaf: Any? = null\n\
         }\n\
         class FinalBox : OpenBox()\n\
         fun OpenBox.checkOpenExt() {\n\
             val a = stableLeaf\n\
             val b = mutLeaf\n\
             val c = openLeaf\n\
         }\n\
         fun FinalBox.checkFinalExt() {\n\
             val a = openLeaf\n\
         }\n\
         class KtSub : JavaBase() {\n\
             val stableOwn: Any? = null\n\
             fun checkFields(b: FinalBox?) {\n\
                 val f1 = this.stableOwn\n\
                 val f2 = this.javaField\n\
                 val f3 = b?.stableLeaf\n\
                 val f4 = b?.mutLeaf\n\
                 val f5 = b.stableLeaf\n\
             }\n\
         }\n",
    );
    let open_tid = resolve_class(db.db(), "app", "OpenBox");
    let final_ty = class_ty(db.db(), "app", "FinalBox", Nullability::NotNull);
    let sub_tid = resolve_class(db.db(), "app", "KtSub");
    let sub_ty = class_ty(db.db(), "app", "KtSub", Nullability::NotNull);
    let java_tid = resolve_class(db.db(), "interop", "JavaBase");

    // Extension function on `OpenBox`: `stableLeaf` true, `mutLeaf` and `openLeaf` false.
    let mut open_ext = top_level_fn_context(db.db(), kt_sf, "checkOpenExt");
    for (name, expected) in [
        ("stableLeaf", true),
        ("mutLeaf", false),
        ("openLeaf", false),
    ] {
        let p = find_path(&open_ext, name);
        open_ext.in_progress.path_resolutions.insert(
            p,
            ResolvedName::Extension {
                receiver: open_tid,
                member_index: member_index_named(db.db(), open_tid, name),
            },
        );
        assert_eq!(is_stable_sink::<StubWalk>(&open_ext, p), expected, "{name}");
    }

    // Extension function on `FinalBox`: inherited `openLeaf` is stable.
    let mut final_ext = top_level_fn_context(db.db(), kt_sf, "checkFinalExt");
    let open_p = find_path(&final_ext, "openLeaf");
    final_ext.in_progress.path_resolutions.insert(
        open_p,
        ResolvedName::Extension {
            receiver: open_tid,
            member_index: member_index_named(db.db(), open_tid, "openLeaf"),
        },
    );
    assert!(is_stable_sink::<StubWalk>(&final_ext, open_p));

    // Qualified `FieldAccess` and `SafeCall`:
    let mut sub_ctx = class_method_context(db.db(), kt_sf, "app", "KtSub", "checkFields");
    let f1 = find_field_access(&sub_ctx, "stableOwn");
    let f2 = find_field_access(&sub_ctx, "javaField");
    let safe_calls = find_all_exprs_sorted(&sub_ctx, |e| matches!(e, Expr::SafeCall { .. }));
    assert_eq!(safe_calls.len(), 2);
    let stable_leaves = find_all_field_accesses(&sub_ctx, "stableLeaf");
    assert_eq!(stable_leaves.len(), 2);
    let mut_leaf = find_field_access(&sub_ctx, "mutLeaf");

    // Missing `field_resolutions` -> false.
    assert!(!is_stable_sink::<StubWalk>(&sub_ctx, f1));

    record_field(&mut sub_ctx, f1, sub_tid, "stableOwn", sub_ty);
    record_field(&mut sub_ctx, f2, java_tid, "javaField", sub_ty);
    record_field(
        &mut sub_ctx,
        stable_leaves[0],
        open_tid,
        "stableLeaf",
        final_ty,
    );
    record_field(&mut sub_ctx, mut_leaf, open_tid, "mutLeaf", final_ty);
    record_field(
        &mut sub_ctx,
        stable_leaves[1],
        open_tid,
        "stableLeaf",
        final_ty,
    );

    assert!(is_stable_sink::<StubWalk>(&sub_ctx, f1));
    // `this.javaField` has `is_kotlin_property: false` -> `is_stable_sink` returns false.
    assert!(!is_stable_sink::<StubWalk>(&sub_ctx, f2));
    // `SafeCall` unwraps via `place_read` to its inner `FieldAccess`.
    assert!(is_stable_sink::<StubWalk>(&sub_ctx, safe_calls[0]));
    assert!(!is_stable_sink::<StubWalk>(&sub_ctx, safe_calls[1]));
    assert!(is_stable_sink::<StubWalk>(&sub_ctx, stable_leaves[1]));
}
