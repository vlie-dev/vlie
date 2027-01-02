// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn callable_value_accepts_function_but_not_nullable_function() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { missing() }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let fun = function(&ctx, None, &[], ctx.unit_type(), false);
    assert!(callable_values::can_call(&ctx, at, fun));
    let nullable = fun.with_top_nullability(ctx.db, Nullability::Nullable);
    assert!(!callable_values::can_call(&ctx, at, nullable));
    assert!(!callable_values::can_call(
        &ctx,
        at,
        ctx.value_type(PrimitiveType::Boolean)
    ));
}

#[test]
fn invoke_candidates_depend_on_arity() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass Callable { operator fun invoke(a:A): A = a }\nfun use(a:A) { a; missing(a) }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let callable = nominal(&ctx, "Callable");
    let a = nominal(&ctx, "A");
    assert!(callable_values::can_call(&ctx, call, callable));
    let found = bare_call_priority::invoke_candidates(&ctx, call, callable, args);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].params, vec![a]);
    assert_eq!(found[0].result.probe(), a);
    assert!(bare_call_priority::invoke_candidates(&ctx, call, callable, &[]).is_empty());
    assert!(bare_call_priority::invoke_candidates(&ctx, call, a, args).is_empty());
}

#[test]
fn function_value_predicate_gets_explicit_types_then_recorded_fallback() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { call(1, 2); true }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let two = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2)),
    );
    ctx.in_progress.record_expr(two, InferTy::IntLiteral);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let fits = function_value_applicability::holds_so_far(&ctx, at, &[Some(bool_ty)], |call| {
        assert_eq!(call.expr_id, at);
        assert_eq!(call.method_name, "call");
        assert_eq!(call.args.len(), 2);
        assert_eq!(call.arg_tys[0], InferTy::Resolved(bool_ty));
        let InferTy::Resolved(second) = call.arg_tys[1] else {
            panic!("expected literal type")
        };
        assert_eq!(
            second.kind(ctx.db),
            &TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(2),
                unsigned: false
            })
        );
        true
    });
    assert!(fits);
    assert!(!function_value_applicability::holds_so_far(
        &ctx,
        at,
        &[],
        |_| false
    ));
    assert!(!function_value_applicability::holds_so_far(
        &ctx,
        two,
        &[],
        |_| panic!("not a call")
    ));
}

#[test]
fn coverage_nominal_value_recovery_keeps_unsolved_values_but_not_functions() {
    use vlie_hir_queries::Pat;
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) =
        TestDb::single_kotlin("fun declared() {}\nfun use(value:Absent) { value() }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[ctx.bwsm.body.params[0]] else {
        panic!("parameter binding")
    };
    let value = ResolvedName::Local(binding);
    let missing = Type::new_error(ctx.db);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(missing));
    assert!(bare_call_priority::nominal_value_can_invoke::<InferenceWalk>(&ctx, at, &value));
    let callable = function(&ctx, None, &[], ctx.unit_type(), false);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(callable));
    assert!(!bare_call_priority::nominal_value_can_invoke::<InferenceWalk>(&ctx, at, &value));
    let resolved = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 0,
    };
    assert!(!bare_call_priority::nominal_value_can_invoke::<InferenceWalk>(&ctx, at, &resolved));
}

#[test]
fn coverage_nullable_callable_value_uses_nullable_extension_invoke() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B { operator fun invoke() {} }\noperator fun A?.invoke() {}\nfun use() { missing() }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    for receiver in [a, a.or_null(ctx.db)] {
        assert!(callable_values::can_call(&ctx, at, receiver));
        assert!(extension_conventions::extension_takes(
            &ctx, at, receiver, "invoke"
        ));
    }
    assert!(callable_values::can_call(&ctx, at, b));
    assert!(!callable_values::can_call(&ctx, at, b.or_null(ctx.db)));
    assert!(!extension_conventions::extension_takes(
        &ctx, at, b, "invoke"
    ));
}

#[test]
fn coverage_lexical_extension_value_rejects_nullable_and_wrong_receivers() {
    use vlie_hir_queries::Pat;

    let (mut db, file) =
        TestDb::single_kotlin("class A\nclass B\nfun use(a:A, block:A.(B)->A, b:B) { a.block(b) }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let args = args.clone();
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[ctx.bwsm.body.params[1]] else {
        panic!("parameter binding")
    };
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let ty = function(&ctx, Some(a), &[b], a, false);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));
    let reached = Reached::declared(ResolvedName::Local(binding));
    let candidate = callback_candidate_filtering::extension_by_shape(&ctx, at, a, &args, &reached)
        .expect("compatible receiver");
    assert_eq!(candidate.params, vec![b]);
    assert_eq!(candidate.result.probe(), a);
    assert_eq!(candidate.called_on, Some(a));
    assert!(
        callback_candidate_filtering::extension_by_shape(&ctx, at, b, &args, &reached).is_none()
    );
    ctx.binding_types
        .insert(binding, InferTy::Resolved(ty.or_null(ctx.db)));
    assert!(
        callback_candidate_filtering::extension_by_shape(&ctx, at, a, &args, &reached).is_none()
    );
}

#[test]
fn coverage_implicit_extension_property_and_receiver_function_property_are_distinct_values() {
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
val A.extension: (B)->A get() = { this }
class Scope {
    val member: A.(B)->A = { this }
}
fun use(a:A,b:B) { scope { a.extension(b); a.member(b); a.missing(b) } }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let scope = nominal(&ctx, "Scope");
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let member = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "member"),
    );
    let member_scope = ctx.bwsm.scopes.expr_scopes[&member];
    let lambda_scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(member_scope)
        .next()
        .expect("lambda body scope");
    ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        vlie_inference_context::context::LambdaReceiver { lambda, ty: scope },
    );
    for name in ["extension", "member", "missing"] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let result = qualified_call_candidates::implicit_value_by_shape::<InferenceWalk>(
            &ctx,
            at,
            a,
            name,
            &[Some(b)],
        );
        match name {
            "extension" => {
                let selected = result.expect("extension property");
                assert!(!selected.takes_receiver);
                assert_eq!(
                    selected.ty,
                    InferTy::Resolved(function(&ctx, None, &[b], a, false))
                );
            }
            "member" => {
                let selected = result.expect("implicit receiver's property");
                assert!(selected.takes_receiver);
                assert_eq!(
                    selected.ty,
                    InferTy::Resolved(function(&ctx, Some(a), &[b], a, false))
                );
            }
            _ => assert!(result.is_none()),
        }
        assert!(
            qualified_call_candidates::implicit_value_by_shape::<InferenceWalk>(
                &ctx,
                at,
                a,
                name,
                &[Some(a)]
            )
            .is_none()
        );
    }
    let not_call = expression(&ctx, |e| matches!(e, Expr::Path(_)));
    assert!(
        qualified_call_candidates::implicit_value_by_shape::<InferenceWalk>(
            &ctx,
            not_call,
            a,
            "extension",
            &[]
        )
        .is_none()
    );
}
