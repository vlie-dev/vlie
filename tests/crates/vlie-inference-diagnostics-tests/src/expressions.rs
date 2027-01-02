// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, Pat};
use vlie_inference_diagnostics::{
    check_guard_assignments, check_lints, check_switch_labels, check_unexpected_type,
    is_type_as_value,
};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use crate::support::{context, count, enable, exprs, java, owner, primitive};

#[test]
fn bare_type_is_rejected_but_static_receiver_is_a_type_name() {
    let (db, file) =
        java("class Use { static void ping() {} void run() { int x = Use; Use.ping(); } }");
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let sites = exprs(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "Use"),
    );
    assert_eq!(sites.len(), 2);
    for &site in &sites {
        ctx.in_progress
            .path_resolutions
            .insert(site, ResolvedName::Type(tid));
    }
    let bare = sites
        .iter()
        .filter(|&&id| is_type_as_value(&ctx, id))
        .count();
    assert_eq!(bare, 1);
    check_unexpected_type(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::UnexpectedType), 1);
}

#[test]
fn type_name_in_case_is_reported_as_expected_pattern() {
    let (db, file) =
        java("class Use { void run(Object o) { switch(o) { case Use: break; default: break; } } }");
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "", "Use");
    let cases: Vec<_> = ctx
        .bwsm
        .body
        .pats
        .iter()
        .filter_map(|(_, pat)| match pat {
            Pat::Literal(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(cases.len(), 1);
    ctx.in_progress
        .path_resolutions
        .insert(cases[0], ResolvedName::Type(tid));
    check_unexpected_type(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::JPatternExpected), 1);
    assert_eq!(count(&ctx, DiagnosticKind::UnexpectedType), 0);
}

#[test]
fn guard_only_reports_simple_assignment_to_outer_local() {
    let (db, file) = java(
        "class Use { void run(Object o, int n) { switch(o) { case Use u when (n = 1) > 0 && (n += 2) > 0: break; default: break; } n = 3; } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "n")
        .unwrap()
        .0;
    let targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 2);
    for target in targets {
        ctx.in_progress
            .path_resolutions
            .insert(target, ResolvedName::Local(binding));
    }
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::GuardAssignsOuterVariable), 1);
    assert_eq!(ctx.in_progress.diagnostics[0].args[0], "n");
}

#[test]
fn unresolved_guard_target_is_silent() {
    let (db, file) = java(
        "class Use { void run(Object o) { switch(o) { case Use u when (missing = 1) > 0: break; default: break; } } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::GuardAssignsOuterVariable), 0);
}

#[test]
fn switch_duplicate_constant_reports_once() {
    let (db, file) = java(
        "class Use { void run(int n) { switch(n) { case 1: break; case 2: break; case 1: break; default: break; } } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    let selector = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        })
        .unwrap();
    let int = primitive(&ctx, PrimitiveType::Int);
    ctx.in_progress.record_expr(selector, int);
    check_switch_labels(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::DuplicateCaseLabel), 1);
}

#[test]
fn redundant_cast_requires_equal_known_operand_and_target_types() {
    let (mut db, file) = TestDb::single_java(
        "class Use { void run(int x) { int a = (int)x; long b = (long)x; int c = (int)missing; } }",
    );
    enable(&mut db, &[DiagnosticKind::RedundantCast]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let casts: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Cast { expr, .. } => Some((id, *expr)),
            _ => None,
        })
        .collect();
    assert_eq!(casts.len(), 3);
    for (index, (cast, operand)) in casts.into_iter().enumerate() {
        let ty = primitive(
            &ctx,
            if index == 1 {
                PrimitiveType::Long
            } else {
                PrimitiveType::Int
            },
        );
        ctx.in_progress.record_expr(cast, ty);
        let from = if index == 2 {
            InferTy::Resolved(Type::new_error(ctx.db))
        } else {
            primitive(&ctx, PrimitiveType::Int)
        };
        ctx.in_progress.record_expr(operand, from);
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::RedundantCast), 1);
}

