// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_receiver_lookup::callback_signatures::*;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Type, TypeKind};

#[test]
fn a_bytecode_member_with_no_return_type_has_an_unknown_result() {
    let (db, _) = TestDb::single_java("class A {}");
    let ty = bytecode_member_result(db.db(), None, |_| Type::new_unit(db.db()));
    assert!(matches!(ty.kind(db.db()), TypeKind::Error), "{ty:?}");
}

#[test]
fn a_bytecode_member_with_a_return_type_has_it_resolved() {
    let (db, _) = TestDb::single_java("class A {}");
    let ret = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("Object"));
    let ty = bytecode_member_result(db.db(), Some(ret), |_| Type::new_unit(db.db()));
    assert_eq!(ty, Type::new_unit(db.db()));
}

#[test]
fn deeply_nested_if_else_chain_in_collect_normal_exit_exprs_does_not_overflow() {
    let mut body = vlie_hir_queries::Body::default();
    let depth = 10_000usize;
    let final_else = body.exprs.alloc(vlie_hir_queries::Expr::Missing);
    let mut expected_ifs = Vec::with_capacity(depth);
    let mut expected_thens = Vec::with_capacity(depth);
    let mut cur = final_else;
    for _ in 0..depth {
        let cond = body.exprs.alloc(vlie_hir_queries::Expr::Missing);
        let then_branch = body.exprs.alloc(vlie_hir_queries::Expr::Missing);
        let if_expr = body.exprs.alloc(vlie_hir_queries::Expr::If {
            condition: cond,
            then_branch,
            else_branch: Some(cur),
        });
        expected_ifs.push(if_expr);
        expected_thens.push(then_branch);
        cur = if_expr;
    }
    let mut out = Vec::new();
    collect_normal_exit_exprs(&body, cur, &mut out);
    assert_eq!(out.len(), depth * 2 + 1);
    for (idx, (&if_expr, &then_branch)) in expected_ifs
        .iter()
        .rev()
        .zip(expected_thens.iter().rev())
        .enumerate()
    {
        assert_eq!(out[idx * 2], if_expr);
        assert_eq!(out[idx * 2 + 1], then_branch);
    }
    assert_eq!(out[depth * 2], final_else);
}

#[test]
fn vararg_arity_and_expected_slots_follow_declaration_and_invocation() {
    use crate::fixture::array;
    use vlie_type_model::PrimitiveType;
    let fixture = TestDb::new();
    let db = fixture.db();
    let fixed = Type::new_primitive(db, PrimitiveType::Int);
    let elem = Type::new_primitive(db, PrimitiveType::Long);
    let variadic = array(db, elem);
    assert!(arity_admits(2, false, 2));
    assert!(!arity_admits(2, false, 3));
    assert!(!arity_admits(2, true, 0));
    assert!(arity_admits(2, true, 1));
    assert!(arity_admits(2, true, 5));
    let declared = vec![fixed, variadic];
    assert_eq!(
        expand_vararg_params(db, declared.clone(), false, 3, None),
        vec![Some(fixed), Some(variadic)]
    );
    assert_eq!(
        expand_vararg_params(db, declared.clone(), true, 2, None),
        vec![Some(fixed), None]
    );
    assert_eq!(
        expand_vararg_params(db, declared.clone(), true, 2, Some(true)),
        vec![Some(fixed), Some(elem)]
    );
    assert_eq!(
        expand_vararg_params(db, declared.clone(), true, 2, Some(false)),
        vec![Some(fixed), Some(variadic)]
    );
    assert_eq!(
        expand_vararg_params(db, declared, true, 4, None),
        vec![Some(fixed), Some(elem), Some(elem), Some(elem)]
    );
}

#[test]
fn dependency_walk_is_cycle_safe_and_deduplicates_shared_leaves() {
    use vlie_type_model::InferVarId;
    let a = InferVarId::new(0);
    let b = InferVarId::new(1);
    let c = InferVarId::new(2);
    let d = InferVarId::new(3);
    let adjacency = rustc_hash::FxHashMap::from_iter([
        (a, vec![b, c]),
        (b, vec![d]),
        (c, vec![d]),
        (d, vec![a]),
    ]);
    let reached = shallow_input_dependencies(&adjacency, a);
    assert_eq!(reached.len(), 4);
    assert!(reached.contains(&a));
    assert!(reached.contains(&b));
    assert!(reached.contains(&c));
    assert!(reached.contains(&d));
    let isolated = InferVarId::new(4);
    assert_eq!(
        shallow_input_dependencies(&adjacency, isolated),
        vec![isolated]
    );
}

