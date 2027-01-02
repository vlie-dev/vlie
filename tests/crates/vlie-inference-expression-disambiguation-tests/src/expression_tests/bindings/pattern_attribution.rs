// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn binding_pattern_receives_scrutinee_type() {
    let (mut db, file) = TestDb::single_kotlin("class A\nfun use(value: A) { value }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let pat = ctx.bwsm.body.params[0];
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        panic!("parameter binding")
    };
    let ty = InferTy::Resolved(nominal(&ctx, "A"));
    assert!(!ctx.binding_types.contains_key(&binding));
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, ty.clone());
    assert_eq!(ctx.binding_types.get(&binding), Some(&ty));
}

#[test]
fn java_type_pattern_uses_tested_type_not_scrutinee_type() {
    let (mut db, file) = TestDb::single_java(
        "class Test { int f(Object x) { return switch(x) { case Test t -> 1; default -> 0; }; } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let (pat, binding) = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, pat)| match pat {
            Pat::TypeTest {
                binding: Some(binding),
                ..
            } => Some((id, *binding)),
            _ => None,
        })
        .expect("binding type test");
    let expected = nominal(&ctx, "Test");
    let scrutinee = InferTy::Resolved(Type::new_error(ctx.db));
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, scrutinee);
    let Some(InferTy::Resolved(actual)) = ctx.binding_types.get(&binding) else {
        panic!("expected narrowed binding type")
    };
    assert_eq!(actual.kind(ctx.db), expected.kind(ctx.db));
    assert_eq!(
        ctx.in_progress
            .type_ref_resolutions
            .get(&vlie_hir_queries::TypeRefSource::Pattern { pat }),
        Some(actual)
    );
}

#[test]
fn when_pattern_resolves_enum_shorthand_and_reports_competing_value() {
    use vlie_diagnostics::DiagnosticKind;

    let (mut db, file) = TestDb::single_kotlin(
        "enum class Color { RED }\nfun ok(c: Color) = when(c) { RED -> 1; else -> 0 }\nfun ambiguous(c: Color, RED: Int) = when(c) { RED -> 1; else -> 0 }",
    );
    db.seal_workspace();
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let id = CompilationId {
        module: "fixture".into(),
        name: "main".into(),
    };
    let options = KotlincOptions::parse(&["-Xcontext-sensitive-resolution".to_string()]);
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file.file_id(db.db()), id.clone())]),
        BTreeMap::from([(
            id,
            Compilation {
                kotlinc: Some(Arc::new(options)),
                ..Compilation::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    for (item, ambiguous) in [(1, false), (2, true)] {
        let mut ctx = context(&db, file, item);
        let color = nominal(&ctx, "Color");
        let (pat, expr) = ctx.bwsm.body.pats.iter().find_map(|(id, pat)| match pat {
            Pat::Literal(e) if matches!(&ctx.bwsm.body.exprs[*e], Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "RED") => Some((id, *e)),
            _ => None,
        }).expect("when pattern");
        if ambiguous {
            let red = ctx.bwsm.body.params[1];
            let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
            patterns::infer_pat::<InferenceWalk>(&mut ctx, red, int.clone());
            patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(color));
            assert_eq!(ctx.expr_ty(expr), int);
            let diagnostic = ctx
                .in_progress
                .diagnostics
                .last()
                .expect("contextual ambiguity");
            assert_eq!(
                diagnostic.kind,
                DiagnosticKind::KContextSensitiveResolutionAmbiguity
            );
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
        } else {
            patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(color));
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(color));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(
                matches!(ctx.in_progress.path_resolutions.get(expr), Some(vlie_name_resolution::ResolvedName::Member { owner, .. }) if *owner == super::class(&ctx, "Color"))
            );
        }
    }
}

