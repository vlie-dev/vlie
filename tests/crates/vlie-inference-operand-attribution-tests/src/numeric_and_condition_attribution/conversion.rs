// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn assignment_conversion_records_narrowing_and_rejects_out_of_range_constants() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    let (mut fixture, source) =
        TestDb::single_java("class A { void f() { int one = 127; int two = 128; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let values: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit)
                if matches!(lit.kind, vlie_hir_queries::LiteralKind::Int(127 | 128)) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect();
    assert_eq!(values.len(), 2);
    ctx.record_lowering_facts = true;
    let db = ctx.db;
    let target = Type::new_primitive(db, P::Byte);
    for id in values {
        let fits = matches!(ctx.bwsm.body.exprs[id],Expr::Literal(ref literal) if literal.kind==vlie_hir_queries::LiteralKind::Int(127));
        check_java_conversion(
            &mut ctx,
            id,
            &InferTy::IntLiteral,
            &InferTy::Resolved(target),
            Conversion::Assignment,
        );
        assert_eq!(ctx.in_progress.assignment_targets.get(&id), Some(&target));
        if fits {
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(ctx.valid_conversions[&id].constant_narrowing);
        } else {
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::LossyConversion
            );
            assert!(!ctx.valid_conversions.contains_key(&id));
        }
        ctx.in_progress.diagnostics.clear();
    }
}

