// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, array, context, java, nominal};
use vlie_inference_context::state::Phase;
use vlie_inference_receiver_lookup::overload_inputs::*;
use vlie_type_model::{InferTy, PrimitiveType, Type};

#[test]
fn strict_and_loose_phases_share_fixed_applicability() {
    assert_eq!(PHASES, [Phase::Strict, Phase::Loose, Phase::Variable]);
    for fixed in [false, true] {
        for variable in [false, true] {
            let potential = Potential { fixed, variable };
            assert_eq!(potential.in_phase(Phase::Strict), fixed);
            assert_eq!(potential.in_phase(Phase::Loose), fixed);
            assert_eq!(potential.in_phase(Phase::Variable), variable);
        }
    }
}

#[test]
fn varargs_expansion_keeps_fixed_formals_and_repeats_element() {
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let params = [int, array(db, long)];
    assert_eq!(expanded_params(&ctx, &params, 1), Some(vec![int]));
    assert_eq!(expanded_params(&ctx, &params, 0), Some(vec![int]));
    assert_eq!(
        expanded_params(&ctx, &params, 4),
        Some(vec![int, long, long, long])
    );
    assert_eq!(expanded_params(&ctx, &[], 1), None);
    assert_eq!(expanded_params(&ctx, &[int], 1), None);
}

#[test]
fn boxing_ignores_unknown_types_and_detects_primitive_reference_boundary() {
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let boxed = applied(db, nominal(db, "java.lang", "Integer"), &[]);
    let error = Type::new_error(db);
    assert!(needs_boxing(db, int, boxed));
    assert!(needs_boxing(db, boxed, int));
    assert!(!needs_boxing(db, int, long));
    assert!(!needs_boxing(db, boxed, boxed));
    assert!(!needs_boxing(db, int, error));
    assert!(!needs_boxing(db, error, int));
    assert_eq!(arg_type(&ctx, &InferTy::IntLiteral), int);
    assert_eq!(arg_type(&ctx, &InferTy::Resolved(boxed)), boxed);
}

