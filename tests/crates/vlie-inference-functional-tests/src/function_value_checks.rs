// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context, function};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_functional::function_value_checks::*;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type};

#[test]
fn known_function_and_scalar_types_have_no_unknown_invoke() {
    let (mut fixture, file) = TestDb::single_kotlin("fun use() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let unit = Type::new_unit(ctx.db);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    for ty in [
        unit,
        int,
        function(ctx.db, None, &[int], unit, Nullability::Nullable),
    ] {
        assert!(!may_have_unknown_invoke(&ctx, ty));
    }
    assert!(may_have_unknown_invoke(&ctx, Type::new_error(ctx.db)));
}

#[test]
fn only_nullable_function_invocations_report_unsafe_call() {
    let (mut fixture, file) = TestDb::single_kotlin("fun use() { f() }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let expr_id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let call = ReceiverCall {
        expr_id,
        method_name: "f",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };
    let unit = Type::new_unit(ctx.db);
    for ty in [
        unit,
        Type::new_error(ctx.db),
        function(ctx.db, None, &[], unit, Nullability::NotNull),
        function(ctx.db, None, &[], unit, Nullability::Unknown),
    ] {
        report_nullable_function(&mut ctx, &call, ty);
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
    let nullable = function(ctx.db, None, &[], unit, Nullability::Nullable);
    report_nullable_function(&mut ctx, &call, nullable);
    let [diagnostic] = ctx.in_progress.diagnostics.as_slice() else {
        panic!("expected one diagnostic");
    };
    assert_eq!(diagnostic.kind, DiagnosticKind::KUnsafeImplicitInvokeCall);
}

#[test]
fn recorded_call_names_the_property_declaration() {
    let (mut fixture, file) = TestDb::single_kotlin("class Owner\nfun use() { f() }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let owner = class(ctx.db, "Owner");
    let expr_id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let call = ReceiverCall {
        expr_id,
        method_name: "f",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };
    record_property(&mut ctx, &call, &ResolvedName::Error);
    assert!(ctx.in_progress.call_resolutions.get(expr_id).is_none());
    record_property(
        &mut ctx,
        &call,
        &ResolvedName::Member {
            owner,
            member_index: 2,
        },
    );
    assert_eq!(
        ctx.in_progress.call_resolutions.get(expr_id),
        Some(&Some((owner, 2)))
    );
    record_property(
        &mut ctx,
        &call,
        &ResolvedName::Extension {
            receiver: owner,
            member_index: 5,
        },
    );
    assert_eq!(
        ctx.in_progress.call_resolutions.get(expr_id),
        Some(&Some((owner, 5)))
    );
}

#[test]
fn known_source_hierarchy_closes_invoke_lookup_but_missing_ancestor_does_not() {
    use crate::fixtures::applied;
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class Parent\nclass Complete : Parent()\nclass Incomplete : Missing()\nfun f() {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let complete = applied(ctx.db, class(ctx.db, "Complete"), vec![]);
    let incomplete = applied(ctx.db, class(ctx.db, "Incomplete"), vec![]);
    assert!(!may_have_unknown_invoke(&ctx, complete));
    assert!(may_have_unknown_invoke(&ctx, incomplete));
}

#[test]
fn wrapped_nullable_function_reports_once_at_the_call() {
    use vlie_type_model::TypeKind;
    let (mut fixture, file) = TestDb::single_kotlin("fun use() { f() }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let expr_id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .expect("call");
    let call = ReceiverCall {
        expr_id,
        method_name: "f",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Declared,
    };
    let unit = Type::new_unit(ctx.db);
    let lower = function(ctx.db, None, &[], unit, Nullability::NotNull);
    let upper = function(ctx.db, None, &[], unit, Nullability::Nullable);
    let wrapped = Type::new(
        ctx.db,
        TypeKind::Flexible { lower, upper },
        Nullability::Nullable,
    );
    assert!(!may_have_unknown_invoke(&ctx, wrapped));
    let expected_range = ctx.expr_diagnostic_range(expr_id);
    report_nullable_function(&mut ctx, &call, wrapped);
    let [reported] = ctx.in_progress.diagnostics.as_slice() else {
        panic!("one diagnostic");
    };
    assert_eq!(reported.kind, DiagnosticKind::KUnsafeImplicitInvokeCall);
    assert_eq!(reported.range, expected_range);
    assert_eq!(reported.args.len(), 1);
    assert!(reported.args[0].contains("Unit"));
}