#[test]
fn coverage_java_record_pattern_types_components_and_recovers_wrong_arity() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::TypeRefSource;

    let mut db = TestDb::new();
    db.add_java("record Pair(int left, long right) {}");
    let (file, _) = db.add_java("class Use { int f(Pair p) { return switch(p) { case Pair(var l, var r) -> 1; case Pair(var only) -> 2; default -> 0; }; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let scrutinee =
        nominal(&ctx, "Pair").with_top_nullability(ctx.db, vlie_type_model::Nullability::Unknown);
    let pats: Vec<_> = ctx
        .bwsm
        .body
        .pats
        .iter()
        .filter_map(|(id, p)| match p {
            Pat::Destructure { fields, .. } => Some((id, fields.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(pats.len(), 2);
    for (pat, fields) in pats {
        patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(scrutinee));
        assert_eq!(
            ctx.in_progress
                .type_ref_resolutions
                .get(&TypeRefSource::Pattern { pat }),
            Some(&scrutinee)
        );
        if fields.len() == 2 {
            for (field, prim) in fields.iter().zip([PrimitiveType::Int, PrimitiveType::Long]) {
                let expected = ctx.value_type(prim);
                assert_eq!(ctx.record_component_types.get(field), Some(&expected));
                let Pat::TypeTest {
                    binding: Some(binding),
                    ..
                } = ctx.bwsm.body.pats[*field]
                else {
                    panic!("component binding")
                };
                assert_eq!(
                    ctx.binding_types.get(&binding),
                    Some(&InferTy::Resolved(expected))
                );
            }
        } else {
            assert_eq!(fields.len(), 1);
            let field = fields[0];
            assert!(!ctx.record_component_types.contains_key(&field));
            let Pat::TypeTest {
                binding: Some(binding),
                ..
            } = ctx.bwsm.body.pats[field]
            else {
                panic!("component binding")
            };
            assert!(matches!(
                ctx.binding_types.get(&binding),
                Some(InferTy::Var(_))
            ));
            assert!(ctx.in_progress.diagnostics.iter().any(|d| d.kind
                == DiagnosticKind::IncorrectNumberOfNestedPatterns
                && d.range == ctx.pat_range(pat)));
        }
    }
}

#[test]
fn coverage_java_generic_record_pattern_recovers_conflicting_component_constraints() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_type_model::{Nullability, TypeArg, TypeKind};

    let (mut db, file) = TestDb::single_java(
        "interface Pair<A, B> {} record Same<T>(T value) implements Pair<T,T> {} class Left {} class Right {} class Use { int f(Pair<Left,Right> p) { return switch(p) { case Same(var v) -> 1; default -> 0; }; } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let left = nominal(&ctx, "Left");
    let right = nominal(&ctx, "Right");
    let scrutinee = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: super::class(&ctx, "Pair"),
            outer: None,
            args: Box::new([TypeArg::Invariant(left), TypeArg::Invariant(right)]),
        },
        Nullability::NotNull,
    );
    let (pat, field) = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, p)| match p {
            Pat::Destructure { fields, .. } if fields.len() == 1 => Some((id, fields[0])),
            _ => None,
        })
        .expect("generic record pattern");
    let Pat::TypeTest {
        binding: Some(binding),
        ..
    } = ctx.bwsm.body.pats[field]
    else {
        panic!("component binding")
    };
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(scrutinee));
    assert!(!ctx.record_component_types.contains_key(&field));
    assert!(matches!(
        ctx.binding_types.get(&binding),
        Some(InferTy::Var(_))
    ));
    assert!(
        ctx.in_progress
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::PatternTypeCannotInfer
                && d.range == ctx.pat_range(pat))
    );
}

#[test]
fn coverage_java_cross_file_enum_pattern_or_visits_every_arm() {
    let mut db = TestDb::new();
    db.add_java("enum Color { RED, BLUE }");
    let (file, _) =
        db.add_java("class Use { int f(Color c) { return switch(c) { case RED, BLUE -> 1; }; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let expected = InferTy::Resolved(nominal(&ctx, "Color"));
    let (pat, children) = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, p)| match p {
            Pat::Or(pats) => Some((id, pats.clone())),
            _ => None,
        })
        .expect("alternative pattern");
    assert_eq!(children.len(), 2);
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, expected.clone());
    for child in children.iter() {
        let Pat::Literal(expr) = ctx.bwsm.body.pats[*child] else {
            panic!("enum case")
        };
        assert_eq!(ctx.expr_ty(expr), expected);
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(ctx.binding_types.is_empty());
}

