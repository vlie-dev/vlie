// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java};
use vlie_hir_queries::BinaryOp;
use vlie_inference_receiver_lookup::operand_types::*;
use vlie_type_model::{InferTy, PrimitiveType};

#[test]
fn arithmetic_result_respects_character_operator_overloads() {
    use BinaryOp::*;
    use PrimitiveType::*;
    for (left, right, op, expected) in [
        (Byte, Short, Add, Some(Int)),
        (Int, Long, Mul, Some(Long)),
        (Float, Long, Div, Some(Float)),
        (Double, Float, Mod, Some(Double)),
        (Char, Char, Sub, Some(Int)),
        (Char, Char, Add, None),
        (Char, Int, Add, Some(Char)),
        (Char, Int, Sub, Some(Char)),
        (Char, Int, Mul, None),
        (Int, Char, Add, None),
        (Boolean, Int, Add, None),
        (Int, Boolean, Add, None),
    ] {
        assert_eq!(
            kotlin_arithmetic_result(left, right, op),
            expected,
            "{left:?} {op:?} {right:?}"
        );
    }
}

#[test]
fn numeric_literal_ranks_and_rhs_narrowing_have_exact_boundaries() {
    use BinaryOp::*;
    let (fixture, file) = java("class X { void f() {} }");
    let ctx = context(fixture.db(), file, 0, 0);
    for (ty, rank) in [
        (InferTy::IntLiteral, 0),
        (InferTy::LongLiteral, 1),
        (InferTy::FloatLiteral, 2),
        (InferTy::DoubleLiteral, 3),
    ] {
        assert_eq!(literal_rank(&ty), Some(rank), "{ty:?}");
    }
    assert_eq!(
        literal_rank(&InferTy::Resolved(ctx.value_type(PrimitiveType::Int))),
        None
    );
    for op in [And, Or, BitAnd, BitOr] {
        assert!(narrows_rhs(op), "{op:?}");
    }
    for op in [Add, Sub, Xor, Eq, Ne, Lt, Gt, Shl] {
        assert!(!narrows_rhs(op), "{op:?}");
    }
}

#[test]
fn java_unary_promotion_preserves_numeric_literals_for_constant_narrowing() {
    let (fixture, file) = java("class X { void f() {} }");
    let ctx = context(fixture.db(), file, 0, 0);
    use PrimitiveType::*;
    for (from, to) in [
        (Byte, Int),
        (Short, Int),
        (Char, Int),
        (Int, Int),
        (Long, Long),
        (Float, Float),
        (Double, Double),
        (Boolean, Boolean),
    ] {
        assert_eq!(
            java_unary_numeric_promotion(&ctx, InferTy::Resolved(ctx.value_type(from))),
            InferTy::Resolved(ctx.value_type(to)),
            "{from:?}"
        );
    }
    assert_eq!(
        java_unary_numeric_promotion(&ctx, InferTy::IntLiteral),
        InferTy::IntLiteral
    );
}

#[test]
fn primitive_wrappers_compare_class_and_join_nullability() {
    use crate::fixture::{applied, nominal};
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let boxed = applied(db, nominal(db, "java.lang", "Integer"), &[]);
    let other = applied(db, nominal(db, "java.lang", "Long"), &[]);
    let nullable = boxed.or_null(db);
    let boxed = InferTy::Resolved(boxed);
    let nullable = InferTy::Resolved(nullable);
    assert_eq!(
        same_wrapper_class(&ctx, &boxed, &nullable),
        Some(nullable.clone())
    );
    assert_eq!(same_wrapper_class(&ctx, &nullable, &boxed), Some(nullable));
    assert_eq!(
        same_wrapper_class(&ctx, &boxed, &boxed),
        Some(boxed.clone())
    );
    assert_eq!(
        same_wrapper_class(&ctx, &boxed, &InferTy::Resolved(other)),
        None
    );
    assert_eq!(same_wrapper_class(&ctx, &boxed, &InferTy::IntLiteral), None);
    assert_eq!(
        same_wrapper_class(
            &ctx,
            &boxed,
            &InferTy::Resolved(ctx.value_type(PrimitiveType::Int))
        ),
        None
    );
}