#[test]
fn java_conversion_distinguishes_widening_lossy_and_lambda_returns() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    let (mut fixture, source) = TestDb::single_java("class A { void f() { long n = 1L; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let value = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    let db = ctx.db;
    let ty = |primitive| InferTy::Resolved(Type::new_primitive(db, primitive));
    for target in [P::Long, P::Float, P::Double] {
        check_java_conversion(
            &mut ctx,
            value,
            &InferTy::LongLiteral,
            &ty(target),
            Conversion::Assignment,
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
    for (target, kind) in [
        (P::Int, DiagnosticKind::LossyConversion),
        (P::Boolean, DiagnosticKind::TypeMismatch),
    ] {
        check_java_conversion(
            &mut ctx,
            value,
            &InferTy::LongLiteral,
            &ty(target),
            Conversion::Assignment,
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(ctx.in_progress.diagnostics[0].kind, kind);
        ctx.in_progress.diagnostics.clear();
    }
    check_java_conversion(
        &mut ctx,
        value,
        &InferTy::LongLiteral,
        &ty(P::Int),
        Conversion::LambdaReturn,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LambdaReturnLossyConversion
    );
}

#[test]
fn case_constant_narrowing_uses_literal_range_and_kind() {
    use vlie_hir_queries::LiteralKind;
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_case_constant;
    let (mut fixture, source) = TestDb::single_java(
        "class A { void f() { int a = 1; int b = 128; long c = 1L; boolean d = true; } }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let literals: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit) => Some((id, lit.kind.clone())),
            _ => None,
        })
        .collect();
    let selector = InferTy::Resolved(Type::new_primitive(ctx.db, P::Byte));
    for (id, kind) in literals {
        let expected = match kind {
            LiteralKind::Int(1) => None,
            LiteralKind::Int(128) | LiteralKind::Long(1) => Some(DiagnosticKind::LossyConversion),
            LiteralKind::Bool(true) => Some(DiagnosticKind::TypeMismatch),
            _ => panic!("unexpected literal"),
        };
        check_case_constant(&mut ctx, id, &selector);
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
fn java_poly_conditional_checks_only_the_incompatible_operand() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    let (mut fixture, source) =
        TestDb::single_java("class A { void f(boolean c) { Object x = c ? 1 : true; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (id, then_branch, else_branch) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => Some((id, *then_branch, *else_branch)),
            _ => None,
        })
        .unwrap();
    let int = Type::new_primitive(ctx.db, P::Int);
    let boolean = Type::new_primitive(ctx.db, P::Boolean);
    let error = Type::new_error(ctx.db);
    ctx.in_progress
        .record_expr(then_branch, InferTy::IntLiteral);
    ctx.in_progress
        .record_expr(else_branch, InferTy::Resolved(boolean));
    check_java_conversion(
        &mut ctx,
        id,
        &InferTy::Resolved(error),
        &InferTy::Resolved(int),
        Conversion::Assignment,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::TypeMismatch
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(else_branch)
    );
    assert_eq!(
        ctx.in_progress.assignment_targets.get(&then_branch),
        Some(&int)
    );
    assert_eq!(
        ctx.in_progress.assignment_targets.get(&else_branch),
        Some(&int)
    );
    assert!(!ctx.in_progress.assignment_targets.contains_key(&id));
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .record_expr(else_branch, InferTy::LongLiteral);
    let long = Type::new_primitive(ctx.db, P::Long);
    check_java_conversion(
        &mut ctx,
        id,
        &InferTy::Resolved(long),
        &InferTy::Resolved(int),
        Conversion::Assignment,
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LossyConversion
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(id)
    );
}

#[test]
fn array_initializer_requires_array_target_and_lambda_is_deferred() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    let (mut fixture, source) =
        TestDb::single_java("class A { void f() { int[] x = {1, 2}; Object fn = () -> 1; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let initializer = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(
                expr,
                Expr::ArrayInit {
                    element_type: None,
                    ..
                }
            )
            .then_some(id)
        })
        .unwrap();
    let lambda = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .unwrap();
    let db = ctx.db;
    let int = Type::new_primitive(db, P::Int);
    let array = Type::new(
        db,
        vlie_type_model::TypeKind::Array(int),
        vlie_type_model::Nullability::NotNull,
    );
    check_java_conversion(
        &mut ctx,
        initializer,
        &InferTy::Resolved(array),
        &InferTy::Resolved(int),
        Conversion::Assignment,
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::IllegalInitializerForType
    );
    assert!(
        !ctx.in_progress
            .assignment_targets
            .contains_key(&initializer)
    );
    ctx.in_progress.diagnostics.clear();
    check_java_conversion(
        &mut ctx,
        initializer,
        &InferTy::Resolved(array),
        &InferTy::Resolved(Type::new_error(db)),
        Conversion::Assignment,
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    check_java_conversion(
        &mut ctx,
        initializer,
        &InferTy::Resolved(array),
        &InferTy::Resolved(array),
        Conversion::Assignment,
    );
    assert_eq!(ctx.in_progress.assignment_targets[&initializer], array);
    check_java_conversion(
        &mut ctx,
        lambda,
        &InferTy::Resolved(array),
        &InferTy::Resolved(int),
        Conversion::Assignment,
    );
    assert_eq!(ctx.in_progress.assignment_targets[&lambda], int);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn java_boxing_constant_narrowing_and_reference_widening() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) =
        TestDb::single_java("class A { void use() { int fit = 127; int outside = 128; } }");
    for declaration in [
        "package java.lang; public class Object {}",
        "package java.lang; public class Number extends Object {}",
        "package java.lang; public class Byte extends Number {}",
        "package java.lang; public class Integer extends Number {}",
        "package java.lang; public class Long extends Number {}",
        "package java.lang; public class Float extends Number {}",
        "package java.lang; public class Double extends Number {}",
        "package java.lang; public class Boolean extends Object {}",
        "package java.lang; public class String extends Object {}",
    ] {
        fixture.add_java(declaration);
    }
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
    let int = Type::new_primitive(db, P::Int);
    ctx.record_lowering_facts = true;
    let ids: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit)
                if matches!(lit.kind, vlie_hir_queries::LiteralKind::Int(127 | 128)) =>
            {
                Some((id, lit.kind == vlie_hir_queries::LiteralKind::Int(127)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 2);
    for (id, fits_byte) in ids {
        for (actual, name, accepted, narrowing) in [
            (InferTy::IntLiteral, "Byte", fits_byte, fits_byte),
            (InferTy::Resolved(int), "Byte", fits_byte, fits_byte),
            (InferTy::IntLiteral, "Integer", true, false),
            (InferTy::IntLiteral, "Number", true, false),
            (InferTy::IntLiteral, "Long", false, false),
            (InferTy::IntLiteral, "Boolean", false, false),
            (InferTy::LongLiteral, "Long", true, false),
            (InferTy::LongLiteral, "Number", true, false),
            (InferTy::LongLiteral, "Float", false, false),
            (InferTy::FloatLiteral, "Float", true, false),
            (InferTy::DoubleLiteral, "Double", true, false),
            (InferTy::DoubleLiteral, "String", false, false),
        ] {
            let target = nominal(name);
            ctx.valid_conversions.clear();
            ctx.in_progress.diagnostics.clear();
            check_java_conversion(
                &mut ctx,
                id,
                &actual,
                &InferTy::Resolved(target),
                Conversion::Assignment,
            );
            assert_eq!(
                ctx.in_progress.diagnostics.is_empty(),
                accepted,
                "{actual:?} to {name}, constant fits byte {fits_byte}"
            );
            if accepted {
                let conversion = &ctx.valid_conversions[&id];
                assert_eq!(conversion.target, target);
                assert_eq!(conversion.constant_narrowing, narrowing);
            } else {
                assert!(!ctx.valid_conversions.contains_key(&id));
                assert_eq!(
                    ctx.in_progress.diagnostics[0].kind,
                    DiagnosticKind::TypeMismatch
                );
            }
        }
    }
}

#[test]
fn case_constants_distinguish_boxed_selectors_from_primitive_narrowing() {
    use vlie_hir_queries::LiteralKind;
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_case_constant;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) = TestDb::single_java(
        "class A { void use() { int one = 1; int large = 128; char c = 'a'; String s = \"abc\"; } }",
    );
    for declaration in [
        "package java.lang; public class Byte {}",
        "package java.lang; public class Integer {}",
        "package java.lang; public class String {}",
    ] {
        fixture.add_java(declaration);
    }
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
    let labels: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit) => Some((id, lit.kind.clone())),
            _ => None,
        })
        .collect();
    for (id, literal) in labels {
        for (name, accepts) in [
            (
                "Byte",
                matches!(literal, LiteralKind::Int(1) | LiteralKind::Char(_)),
            ),
            ("Integer", matches!(literal, LiteralKind::Int(_))),
            ("String", matches!(literal, LiteralKind::String(_))),
        ] {
            check_case_constant(&mut ctx, id, &InferTy::Resolved(nominal(name)));
            assert_eq!(
                ctx.in_progress.diagnostics.is_empty(),
                accepts,
                "{literal:?} to {name}"
            );
            if !accepts {
                assert_eq!(
                    ctx.in_progress.diagnostics[0].kind,
                    DiagnosticKind::TypeMismatch
                );
            }
            ctx.in_progress.diagnostics.clear();
        }
    }
}