#[test]
fn coverage_contextual_sealed_pattern_distinguishes_unique_and_ambiguous_leaves() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    use vlie_type_model::TypeKind;

    let (mut db, file) = TestDb::single_kotlin(
        "sealed interface Event { sealed interface Input: Event { object Start: Input }; sealed interface Output: Event { object End: Output } }\nsealed interface Choice { sealed interface One: Choice { object Shared: One }; sealed interface Two: Choice { object Shared: Two } }\nobject Start\nfun unique(e: Event) = when(e) { End -> 0; else -> 1 }\nfun competing(e: Event) = when(e) { Start -> 0; else -> 1 }\nfun duplicate(c: Choice) = when(c) { Shared -> 0; else -> 1 }\nfun compatible(e: Event, End: Event) = when(e) { End -> 0; else -> 1 }",
    );
    db.seal_workspace();
    let id = CompilationId {
        module: "fixture".into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file.file_id(db.db()), id.clone())]),
        BTreeMap::from([(
            id,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-Xcontext-sensitive-resolution".to_string(),
                ]))),
                ..Compilation::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    for (item, subject, name, ambiguous) in [
        (3, "Event", "End", false),
        (4, "Event", "Start", true),
        (5, "Choice", "Shared", true),
        (6, "Event", "End", false),
    ] {
        let mut ctx = context(&db, file, item);
        let subject_ty = InferTy::Resolved(nominal(&ctx, subject));
        let (pat, expr) = ctx.bwsm.body.pats.iter().find_map(|(id, p)| match p {
            Pat::Literal(e) if matches!(&ctx.bwsm.body.exprs[*e], Expr::Path(path) if path.segments[0] == name) => Some((id, *e)),
            _ => None,
        }).expect("when arm pattern");
        if item == 6 {
            let ordinary = ctx.bwsm.body.params[1];
            patterns::infer_pat::<InferenceWalk>(&mut ctx, ordinary, subject_ty.clone());
        }
        patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, subject_ty.clone());
        match item {
            3 => {
                let Some(vlie_name_resolution::ResolvedName::Type(leaf)) =
                    ctx.in_progress.path_resolutions.get(expr)
                else {
                    panic!("contextual leaf resolution")
                };
                assert_eq!(leaf.fqn(ctx.db).class_path.join("."), "Event.Output.End");
                assert!(
                    matches!(ctx.expr_ty(expr), InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Applied { base, .. } if base == leaf))
                );
            }
            4 => {
                assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(nominal(&ctx, "Start")));
                assert_eq!(
                    ctx.in_progress.path_resolutions.get(expr),
                    Some(&vlie_name_resolution::ResolvedName::Type(super::class(
                        &ctx, "Start"
                    )))
                );
            }
            5 => {
                assert_eq!(ctx.expr_ty(expr), ctx.error_ty());
                assert!(ctx.in_progress.path_resolutions.get(expr).is_none());
            }
            6 => {
                assert_eq!(ctx.expr_ty(expr), subject_ty);
                assert!(matches!(
                    ctx.in_progress.path_resolutions.get(expr),
                    Some(vlie_name_resolution::ResolvedName::Local(_))
                ));
            }
            _ => unreachable!(),
        }
        if ambiguous {
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(
                diagnostic.kind,
                DiagnosticKind::KContextSensitiveResolutionAmbiguity
            );
            assert_eq!(diagnostic.args[0], subject);
            assert_eq!(diagnostic.args[1], name);
        } else {
            assert!(ctx.in_progress.diagnostics.is_empty());
        }
    }
}