#[test]
fn raw_call_reports_erased_parameters_but_not_ordinary_or_typed_receivers() {
    let (mut db, file) = TestDb::single_java(
        "class Use { void run(Box raw, Box<Object> typed) {
            raw.add(null); typed.add(null); raw.array(null); raw.fixed(null);
            raw.annotated(null); typed.annotated(null); raw.annotatedFixed(null);
        } }",
    );
    db.add_java("package java.lang; public class Object {}");
    let (box_file, _) = db.add_java(
        "@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
        @interface Nullable {}
        class Box<T> {
            void add(@Nullable T e) {}
            void array(T[] e) {}
            void fixed(Object e) {}
            void annotated(T @Nullable [] e) {}
            void annotatedFixed(Object @Nullable [] e) {}
        }",
    );
    let kind = DiagnosticKind::UncheckedCallOnRawType;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let owner = owner(&ctx, "", "Box");
    let declaration =
        vlie_declaration_index::class_item_for_fqn(ctx.declarations(box_file), &owner.fqn(ctx.db))
            .unwrap();
    // A leading annotation is a parameter modifier. The array dimension
    // annotation is an actual wrapper that the erasure test must traverse.
    for (index, expected) in [(3, "T"), (4, "Object")] {
        let vlie_item_tree::MemberItem::Method(method) = &declaration.members[index] else {
            panic!("expected method")
        };
        let vlie_item_tree::TypeRef::Annotated { inner, .. } = &method.params[0].type_ref else {
            panic!("expected explicit type-use annotation")
        };
        let vlie_item_tree::TypeRef::Array { element, .. } = inner.as_ref() else {
            panic!("expected annotated array")
        };
        assert!(
            matches!(element.as_ref(), vlie_item_tree::TypeRef::Named { name, .. } if name.as_str() == expected)
        );
    }
    let raw = Type::new(
        ctx.db,
        vlie_type_model::TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let object = crate::support::class(&ctx, "java.lang", "Object");
    let typed = Type::new(
        ctx.db,
        vlie_type_model::TypeKind::Applied {
            base: owner,
            args: Box::new([vlie_type_model::TypeArg::Invariant(object)]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let mut expected_ranges = Vec::new();
    for (name, index, erased) in [
        ("add", 0, true),
        ("array", 1, true),
        ("fixed", 2, false),
        ("annotated", 3, true),
        ("annotatedFixed", 4, false),
    ] {
        let sites = crate::support::calls(&ctx, name);
        assert_eq!(
            sites.len(),
            if matches!(name, "add" | "annotated") {
                2
            } else {
                1
            }
        );
        for site in sites {
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[site]
            else {
                panic!("call")
            };
            let receiver_type = match &ctx.bwsm.body.exprs[receiver] {
                Expr::Path(p) if p.segments.last().is_some_and(|s| s == "typed") => typed,
                _ => raw,
            };
            ctx.in_progress
                .record_expr(receiver, InferTy::Resolved(receiver_type));
            ctx.in_progress
                .call_resolutions
                .insert(site, Some((owner, index)));
            if erased && receiver_type == raw {
                expected_ranges.push(*ctx.bwsm.source_map.invocation_site_in_body(&site).unwrap());
            }
        }
    }
    check_lints(&mut ctx);
    let actual: Vec<_> = ctx
        .in_progress
        .diagnostics
        .iter()
        .filter(|d| d.kind == kind)
        .map(|d| d.range)
        .collect();
    assert_eq!(actual, expected_ranges);
}

#[test]
fn static_access_warns_on_value_but_not_type_receiver() {
    let (mut db, file) = TestDb::single_java(
        "class Use { static void target() {} void run(Use value) { value.target(); Use.target(); } }",
    );
    let kind = DiagnosticKind::StaticAccessThroughInstance;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let sites = crate::support::calls(&ctx, "target");
    assert_eq!(sites.len(), 2);
    for site in sites {
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[site]
        else {
            panic!("call")
        };
        if matches!(&ctx.bwsm.body.exprs[receiver], Expr::Path(p) if p.segments.last().is_some_and(|s| s == "Use"))
        {
            ctx.in_progress
                .path_resolutions
                .insert(receiver, ResolvedName::Type(tid));
        }
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((tid, 0)));
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
}

#[test]
fn lossy_compound_assignment_respects_constant_narrowing_and_widening() {
    let (mut db, file) = TestDb::single_java(
        "class Use { void run(byte b, long l, int n) { b += 127; b += 128; b += n; l += n; } }",
    );
    let kind = DiagnosticKind::CompoundAssignmentNarrowing;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let assignments: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::CompoundAssign { target, value, .. } => Some((*target, *value)),
            _ => None,
        })
        .collect();
    assert_eq!(assignments.len(), 4);
    for (index, (target, value)) in assignments.into_iter().enumerate() {
        let to = primitive(
            &ctx,
            if index == 3 {
                PrimitiveType::Long
            } else {
                PrimitiveType::Byte
            },
        );
        ctx.in_progress.record_expr(target, to);
        let from = primitive(&ctx, PrimitiveType::Int);
        ctx.in_progress.record_expr(value, from);
    }
    check_lints(&mut ctx);
    assert_eq!(count(&ctx, kind), 2);
}

#[test]
fn guard_allows_assignment_to_pattern_variable_declared_inside_it() {
    let (db, file) = java(
        "class Use { void run(Object o) { switch(o) { case Use u when o instanceof Use v && (v = u) != null: break; default: break; } } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "v")
        .unwrap()
        .0;
    let target = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .unwrap();
    ctx.in_progress
        .path_resolutions
        .insert(target, ResolvedName::Local(binding));
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::GuardAssignsOuterVariable), 0);
}

