// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_diagnostics::{
    check_deprecated_uses, check_final_field_assignments, check_requires_identity,
    check_serializable_access,
};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::InferTy;

use crate::support::{calls, class, context, count, enable, exprs, java, owner};

#[test]
fn final_field_assignment_reports_only_final_member_in_method() {
    let (db, file) =
        java("class Use { final int x = 0; int y; void run() { x = 1; y = 2; x++; } }");
    let mut ctx = context(&db, file, 0, 2);
    let tid = owner(&ctx, "", "Use");
    for (name, index) in [("x", 0), ("y", 1)] {
        let sites = exprs(
            &ctx,
            |e| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == name)),
        );
        assert_eq!(sites.len(), if name == "x" { 2 } else { 1 });
        for site in sites {
            ctx.in_progress.path_resolutions.insert(
                site,
                ResolvedName::Member {
                    owner: tid,
                    member_index: index,
                },
            );
        }
    }
    check_final_field_assignments(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::AssignmentToFinal), 2);
    assert!(ctx.in_progress.diagnostics.iter().all(|d| d.args[0] == "x"));
}

#[test]
fn blank_final_field_can_be_initialized_by_own_constructor() {
    let (db, file) = java("class Use { final int x; Use() { x = 1; } }");
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let sites = exprs(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == "x")),
    );
    assert_eq!(sites.len(), 1);
    ctx.in_progress.path_resolutions.insert(
        sites[0],
        ResolvedName::Member {
            owner: tid,
            member_index: 0,
        },
    );
    check_final_field_assignments(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::AssignmentToFinal), 0);
}

#[test]
fn deprecated_use_requires_selected_deprecated_member_and_enabled_warning() {
    for enabled in [false, true] {
        let (mut db, file) = TestDb::single_java(
            "import p.Old; class Use { void run() { Old.old(); Old.current(); } }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public @interface Deprecated { boolean forRemoval() default false; }");
        db.add_java("package p; public class Old { @Deprecated public static void old() {} public static void current() {} }");
        let kind = DiagnosticKind::DeprecatedApiUse;
        if enabled {
            enable(&mut db, &[kind]);
        }
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let tid = owner(&ctx, "p", "Old");
        for (name, index) in [("old", 0), ("current", 1)] {
            let sites = calls(&ctx, name);
            assert_eq!(sites.len(), 1);
            ctx.in_progress
                .call_resolutions
                .insert(sites[0], Some((tid, index)));
        }
        check_deprecated_uses(&mut ctx);
        assert_eq!(count(&ctx, kind), usize::from(enabled));
    }
}

#[test]
fn identity_warning_checks_annotated_arguments_and_varargs_only() {
    let (mut db, file) = TestDb::single_java(
        "@jdk.internal.ValueBased final class Vb {} class Use { void fixed(@jdk.internal.RequiresIdentity Object o) {} void variable(@jdk.internal.RequiresIdentity Object... os) {} void run(Object ordinary, Vb vb) { fixed(ordinary, vb); variable(ordinary, vb); } }",
    );
    db.add_java("package java.lang; public class Object {}");
    let kind = DiagnosticKind::ValueBasedWhereIdentityExpected;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 1, 2);
    let tid = owner(&ctx, "", "Use");
    let ordinary = class(&ctx, "java.lang", "Object");
    let value_based = class(&ctx, "", "Vb");
    for (name, index) in [("fixed", 0), ("variable", 1)] {
        let site = calls(&ctx, name)[0];
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[site] else {
            panic!("call")
        };
        let (first, second) = (args[0], args[1]);
        ctx.in_progress
            .record_expr(first, InferTy::Resolved(ordinary));
        ctx.in_progress
            .record_expr(second, InferTy::Resolved(value_based));
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((tid, index)));
    }
    check_requires_identity(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
}

#[test]
fn serializable_reference_warns_only_for_nonpublic_platform_member() {
    let (mut db, file) = TestDb::single_java(
        "package java.util; public class Use { static void hidden() {} public static void visible() {} void run() { Object a = Use::hidden; Object b = Use::visible; } }",
    );
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.io; public interface Serializable {}");
    let kind = DiagnosticKind::AccessToMemberFromSerializableLambda;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 2);
    let use_type = owner(&ctx, "java.util", "Use");
    let target = class(&ctx, "java.io", "Serializable");
    for (name, index) in [("hidden", 0), ("visible", 1)] {
        let sites = exprs(
            &ctx,
            |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == name),
        );
        assert_eq!(sites.len(), 1);
        ctx.in_progress
            .method_ref_resolutions
            .insert(sites[0], Some((use_type, index)));
        ctx.functional_targets.insert(sites[0], target);
    }
    check_serializable_access(&mut ctx);
    assert_eq!(ctx.serializable_functions.len(), 2);
    assert_eq!(count(&ctx, kind), 1);
    // Making both references target a
    // non-serializable type removes this check regardless of accessibility.
    let ordinary = class(&ctx, "java.lang", "Object");
    for target in ctx.functional_targets.values_mut() {
        *target = ordinary;
    }
    ctx.in_progress.diagnostics.clear();
    check_serializable_access(&mut ctx);
    assert!(ctx.serializable_functions.is_empty());
    assert_eq!(count(&ctx, kind), 0);
}