#[test]
fn numeric_java_conditional_is_one_result_but_kotlin_if_keeps_branches() {
    use crate::fixture::kotlin;
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { int f(boolean b) { return b ? 1 : 2; } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let (conditional, then_branch, else_branch) = ctx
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
        .expect("conditional expression");
    ctx.in_progress
        .expr_tys
        .insert(then_branch, InferTy::IntLiteral);
    ctx.in_progress
        .expr_tys
        .insert(else_branch, InferTy::IntLiteral);
    assert_eq!(result_leaves(&ctx, conditional), vec![conditional]);
    let (fixture, file) = kotlin("fun f(b: Boolean) = if (b) 1 else 2");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let (conditional, then_branch, else_branch) = ctx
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
        .expect("conditional expression");
    ctx.in_progress
        .expr_tys
        .insert(then_branch, InferTy::IntLiteral);
    ctx.in_progress
        .expr_tys
        .insert(else_branch, InferTy::IntLiteral);
    assert_eq!(
        result_leaves(&ctx, conditional),
        vec![then_branch, else_branch]
    );
}

#[test]
fn java_varargs_argument_pairs_follow_the_invocation_phase() {
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let first = ctx.value_type(PrimitiveType::Int);
    let elem = ctx.value_type(PrimitiveType::Long);
    let tail = array(db, elem);
    let params = [first, tail];
    for phase in [Phase::Strict, Phase::Loose] {
        assert_eq!(
            invocation_pairs(db, &params, true, &[first, tail], phase),
            Some(vec![(first, first), (tail, tail)])
        );
        assert_eq!(invocation_pairs(db, &params, true, &[first], phase), None);
        assert_eq!(
            invocation_pairs(db, &[first, elem], true, &[first, elem], phase),
            None
        );
    }
    assert_eq!(
        invocation_pairs(db, &params, true, &[first, elem, elem], Phase::Variable),
        Some(vec![(first, first), (elem, elem), (elem, elem)])
    );
    assert_eq!(
        invocation_pairs(db, &params, true, &[first], Phase::Variable),
        Some(vec![(first, first)])
    );
    assert_eq!(
        invocation_pairs(db, &params, true, &[], Phase::Variable),
        None
    );
    assert_eq!(
        invocation_pairs(db, &params, false, &[first, tail], Phase::Variable),
        None
    );
    assert_eq!(
        invocation_pairs(
            db,
            &[first, elem],
            true,
            &[first, elem, elem],
            Phase::Variable
        ),
        Some(vec![(first, first)])
    );
}

#[test]
fn comparison_expands_both_varargs_to_same_length() {
    use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let receiver = Type::new_error(db);
    let result = ctx.unit_type();
    let mut a = function_invoke_candidate(&ctx, receiver, vec![array(db, int)], result);
    let mut b = function_invoke_candidate(&ctx, receiver, vec![long, array(db, long)], result);
    a.varargs = true;
    b.varargs = true;
    assert_eq!(compared_params(db, &a, &b, Phase::Strict, Some(1)), None);
    assert_eq!(
        compared_params(db, &a, &b, Phase::Variable, Some(1)),
        Some((vec![int, int], vec![long, long]))
    );
    assert_eq!(
        compared_params(db, &b, &a, Phase::Variable, Some(1)),
        Some((vec![long, long], vec![int, int]))
    );
    assert_eq!(
        compared_params(db, &a, &b, Phase::Variable, Some(3)),
        Some((vec![int, int, int], vec![long, long, long]))
    );
    b.varargs = false;
    assert_eq!(compared_params(db, &a, &b, Phase::Variable, Some(1)), None);
}

#[test]
fn recovery_prefers_accessible_arity_match_then_type_argument_fit() {
    use vlie_inference_context::state::TypeArgFit;
    use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let first = ctx.value_type(PrimitiveType::Int);
    let receiver = Type::new_error(db);
    let result = ctx.unit_type();
    let make = |name: &str, arity, accessible, type_arg_fit| {
        let mut candidate = function_invoke_candidate(&ctx, receiver, vec![first; arity], result);
        candidate.method_name = name.into();
        candidate.accessible = accessible;
        candidate.type_arg_fit = type_arg_fit;
        candidate
    };
    let candidates = [
        make("wrong_arity", 0, true, TypeArgFit::Fits),
        make("hidden", 1, false, TypeArgFit::Fits),
        make("wrong_count", 1, true, TypeArgFit::WrongCount),
        make("chosen", 1, true, TypeArgFit::Fits),
    ];
    assert_eq!(
        recovery_candidate(&candidates, 1)
            .unwrap()
            .method_name
            .as_str(),
        "chosen"
    );
    assert_eq!(
        recovery_candidate(&candidates[..3], 1)
            .unwrap()
            .method_name
            .as_str(),
        "wrong_count"
    );
    assert!(recovery_candidate(&candidates, 2).is_none());
    let accessible = accessible_sigs(&ctx, &candidates).unwrap();
    assert_eq!(accessible.len(), 3);
    assert!(accessible.iter().all(|candidate| candidate.accessible));
    assert!(accessible_sigs(&ctx, &accessible).is_none());
    assert!(accessible_sigs(&ctx, &candidates[1..2]).is_none());
}

#[test]
fn nominal_array_relations_preserve_reference_and_primitive_rules() {
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let ints = array(db, int);
    let longs = array(db, long);
    let object = applied(db, nominal(db, "java.lang", "Object"), &[]);
    let cloneable = applied(db, nominal(db, "java.lang", "Cloneable"), &[]);
    let serializable = applied(db, nominal(db, "java.io", "Serializable"), &[]);
    let unrelated = applied(db, nominal(db, "p", "A"), &[]);
    assert!(classes_related(&ctx, ints, ints));
    assert!(!classes_related(&ctx, ints, longs));
    assert!(!classes_related(&ctx, ints, array(db, object)));
    assert!(classes_related(&ctx, ints, object));
    assert!(classes_related(&ctx, ints, cloneable));
    assert!(classes_related(&ctx, ints, serializable));
    assert!(!classes_related(&ctx, ints, unrelated));
    assert!(!classes_related(&ctx, ints, int));
    assert!(!classes_related(&ctx, object, ints));
}

#[test]
fn generic_constructor_retains_uncaptured_arguments_and_named_methods_do_not() {
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = java(
        "class Box<T> { Box(T t) {} void f(T t) {} } class Plain { Plain() {} void test() {} }",
    );
    let db = fixture.db();
    let ctx = context(db, file, 1, 1);
    let member = |name, index| ResolvedName::Member {
        owner: vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
        member_index: index,
    };
    assert!(arguments_stay_uncaptured(&ctx, &member("Box", 0)));
    assert!(!arguments_stay_uncaptured(&ctx, &member("Box", 1)));
    assert!(!arguments_stay_uncaptured(&ctx, &member("Plain", 0)));
    assert!(!arguments_stay_uncaptured(&ctx, &ResolvedName::Error));
}

#[test]
fn lambda_return_collection_stops_at_nested_callable_and_computes_normal_completion() {
    use vlie_hir_queries::Expr;
    let (fixture, file) = java(
        "class X { void f() { g(() -> { if (x) return 1; g(() -> { return 2; }); return; }); g(() -> { a(); }); } }",
    );
    let ctx = context(fixture.db(), file, 0, 0);
    let mut lambdas = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambdas[0]] else {
        panic!("lambda")
    };
    let mut has_value = false;
    let mut has_void = false;
    collect_reachable_returns(&ctx, body, &mut has_value, &mut has_void);
    assert!(has_value && has_void);
    let mut returned = vec![];
    collect_returned_values(&ctx, body, &mut returned);
    assert_eq!(returned.len(), 1);
    assert!(block_cannot_complete_normally(&ctx, body));
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambdas[2]] else {
        panic!("lambda")
    };
    assert!(!block_cannot_complete_normally(&ctx, body));
}

