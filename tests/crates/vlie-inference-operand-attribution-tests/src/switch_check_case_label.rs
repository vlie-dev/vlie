// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, LiteralKind};
use vlie_inference_operand_attribution::switch_check_case_label::check_case_label;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType, Type};

#[test]
fn null_case_label_requires_a_reference_selector() {
    let (mut fixture, source) = TestDb::single_java(
        "class A { int f(int n) { switch (n) { case null: return 1; default: return 0; } } }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let label = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Literal(lit) if lit.kind == LiteralKind::Null => Some(id),
            _ => None,
        })
        .unwrap();
    let db = ctx.db;
    check_case_label(
        &mut ctx,
        label,
        &InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int)),
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>(),
        [DiagnosticKind::TypeMismatch]
    );
    ctx.in_progress.diagnostics.clear();
    check_case_label(&mut ctx, label, &InferTy::Resolved(Type::new_error(db)));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn integral_case_requires_constant_only_for_compatible_resolved_variable() {
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) = TestDb::single_java(
        "class A { int f(int n, int k) { switch (n) { case k: return 1; default: return 0; } } }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let label = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(path) if path.segments.last().is_some_and(|s| s.as_str() == "k") => Some(id),
            _ => None,
        })
        .unwrap();
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == "k").then_some(id))
        .unwrap();
    let db = ctx.db;
    let selector = InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int));
    ctx.in_progress.record_expr(label, selector.clone());
    check_case_label(&mut ctx, label, &selector);
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "unresolved label is handled elsewhere"
    );
    ctx.in_progress
        .path_resolutions
        .insert(label, ResolvedName::Local(binding));
    check_case_label(&mut ctx, label, &selector);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::NonConstantCaseLabel
    );
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.record_expr(
        label,
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long)),
    );
    check_case_label(&mut ctx, label, &selector);
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "incompatible types are handled by conversion"
    );
}

#[test]
fn primitive_preview_switch_rejects_widening_constant_and_variable() {
    use vlie_name_resolution::ResolvedName;
    use vlie_salsa::LanguageVersions;
    let (mut fixture, source) = TestDb::single_java(
        "class A { int f(long n, long k) { switch (n) { case 1: return 3; case 2L: return 4; case k: return 5; default: return 0; } } }",
    );
    fixture.seal_workspace();
    let file = source.file_id(fixture.db());
    let mut versions = vlie_salsa::resolve_target_versions(fixture.db(), file);
    versions.java_preview = true;
    let overrides = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(overrides);
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let selector = InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long));
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == "k").then_some(id))
        .unwrap();
    let labels: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit) if lit.kind == LiteralKind::Int(1) => Some((
                id,
                InferTy::IntLiteral,
                Some(DiagnosticKind::CaseConstantIncompatibleWithSelector),
            )),
            Expr::Literal(lit) if lit.kind == LiteralKind::Long(2) => {
                Some((id, InferTy::LongLiteral, None))
            }
            Expr::Path(path) if path.segments.last().is_some_and(|s| s.as_str() == "k") => Some((
                id,
                selector.clone(),
                Some(DiagnosticKind::PatternOrEnumConstantRequired),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 3);
    for (id, ty, expected) in labels {
        if matches!(ctx.bwsm.body.exprs[id], Expr::Path(_)) {
            ctx.in_progress
                .path_resolutions
                .insert(id, ResolvedName::Local(binding));
        }
        ctx.in_progress.record_expr(id, ty);
        check_case_label(&mut ctx, id, &selector);
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        ctx.in_progress.diagnostics.clear();
    }
}