#[test]
fn duplicate_enum_label_uses_selector_for_unqualified_constant() {
    let (db, file) = java(
        "enum Color { RED, BLUE } class Use { void run(Color c) { switch(c) { case RED: break; case BLUE: break; case RED: break; } } }",
    );
    let mut ctx = context(&db, file, 1, 0);
    let selector = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        })
        .unwrap();
    let color = crate::support::class(&ctx, "", "Color");
    ctx.in_progress
        .record_expr(selector, InferTy::Resolved(color));
    check_switch_labels(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::DuplicateCaseLabel), 1);
}

#[test]
fn switch_false_guard_is_reported_without_marking_pattern_unconditional() {
    let (db, file) = java(
        "class Use { void run(Object o) { switch(o) { case Object v when false: break; case Object w when true: break; } } }",
    );
    let mut ctx = context(&db, file, 0, 0);
    let selector = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        })
        .unwrap();
    let object = crate::support::class(&ctx, "java.lang", "Object");
    ctx.in_progress
        .record_expr(selector, InferTy::Resolved(object));
    check_switch_labels(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::FalseConstantGuard), 1);
    assert_eq!(
        count(&ctx, DiagnosticKind::DuplicateUnconditionalPattern),
        0
    );
}

#[test]
fn switch_unconditional_pattern_conflicts_with_default_in_either_order() {
    for labels in [
        "case Object value: break; default: break;",
        "default: break; case Object value: break;",
    ] {
        let source = format!("class Use {{ void run(Object o) {{ switch(o) {{ {labels} }} }} }}");
        let (db, file) = java(&source);
        let mut ctx = context(&db, file, 0, 0);
        let selector = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Match { scrutinee, .. } => Some(*scrutinee),
                _ => None,
            })
            .unwrap();
        let object = crate::support::class(&ctx, "java.lang", "Object");
        ctx.in_progress
            .record_expr(selector, InferTy::Resolved(object));
        check_switch_labels(&mut ctx);
        assert_eq!(
            count(&ctx, DiagnosticKind::UnconditionalPatternAndDefault),
            1
        );
    }
}