#[test]
fn diagnostic_cast_conversion_preserves_language_and_error_recovery() {
    use crate::fixture::kotlin;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { void f() { int i = 1; } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Literal(_)))
        .unwrap()
        .0;
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let int = ctx.value_type(PrimitiveType::Int);
    check_inconvertible_cast(&mut ctx, id, &InferTy::IntLiteral, boolean);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::InconvertibleCast
    );
    check_inconvertible_cast(&mut ctx, id, &InferTy::IntLiteral, int);
    let error = InferTy::Resolved(vlie_type_model::Type::new_error(ctx.db));
    check_inconvertible_cast(&mut ctx, id, &error, boolean);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let (fixture, file) = kotlin("fun f() = 1");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Literal(_)))
        .unwrap()
        .0;
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    check_inconvertible_cast(&mut ctx, id, &InferTy::IntLiteral, boolean);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn error_operand_propagates_only_explicit_error_types() {
    let (fixture, _) = java("class X {}");
    let db = fixture.db();
    let error = InferTy::Resolved(vlie_type_model::Type::new_error(db));
    let literal = InferTy::IntLiteral;
    assert_eq!(error_operand(db, &error, &literal), Some(error.clone()));
    assert_eq!(error_operand(db, &literal, &error), Some(error));
    assert_eq!(error_operand(db, &literal, &literal), None);
}

#[test]
fn nullable_receiver_display_excludes_bottom_errors_and_java_types() {
    use crate::fixture::{applied, kotlin, nominal};
    use vlie_type_model::Type;
    let (fixture, file) = kotlin("class Value\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let base = vlie_declaration_index::resolve_type_id(db, "", "Value").unwrap();
    let value = applied(db, base, &[]);
    assert_eq!(
        nullable_receiver_display(&ctx, &InferTy::Resolved(value)),
        None
    );
    assert_eq!(
        nullable_receiver_display(&ctx, &InferTy::Resolved(value.or_null(db))).as_deref(),
        Some("Value?")
    );
    assert_eq!(
        nullable_receiver_display(&ctx, &InferTy::Resolved(Type::null_type(db))),
        None
    );
    assert_eq!(
        nullable_receiver_display(&ctx, &InferTy::Resolved(Type::new_error(db))),
        None
    );
    assert_eq!(nullable_receiver_display(&ctx, &InferTy::IntLiteral), None);
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let ty = applied(db, nominal(db, "p", "Value"), &[]).or_null(db);
    assert_eq!(
        nullable_receiver_display(&ctx, &InferTy::Resolved(ty)),
        None
    );
}

#[test]
fn binary_operator_mapping_and_symbols_cover_each_hir_operator() {
    use BinaryOp::*;
    use vlie_type_model::constant::BinaryOperator as O;
    for (op, symbol, mapped) in [
        (Add, "+", Some(O::Add)),
        (Sub, "-", Some(O::Sub)),
        (Mul, "*", Some(O::Mul)),
        (Div, "/", Some(O::Div)),
        (Mod, "%", Some(O::Rem)),
        (And, "&&", Some(O::CondAnd)),
        (Or, "||", Some(O::CondOr)),
        (BitAnd, "&", Some(O::BitAnd)),
        (BitOr, "|", Some(O::BitOr)),
        (Xor, "^", Some(O::BitXor)),
        (Shl, "<<", Some(O::Shl)),
        (Shr, ">>", Some(O::Shr)),
        (UShr, ">>>", Some(O::UShr)),
        (Eq, "==", Some(O::Eq)),
        (Ne, "!=", Some(O::Ne)),
        (RefEq, "===", None),
        (RefNe, "!==", None),
        (Lt, "<", Some(O::Lt)),
        (Gt, ">", Some(O::Gt)),
        (Le, "<=", Some(O::Le)),
        (Ge, ">=", Some(O::Ge)),
        (In, "?", None),
        (NotIn, "?", None),
    ] {
        assert_eq!(binary_symbol(op), symbol, "{op:?}");
        assert_eq!(java_binary_operator(op), mapped, "{op:?}");
    }
}

#[test]
fn primitive_classification_and_names_cover_all_java_primitive_types() {
    use PrimitiveType::*;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    for (primitive, name) in [
        (Boolean, "boolean"),
        (Byte, "byte"),
        (Short, "short"),
        (Char, "char"),
        (Int, "int"),
        (Long, "long"),
        (Float, "float"),
        (Double, "double"),
    ] {
        assert_eq!(primitive_name(primitive), name, "{primitive:?}");
        assert_eq!(
            as_primitive(ctx.value_type(primitive), db),
            Some(primitive),
            "{primitive:?}"
        );
    }
    assert_eq!(as_primitive(vlie_type_model::Type::new_error(db), db), None);
    for lit in [
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ] {
        assert!(is_literal_ty(&lit), "{lit:?}");
    }
    assert!(!is_literal_ty(&InferTy::Resolved(ctx.value_type(Int))));
    assert!(!is_literal_ty(&InferTy::Var(
        vlie_type_model::InferenceVarId::new(0)
    )));
}

#[test]
fn nominal_operand_classification_is_sensitive_to_fully_qualified_name_and_declaration_kind() {
    use crate::fixture::{applied, nominal};
    let (fixture, file) = java(
        "class C { void f() {} } interface I {} enum E { A } @interface Ann {} record R(int a) {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    assert!(is_enum_class(&ctx, ty("E")));
    assert!(!is_enum_class(&ctx, ty("C")));
    assert!(!is_enum_class(&ctx, ctx.unit_type()));
    for name in ["C", "R", "E"] {
        assert!(is_unrelatable_class(&ctx, ty(name)), "{name}");
    }
    for name in ["I", "Ann"] {
        assert!(!is_unrelatable_class(&ctx, ty(name)), "{name}");
    }
    assert!(!is_unrelatable_class(&ctx, ctx.unit_type()));
    assert!(is_java_string(
        db,
        &InferTy::Resolved(applied(db, nominal(db, "java.lang", "String"), &[]))
    ));
    assert!(!is_java_string(
        db,
        &InferTy::Resolved(applied(db, nominal(db, "kotlin", "String"), &[]))
    ));
    assert!(!is_java_string(db, &InferTy::IntLiteral));
}

#[test]
fn primitive_pattern_cast_reports_only_inconvertible_nonempty_source_ranges() {
    use crate::fixture::{applied, nominal};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_type_model::Type;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let range = rowan::TextRange::new(1.into(), 5.into());
    let empty = rowan::TextRange::empty(1.into());
    check_primitive_inconvertible(&mut ctx, empty, &InferTy::IntLiteral, boolean);
    check_primitive_inconvertible(&mut ctx, range, &InferTy::IntLiteral, int);
    check_primitive_inconvertible(
        &mut ctx,
        range,
        &InferTy::Resolved(Type::new_error(db)),
        int,
    );
    let any = applied(db, nominal(db, "java.lang", "Object"), &[]);
    check_primitive_inconvertible(&mut ctx, range, &InferTy::Resolved(any), any);
    assert!(ctx.in_progress.diagnostics.is_empty());
    check_primitive_inconvertible(&mut ctx, range, &InferTy::IntLiteral, boolean);
    assert_eq!(ctx.in_progress.diagnostics[0].range, range);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::InconvertibleCast
    );
}

#[test]
fn rigid_type_walk_matches_owner_at_every_nested_type_shape() {
    use crate::fixture::{applied, array, flexible, nominal};
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
    let (fixture, _) = java("class X {}");
    let db = fixture.db();
    let owner = nominal(db, "p", "Owner");
    let other = nominal(db, "p", "Other");
    let rigid = rustc_hash::FxHashSet::from_iter([owner]);
    let t = placeholder(db, owner, 0);
    let u = placeholder(db, other, 0);
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(u),
            params: Box::new([t]),
            ret: u,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([u, t])),
        Nullability::NotNull,
    );
    for ty in [
        t,
        array(db, t),
        applied(db, other, &[TypeArg::Covariant(t)]),
        function,
        intersection,
        flexible(db, u, t),
    ] {
        assert!(mentions_rigid(db, ty, &rigid), "{ty:?}");
        assert!(
            !mentions_rigid(db, ty, &rustc_hash::FxHashSet::default()),
            "{ty:?}"
        );
    }
    assert!(!mentions_rigid(db, u, &rigid));
    assert!(!mentions_rigid(db, Type::new_unit(db), &rigid));
    let mut deep = u;
    for _ in 0..520 {
        deep = array(db, deep);
    }
    assert!(mentions_rigid(db, deep, &rigid));
}