#[test]
fn try_resource_assignment_is_reported_but_local_assignment_is_not() {
    let (db, file) = java(
        "class Use { void run() { Object local = null; try (Object resource = null) { resource = null; local = null; } } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    for name in ["local", "resource"] {
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name == name)
            .unwrap()
            .0;
        let targets = exprs(
            &ctx,
            |e| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == name)),
        );
        assert_eq!(targets.len(), 1);
        ctx.in_progress
            .path_resolutions
            .insert(targets[0], ResolvedName::Local(binding));
    }
    check_final_field_assignments(&mut ctx);
    let kind = DiagnosticKind::TryResourceAssignment;
    assert_eq!(count(&ctx, kind), 1);
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .find(|d| d.kind == kind)
            .unwrap()
            .args[0],
        "resource"
    );
}

#[test]
fn ordinary_deprecation_is_suppressed_inside_deprecated_method_but_removal_is_not() {
    let (mut db, file) = TestDb::single_java(
        "import p.Old; class Use { @Deprecated void run() { Old.old(); Old.removed(); } }",
    );
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }",
    );
    db.add_java("package p; public class Old { @Deprecated public static void old() {} @Deprecated(forRemoval = true) public static void removed() {} }");
    enable(
        &mut db,
        &[
            DiagnosticKind::DeprecatedApiUse,
            DiagnosticKind::ForRemovalApiUse,
        ],
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "p", "Old");
    for (name, index) in [("old", 0), ("removed", 1)] {
        let site = calls(&ctx, name)[0];
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((tid, index)));
    }
    check_deprecated_uses(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::DeprecatedApiUse), 0);
    assert_eq!(count(&ctx, DiagnosticKind::ForRemovalApiUse), 1);
}

#[test]
fn serializable_reference_exempts_nonplatform_package_and_serializable_owner() {
    for (package, implements) in [("p", ""), ("java.util", "implements java.io.Serializable")] {
        let source = format!(
            "package {package}; public class Use {implements} {{ static void hidden() {{}} void run() {{ Object a = Use::hidden; }} }}"
        );
        let (mut db, file) = TestDb::single_java(&source);
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.io; public interface Serializable {}");
        let kind = DiagnosticKind::AccessToMemberFromSerializableLambda;
        enable(&mut db, &[kind]);
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 1);
        let tid = owner(&ctx, package, "Use");
        let target = class(&ctx, "java.io", "Serializable");
        let site = exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }))[0];
        ctx.in_progress
            .method_ref_resolutions
            .insert(site, Some((tid, 0)));
        ctx.functional_targets.insert(site, target);
        check_serializable_access(&mut ctx);
        assert_eq!(ctx.serializable_functions.len(), 1);
        assert_eq!(count(&ctx, kind), 0);
    }
}

#[test]
fn local_class_deprecation_suppresses_only_its_own_method_body() {
    let source = "import p.Old; class Use { void host() { @Deprecated class Suppressed { void call() { Old.legacy(); } } class Active { void call() { Old.legacy(); } } } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }",
    );
    db.add_java("package p; public class Old { @Deprecated public static void legacy() {} }");
    let kind = DiagnosticKind::DeprecatedApiUse;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let host = context(&db, file, 0, 0);
    let tid = owner(&host, "p", "Old");
    assert_eq!(host.bwsm.body.local_classes.len(), 2);
    for (index, expected) in [(0, 0), (1, 1)] {
        let class =
            vlie_hir_queries::local_class_type_id(host.db, &host.bwsm.body, host.func, index)
                .unwrap();
        let method = vlie_hir_queries::inner_member_function(host.db, class, 0).unwrap();
        let mut ctx = vlie_test_mocks::inference::body_context(host.db, method);
        let site = calls(&ctx, "legacy")[0];
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((tid, 0)));
        check_deprecated_uses(&mut ctx);
        assert_eq!(count(&ctx, kind), expected);
        if expected == 1 {
            let diagnostic = ctx
                .in_progress
                .diagnostics
                .iter()
                .find(|d| d.kind == kind)
                .unwrap();
            assert!(diagnostic.args[0].contains("legacy"));
        }
    }
}