#[test]
fn enum_case_distinguishes_variable_constant_and_qualified_pre21_constant() {
    use vlie_name_resolution::ResolvedName;
    use vlie_salsa::LanguageVersions;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) = TestDb::single_java(
        "class A { void f(Color x, Color variable) { switch (x) { case variable: break; case Color.RED: break; case RED: break; } } }",
    );
    fixture.add_java("enum Color { RED }");
    fixture.seal_workspace();
    let file = source.file_id(fixture.db());
    let mut versions = vlie_salsa::resolve_target_versions(fixture.db(), file);
    versions.java.0 = 17;
    versions.java_preview = false;
    let inputs = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(inputs);
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Color").unwrap();
    let enum_ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "variable").then_some(id))
        .unwrap();
    let labels: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Path(path)
                if path
                    .segments
                    .last()
                    .is_some_and(|s| s.as_str() == "variable") =>
            {
                Some((id, Some(DiagnosticKind::EnumCaseLabelNotConstant)))
            }
            Expr::Path(path) if path.segments.last().is_some_and(|s| s.as_str() == "RED") => {
                Some((
                    id,
                    (path.segments.len() > 1).then_some(DiagnosticKind::QualifiedEnumCaseLabel),
                ))
            }
            Expr::FieldAccess { name, .. } if name.as_str() == "RED" => {
                Some((id, Some(DiagnosticKind::QualifiedEnumCaseLabel)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 3);
    for (id, expected) in labels {
        ctx.in_progress.record_expr(id, InferTy::Resolved(enum_ty));
        match &ctx.bwsm.body.exprs[id] {
            Expr::Path(path)
                if path
                    .segments
                    .last()
                    .is_some_and(|s| s.as_str() == "variable") =>
            {
                ctx.in_progress
                    .path_resolutions
                    .insert(id, ResolvedName::Local(binding));
            }
            Expr::Path(path) if path.segments.len() > 1 => {
                ctx.in_progress.path_resolutions.insert(
                    id,
                    ResolvedName::Member {
                        owner,
                        member_index: 0,
                    },
                );
            }
            Expr::FieldAccess { .. } => {
                ctx.in_progress
                    .field_resolutions
                    .insert(id, Some((owner, 0)));
            }
            _ => {}
        }
        check_case_label(&mut ctx, id, &InferTy::Resolved(enum_ty));
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        ctx.in_progress.diagnostics.clear();
    }
    drop(ctx);
    versions.java.0 = 21;
    let inputs = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(inputs);
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Color").unwrap();
    let enum_ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let qualified = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Path(path)
                if path.segments.len() > 1
                    && path.segments.last().is_some_and(|s| s.as_str() == "RED") =>
            {
                Some(id)
            }
            Expr::FieldAccess { name, .. } if name.as_str() == "RED" => Some(id),
            _ => None,
        })
        .unwrap();
    if matches!(ctx.bwsm.body.exprs[qualified], Expr::Path(_)) {
        ctx.in_progress.path_resolutions.insert(
            qualified,
            ResolvedName::Member {
                owner,
                member_index: 0,
            },
        );
    } else {
        ctx.in_progress
            .field_resolutions
            .insert(qualified, Some((owner, 0)));
    }
    ctx.in_progress
        .record_expr(qualified, InferTy::Resolved(enum_ty));
    check_case_label(&mut ctx, qualified, &InferTy::Resolved(enum_ty));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn string_case_variable_requires_constant_but_literal_and_final_binding_fit() {
    use vlie_name_resolution::ResolvedName;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) = TestDb::single_java(
        "class A { void f(String s, String variable) { final String constant = \"c\"; switch(s) { case variable: break; case constant: break; case \"literal\": break; } } }",
    );
    fixture.add_java("package java.lang; public class String {} ");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let base =
        vlie_declaration_index::resolve_type_id_from(db, ctx.file, "java.lang", "String").unwrap();
    let ty = InferTy::Resolved(Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ));
    for (name, expected) in [
        ("variable", Some(DiagnosticKind::NonConstantCaseLabel)),
        ("constant", None),
    ] {
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == name)
            .unwrap()
            .0;
        let label = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Path(p) if p.segments.last().is_some_and(|s| s.as_str() == name) => Some(id),
                _ => None,
            })
            .unwrap();
        ctx.in_progress
            .path_resolutions
            .insert(label, ResolvedName::Local(binding));
        ctx.in_progress.record_expr(label, ty.clone());
        check_case_label(&mut ctx, label, &ty);
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        ctx.in_progress.diagnostics.clear();
    }
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e,Expr::Literal(lit) if matches!(lit.kind,LiteralKind::String(_)))
                .then_some(id)
        })
        .next_back()
        .unwrap();
    ctx.in_progress.record_expr(literal, ty.clone());
    check_case_label(&mut ctx, literal, &ty);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn pattern_switch_constants_require_exact_boxed_selector_type() {
    use vlie_name_resolution::ResolvedName;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) = TestDb::single_java(
        "class A { void f(Object x, Integer variable) { switch (x) { case variable: break; case 1: break; case null: break; } } }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Number extends Object {}");
    fixture.add_java("package java.lang; public class Integer extends Number {}");
    fixture.add_java("package java.lang; public class String extends Object {}");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let file = ctx.file;
    let nominal = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, file, "java.lang", name)
                    .unwrap(),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let number = nominal("Number");
    let object = nominal("Object");
    let integer = nominal("Integer");
    let string = nominal("String");
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "variable").then_some(id))
        .unwrap();
    let labels: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Path(path)
                if path
                    .segments
                    .last()
                    .is_some_and(|s| s.as_str() == "variable") =>
            {
                Some((
                    id,
                    InferTy::Resolved(integer),
                    Some(DiagnosticKind::PatternOrEnumConstantRequired),
                ))
            }
            Expr::Literal(lit) if lit.kind == LiteralKind::Int(1) => Some((
                id,
                InferTy::IntLiteral,
                Some(DiagnosticKind::CaseConstantIncompatibleWithSelector),
            )),
            Expr::Literal(lit) if lit.kind == LiteralKind::Null => Some((
                id,
                InferTy::Resolved(Type::new_never(db, Nullability::Nullable)),
                None,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 3);
    for (id, ty, expected) in labels {
        if matches!(ctx.bwsm.body.exprs[id], Expr::Path(_)) {
            ctx.in_progress
                .path_resolutions
                .insert(id, ResolvedName::Local(binding));
        }
        ctx.in_progress.record_expr(id, ty);
        for selector in [object, number] {
            check_case_label(&mut ctx, id, &InferTy::Resolved(selector));
            assert_eq!(
                ctx.in_progress
                    .diagnostics
                    .iter()
                    .map(|d| d.kind)
                    .collect::<Vec<_>>(),
                expected.into_iter().collect::<Vec<_>>()
            );
            ctx.in_progress.diagnostics.clear();
        }
        check_case_label(&mut ctx, id, &InferTy::Resolved(string));
        assert!(
            ctx.in_progress.diagnostics.is_empty(),
            "conversion handles incompatible types"
        );
    }
}