#[test]
fn narrowing_constants_respect_signed_boundaries_and_nonconstant_values() {
    use vlie_hir_queries::Expr;
    let (fixture, file) =
        java("class X { void f(int n) { byte a = 127; byte b = 128; byte c = n; } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let literals = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(literals.len(), 2);
    assert!(narrowing_literal_fits(
        &ctx,
        literals[0],
        PrimitiveType::Byte
    ));
    assert!(!narrowing_literal_fits(
        &ctx,
        literals[1],
        PrimitiveType::Byte
    ));
    assert!(narrowing_literal_fits(
        &ctx,
        literals[1],
        PrimitiveType::Short
    ));
    let nonconstant =
        crate::fixture::exprs(&ctx, |e| matches!(e, Expr::LocalRef(_) | Expr::Path(_)))[0];
    assert!(narrowing_literal_fits(
        &ctx,
        nonconstant,
        PrimitiveType::Byte
    ));
}

#[test]
fn operator_ranges_name_the_operator_and_fall_back_for_synthetic_sites() {
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { int f(int a, int b) { return a + b; } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let binary = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::BinaryOp { .. }))[0];
    assert_eq!(operator_range(&ctx, binary).len(), rowan::TextSize::from(1));
    let synthetic = std::sync::Arc::make_mut(&mut ctx.bwsm)
        .body
        .exprs
        .alloc(Expr::Missing);
    assert_eq!(
        operator_range(&ctx, synthetic),
        ctx.expr_diagnostic_range(synthetic)
    );
}

