// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::operand_attribution as operands;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_inference_receiver_lookup::operand_types::{Conversion, NullableAccess};
use vlie_type_model::constant::Operand;

#[test]
fn branch_raw_record_pattern_reports_conflicting_inference_and_honors_raw_warning() {
    let (mut fixture, file) = TestDb::single_java(
        "interface PairLike<A,B> {} class Base{} class Other{} record Same<T>(T value) implements PairLike<T,T> {} record Limited<T extends Base>(T value) implements PairLike<T,T> {} class Main { boolean f(PairLike<Base,Other> value){return value instanceof Same(var element);} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    for warn_raw in [false, true] {
        let config = vlie_salsa::DiagnosticsConfig::new(
            fixture.db(),
            if warn_raw {
                Default::default()
            } else {
                [D::RawTypeUse.code().to_owned()].into_iter().collect()
            },
            Default::default(),
            if warn_raw {
                [(
                    D::RawTypeUse.code().to_owned(),
                    vlie_diagnostics::Severity::Warning,
                )]
                .into_iter()
                .collect()
            } else {
                Default::default()
            },
            Default::default(),
            true,
            None,
            None,
        );
        fixture.db_mut().set_diagnostics_config(config);
        let mut ctx = context(&fixture, file, 5);
        let db = ctx.db;
        let pattern = ctx
            .bwsm
            .body
            .pats
            .iter()
            .find_map(|(id, p)| {
                matches!(p, vlie_hir_queries::Pat::Destructure { .. }).then_some(id)
            })
            .expect("record pattern");
        let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
        let class = |name| applied(db, id(name), vec![]);
        let base = class("Base");
        let other = class("Other");
        let raw = class("Same");
        let limited = class("Limited");
        let same = TypeRef::named([], Name::new("Same"));
        let limited_ref = TypeRef::named([], Name::new("Limited"));
        let pair = |a, b| {
            InferTy::Resolved(applied(
                db,
                id("PairLike"),
                vec![TypeArg::Invariant(a), TypeArg::Invariant(b)],
            ))
        };
        let conflicting = pair(base, other);
        let agreeing = pair(base, base);
        let outside_bound = pair(other, other);
        operands::check_record_pattern(&mut ctx, pattern, &same, raw, &agreeing, None, 1);
        operands::check_record_pattern(
            &mut ctx,
            pattern,
            &limited_ref,
            limited,
            &agreeing,
            None,
            1,
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        for (reference, record, matched) in [
            (&same, raw, &conflicting),
            (&limited_ref, limited, &outside_bound),
        ] {
            operands::check_record_pattern(&mut ctx, pattern, reference, record, matched, None, 1);
        }
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .filter(|d| d.kind == D::PatternTypeCannotInfer)
                .count(),
            2
        );
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .filter(|d| d.kind == D::RawTypeUse)
                .count(),
            if warn_raw { 2 } else { 0 }
        );
        assert!(
            ctx.in_progress
                .diagnostics
                .iter()
                .all(|d| d.range == ctx.pat_range(pattern))
        );
    }
}

#[test]
fn branch_live_class_facts_rebase_local_narrowings_to_captured_body_variables() {
    use attribution::class_facts as facts;
    use std::sync::Arc;
    use vlie_hir_queries::{
        ClassImplicitParams, ImplicitParam, InnerClass, InnerMember, InnerStep, NarrowTarget,
        Narrowing,
    };
    use vlie_inference_context::context::LivePclaFrame;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f(x:Box?,y:Box?,z:Box?) { class Local { fun read()=x } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let outer = context(&fixture, file, 1);
    let binding = |name| {
        outer
            .bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
            .expect("binding")
    };
    let x = binding("x");
    let y = binding("y");
    let z = binding("z");
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box"),
        vec![],
    );
    let nullable = ty.with_top_nullability(db, Nullability::Nullable);
    let func = outer.func.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let mut ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: [(x, nullable), (y, nullable)].into_iter().collect(),
            receivers: Default::default(),
            class: InnerClass::Local(0),
            facts: Box::new([(NarrowTarget::Local(x), Narrowing::NotNull)]),
            aliases: Box::new([(NarrowTarget::Local(y), NarrowTarget::Local(x))]),
            implicit_params: Some(ClassImplicitParams {
                read: ImplicitParam::Typed(ty),
                calls: Box::new([]),
            }),
        }),
    );
    assert_eq!(
        facts::captured_declared_type(&ctx, outer.func, x),
        Some(nullable)
    );
    assert_eq!(
        facts::captured_local_type(&ctx, outer.func, x),
        Some(InferTy::Resolved(nullable))
    );
    assert_eq!(facts::captured_declared_type(&ctx, outer.func, z), None);
    assert_eq!(facts::captured_local_type(&ctx, outer.func, z), None);
    facts::assume(&mut ctx);
    assert!(matches!(ctx.enclosing_it,ImplicitParam::Typed(actual) if actual==ty));
    assert_eq!(
        facts::captured_local_type(&ctx, outer.func, x),
        Some(InferTy::Resolved(ty))
    );
    assert_eq!(
        facts::captured_local_type(&ctx, outer.func, y),
        Some(InferTy::Resolved(ty))
    );
}