#[test]
fn raw_call_reports_erased_parameters_beyond_sixty_four_array_dimensions() {
    let (mut db, file) = TestDb::single_java(
        "class Use { void run(Box raw) { raw.variable(null); raw.parameterized(null); raw.fixed(null); } }",
    );
    db.add_java("package java.lang; public class Object {}");
    let dimensions = "[]".repeat(65);
    db.add_java(&format!("class Box<T> {{ void variable(T{dimensions} x) {{}} void parameterized(Box<Object>{dimensions} x) {{}} void fixed(Object{dimensions} x) {{}} }}"));
    let kind = DiagnosticKind::UncheckedCallOnRawType;
    enable(&mut db, &[kind]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let box_id = owner(&ctx, "", "Box");
    let raw = Type::new(
        ctx.db,
        vlie_type_model::TypeKind::Applied {
            base: box_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let mut expected_ranges = Vec::new();
    for (name, index) in [("variable", 0), ("parameterized", 1), ("fixed", 2)] {
        let sites = crate::support::calls(&ctx, name);
        assert_eq!(sites.len(), 1);
        let site = sites[0];
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[site]
        else {
            panic!("call")
        };
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(raw));
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((box_id, index)));
        if name != "fixed" {
            expected_ranges.push(*ctx.bwsm.source_map.invocation_site_in_body(&site).unwrap());
        }
    }
    check_lints(&mut ctx);
    let actual: Vec<_> = ctx
        .in_progress
        .diagnostics
        .iter()
        .filter(|d| d.kind == kind)
        .map(|d| d.range)
        .collect();
    assert_eq!(actual, expected_ranges);
}

#[test]
fn guard_reports_resolved_this_field_but_ignores_unknown_and_outside_fields() {
    let source = "class Use { int f; void run(Object o) { switch(o) { case Use u when (this.f = 1) > 0 && (this.missing = 2) > 0: break; default: break; } this.f = 3; } }";
    let (db, file) = java(source);
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 3);
    for &target in &targets {
        let Expr::FieldAccess { name, .. } = &ctx.bwsm.body.exprs[target] else {
            panic!("field assignment")
        };
        ctx.in_progress
            .field_resolutions
            .insert(target, if name == "f" { Some((tid, 0)) } else { None });
    }
    let kind = DiagnosticKind::GuardAssignsOuterVariable;
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    let report = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(report.args[0], "f");
    assert_eq!(report.range, ctx.expr_diagnostic_range(targets[0]));
}

#[test]
fn guard_captured_variable_assignment_is_reported_in_local_class_body() {
    let source = "class Use { void host(int n) { class Inner { void run(Object o) { switch(o) { case Use u when (n = 1) > 0: break; default: break; } n = 2; } } } }";
    let (db, file) = java(source);
    let host = context(&db, file, 0, 0);
    let binding = host
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "n")
        .unwrap()
        .0;
    let class =
        vlie_hir_queries::local_class_type_id(host.db, &host.bwsm.body, host.func, 0).unwrap();
    let method = vlie_hir_queries::inner_member_function(host.db, class, 0).unwrap();
    let mut ctx = vlie_test_mocks::inference::body_context(host.db, method);
    let targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 2);
    for &target in &targets {
        ctx.in_progress.path_resolutions.insert(
            target,
            ResolvedName::Captured {
                owner: host.func,
                binding,
            },
        );
    }
    let kind = DiagnosticKind::GuardAssignsOuterVariable;
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    let report = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(report.args[0], "n");
    assert_eq!(report.range, ctx.expr_diagnostic_range(targets[0]));
}

#[test]
fn nested_guard_uses_innermost_guard_and_restores_enclosing_guard_scope() {
    let source = "class Use { void run(Object o) { switch(o) { case Use u when o instanceof Use v && (switch(o) { case Use w when (v = w) != null && o instanceof Use z && (z = w) != null -> true; default -> false; }) && (v = u) != null: break; default: break; } } }";
    let (db, file) = java(source);
    let mut ctx = context(&db, file, 0, 0);
    let targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 3);
    for &target in &targets {
        let Expr::Path(path) = &ctx.bwsm.body.exprs[target] else {
            panic!("assignment to pattern variable")
        };
        let name = path.segments.last().unwrap();
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| &b.name == name)
            .unwrap()
            .0;
        ctx.in_progress
            .path_resolutions
            .insert(target, ResolvedName::Local(binding));
    }
    let kind = DiagnosticKind::GuardAssignsOuterVariable;
    check_guard_assignments(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    let report = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(report.args[0], "v");
    assert_eq!(report.range, ctx.expr_diagnostic_range(targets[0]));
}