#[test]
fn generic_candidate_requires_live_owner_parameter_in_formals_or_receiver() {
    use crate::fixture::candidate;
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Method");
    let t = placeholder(db, owner, 0);
    let unit = ctx.unit_type();
    let mut cand = candidate(&ctx, vec![t], unit);
    assert_eq!(candidate_generics(&ctx, &cand), None);
    let own = OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![unit]],
        rigid_params: None,
    };
    cand.type_params = Some(own);
    assert_eq!(
        candidate_generics(&ctx, &cand),
        Some((owner, vec![vec![unit]]))
    );
    cand.params = vec![unit];
    assert_eq!(candidate_generics(&ctx, &cand), None);
    cand.extended = Some(t);
    assert_eq!(
        candidate_generics(&ctx, &cand),
        Some((owner, vec![vec![unit]]))
    );
}

#[test]
fn capture_conversion_preserves_equal_and_kotlin_argument_types() {
    use crate::fixture::kotlin;
    use vlie_type_model::TypeArg;
    let (fixture, file) = java("class Box<T> {} class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Box").unwrap();
    let wild = applied(db, owner, &[TypeArg::Star]);
    assert_eq!(captured_argument(&ctx, wild, wild, 0), wild);
    let captured = captured_argument(&ctx, wild, Type::new_error(db), 0);
    assert_ne!(captured, wild);
    assert_ne!(
        captured,
        captured_argument(&ctx, wild, Type::new_error(db), 1)
    );
    let (fixture, file) = kotlin("class Box<T>\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Box").unwrap();
    let wild = applied(db, owner, &[TypeArg::Star]);
    assert_eq!(captured_argument(&ctx, wild, Type::new_error(db), 0), wild);
}