#[test]
fn null_mismatch_diagnostic_requires_null_literal_known_nonnull_target() {
    use crate::fixture::{applied, kotlin};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_type_model::Type;
    let (fixture, file) = kotlin("class C\nfun f() { consume(null); consume(1) }");
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 0);
    let values = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "C").unwrap(),
        &[],
    );
    assert!(!report_null_for_non_null(&mut ctx, values[1], ty));
    assert!(!report_null_for_non_null(
        &mut ctx,
        values[0],
        ty.or_null(db)
    ));
    assert!(!report_null_for_non_null(
        &mut ctx,
        values[0],
        Type::new_error(db)
    ));
    assert!(report_null_for_non_null(&mut ctx, values[0], ty));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullForNonNullType
    );
}

#[test]
fn operator_diagnostics_suppress_unknown_types_and_print_every_literal_category() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_type_model::{InferenceVarId, Type};
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let range = rowan::TextRange::new(1.into(), 2.into());
    let unknown = InferTy::Resolved(Type::new_error(db));
    let variable = InferTy::Var(InferenceVarId::new(0));
    let int = InferTy::IntLiteral;
    report_operator_not_applicable(&mut ctx, range, "+", &[&int, &unknown]);
    report_operator_not_applicable(&mut ctx, range, "+", &[&int, &variable]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let bool_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
    for (literal, name) in [
        (InferTy::IntLiteral, "int"),
        (InferTy::LongLiteral, "long"),
        (InferTy::FloatLiteral, "float"),
        (InferTy::DoubleLiteral, "double"),
    ] {
        report_operator_not_applicable(&mut ctx, range, "+", &[&bool_ty, &literal]);
        let d = ctx.in_progress.diagnostics.last().unwrap();
        assert_eq!(d.kind, DiagnosticKind::OperatorNotApplicable);
        assert_eq!(d.args[0].as_str(), "+");
        assert_eq!(
            d.args[1].as_str(),
            format!("'boolean' and '{name}'"),
            "{literal:?}"
        );
    }
    report_unsafe_receiver(&mut ctx, range, "T?");
    assert_eq!(
        ctx.in_progress.diagnostics.last().unwrap().kind,
        DiagnosticKind::KUnsafeCall
    );
}

#[test]
fn void_values_and_no_type_local_initializers_use_precise_diagnostic_ranges() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::{Expr, Pat};
    let (fixture, file) = java("class C { void f() { var x = null; var y = call(); var z = 1; } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let pat = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find(|(_, p)| matches!(p, Pat::Bind { .. }))
        .unwrap()
        .0;
    let d = no_type_to_infer(&ctx, pat);
    assert_eq!(d.kind, DiagnosticKind::CannotInferLocalVariableType);
    assert_eq!(d.range, ctx.local_header_range(pat));
    let call = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    let unit = InferTy::Resolved(ctx.unit_type());
    assert!(reports_void_value(&mut ctx, call, &unit));
    assert!(!reports_void_value(&mut ctx, call, &InferTy::IntLiteral));
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::JVoidNotAllowedHere
    );
    assert!(var_initializer_is_non_denotable(&ctx, call, &unit));
    assert!(!var_initializer_is_non_denotable(
        &ctx,
        call,
        &InferTy::IntLiteral
    ));
    let literals = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(var_initializer_is_non_denotable(&ctx, literals[0], &unit));
    assert!(!var_initializer_is_non_denotable(
        &ctx,
        literals[1],
        &InferTy::IntLiteral
    ));
}