#[test]
fn coverage_kotlin_when_without_context_retains_ordinary_literal_and_wildcard() {
    let (mut db, file) =
        TestDb::single_kotlin("fun use(x:Int) = when(x) { 1, 2 -> 0; else -> -1 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let literal = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
    let pat = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, p)| matches!(p, Pat::Or(_)).then_some(id))
        .expect("multiple conditions");
    let Pat::Or(children) = ctx.bwsm.body.pats[pat].clone() else {
        panic!("or pattern")
    };
    let exprs: Vec<_> = children
        .iter()
        .map(|child| match ctx.bwsm.body.pats[*child] {
            Pat::Literal(expr) => expr,
            _ => panic!("literal pattern"),
        })
        .collect();
    assert_eq!(exprs.len(), 2);
    for expr in &exprs {
        ctx.in_progress.record_expr(*expr, literal.clone());
    }
    let unsolved = ctx.table.fresh_var();
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, unsolved);
    let wild = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, p)| matches!(p, Pat::Wild).then_some(id))
        .expect("else pattern");
    patterns::infer_pat::<InferenceWalk>(&mut ctx, wild, literal.clone());
    for expr in exprs {
        assert_eq!(ctx.expr_ty(expr), literal);
        assert!(ctx.in_progress.path_resolutions.get(expr).is_none());
    }
    assert!(ctx.binding_types.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn review_java_switch_literal_labels_check_constant_range_and_variable_constancy() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::LiteralKind;
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_java(
        "class C { int use(byte selector, int local) { return switch (selector) { case 127 -> 1; case 128 -> 2; case local -> 3; default -> 0; }; } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let selector = InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Byte));
    let int = InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Int));
    let mut labels: Vec<_> = ctx
        .bwsm
        .body
        .pats
        .iter()
        .filter_map(|(id, pat)| match pat {
            Pat::Literal(expr) => Some((id, *expr)),
            _ => None,
        })
        .collect();
    labels.sort_by_key(|(_, expr)| ctx.expr_diagnostic_range(*expr).start());
    assert_eq!(labels.len(), 3);
    for (index, (pat, expr)) in labels.into_iter().enumerate() {
        let ty = match &ctx.bwsm.body.exprs[expr] {
            Expr::Literal(literal) => {
                assert_eq!(
                    literal.kind,
                    LiteralKind::Int(if index == 0 { 127 } else { 128 })
                );
                InferTy::IntLiteral
            }
            Expr::Path(path) => {
                assert_eq!(path.segments[0], "local");
                let binding = ctx
                    .resolve_local(expr)
                    .expect("ordinary integral parameter");
                ctx.binding_types.insert(binding, int.clone());
                ctx.in_progress
                    .path_resolutions
                    .insert(expr, ResolvedName::Local(binding));
                int.clone()
            }
            _ => panic!("unexpected case label"),
        };
        ctx.in_progress.record_expr(expr, ty.clone());
        ctx.in_progress.diagnostics.clear();
        patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, selector.clone());
        assert_eq!(ctx.expr_ty(expr), ty);
        let expected = match index {
            0 => None,
            1 => Some(DiagnosticKind::LossyConversion),
            _ => Some(DiagnosticKind::NonConstantCaseLabel),
        };
        assert_eq!(
            ctx.in_progress.diagnostics.len(),
            usize::from(expected.is_some())
        );
        if let Some(expected) = expected {
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, expected);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
        }
    }
}

#[test]
fn coverage_more_java_preview_record_component_checks_primitive_conversion() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::TypeRefSource;
    use vlie_type_model::Nullability;

    for preview in [false, true] {
        let (mut db, file) = TestDb::single_java(
            "record Box(boolean flag) {} class Use { int f(Box box) { return switch(box) { case Box(boolean valid) -> 1; case Box(int invalid) -> 2; default -> 0; }; } }",
        );
        db.seal_workspace();
        let mut versions = vlie_salsa::resolve_target_versions(db.db(), file.file_id(db.db()));
        versions.java_preview = preview;
        let table = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
        db.db_mut().set_language_versions(table);
        let mut ctx = context(&db, file, 1);
        let scrutinee = nominal(&ctx, "Box").with_top_nullability(ctx.db, Nullability::Unknown);
        let records: Vec<_> = ctx
            .bwsm
            .body
            .pats
            .iter()
            .filter_map(|(id, pat)| match pat {
                Pat::Destructure { fields, .. } if fields.len() == 1 => Some((id, fields[0])),
                _ => None,
            })
            .collect();
        assert_eq!(records.len(), 2);
        let boolean = ctx.value_type(PrimitiveType::Boolean);
        let integer = ctx.value_type(PrimitiveType::Int);
        for (pat, field) in records {
            let Pat::TypeTest {
                binding: Some(binding),
                ..
            } = ctx.bwsm.body.pats[field]
            else {
                panic!("component type pattern")
            };
            let invalid = ctx.bwsm.body.bindings[binding].name == "invalid";
            let target = if invalid { integer } else { boolean };
            patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(scrutinee));
            assert_eq!(ctx.record_component_types.get(&field), Some(&boolean));
            assert_eq!(
                ctx.in_progress
                    .type_ref_resolutions
                    .get(&TypeRefSource::Pattern { pat: field }),
                Some(&target)
            );
            assert_eq!(
                ctx.binding_types.get(&binding),
                Some(&InferTy::Resolved(target))
            );
            let diagnostic = ctx.in_progress.diagnostics.iter().find(|d| {
                d.range == ctx.pat_range(field) && d.kind == DiagnosticKind::InconvertibleCast
            });
            assert_eq!(diagnostic.is_some(), preview && invalid);
            if let Some(diagnostic) = diagnostic {
                assert_eq!(diagnostic.args[0], "boolean");
                assert_eq!(diagnostic.args[1], "int");
            }
        }
    }
}