#[test]
fn branch_class_fact_schedule_preserves_same_position_classes_and_java_statement_order() {
    use attribution::class_facts::schedule_statements;
    use vlie_hir_queries::InnerClass;
    use vlie_inference_context::expression_walk::Step;
    let (mut fixture, file) =
        TestDb::single_kotlin("fun f() { class First; class Second; val x=1; class Third }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let block = ctx.bwsm.body.body_expr.expect("Kotlin body");
    let Expr::Block { stmts, .. } = &ctx.bwsm.body.exprs[block] else {
        panic!("block")
    };
    let mut stack = vec![];
    schedule_statements(&ctx, &mut stack, block, stmts);
    assert!(matches!(
        stack.pop(),
        Some(Step::DeclareClass(InnerClass::Local(0)))
    ));
    assert!(matches!(
        stack.pop(),
        Some(Step::DeclareClass(InnerClass::Local(1)))
    ));
    assert!(matches!(stack.pop(),Some(Step::EvalStmt(s)) if s==stmts[0]));
    assert!(matches!(
        stack.pop(),
        Some(Step::DeclareClass(InnerClass::Local(2)))
    ));
    assert!(stack.is_empty());
    let (mut fixture, file) =
        TestDb::single_java("class T { void f(){ int x=1; class L{} int y=2; } }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let block = ctx.bwsm.body.body_expr.expect("Java body");
    let Expr::Block { stmts, .. } = &ctx.bwsm.body.exprs[block] else {
        panic!("block")
    };
    let mut stack = vec![];
    schedule_statements(&ctx, &mut stack, block, stmts);
    assert!(stmts.len() >= 2);
    for &stmt in stmts {
        assert!(matches!(stack.pop(),Some(Step::EvalStmt(s)) if s==stmt));
    }
    assert!(stack.is_empty());
}

#[test]
fn branch_kotlin_nullable_access_distinguishes_member_read_call_and_operator() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f(x:Box?) { x.field; x.call(); x plus 1; x + 1; x is Box }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let access = expression(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let call = expression(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()=="call"),
    );
    let infix = expression(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()=="plus"),
    );
    let binary = expression(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let typecheck = expression(&ctx, |e| matches!(e, Expr::TypeCheck { .. }));
    assert!(matches!(
        operands::nullable_access(&ctx, access),
        NullableAccess::Read
    ));
    assert!(matches!(
        operands::nullable_access(&ctx, call),
        NullableAccess::Call
    ));
    assert!(matches!(
        operands::nullable_access(&ctx, infix),
        NullableAccess::Function
    ));
    assert!(matches!(
        operands::nullable_access(&ctx, binary),
        NullableAccess::Function
    ));
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box"),
        vec![],
    );
    assert_eq!(operands::checked_type(&ctx, typecheck), None);
    ctx.in_progress.type_ref_resolutions.insert(
        vlie_hir_queries::TypeRefSource::TypeCheck { expr: typecheck },
        ty,
    );
    assert_eq!(operands::checked_type(&ctx, typecheck), Some(ty));
    operands::check_unsafe_dispatch(&mut ctx, access, ty);
    assert!(ctx.in_progress.diagnostics.is_empty());
    operands::check_unsafe_dispatch(
        &mut ctx,
        access,
        ty.with_top_nullability(db, Nullability::Nullable),
    );
    assert_eq!(ctx.in_progress.diagnostics[0].kind, D::KUnsafeCall);
    assert_eq!(
        operands::kotlin_number_operand(&ctx, &InferTy::IntLiteral),
        Some(P::Int)
    );
    assert_eq!(
        operands::kotlin_number_operand(&ctx, &InferTy::LongLiteral),
        Some(P::Long)
    );
    assert_eq!(
        operands::kotlin_number_operand(&ctx, &InferTy::Resolved(ty)),
        None
    );
}