#[test]
fn same_type_constraint_records_equal_owner_variables_and_respects_variance() {
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    use vlie_type_model::TypeArg;
    let (fixture, _) = java("class X {}");
    let db = fixture.db();
    let owner = nominal(db, "p", "Method");
    let t = placeholder(db, owner, 0);
    let box_id = nominal(db, "p", "Box");
    let value = applied(db, nominal(db, "p", "Value"), &[]);
    let plain_value = value.with_nullability_stripped(db);
    let mut exact = vec![];
    assert!(constrain_same_type(
        db,
        owner,
        array(db, value),
        array(db, t),
        &mut exact,
        0
    ));
    assert_eq!(exact, vec![(0, plain_value)]);
    exact.clear();
    assert!(constrain_same_type(
        db,
        owner,
        applied(db, box_id, &[TypeArg::Covariant(value)]),
        applied(db, box_id, &[TypeArg::Covariant(t)]),
        &mut exact,
        0
    ));
    assert_eq!(exact, vec![(0, plain_value)]);
    assert!(!constrain_same_type(
        db,
        owner,
        applied(db, box_id, &[TypeArg::Contravariant(value)]),
        applied(db, box_id, &[TypeArg::Covariant(t)]),
        &mut vec![],
        0
    ));
    assert!(!constrain_same_type(db, owner, value, t, &mut vec![], 32));
    assert!(constrain_same_type(
        db,
        owner,
        Type::new_error(db),
        t,
        &mut vec![],
        0
    ));
    assert!(constrain_same_type(
        db,
        owner,
        value,
        value.or_null(db),
        &mut vec![],
        0
    ));
    assert!(!constrain_same_type(
        db,
        owner,
        value,
        Type::new_unit(db),
        &mut vec![],
        0
    ));
}

#[test]
fn java_erasure_follows_declared_leftmost_bound_and_array_structure() {
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    use vlie_type_model::TypeArg;
    let (fixture, file) =
        java("interface I {} interface J {} class Box<T extends I & J> { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let owner = id("Box");
    let variable = placeholder(db, owner, 0);
    let erasure = erasure_within(&ctx, variable, 0);
    assert!(
        matches!(erasure.kind(db),vlie_type_model::TypeKind::Applied{base,..} if *base==id("I"))
    );
    assert_eq!(
        erasure_within(&ctx, array(db, variable), 0),
        array(db, erasure)
    );
    let generic = applied(db, owner, &[TypeArg::Invariant(variable)]).or_null(db);
    let erased = erasure_within(&ctx, generic, 0);
    assert!(
        matches!(erased.kind(db),vlie_type_model::TypeKind::Applied{base,args,..} if *base==owner&&args.is_empty())
    );
    assert_eq!(erased.nullability(db), generic.nullability(db));
}

#[test]
fn explicit_lambda_types_and_witness_underscore_recognize_only_written_types() {
    use vlie_hir_queries::Expr;
    use vlie_item_tree::{Name, TypeRef};
    let (fixture, file) =
        java("class X { void f() { g(() -> 1); g(x -> x); g((int x) -> x); g((var x) -> x); } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let mut lambdas = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    for (lambda, expected) in lambdas.into_iter().zip([true, false, true, false]) {
        let Expr::Lambda {
            params,
            param_types,
            ..
        } = &ctx.bwsm.body.exprs[lambda]
        else {
            panic!("lambda")
        };
        assert_eq!(explicitly_typed(params, param_types), expected);
    }
    assert!(inferred_type_witness(&TypeRef::named([], Name::new("_"))));
    assert!(!inferred_type_witness(&TypeRef::named(
        [Name::new("p")],
        Name::new("_")
    )));
    assert!(!inferred_type_witness(&TypeRef::named([], Name::new("T"))));
    assert!(!inferred_type_witness(&TypeRef::Error));
}

#[test]
fn missing_arguments_and_written_type_witnesses_belong_to_invocation_nodes() {
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { void f() { X.<String>g(1); new <String>X(); } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. } | Expr::New { .. }));
    assert_eq!(calls.len(), 2);
    for id in calls {
        assert_eq!(written_type_args(&ctx, id).len(), 1);
    }
    let literal = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    assert!(written_type_args(&ctx, literal).is_empty());
    assert!(!has_missing_argument(&ctx, &[literal]));
    let missing = std::sync::Arc::make_mut(&mut ctx.bwsm)
        .body
        .exprs
        .alloc(Expr::Missing);
    assert!(has_missing_argument(&ctx, &[literal, missing]));
    assert!(!has_missing_argument(&ctx, &[]));
}

