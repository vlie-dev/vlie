// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId, file_functions, function_body};
use vlie_inference_bodies::{
    call_entry, entry, expr,
    worklist_walk::{PostStep, Step, run_worklist},
};
use vlie_inference_context::InferenceContext;
use vlie_name_resolution::file_import_map;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType, Type};

fn context(db: &dyn Db, file: SourceFile) -> InferenceContext<'_> {
    let function = file_functions(db, file)[0];
    InferenceContext::new(
        db,
        function,
        function_body(db, function),
        file_import_map(db, file),
    )
}

fn find_expr<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| predicate(expr).then_some(id))
        .unwrap()
}

#[test]
fn eval_one_schedules_children_before_binary_completion() {
    let (mut fixture, file) = TestDb::single_java("class A { int m() { return 1 + 2; } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file);
    let root = find_expr(&ctx, |expr| matches!(expr, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[root] else {
        panic!("expected binary")
    };
    let mut steps = Vec::new();
    expr::eval_one(&mut ctx, root, &mut steps);
    let evals: Vec<_> = steps
        .iter()
        .rev()
        .filter_map(|step| match step {
            Step::Eval(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(evals, [lhs, rhs]);
    assert!(matches!(steps.first(), Some(Step::Post(PostStep::Expr(id))) if *id == root));
}

#[test]
fn membership_evaluates_right_receiver_before_left_callback() {
    for operator in ["in", "!in"] {
        let source = format!("fun test(matcher: Any) = ({{ x -> x }}) {operator} matcher");
        let (mut fixture, file) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), file);
        let root = find_expr(&ctx, |expr| matches!(expr, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[root] else {
            panic!("expected membership expression");
        };
        let mut steps = Vec::new();
        expr::eval_one(&mut ctx, root, &mut steps);
        let receiver = steps
            .iter()
            .position(|step| matches!(step, Step::Eval(id) if *id == rhs))
            .unwrap();
        let callback = steps
            .iter()
            .position(
                |step| matches!(step, Step::Post(PostStep::OperatorCallback(id)) if *id == root),
            )
            .unwrap();
        assert!(
            receiver > callback,
            "{operator} must evaluate its receiver before the callback"
        );
        assert!(
            !steps
                .iter()
                .any(|step| matches!(step, Step::Eval(id) if *id == lhs))
        );
        assert!(matches!(steps.first(), Some(Step::Post(PostStep::Expr(id))) if *id == root));
    }
}

#[test]
fn membership_infers_callback_and_comparison_expression_types() {
    for operator in ["in", "!in"] {
        let source = format!(
            "class Matcher {{ operator fun contains(predicate: (Int) -> Boolean): Boolean = predicate(1) }}
             fun test(matcher: Matcher): Boolean = ({{ value -> value > 0 }}) {operator} matcher"
        );
        let (mut fixture, file) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let function = vlie_hir_queries::FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(1),
            0,
        );
        let ctx = InferenceContext::new(
            db,
            function,
            function_body(db, function),
            file_import_map(db, file),
        );
        let result = vlie_inference_bodies::inference(db, function);
        let root = find_expr(&ctx, |expr| {
            matches!(
                expr,
                Expr::BinaryOp {
                    op: vlie_hir_queries::BinaryOp::In | vlie_hir_queries::BinaryOp::NotIn,
                    ..
                }
            )
        });
        let lambda = find_expr(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
        let comparison = find_expr(&ctx, |expr| {
            matches!(
                expr,
                Expr::BinaryOp {
                    op: vlie_hir_queries::BinaryOp::Gt,
                    ..
                }
            )
        });
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[comparison] else {
            panic!("expected comparison")
        };
        let printer = vlie_inference_bodies::TypePrinter::new(db).with_kotlin_style(true);
        let actual = |id| printer.display_type(result.expr_types.get(id).unwrap());
        assert_eq!(actual(lhs), "Int");
        assert_eq!(actual(rhs), "Int");
        assert_eq!(actual(comparison), "Boolean");
        assert_eq!(actual(root), "Boolean");
        let callback = result.expr_types.get(lambda).unwrap();
        let vlie_type_model::TypeKind::Function { params, ret, .. } = callback.kind(db) else {
            panic!("expected callback function type")
        };
        assert_eq!(params.len(), 1);
        assert_eq!(printer.display_type(params[0]), "Int");
        assert_eq!(printer.display_type(*ret), "Boolean");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    }
}

#[test]
fn post_expr_uses_inferred_operands_for_java_numeric_promotion() {
    let (mut fixture, file) = TestDb::single_java("class A { long m() { return 1 + 2L; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file);
    let root = find_expr(&ctx, |expr| matches!(expr, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[root] else {
        panic!("expected binary")
    };
    ctx.in_progress.record_expr(
        lhs,
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int)),
    );
    ctx.in_progress.record_expr(
        rhs,
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long)),
    );
    let mut steps = Vec::new();
    expr::post_expr(&mut ctx, root, &mut steps);
    assert!(steps.is_empty());
    assert_eq!(
        ctx.expr_ty(root),
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long))
    );
}

#[test]
fn worklist_types_both_nested_arithmetic_operands_and_root() {
    let (mut fixture, file) =
        TestDb::single_java("class A { long m() { return ((int) 1 + 2) * 3L; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file);
    let root = find_expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: vlie_hir_queries::BinaryOp::Mul,
                ..
            }
        )
    });
    let inner = find_expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: vlie_hir_queries::BinaryOp::Add,
                ..
            }
        )
    });
    run_worklist(&mut ctx, root);
    assert_eq!(
        ctx.expr_ty(inner),
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int))
    );
    assert_eq!(
        ctx.expr_ty(root),
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long))
    );
}

