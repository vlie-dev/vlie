// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_context::context::{InferenceContext, Invocation};
use vlie_inference_diagnostics::check_lints;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::support::{calls, class, context, count, enable, exprs, owner, snippets};

fn parameterized<'db>(ctx: &InferenceContext<'db>, name: &str, arg: Type<'db>) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner(ctx, "", name),
            args: Box::new([TypeArg::Invariant(arg)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn unchecked_assignment_and_cast_use_resolved_source_and_target_types() {
    let source = "class Use { void run(Box raw, Box<Object> typed) { Box<Object> a = raw; Box<Object> b = typed; Box<Object> c = (Box<Object>)raw; Box<Object> d = (Box<Object>)typed; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Box<T> {}");
    let assignment = DiagnosticKind::UncheckedAssignment;
    let cast = DiagnosticKind::UncheckedCast;
    enable(&mut db, &[assignment, cast]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let raw = class(&ctx, "", "Box");
    let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
    for (name, ty) in [("raw", raw), ("typed", typed)] {
        let sites = exprs(
            &ctx,
            |e| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == name)),
        );
        assert_eq!(sites.len(), 2);
        for site in sites {
            ctx.in_progress.record_expr(site, InferTy::Resolved(ty));
        }
    }
    let initializers: Vec<_> = ctx
        .bwsm
        .body
        .stmts
        .iter()
        .filter_map(|(_, stmt)| match stmt {
            vlie_hir_queries::Stmt::Let {
                initializer: Some(id),
                ..
            } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(initializers.len(), 4);
    for site in initializers {
        if matches!(ctx.bwsm.body.exprs[site], Expr::Cast { .. }) {
            ctx.in_progress.record_expr(site, InferTy::Resolved(typed));
        }
        ctx.in_progress.assignment_targets.insert(site, typed);
    }
    check_lints(&mut ctx);
    // The attribution pass emits the body source-map range, including the
    // leading space. The file diagnostic composition trims trivia.
    assert_eq!(snippets(&ctx, source, assignment), [" raw"]);
    assert_eq!(snippets(&ctx, source, cast), ["raw"]);
}

#[test]
fn unchecked_assignment_walk_reaches_conditional_leaves_individually() {
    let source = "class Use { void run(boolean b, Box raw, Box<Object> typed) { Box<Object> x = b ? raw : typed; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Box<T> {}");
    let kind = DiagnosticKind::UncheckedAssignment;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let raw = class(&ctx, "", "Box");
    let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
    let site = exprs(&ctx, |e| matches!(e, Expr::If { .. }))[0];
    let Expr::If {
        then_branch,
        else_branch: Some(other),
        ..
    } = ctx.bwsm.body.exprs[site]
    else {
        panic!("conditional")
    };
    ctx.in_progress
        .record_expr(then_branch, InferTy::Resolved(raw));
    ctx.in_progress.record_expr(other, InferTy::Resolved(typed));
    ctx.in_progress.record_expr(site, InferTy::Resolved(typed));
    ctx.in_progress.assignment_targets.insert(site, typed);
    check_lints(&mut ctx);
    assert_eq!(snippets(&ctx, source, kind), [" raw"]);
}

#[test]
fn unchecked_field_assignment_requires_raw_instance_and_variable_type() {
    let source = "class Use { void run(Box raw, Box<Object> typed) { raw.variable = null; raw.fixed = null; typed.variable = null; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Box<T> { T variable; Object fixed; }");
    let kind = DiagnosticKind::UncheckedAssignToField;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "", "Box");
    let raw = class(&ctx, "", "Box");
    let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
    let accesses: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::FieldAccess { receiver, name } => {
                Some((id, *receiver, if name == "variable" { 0 } else { 1 }))
            }
            _ => None,
        })
        .collect();
    assert_eq!(accesses.len(), 3);
    for (id, receiver, member) in accesses {
        let ty = match &ctx.bwsm.body.exprs[receiver] {
            Expr::Path(p) if p.segments[0] == "typed" => typed,
            _ => raw,
        };
        ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
        ctx.in_progress
            .field_resolutions
            .insert(id, Some((tid, member)));
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(diagnostic.args.len(), 2);
    assert_eq!(diagnostic.args[0], "variable");
    assert_eq!(diagnostic.args[1], "Box");
    let accesses = exprs(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "variable"),
    );
    assert_eq!(
        diagnostic.range,
        ctx.member_selection_range(accesses[0]).unwrap()
    );
}