#[test]
fn java_interface_members_distinguish_abstract_default_private_and_static() {
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = java(
        "package p; interface I { void abstractMethod(); default void fallback() {} static void utility() {} private void helper() {} } class C { <T> void generic(T t) {} void test() {} }",
    );
    let db = fixture.db();
    let ctx = context(db, file, 1, 1);
    let i = vlie_declaration_index::resolve_type_id(db, "p", "I").unwrap();
    let c = vlie_declaration_index::resolve_type_id(db, "p", "C").unwrap();
    assert!(is_interface(&ctx, i));
    assert!(!is_interface(&ctx, c));
    for index in 0..4 {
        let member = ResolvedName::Member {
            owner: i,
            member_index: index,
        };
        assert_eq!(is_abstract_member(&ctx, &member), index == 0);
        assert_eq!(is_static_member(&ctx, &member), index == 2);
    }
    assert!(!is_abstract_member(&ctx, &ResolvedName::Error));
    assert!(!is_static_member(&ctx, &ResolvedName::Error));
    let generic = ResolvedName::Member {
        owner: c,
        member_index: 0,
    };
    assert_eq!(method_type_params(&ctx, &generic).unwrap().1, 1);
    assert_eq!(method_type_params(&ctx, &ResolvedName::Error), None);
    assert_eq!(package_of_type(&ctx, c).as_str(), "p");
}

#[test]
fn raw_member_and_unchecked_conversion_respect_generic_owner_and_argument_shape() {
    use vlie_type_model::TypeArg;
    let (fixture, file) =
        java("class Box<T> {} class Child extends Box {} class Plain { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let owner = id("Box");
    let raw = applied(db, owner, &[]);
    let child = applied(db, id("Child"), &[]);
    let typed = applied(db, owner, &[TypeArg::Invariant(Type::new_unit(db))]);
    assert!(member_of_raw_type(&ctx, owner, raw));
    assert!(member_of_raw_type(&ctx, owner, child));
    assert!(!member_of_raw_type(&ctx, owner, typed));
    assert!(!member_of_raw_type(&ctx, id("Plain"), typed));
    assert!(permits_unchecked_conversion(&ctx, raw, typed));
    assert!(!permits_unchecked_conversion(&ctx, typed, raw));
}

#[test]
fn method_reference_form_and_standalone_result_follow_attributed_type() {
    use vlie_hir_queries::Expr;
    use vlie_type_model::InferenceVarId;
    let (fixture, file) = java("class X { void f() { g(() -> 1); g(X::f); g(1); } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    for id in crate::fixture::exprs(&ctx, |e| {
        matches!(e, Expr::Lambda { .. } | Expr::MethodRef { .. })
    }) {
        assert!(read_by_form(&ctx, id));
        assert_eq!(standalone_primitive_result(&ctx, id), Some(false));
    }
    let id = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    assert!(!read_by_form(&ctx, id));
    assert_eq!(standalone_primitive_result(&ctx, id), None);
    let unit = ctx.unit_type();
    let int = ctx.value_type(PrimitiveType::Int);
    for (ty, expected) in [
        (InferTy::IntLiteral, Some(true)),
        (InferTy::Resolved(int), Some(true)),
        (InferTy::Resolved(unit), None),
        (InferTy::Var(InferenceVarId::new(0)), None),
        (
            InferTy::Resolved(applied(db, nominal(db, "p", "A"), &[])),
            Some(false),
        ),
    ] {
        ctx.in_progress.expr_tys.insert(id, ty);
        assert_eq!(standalone_primitive_result(&ctx, id), expected);
    }
}