#[test]
fn branch_record_pattern_diagnostics_require_record_and_matching_component_arity() {
    let (mut fixture, file) = TestDb::single_java(
        "record Pair(int a,int b) {} class Other {} class Main { boolean f(Object x){return x instanceof Pair(int a,int b);} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let pattern = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, p)| matches!(p, vlie_hir_queries::Pat::Destructure { .. }).then_some(id))
        .expect("record pattern");
    let get = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).expect("class"),
            vec![],
        )
    };
    let pair = get("Pair");
    let other = get("Other");
    let tr = TypeRef::named([], Name::new("Pair"));
    let matched = InferTy::Resolved(pair);
    operands::check_record_pattern(
        &mut ctx,
        pattern,
        &tr,
        pair,
        &matched,
        Some(&[int(db), int(db)]),
        2,
    );
    operands::check_record_pattern(
        &mut ctx,
        pattern,
        &tr,
        pair,
        &matched,
        Some(&[Type::new_error(db)]),
        2,
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    operands::check_record_pattern(
        &mut ctx,
        pattern,
        &tr,
        pair,
        &matched,
        Some(&[int(db), int(db)]),
        1,
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::IncorrectNumberOfNestedPatterns
    );
    operands::check_record_pattern(&mut ctx, pattern, &tr, other, &matched, None, 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        D::DeconstructionPatternOnlyRecords
    );
    operands::check_record_pattern(
        &mut ctx,
        pattern,
        &tr,
        Type::new_error(db),
        &matched,
        None,
        2,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
}

#[test]
fn branch_conversion_diagnostics_and_assert_message_report_context_specific_errors() {
    let (mut fixture, file) = TestDb::single_java(
        "class T { void f(boolean ok) { assert ok : message(); } void message(){} }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let message = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let assertion = expression(&ctx, |e| matches!(e, Expr::Assert { .. }));
    let range = ctx.expr_diagnostic_range(message);
    for (conversion, lossy, kind) in [
        (Conversion::Assignment, false, D::TypeMismatch),
        (Conversion::Assignment, true, D::LossyConversion),
        (
            Conversion::LambdaReturn,
            false,
            D::LambdaReturnNotConvertible,
        ),
        (
            Conversion::LambdaReturn,
            true,
            D::LambdaReturnLossyConversion,
        ),
    ] {
        operands::report_not_convertible(&mut ctx, range, conversion, lossy, "found", "want");
        assert_eq!(
            ctx.in_progress.diagnostics.last().expect("diagnostic").kind,
            kind
        );
    }
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .expr_tys
        .insert(message, InferTy::Resolved(int(db)));
    ctx.refinements.defer_continuation();
    operands::post_assert(&mut ctx, assertion, Some(message), &[]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(
        ctx.recorded_ty(assertion),
        InferTy::Resolved(ctx.unit_type())
    );
    ctx.in_progress
        .expr_tys
        .insert(message, InferTy::Resolved(Type::new_unit(db)));
    ctx.refinements.defer_continuation();
    operands::post_assert(&mut ctx, assertion, Some(message), &[]);
    assert_eq!(ctx.in_progress.diagnostics[0].kind, D::JVoidNotAllowedHere);
}

#[test]
fn branch_java_reference_lub_boxes_literals_and_primitive_operands_without_reboxing_references() {
    let (mut fixture, file) = TestDb::single_java("class Test { void f() {} }");
    fixture.add_java("package java.lang; class Integer{} class Long{} class Float{} class Double{} class Character{} class Boolean{} class Byte{} class Short{} class String{}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    for (literal, primitive, known) in [
        (
            InferTy::IntLiteral,
            P::Int,
            vlie_salsa::WellKnownType::JavaLangInteger,
        ),
        (
            InferTy::LongLiteral,
            P::Long,
            vlie_salsa::WellKnownType::JavaLangLong,
        ),
        (
            InferTy::FloatLiteral,
            P::Float,
            vlie_salsa::WellKnownType::JavaLangFloat,
        ),
        (
            InferTy::DoubleLiteral,
            P::Double,
            vlie_salsa::WellKnownType::JavaLangDouble,
        ),
    ] {
        let wrapper =
            operands::box_for_java_reference_lub(db, ctx.view, &literal).expect("wrapper");
        assert!(wrapper.is_bare(db, known));
        assert_eq!(
            operands::box_for_java_reference_lub(
                db,
                ctx.view,
                &InferTy::Resolved(Type::new_primitive(db, primitive))
            ),
            Some(wrapper)
        );
        let infer = InferTy::Resolved(wrapper);
        assert_eq!(
            operands::box_for_java_reference_lub(db, ctx.view, &infer),
            Some(wrapper)
        );
        assert_eq!(
            operands::java_operand(db, &infer),
            Some(Operand::Boxed(primitive))
        );
    }
    let string = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "java.lang", "String").expect("String"),
        vec![],
    );
    assert_eq!(
        operands::java_operand(db, &InferTy::Resolved(string)),
        Some(Operand::String)
    );
    let array = Type::new(db, TypeKind::Array(int(db)), Nullability::NotNull);
    assert_eq!(
        operands::java_operand(db, &InferTy::Resolved(array)),
        Some(Operand::Reference)
    );
    assert_eq!(
        operands::box_for_java_reference_lub(db, ctx.view, &InferTy::Resolved(array)),
        Some(array)
    );
    assert_eq!(
        operands::java_operand(db, &InferTy::Resolved(Type::new_error(db))),
        None
    );
    assert!(operands::is_member_body(&ctx));
}

#[test]
fn branch_comparisons_reject_unrelated_java_classes_and_only_disjoint_kotlin_enums() {
    let (mut fixture, file) = TestDb::single_java(
        "class A{} class B{} class Child extends A{} interface I{} class Main { boolean f(A a, B b){return a==b;} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 4);
    let db = ctx.db;
    let expr = expression(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let type_of = |name| {
        InferTy::Resolved(applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).expect("type"),
            vec![],
        ))
    };
    for (a, b) in [("A", "Child"), ("A", "I"), ("A", "A")] {
        operands::check_incomparable(&mut ctx, expr, &type_of(a), &type_of(b));
    }
    operands::check_incomparable(&mut ctx, expr, &type_of("A"), &InferTy::IntLiteral);
    assert!(ctx.in_progress.diagnostics.is_empty());
    operands::check_incomparable(&mut ctx, expr, &type_of("A"), &type_of("B"));
    assert_eq!(ctx.in_progress.diagnostics[0].kind, D::IncomparableTypes);
    operands::check_incompatible_enum_comparison(&mut ctx, expr, &type_of("A"), &type_of("B"));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);

    let (mut fixture, file) = TestDb::single_kotlin(
        "enum class A { ONE }\nenum class B { TWO }\nclass C\nfun f(a:A,b:B)=a==b",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 3);
    let db = ctx.db;
    let expr = expression(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let of = |name, nullable| {
        InferTy::Resolved(
            applied(
                db,
                vlie_declaration_index::resolve_type_id(db, "", name).expect("type"),
                vec![],
            )
            .with_top_nullability(db, nullable),
        )
    };
    let a = of("A", Nullability::NotNull);
    let b = of("B", Nullability::NotNull);
    operands::check_incomparable(&mut ctx, expr, &a, &b);
    operands::check_incompatible_enum_comparison(&mut ctx, expr, &a, &a);
    operands::check_incompatible_enum_comparison(
        &mut ctx,
        expr,
        &a,
        &of("C", Nullability::NotNull),
    );
    operands::check_incompatible_enum_comparison(
        &mut ctx,
        expr,
        &of("A", Nullability::Nullable),
        &of("B", Nullability::Nullable),
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    operands::check_incompatible_enum_comparison(&mut ctx, expr, &a, &b);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::KIncompatibleEnumComparison
    );
    assert!(!operands::is_member_body(&ctx));
}