#[test]
fn java_switch_poly_conversion_checks_results_individually() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
    use vlie_inference_receiver_lookup::operand_types::Conversion;
    let (mut fixture, source) = TestDb::single_java(
        "class A { void use(int n) { int x = switch (n) { case 0 -> 1; default -> 2L; }; } }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (switch, arms) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match {
                arms,
                is_expression: true,
                ..
            } => Some((id, arms.clone())),
            _ => None,
        })
        .unwrap();
    let results = vlie_inference_context::context::switch_results(&ctx.bwsm.body, &arms);
    assert_eq!(results.len(), 2);
    let int = Type::new_primitive(ctx.db, P::Int);
    let long = Type::new_primitive(ctx.db, P::Long);
    let mut bad = None;
    for id in results.iter().copied() {
        let ty = match ctx.bwsm.body.exprs[id] {
            Expr::Literal(ref literal)
                if matches!(literal.kind, vlie_hir_queries::LiteralKind::Long(_)) =>
            {
                bad = Some(id);
                InferTy::LongLiteral
            }
            Expr::Literal(_) => InferTy::IntLiteral,
            _ => panic!("case result is literal"),
        };
        ctx.in_progress.record_expr(id, ty);
    }
    check_java_conversion(
        &mut ctx,
        switch,
        &InferTy::Resolved(long),
        &InferTy::Resolved(int),
        Conversion::Assignment,
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LossyConversion
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(bad.unwrap())
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert!(!ctx.in_progress.assignment_targets.contains_key(&switch));
    for id in results {
        assert_eq!(ctx.in_progress.assignment_targets.get(&id), Some(&int));
    }
}

#[test]
fn preview_case_constants_accept_exact_or_primitive_widening_for_label_check() {
    use vlie_hir_queries::LiteralKind;
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_case_constant;
    use vlie_salsa::LanguageVersions;
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, source) = TestDb::single_java(
        "class A { void use() { int i=1; long l=1L; double d=1.0; boolean b=true; } }",
    );
    fixture.add_java("package java.lang; public class Long {}");
    fixture.seal_workspace();
    let file = source.file_id(fixture.db());
    let mut versions = vlie_salsa::resolve_target_versions(fixture.db(), file);
    versions.java_preview = true;
    let input = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(input);
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let long = Type::new_primitive(db, P::Long);
    let boxed_long = Type::new(
        db,
        TypeKind::Applied {
            base: vlie_declaration_index::resolve_type_id_from(db, file, "java.lang", "Long")
                .unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let labels: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Literal(lit) => Some((id, lit.kind.clone())),
            _ => None,
        })
        .collect();
    for (id, literal) in labels {
        let primitive_error = match literal {
            LiteralKind::Int(_) | LiteralKind::Long(_) => None,
            LiteralKind::Double(_) => Some(DiagnosticKind::LossyConversion),
            LiteralKind::Bool(_) => Some(DiagnosticKind::TypeMismatch),
            _ => panic!("numeric or boolean literal"),
        };
        check_case_constant(&mut ctx, id, &InferTy::Resolved(long));
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            primitive_error.into_iter().collect::<Vec<_>>()
        );
        ctx.in_progress.diagnostics.clear();
        check_case_constant(&mut ctx, id, &InferTy::Resolved(boxed_long));
        assert_eq!(
            ctx.in_progress.diagnostics.is_empty(),
            matches!(literal, LiteralKind::Long(_))
        );
        if !matches!(literal, LiteralKind::Long(_)) {
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::TypeMismatch
            );
        }
        ctx.in_progress.diagnostics.clear();
    }
}