#[test]
fn agreed_callback_result_ignores_nested_nullability_but_not_nominal_type() {
    use crate::fixture::{applied, context, java, nominal};
    use vlie_type_model::{InferTy, TypeArg};
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let value = applied(db, nominal(db, "p", "Value"), &[]);
    let container = nominal(db, "p", "Container");
    let first = applied(db, container, &[TypeArg::Invariant(value)]);
    let second = applied(db, container, &[TypeArg::Invariant(value.or_null(db))]);
    assert_eq!(
        agreed_return_type(&ctx, &[first, second]),
        Some(InferTy::Resolved(first))
    );
    assert_eq!(agreed_return_type(&ctx, &[first, value]), None);
    assert_eq!(agreed_return_type(&ctx, &[]), None);
}

#[test]
fn shallow_adjacency_orients_lower_upper_and_equal_bounds() {
    use vlie_inference_constraints::{Bound, BoundSource};
    use vlie_type_model::{InferVarFlavour, InferVarId, Nullability};
    let fixture = TestDb::new();
    let db = fixture.db();
    let a = InferVarId::new(0);
    let b = InferVarId::new(1);
    let c = InferVarId::new(2);
    let d = InferVarId::new(3);
    let ignored = InferVarId::new(4);
    let variable =
        |id, flavour| Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull);
    let builder = |id| variable(id, InferVarFlavour::BuilderReceiver);
    let source = BoundSource::Receiver;
    let bounds = [
        (a, Bound::lower(builder(b), source)),
        (c, Bound::upper(builder(b), source)),
        (c, Bound::equal(builder(d), source)),
        (
            a,
            Bound::lower(variable(ignored, InferVarFlavour::Invocation), source),
        ),
        (a, Bound::equal(Type::new_unit(db), source)),
    ];
    let graph = build_shallow_input_adjacency(db, &bounds);
    assert_eq!(graph.get(&a), Some(&vec![b]));
    assert_eq!(graph.get(&b), Some(&vec![c]));
    assert_eq!(graph.get(&c), Some(&vec![d]));
    assert_eq!(graph.get(&d), Some(&vec![c]));
    assert!(!graph.contains_key(&ignored));
    assert_eq!(shallow_input_dependencies(&graph, a), vec![a, b, c, d]);
}

#[test]
fn contextual_callback_shape_uses_input_types_but_not_its_result() {
    use crate::fixture::{context, kotlin};
    use std::sync::Arc;
    use vlie_inference_context::context::{CallbackInputs, Expected};
    use vlie_type_model::{InferTy, Nullability, PrimitiveType};
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let receiver = ctx.value_type(PrimitiveType::Int);
    let param = ctx.value_type(PrimitiveType::Long);
    let ret = Type::new_error(db);
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(receiver),
            params: Box::new([param]),
            ret,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let expected = Expected::Type(InferTy::Resolved(function));
    assert_eq!(
        callback_input_shape(&ctx, &expected),
        Some((Some(receiver), vec![param], true))
    );
    assert_eq!(
        extract_function_type(&InferTy::Resolved(function), &ctx),
        Some((Some(receiver), vec![param], ret, true))
    );
    let expected = Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: Some(receiver),
        params: Box::new([param]),
        suspend: true,
    }));
    assert_eq!(
        callback_input_shape(&ctx, &expected),
        Some((Some(receiver), vec![param], true))
    );
    let malformed = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([ret]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        callback_input_shape(&ctx, &Expected::Type(InferTy::Resolved(malformed))),
        None
    );
    assert_eq!(callback_input_shape(&ctx, &Expected::Nothing), None);
    assert_eq!(callback_input_shape(&ctx, &Expected::Unknown), None);
    assert_eq!(extract_function_type(&InferTy::IntLiteral, &ctx), None);
}