#[test]
fn related_interfaces_are_symmetric_and_unknown_non_nominal_types_defer() {
    let (fixture, file) =
        java("interface A {} interface B extends A {} interface C {} class Use { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    assert!(related_interfaces(db, ctx.view, ty("A"), ty("B")));
    assert!(related_interfaces(db, ctx.view, ty("B"), ty("A")));
    assert!(related_interfaces(db, ctx.view, ty("A"), ty("A")));
    assert!(!related_interfaces(db, ctx.view, ty("B"), ty("C")));
    assert!(related_interfaces(
        db,
        ctx.view,
        Type::new_error(db),
        ty("A")
    ));
}

#[test]
fn explicit_type_arguments_substitute_and_renaming_aligns_generic_owners() {
    use crate::fixture::candidate;
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let a = nominal(db, "p", "A");
    let b = nominal(db, "p", "B");
    let at = placeholder(db, a, 0);
    let bt = placeholder(db, b, 0);
    let own = |owner| OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    };
    let mut from = candidate(&ctx, vec![at], at);
    let mut to = candidate(&ctx, vec![bt], bt);
    assert_eq!(rename_type_params(&ctx, &from, &to, at), at);
    from.type_params = Some(own(a));
    to.type_params = Some(own(b));
    assert_eq!(rename_type_params(&ctx, &from, &to, at), bt);
    let witness = ctx.value_type(PrimitiveType::Int);
    let instantiated = with_type_args_applied(&ctx, &from, &own(a), &[witness]);
    assert_eq!(instantiated.params, vec![witness]);
    assert_eq!(instantiated.result.probe(), witness);
    assert_eq!(from.params, vec![at]);
}

#[test]
fn unknown_parts_become_distinct_captures_in_original_type_structure() {
    use vlie_type_model::{TypeArg, TypeKind};
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Box");
    let error = Type::new_error(db);
    let known = ctx.value_type(PrimitiveType::Int);
    let ty = applied(
        db,
        owner,
        &[
            TypeArg::Invariant(error),
            TypeArg::Covariant(array(db, error)),
            TypeArg::Contravariant(known),
            TypeArg::Star,
        ],
    );
    let mut made = 0;
    let result = with_unknown_parts_within(&ctx, ty, &mut made, 0);
    assert_eq!(made, 2);
    let TypeKind::Applied { args, .. } = result.kind(db) else {
        panic!("applied")
    };
    assert!(
        matches!(args[0],TypeArg::Invariant(t) if matches!(t.kind(db),TypeKind::Captured{index:0,..}))
    );
    assert!(
        matches!(args[1],TypeArg::Covariant(t) if matches!(t.kind(db),TypeKind::Array(elem) if matches!(elem.kind(db),TypeKind::Captured{index:1,..})))
    );
    assert_eq!(args[2], TypeArg::Contravariant(known));
    assert_eq!(args[3], TypeArg::Star);
    assert_eq!(with_unknown_parts_within(&ctx, known, &mut made, 0), known);
    assert_eq!(made, 2);
}

#[test]
fn overload_diagnostic_selection_uses_configuration_and_reports_vararg_argument_position() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { void f() { g(1); } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    assert_eq!(
        compact_method_diags(&ctx),
        vlie_salsa::javac_options_of(ctx.db, file).compact_method_diags()
    );
    let call = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    report_varargs_mismatch(&mut ctx, call, "g", 2, "long".into(), "String".into());
    let d = &ctx.in_progress.diagnostics[0];
    assert_eq!(d.kind, DiagnosticKind::VarargsArgumentMismatch);
    assert_eq!(
        &*d.args,
        &["3", "g", "long", "String"].map(smol_str::SmolStr::new)
    );
    assert_eq!(d.range, ctx.invocation_range(call));
}