#[test]
fn generic_array_creation_distinguishes_nonreifiable_fixed_and_trusted_invocation() {
    let source = "class Use { void run() { untrusted(null); trusted(null); fixed(null); reifiable(null); } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface SafeVarargs {}");
    db.add_java("class Box<T> {} class Target { static void untrusted(Box<Object>... x) {} @SafeVarargs static void trusted(Box<Object>... x) {} static void fixed(Box<Object>... x) {} static void reifiable(Object... x) {} }");
    let kind = DiagnosticKind::UncheckedGenericArrayCreation;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "", "Target");
    let object = class(&ctx, "java.lang", "Object");
    let typed = parameterized(&ctx, "Box", object);
    for (name, index, element) in [
        ("untrusted", 0, Some(typed)),
        ("trusted", 1, Some(typed)),
        ("fixed", 2, None),
        ("reifiable", 3, Some(object)),
    ] {
        let site = calls(&ctx, name)[0];
        ctx.in_progress.invocations.insert(
            site,
            Invocation {
                polymorphic_signature: false,
                member: (tid, index),
                vararg_element: element,
                method_type_params: None,
                signature_parameters: None,
                signature_result: None,
                unchecked_args: Vec::new(),
                unchecked_bound: false,
            },
        );
    }
    check_lints(&mut ctx);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(count(&ctx, kind), 1);
    assert_eq!(
        &diagnostic.range,
        ctx.bwsm
            .source_map
            .invocation_site_in_body(&calls(&ctx, "untrusted")[0])
            .unwrap()
    );
}

#[test]
fn unchecked_invocation_and_argument_reports_follow_actual_conversion() {
    let source = "class Use { void run(Box raw, Box<Object> typed) { call(raw); call(typed); } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Box<T> {} class Target { static void call(Box<Object> x) {} }");
    let method = DiagnosticKind::UncheckedMethodInvocation;
    let argument = DiagnosticKind::UncheckedAssignment;
    enable(&mut db, &[method, argument]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "", "Target");
    let raw = class(&ctx, "", "Box");
    let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
    let sites = calls(&ctx, "call");
    assert_eq!(sites.len(), 2);
    for (index, &site) in sites.iter().enumerate() {
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[site] else {
            panic!("call")
        };
        let arg = args[0];
        ctx.in_progress
            .record_expr(arg, InferTy::Resolved(if index == 0 { raw } else { typed }));
        ctx.in_progress.invocations.insert(
            site,
            Invocation {
                polymorphic_signature: false,
                member: (tid, 0),
                vararg_element: None,
                method_type_params: None,
                signature_parameters: None,
                signature_result: None,
                unchecked_args: if index == 0 {
                    vec![(arg, typed)]
                } else {
                    Vec::new()
                },
                unchecked_bound: false,
            },
        );
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, method), 1);
    assert_eq!(snippets(&ctx, source, argument), ["raw"]);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == method)
        .unwrap();
    assert_eq!(
        &diagnostic.range,
        ctx.bwsm
            .source_map
            .invocation_site_in_body(&sites[0])
            .unwrap()
    );
}

#[test]
fn raw_super_constructor_checks_deep_array_parameter_erasure() {
    let dimensions = "[]".repeat(65);
    for (parameter, generic, expected) in [
        ("T", "", 1),
        ("Box<Object>", "", 1),
        ("Object", "", 0),
        ("T", "<Object>", 0),
    ] {
        let source = format!("class Use extends Box{generic} {{ Use() {{ super(null); }} }}");
        let (mut db, file) = TestDb::single_java(&source);
        db.add_java("package java.lang; public class Object {}");
        db.add_java(&format!(
            "class Box<T> {{ Box({parameter}{dimensions} x) {{}} }}"
        ));
        let kind = DiagnosticKind::UncheckedCallOnRawType;
        enable(&mut db, &[kind]);
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let box_id = owner(&ctx, "", "Box");
        let site = calls(&ctx, "super")[0];
        ctx.in_progress
            .constructor_resolutions
            .insert(site, (box_id, 0));
        check_lints(&mut ctx);
        assert_eq!(
            count(&ctx, kind),
            expected,
            "{parameter}, generic: {generic}"
        );
        if expected == 1 {
            assert_eq!(snippets(&ctx, &source, kind), ["("]);
        }
    }
}