#[test]
fn reference_invocation_chooses_fixed_arity_array_or_expands_variable_tail() {
    use crate::fixture::{array, context, java};
    use vlie_type_model::PrimitiveType;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let first = ctx.value_type(PrimitiveType::Int);
    let elem = ctx.value_type(PrimitiveType::Long);
    let tail = array(db, elem);
    let declared = vec![first, tail];
    assert_eq!(
        invoked_params(&ctx, declared.clone(), true, &[first, tail]),
        Some(declared.clone())
    );
    assert_eq!(
        invoked_params(&ctx, declared.clone(), true, &[first, elem]),
        Some(vec![first, elem])
    );
    assert_eq!(
        invoked_params(&ctx, declared.clone(), true, &[first]),
        Some(vec![first])
    );
    assert_eq!(invoked_params(&ctx, declared.clone(), true, &[]), None);
    assert_eq!(
        invoked_params(&ctx, declared.clone(), true, &[first, elem, elem]),
        Some(vec![first, elem, elem])
    );
    assert_eq!(
        invoked_params(&ctx, declared.clone(), false, &[first]),
        None
    );
    assert_eq!(
        invoked_params(&ctx, declared.clone(), false, &[first, tail]),
        Some(declared)
    );
}

#[test]
fn unknown_vararg_slot_uses_source_form_and_known_type_overrides_it() {
    use crate::fixture::{array, context, java};
    use vlie_hir_queries::Expr;
    use vlie_type_model::PrimitiveType;
    let (fixture, file) = java("class X { void f(int n) { g(null); g(1); g(n); } }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let mut args: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call { args, .. } if args.len() == 1 => Some((id, args[0])),
            _ => None,
        })
        .collect();
    args.sort_by_key(|(id, _)| ctx.expr_range(*id).start());
    assert_eq!(args.len(), 3);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(
        vararg_slot_takes_element(&ctx, args[0].1, None),
        Some(false)
    );
    assert_eq!(vararg_slot_takes_element(&ctx, args[1].1, None), Some(true));
    assert_eq!(vararg_slot_takes_element(&ctx, args[2].1, None), None);
    assert_eq!(
        vararg_slot_takes_element(&ctx, args[2].1, Some(array(db, int))),
        Some(false)
    );
    assert_eq!(
        vararg_slot_takes_element(&ctx, args[2].1, Some(int)),
        Some(true)
    );
    assert_eq!(
        vararg_slot_takes_element(&ctx, args[2].1, Some(Type::new_error(db))),
        None
    );
}

#[test]
fn trailing_lambda_realigns_targets_only_for_kotlin() {
    use crate::fixture::{context, exprs, java, kotlin};
    use vlie_hir_queries::Expr;
    let (fixture, file) = kotlin("fun f() { g(1) { 2 } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let call = exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call")
    };
    assert_eq!(
        align_expected_to_args(&ctx, args, vec![0, 1, 2]),
        vec![0, 2]
    );
    assert_eq!(align_expected_to_args(&ctx, args, vec![0, 1]), vec![0, 1]);
    assert_eq!(
        align_expected_to_args(&ctx, &[], vec![0, 1, 2]),
        vec![0, 1, 2]
    );
    let (fixture, file) = java("class X { void f() { g(1, () -> 2); } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let call = exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call")
    };
    assert_eq!(
        align_expected_to_args(&ctx, args, vec![0, 1, 2]),
        vec![0, 1, 2]
    );
}

#[test]
fn lambda_input_forms_distinguish_implicit_explicit_and_no_lambda() {
    use crate::fixture::{context, exprs, java};
    use vlie_hir_queries::Expr;
    let (fixture, file) = java(
        "class X { void f() { consume(a -> a); consume((int a) -> a); consume((var a) -> a); consume(() -> 1); } }",
    );
    let ctx = context(fixture.db(), file, 0, 0);
    let mut lambdas = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    assert_eq!(lambdas.len(), 4);
    for (id, (implicit, target_inputs)) in
        lambdas
            .into_iter()
            .zip([(true, true), (false, false), (true, true), (false, true)])
    {
        assert_eq!(lambda_is_implicitly_typed(&ctx, id), implicit);
        assert_eq!(takes_inputs_from_target(&ctx, id), target_inputs);
        assert!(lambda_is_argument(&ctx, id));
    }
    let literal = exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    assert!(!lambda_is_implicitly_typed(&ctx, literal));
    assert!(!takes_inputs_from_target(&ctx, literal));
    assert!(!lambda_is_argument(&ctx, literal));
}