#[test]
fn fixed_arity_varargs_warns_only_for_null_or_different_reference_array() {
    use crate::fixture::candidate;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let (fixture, file) = java("class X { void f() { g(null); } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let expr = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    let object = applied(db, nominal(db, "java.lang", "Object"), &[]);
    let string = applied(db, nominal(db, "java.lang", "String"), &[]);
    let mut cand = candidate(&ctx, vec![array(db, object)], Type::new_unit(db));
    check_inexact_varargs(&mut ctx, &cand, &[expr], &[Type::java_null_type(db)]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    cand.varargs = true;
    for arg in [
        object,
        array(db, object),
        array(db, ctx.value_type(PrimitiveType::Int)),
    ] {
        check_inexact_varargs(&mut ctx, &cand, &[expr], &[arg]);
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
    check_inexact_varargs(&mut ctx, &cand, &[], &[]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let enabled = ctx.check_enabled(DiagnosticKind::InexactVarargsArgument);
    check_inexact_varargs(&mut ctx, &cand, &[expr], &[Type::java_null_type(db)]);
    check_inexact_varargs(&mut ctx, &cand, &[expr], &[array(db, string)]);
    assert_eq!(
        ctx.in_progress.diagnostics.len(),
        if enabled { 2 } else { 0 }
    );
    if enabled {
        assert!(
            ctx.in_progress
                .diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::InexactVarargsArgument)
        );
    }
}

#[test]
fn sole_meaning_skips_overload_candidates_and_preserves_local_identity() {
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = java("class X { void f(int n) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let binding = ctx.bwsm.body.bindings.iter().next().unwrap().0;
    let owner = nominal(db, "p", "Owner");
    let member = ResolvedName::Member {
        owner,
        member_index: 0,
    };
    let local = ResolvedName::Local(binding);
    let ty = ResolvedName::Type(owner);
    assert_eq!(
        sole_meaning(&[member.clone(), local.clone(), ty.clone()]),
        Some(&local)
    );
    assert_eq!(sole_meaning(&[member.clone(), ty.clone()]), Some(&ty));
    assert_eq!(sole_meaning(&[member, ResolvedName::Error]), None);
    assert_eq!(sole_meaning(&[]), None);
}

fn numeric_if_leaves(ctx: &mut vlie_inference_context::context::InferenceContext<'_>) -> usize {
    let db = ctx.db;
    let (conditional, then_branch, else_branch) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            vlie_hir_queries::Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => Some((id, *then_branch, *else_branch)),
            _ => None,
        })
        .expect("the body has a two-branch conditional");
    let primitive = |p| {
        InferTy::Resolved(Type::new(
            db,
            vlie_type_model::TypeKind::Primitive(p),
            vlie_type_model::Nullability::NotNull,
        ))
    };
    ctx.in_progress
        .record_expr(then_branch, primitive(vlie_type_model::PrimitiveType::Int));
    ctx.in_progress
        .record_expr(else_branch, primitive(vlie_type_model::PrimitiveType::Long));
    result_leaves(ctx, conditional).len()
}

#[test]
fn a_numeric_conditional_is_one_result_in_java_and_two_in_kotlin() {
    // JLS 15.25.2 makes `c ? 1 : 2L` a standalone numeric conditional, one
    // result typed by promotion; a Kotlin `if` promotes nothing, so each of
    // its branches is a result of its own.
    let (fixture, file) = java("class A { void f(boolean c) { long x = c ? 1 : 2L; } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    assert_eq!(numeric_if_leaves(&mut ctx), 1);
    let (fixture, file) = crate::fixture::kotlin("fun f(c: Boolean) { val x = if (c) 1 else 2L }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    assert_eq!(numeric_if_leaves(&mut ctx), 2);
}