#[test]
fn raw_new_and_anonymous_constructor_checks_deep_arrays() {
    let dimensions = "[]".repeat(65);
    let source = "class Use { void run() { new Box(null); new Box<Object>(null); new Box<>(null); new Box(null) {}; new Box<Object>(null) {}; } }";
    for (parameter, expected) in [("T", 2), ("Box<Object>", 2), ("Object", 0)] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package java.lang; public class Object {}");
        db.add_java(&format!(
            "class Box<T> {{ Box({parameter}{dimensions} x) {{}} }}"
        ));
        let kind = DiagnosticKind::UncheckedCallOnRawType;
        enable(&mut db, &[kind]);
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let box_id = owner(&ctx, "", "Box");
        let raw = class(&ctx, "", "Box");
        let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
        let sites = exprs(&ctx, |e| {
            matches!(e, Expr::New { .. } | Expr::NewAnonymous { .. })
        });
        assert_eq!(sites.len(), 5);
        let mut expected_ranges = Vec::new();
        for (index, site) in sites.into_iter().enumerate() {
            let ty = match ctx.bwsm.body.exprs[site] {
                Expr::NewAnonymous {
                    anonymous_type_id, ..
                } => Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: anonymous_type_id,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                ),
                _ if index == 0 => raw,
                _ => typed,
            };
            if expected > 0 && (index == 0 || index == 3) {
                let creation = ctx.java_sites().creation(&site).unwrap();
                expected_ranges.push(if index == 0 {
                    creation.new_keyword_in_body().unwrap()
                } else {
                    creation.class_body_brace_in_body().unwrap()
                });
            }
            ctx.in_progress.record_expr(site, InferTy::Resolved(ty));
            ctx.in_progress
                .constructor_resolutions
                .insert(site, (box_id, 0));
        }
        check_lints(&mut ctx);
        let ranges: Vec<_> = ctx
            .in_progress
            .diagnostics
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| d.range)
            .collect();
        assert_eq!(ranges.len(), expected, "parameter {parameter}");
        assert_eq!(ranges, expected_ranges);
    }
}

#[test]
fn anonymous_diamond_constructor_reads_inferred_supertype_rawness() {
    let source =
        "class Use { void run() { new Box<>(null) {}; new Box<>(null) {}; new Box<>(null) {}; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    let dimensions = "[]".repeat(65);
    db.add_java(&format!("class Box<T> {{ Box(T{dimensions} x) {{}} }}"));
    let kind = DiagnosticKind::UncheckedCallOnRawType;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let box_id = owner(&ctx, "", "Box");
    let raw = class(&ctx, "", "Box");
    let typed = parameterized(&ctx, "Box", class(&ctx, "java.lang", "Object"));
    let sites = exprs(&ctx, |e| matches!(e, Expr::NewAnonymous { .. }));
    assert_eq!(sites.len(), 3);
    for (index, &site) in sites.iter().enumerate() {
        let Expr::NewAnonymous {
            anonymous_type_id, ..
        } = ctx.bwsm.body.exprs[site]
        else {
            panic!("anonymous creation")
        };
        let vlie_salsa::DeclOrigin::Anonymous { anon_index, .. } = anonymous_type_id.origin(ctx.db)
        else {
            panic!("anonymous owner")
        };
        if index != 2 {
            ctx.in_progress
                .anonymous_supertypes
                .insert(anon_index, if index == 0 { raw } else { typed });
        }
        ctx.in_progress
            .constructor_resolutions
            .insert(site, (box_id, 0));
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    let brace = ctx
        .java_sites()
        .creation(&sites[0])
        .unwrap()
        .class_body_brace_in_body()
        .unwrap();
    assert_eq!(diagnostic.range, brace);
}