#[test]
fn java_callback_return_collection_does_not_enter_nested_lambdas() {
    use crate::fixture::{context, exprs, java};
    use vlie_hir_queries::Expr;
    let (fixture, file) = java(
        "class X { void f() { call(() -> { if (x) return 1; call(() -> { return 2; }); return; }); } }",
    );
    let ctx = context(fixture.db(), file, 0, 0);
    let mut lambdas = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambdas[0]] else {
        panic!("lambda")
    };
    let mut values = Vec::new();
    let mut bare = false;
    collect_reachable_return_values(&ctx, body, &mut values, &mut bare);
    assert!(bare);
    assert_eq!(values.len(), 1);
    assert!(
        matches!(&ctx.bwsm.body.exprs[values[0]], Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::Int(1)))
    );
    assert!(!lambda_block_ends_alive(&ctx, body));
}

#[test]
fn lambda_result_context_is_specific_to_kotlin_literals_and_proper_targets() {
    use crate::fixture::{context, exprs, kotlin};
    use vlie_hir_queries::Expr;
    use vlie_type_model::{Nullability, PrimitiveType};
    let (fixture, file) = kotlin("fun f() { consume { 1 }; consume(fun(): Int = 1) }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let mut lambdas = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    assert_eq!(lambdas.len(), 2);
    let bottom = Type::new_never(db, Nullability::NotNull);
    let unit = ctx.unit_type();
    let int = ctx.value_type(PrimitiveType::Int);
    assert!(coerces_to_unit(&ctx, lambdas[0], unit));
    assert!(!coerces_to_unit(&ctx, lambdas[1], unit));
    assert!(!coerces_to_unit(&ctx, lambdas[0], int));
    assert!(uses_contextual_function_result(
        &ctx, lambdas[0], int, bottom
    ));
    assert!(!uses_contextual_function_result(
        &ctx, lambdas[1], int, bottom
    ));
    assert!(!uses_contextual_function_result(
        &ctx,
        lambdas[0],
        Type::new_error(db),
        bottom
    ));
    assert!(!uses_contextual_function_result(&ctx, lambdas[0], int, int));
    assert!(anonymous_context_params(&ctx, lambdas[0]).is_empty());
    assert!(anonymous_context_params(&ctx, lambdas[1]).is_empty());
}

#[test]
fn reference_constructor_preserves_generic_arity_and_owner_chain() {
    use crate::fixture::{context, java};
    use vlie_type_model::TypeArg;
    let (fixture, file) =
        java("class A<T> {} class B extends A<String> {} class C extends B { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let a = id("A");
    let b = id("B");
    let c = id("C");
    let result = constructor_ref_result(&ctx, a);
    assert!(
        matches!(result.kind(db), TypeKind::Applied { base, args, outer: None } if *base == a && **args == [TypeArg::Invariant(Type::new_error(db))])
    );
    let result = constructor_ref_result(&ctx, c);
    assert!(
        matches!(result.kind(db), TypeKind::Applied { base, args, .. } if *base == c && args.is_empty())
    );
    let chain = owner_chain(&ctx, c);
    assert_eq!(&chain[..3], &[c, b, a]);
    assert_eq!(chain.iter().filter(|id| **id == a).count(), 1);
}

#[test]
fn member_reference_indices_distinguish_method_constructor_and_static_members() {
    use crate::fixture::{context, java};
    let (fixture, file) =
        java("class X { X() {} X(int x) {} static void f() {} void f(int n) {} int field; }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 2);
    let x = vlie_declaration_index::resolve_type_id(db, "", "X").unwrap();
    assert_eq!(member_indices(&ctx, x, "new"), vec![0, 1]);
    assert_eq!(member_indices(&ctx, x, "f"), vec![2, 3]);
    assert!(member_indices(&ctx, x, "field").is_empty());
    assert!(member_indices(&ctx, x, "missing").is_empty());
    assert!(member_is_static_ref(&ctx, x, 2));
    assert!(!member_is_static_ref(&ctx, x, 3));
    assert!(!member_is_static_ref(&ctx, x, 999));
}

#[test]
fn reference_receiver_uses_bound_instance_or_first_sam_parameter() {
    use crate::fixture::{applied, nominal};
    let fixture = TestDb::new();
    let db = fixture.db();
    let written = applied(db, nominal(db, "p", "A"), &[]);
    let sam = applied(db, nominal(db, "p", "B"), &[]);
    assert_eq!(member_receiver(false, true, Some(written), &[sam]), None);
    assert_eq!(
        member_receiver(true, true, Some(written), &[sam]),
        Some(written)
    );
    assert_eq!(
        member_receiver(true, false, Some(written), &[sam]),
        Some(written)
    );
    assert_eq!(member_receiver(true, true, None, &[sam]), Some(sam));
    assert_eq!(member_receiver(true, false, None, &[sam]), None);
    assert_eq!(member_receiver(true, true, None, &[]), None);
    assert_eq!(
        referenced_params(vec![written], &[sam], &[], |_| sam),
        vec![sam]
    );
    assert_eq!(
        referenced_params(vec![written], &[sam], &[written], |_| written),
        vec![sam]
    );
}

#[test]
fn reference_subclass_check_respects_arrays_nominal_bounds_and_unknown() {
    use crate::fixture::{applied, array, context, java, nominal};
    use vlie_type_model::PrimitiveType;
    let (fixture, file) = java("class A {} class B extends A {} class C { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let a = id("A");
    let b = id("B");
    let c = id("C");
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert!(may_be_subclass_of(&ctx, applied(db, b, &[]), a));
    assert!(!may_be_subclass_of(&ctx, applied(db, c, &[]), a));
    assert!(!may_be_subclass_of(&ctx, int, a));
    assert!(may_be_subclass_of(&ctx, Type::new_error(db), a));
    assert!(may_be_subclass_of(&ctx, array(db, Type::new_error(db)), a));
    assert!(!may_be_subclass_of(&ctx, array(db, int), a));
    assert!(may_be_subclass_of(
        &ctx,
        array(db, int),
        nominal(db, "java.lang", "Object")
    ));
}

#[test]
fn kotlin_literal_result_uses_expected_numeric_type_when_literal_fits() {
    use crate::fixture::{context, kotlin};
    use vlie_type_model::{InferTy, PrimitiveType};
    let (fixture, file) = kotlin("fun f() {}");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let unit = ctx.unit_type();
    assert_eq!(
        kotlin_literal_result(&mut ctx, InferTy::IntLiteral, None),
        int
    );
    assert_eq!(
        kotlin_literal_result(&mut ctx, InferTy::IntLiteral, Some(long)),
        long
    );
    assert_eq!(
        kotlin_literal_result(&mut ctx, InferTy::IntLiteral, Some(unit)),
        int
    );
}

#[test]
fn function_class_and_own_parameter_identification_is_precise() {
    use crate::fixture::{applied, context, kotlin, nominal};
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Owner");
    let other = nominal(db, "p", "Other");
    let var = placeholder(db, owner, 0);
    assert!(is_own_type_param(db, var, Some(owner)));
    assert!(!is_own_type_param(db, var, Some(other)));
    assert!(!is_own_type_param(db, var, None));
    assert!(!is_own_type_param(db, Type::new_unit(db), Some(owner)));
    let function = applied(db, nominal(db, "kotlin", "Function1"), &[]);
    assert!(is_function_n(&ctx, function));
    assert!(!is_function_n(
        &ctx,
        applied(db, nominal(db, "p", "Function1"), &[])
    ));
    assert!(!is_function_n(&ctx, Type::new_unit(db)));
    assert_eq!(extract_sam_signature(function, &ctx), None);
}

#[test]
fn local_function_vararg_parameter_maps_only_declared_variadic_slot() {
    use crate::fixture::{context, exprs, kotlin};
    use vlie_hir_queries::Expr;
    use vlie_type_model::PrimitiveType;
    let (fixture, file) = kotlin("fun f() { fun p(vararg xs: Int) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let lambda = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }))[0];
    let Expr::Lambda {
        params, signature, ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        panic!("local function")
    };
    let int = ctx.value_type(PrimitiveType::Int);
    assert_eq!(parameter_type(&ctx, None, params[0], int), int);
    let vararg = parameter_type(&ctx, signature.as_deref(), params[0], int);
    assert!(
        matches!(vararg.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).display() == "kotlin.IntArray")
    );
    assert!(is_block_body(&ctx, lambda));
}

#[test]
fn return_frame_chooses_nearest_java_lambda_and_ignores_absent_frame() {
    use crate::fixture::{context, exprs, java};
    use vlie_hir_queries::{Expr, ReturnScope};
    use vlie_inference_context::context::{Expected, LambdaReturnFrame};
    let (fixture, file) = java("class X { void f() { g(() -> { return 1; }); } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let lambda = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }))[0];
    let ret = exprs(&ctx, |e| matches!(e, Expr::Return { .. }))[0];
    assert_eq!(return_frame(&ctx, ret), None);
    for _ in 0..2 {
        ctx.lambda_return_frames.push(LambdaReturnFrame {
            lambda,
            scope: ReturnScope::JavaLambda,
            target: Expected::Nothing,
            invocation: None,
            return_exits: vec![],
            returns: vec![],
        });
    }
    assert_eq!(return_frame(&ctx, ret), Some(1));
}

#[test]
fn conditional_java_lambda_bodies_are_classified_from_source_site() {
    use crate::fixture::{context, exprs, java};
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { void f() { a(() -> x ? 1 : 2); a(() -> 1); } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let mut lambdas = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    assert!(lambda_body_is_conditional(&ctx, lambdas[0]));
    assert!(!lambda_body_is_conditional(&ctx, lambdas[1]));
}

inventory::submit! { vlie_test_mocks::body_inference::SAM_PROVIDER }

#[test]
fn callback_input_and_descriptor_hooks_distinguish_structural_and_sam_functions() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_hir_queries::Expr;
    use vlie_inference_context::context::Expected;
    use vlie_type_model::{InferTy, Nullability, PrimitiveType};
    let (fixture, file) =
        kotlin("fun interface FixtureSam { fun f(x: Int): Long }\nfun f() { g { 1 } }");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let lambda = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }))[0];
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let sam = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "FixtureSam").unwrap(),
        &[],
    );
    assert_eq!(extract_sam_signature(sam, &ctx), Some((vec![int], long)));
    assert_eq!(
        callback_input_shape(&ctx, &Expected::Type(InferTy::Resolved(sam))),
        Some((None, vec![int], false))
    );
    assert_eq!(
        Callback {
            arg: lambda,
            param: sam,
            has_inputs: true
        }
        .input_types(&ctx),
        vec![int]
    );
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(long),
            params: Box::new([int]),
            ret: long,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        Callback {
            arg: lambda,
            param: function,
            has_inputs: true
        }
        .input_types(&ctx),
        vec![long, int]
    );
    assert!(
        Callback {
            arg: lambda,
            param: Type::new_error(db),
            has_inputs: false
        }
        .input_types(&ctx)
        .is_empty()
    );
}