#[test]
fn condition_uses_boolean_expected_frame_and_comparison_restores_unstable_read() {
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_hir_queries::Expr;
    use vlie_inference_context::{
        context::{Expected, UnstableSmartcast},
        expression_walk::{PostStep, Step},
    };
    let (fixture, file) = java("class X { void f(boolean b) { if (b) {} } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let conditional = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::If { .. }))[0];
    let Expr::If { condition, .. } = ctx.bwsm.body.exprs[conditional] else {
        panic!("conditional")
    };
    let mut stack = vec![];
    schedule_if(&ctx, &mut stack, conditional, condition);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    assert!(
        matches!(stack.pop(),Some(Step::PushExpected(Expected::Type(InferTy::Resolved(ty)))) if ty==bool_ty)
    );
    assert!(matches!(stack.pop(),Some(Step::Eval(id)) if id==condition));
    assert!(matches!(stack.pop(), Some(Step::PopExpected)));
    assert!(matches!(stack.pop(),Some(Step::Post(PostStep::Expr(id))) if id==conditional));
    let declared = ctx.value_type(PrimitiveType::Int);
    ctx.in_progress.unstable_smartcasts.insert(
        condition,
        UnstableSmartcast {
            declared,
            report: Diagnostic::new(
                DiagnosticKind::KUnsafeCall,
                ctx.expr_diagnostic_range(condition),
            ),
        },
    );
    ctx.in_progress
        .expr_tys
        .insert(condition, InferTy::Resolved(bool_ty));
    settle_unstable_comparison_operand(&mut ctx, condition);
    assert_eq!(ctx.expr_ty(condition), InferTy::Resolved(declared));
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&condition));
    settle_unstable_comparison_operand(&mut ctx, condition);
    assert_eq!(ctx.expr_ty(condition), InferTy::Resolved(declared));
}

#[test]
fn strip_nullable_removes_only_resolved_nullability_and_configuration_matches_context() {
    use crate::fixture::{applied, kotlin};
    use vlie_diagnostics::DiagnosticKind;
    let (fixture, file) = kotlin("class C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "C").unwrap(),
        &[],
    );
    assert_eq!(
        strip_nullable_infer(&ctx, InferTy::Resolved(ty.or_null(db))),
        InferTy::Resolved(ty)
    );
    assert_eq!(
        strip_nullable_infer(&ctx, InferTy::IntLiteral),
        InferTy::IntLiteral
    );
    assert_eq!(
        platform_coercion_checked(&ctx),
        ctx.check_enabled(DiagnosticKind::KPlatformTypeCoercion)
    );
}

#[test]
fn record_pattern_inference_detects_conflicting_repeated_type_parameter() {
    use crate::fixture::applied;
    use vlie_type_model::{Type, TypeArg};
    let (fixture, file) = java(
        "interface Pair<A,B> {} class A {} class B {} record Same<T>(T x) implements Pair<T,T> {} class Use { void f() {} }",
    );
    let db = fixture.db();
    let ctx = context(db, file, 4, 0);
    let owner = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let record = applied(db, owner("Same"), &[]);
    let a = applied(db, owner("A"), &[]);
    let b = applied(db, owner("B"), &[]);
    let pair = |first, second| {
        InferTy::Resolved(applied(
            db,
            owner("Pair"),
            &[TypeArg::Invariant(first), TypeArg::Invariant(second)],
        ))
    };
    assert_eq!(record_pattern_infers(&ctx, record, &pair(a, a)), Some(true));
    assert_eq!(
        record_pattern_infers(&ctx, record, &pair(a, b)),
        Some(false)
    );
    assert_eq!(
        record_pattern_infers(&ctx, record, &InferTy::Resolved(record)),
        None
    );
    assert_eq!(
        record_pattern_infers(&ctx, record, &InferTy::IntLiteral),
        None
    );
    assert_eq!(
        record_pattern_infers(&ctx, Type::new_error(db), &pair(a, b)),
        None
    );
}

#[test]
fn initializer_self_read_excludes_other_bindings_and_nested_lambda_bodies() {
    use vlie_hir_queries::{Expr, Pat, Stmt};
    let (fixture, file) =
        java("class C { void f(int n) { var x = x; var y = n; var z = () -> z; } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let mut locals = Vec::new();
    for (_, stmt) in ctx.bwsm.body.stmts.iter() {
        if let Stmt::Let {
            pat,
            initializer: Some(init),
            ..
        } = stmt
            && matches!(ctx.bwsm.body.pats[*pat], Pat::Bind { .. })
        {
            locals.push((*pat, *init));
        }
    }
    assert_eq!(locals.len(), 3);
    assert!(var_initializer_reads_itself(&ctx, locals[0].0, locals[0].1));
    assert!(!var_initializer_reads_itself(
        &ctx,
        locals[1].0,
        locals[1].1
    ));
    assert!(matches!(
        ctx.bwsm.body.exprs[locals[2].1],
        Expr::Lambda { .. }
    ));
    assert!(!var_initializer_reads_itself(
        &ctx,
        locals[2].0,
        locals[2].1
    ));
}