#[test]
fn post_call_args_records_selected_method_and_ignores_non_call() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { long pick(int x) { return x; } long m() { return pick(1); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[1];
    let mut ctx =
        InferenceContext::new(db, func, function_body(db, func), file_import_map(db, file));
    let call = find_expr(
        &ctx,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "pick"),
    );
    let Expr::Call { ref args, .. } = ctx.bwsm.body.exprs[call] else {
        panic!("expected call")
    };
    let arg = args[0];
    let arg_ty = expr::infer_expr(&mut ctx, arg);
    call_entry::post_call_args(&mut ctx, arg);
    assert_eq!(ctx.expr_ty(arg), arg_ty);
    assert!(ctx.in_progress.call_resolutions.get(arg).is_none());
    call_entry::post_call_args(&mut ctx, call);
    assert_eq!(
        ctx.expr_ty(call),
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long))
    );
    let (_, member_index) = ctx.in_progress.call_resolutions.get(call).unwrap().unwrap();
    assert_eq!(member_index, 0);
}

#[test]
fn java_field_target_applies_only_to_initializer_bodies() {
    let (mut fixture, file) =
        TestDb::single_java("class A { long field = 1; long m() { return 1; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let fields = vlie_hir_queries::file_field_initializers(db, file);
    let initializer = InferenceContext::new(
        db,
        fields[0],
        function_body(db, fields[0]),
        file_import_map(db, file),
    );
    assert_eq!(
        entry::java_field_type(&initializer),
        Some(Type::new_primitive(db, PrimitiveType::Long))
    );
    let method = context(db, file);
    assert_eq!(entry::java_field_type(&method), None);
}

#[test]
fn array_iteration_uses_array_element_without_a_member_call() {
    use vlie_hir_queries::ForEachOp;
    use vlie_type_model::{Nullability, TypeKind};

    let (mut fixture, file) =
        TestDb::single_java("class A { void m(int[] xs) { for (int x : xs) {} } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file);
    let operation = find_expr(&ctx, |expr| matches!(expr, Expr::ForEach { .. }));
    let Expr::ForEach { source, .. } = ctx.bwsm.body.exprs[operation] else {
        panic!("expected foreach")
    };
    let element = Type::new_primitive(db, PrimitiveType::Int);
    let array = Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    ctx.in_progress
        .record_expr(source, InferTy::Resolved(array));
    for (op, expected) in [
        (ForEachOp::Start, array),
        (
            ForEachOp::HasNext,
            Type::new_primitive(db, PrimitiveType::Boolean),
        ),
        (ForEachOp::Next, element),
    ] {
        assert_eq!(
            call_entry::infer_for_each(&mut ctx, operation, source, op),
            InferTy::Resolved(expected)
        );
    }
    assert!(ctx.in_progress.call_resolutions.get(operation).is_none());
}

#[test]
fn numeric_conditional_is_not_retyped_as_a_poly_reference_argument() {
    let (mut fixture, file) = TestDb::single_java("class A { int m() { return true ? 1 : 2; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, file);
    let conditional = find_expr(&ctx, |expr| matches!(expr, Expr::If { .. }));
    run_worklist(&mut ctx, conditional);
    let target = Type::new_primitive(db, PrimitiveType::Long);
    assert_eq!(
        call_entry::retype_poly_argument_in_place(&mut ctx, conditional, target),
        None
    );
}