#[test]
fn a_vararg_parameter_expands_to_one_expected_type_per_argument() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_type_model::Nullability;
    // A vararg method declares one parameter for its trailing slot however
    // many elements a call passes, while every expected-type consumer is
    // aligned with the *arguments*. Without the expansion each position past
    // the first gets nothing — fatal for a lambda, which has no type without
    // a target (AssertJ's `extracting(x -> …, x -> …)`, J06005 on the whole
    // chain after it).
    let (mut db, _sf) = TestDb::single_java("class T { void f() {} }");
    db.seal_workspace();
    let int_ty = Type::new(
        db.db(),
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int),
        Nullability::NotNull,
    );
    let elem = Type::new(
        db.db(),
        TypeKind::Applied {
            base: TypeId::new(
                db.db(),
                DeclOrigin::Error,
                FqName::from_segments("p", &["Elem"]),
            ),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let vararg = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);

    // Three arguments into `f(int, Elem...)`: the fixed slot, then the
    // vararg's *element* type once per remaining argument.
    let db = db.db();
    let expand =
        |declared, vararg, count, last| expand_vararg_params(db, declared, vararg, count, last);
    assert_eq!(
        expand(vec![int_ty, vararg], true, 3, None),
        vec![Some(int_ty), Some(elem), Some(elem)]
    );

    // At equal arity the last argument meets the array when it applies by
    // fixed arity and the element when only by variable arity (JLS
    // 15.12.2.4), and neither while its type doesn't decide.
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, Some(false)),
        vec![Some(int_ty), Some(vararg)]
    );
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, Some(true)),
        vec![Some(int_ty), Some(elem)]
    );
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, None),
        vec![Some(int_ty), None]
    );
    // A fixed-arity method is never expanded.
    assert_eq!(
        expand(vec![int_ty, vararg], false, 3, Some(true)),
        vec![Some(int_ty), Some(vararg)]
    );
}
