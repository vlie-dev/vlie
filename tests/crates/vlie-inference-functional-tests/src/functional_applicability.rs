// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use crate::kotlin_override_signatures::candidate;
use vlie_inference_context::state::{CandidateResult, ExactMethodRef, Phase};
use vlie_inference_functional::functional_applicability::*;
use vlie_inference_receiver_lookup::overload_inputs::ReturnCheck;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn exact_reference_checks_arity_receiver_and_primitive_widening() {
    let (mut fixture, file) = TestDb::single_java("class A {} class B {} class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let exact = ExactMethodRef {
        params: Box::new([long]),
        receiver: Some(a),
    };
    assert!(exact_method_ref_meets(&ctx, &exact, &[a, int]));
    assert!(!exact_method_ref_meets(&ctx, &exact, &[b, int]));
    assert!(!exact_method_ref_meets(&ctx, &exact, &[a]));
    assert!(!exact_method_ref_meets(&ctx, &exact, &[]));
    assert!(exact_method_ref_meets(
        &ctx,
        &exact,
        &[a, Type::new_error(ctx.db)]
    ));
}

#[test]
fn java_signature_ignores_nullness_and_varargs_but_compares_types() {
    let (mut fixture, file) = TestDb::single_java("class A { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "A");
    let a = applied(ctx.db, owner, vec![]);
    let nullable = Type::new(ctx.db, a.kind(ctx.db).clone(), Nullability::Nullable);
    let mut first = candidate(ctx.db, owner, &[a]);
    first.varargs = true;
    let mut second = candidate(ctx.db, owner, &[nullable]);
    assert!(same_args(
        &ctx,
        &MethodSignature::of(&ctx, &first),
        &MethodSignature::of(&ctx, &second)
    ));
    assert!(subsignature(&ctx, &first, &second));
    second.params[0] = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert!(!subsignature(&ctx, &first, &second));
    second.params.clear();
    assert!(!subsignature(&ctx, &first, &second));
}

#[test]
fn return_specificity_uses_covariance_but_no_primitive_widening() {
    let (mut fixture, file) = TestDb::single_java("class A {} class B extends A { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let a_id = class(ctx.db, "A");
    let a = applied(ctx.db, a_id, vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let mut first = candidate(ctx.db, a_id, &[]);
    let mut second = first.clone();
    first.result = CandidateResult::declared(b);
    second.result = CandidateResult::declared(a);
    assert!(return_more_specific(
        &ctx,
        &first,
        &second,
        true,
        ReturnCheck::Subtype
    ));
    assert!(!return_more_specific(
        &ctx,
        &second,
        &first,
        true,
        ReturnCheck::Subtype
    ));
    first.result = CandidateResult::declared(Type::new_primitive(ctx.db, PrimitiveType::Int));
    second.result = CandidateResult::declared(Type::new_primitive(ctx.db, PrimitiveType::Long));
    assert!(!return_more_specific(
        &ctx,
        &first,
        &second,
        true,
        ReturnCheck::Substitutable
    ));
}

#[test]
fn unknown_arguments_require_matching_masks_and_select_loose_phase() {
    let (mut fixture, file) = TestDb::single_java("class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let error = Type::new_error(ctx.db);
    assert!(unknown_types(&ctx, &[int], &[], false).is_none());
    assert!(unknown_types(&ctx, &[int], &[false], true).is_none());
    assert_eq!(
        unknown_types(&ctx, &[int, error], &[false, false], false),
        Some((Phase::Strict, vec![int, error]))
    );
    let (phase, types) = unknown_types(&ctx, &[int, error], &[false, true], false).unwrap();
    assert_eq!(phase, Phase::Loose);
    assert_eq!(types[0], int);
    assert!(matches!(
        types[1].kind(ctx.db),
        TypeKind::Captured { .. } | TypeKind::TypeParam { .. }
    ));
}

#[test]
fn functional_argument_diagnostic_shows_written_shape() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let (mut fixture, file) =
        TestDb::single_java("class C { void f() { g(x -> x, C::f, null, 1); } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let (call, args) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Call {
                args, method_name, ..
            } if method_name == "g" => Some((id, args)),
            _ => None,
        })
        .expect("call");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let types = [int; 4];
    let relevant = pertinent_arg_types(&ctx, &types, args);
    assert!(relevant[0].has_error(ctx.db));
    assert!(relevant[1].has_error(ctx.db));
    assert_eq!(relevant[2..], [int, int]);
    assert_eq!(pertinent_arg_types(&ctx, &types[..2], args), vec![int, int]);
    let diagnostic = no_applicable_overload(&ctx, call, "g", args, &types);
    assert_eq!(diagnostic.kind, DiagnosticKind::NoApplicableOverload);
    assert_eq!(diagnostic.args[1].as_str(), "lambda, ::f, null, int");
}

#[test]
fn non_generic_constructor_or_applicable_bound_does_not_report_inference_failure() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::OwnTypeParams;
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} class Other {} class C { void f(Other value) { new C(value); } C(Object o) {} }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "C");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let other = applied(ctx.db, class(ctx.db, "Other"), vec![]);
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let (creation, args) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::New { args, .. } => Some((id, args.to_vec())),
            _ => None,
        })
        .expect("creation");
    let mut signature = candidate(ctx.db, owner, &[param]);
    assert!(!report_constructor_bound_failure(
        &mut ctx,
        creation,
        &signature,
        &args,
        &[other]
    ));
    signature.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![a]],
        rigid_params: None,
    });
    assert!(!report_constructor_bound_failure(
        &mut ctx,
        creation,
        &signature,
        &args,
        &[b]
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(report_constructor_bound_failure(
        &mut ctx,
        creation,
        &signature,
        &args,
        &[other]
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::InferredTypeViolatesBounds
    );
}

#[test]
fn explicit_lambda_results_are_attributed_before_they_constrain_an_overload() {
    use crate::fixtures::function;
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::LambdaResult;
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java("class C { void f() { g((int x) -> x); } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let (lambda, body) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Lambda { body, .. } => Some((id, *body)),
            _ => None,
        })
        .expect("lambda");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert!(explicit_lambda(&ctx, lambda, AttributionMode::Normal).is_none());
    assert!(explicit_lambda(&ctx, body, AttributionMode::Normal).is_none());
    let own = function(ctx.db, None, &[int], int, Nullability::NotNull);
    ctx.in_progress.record_expr(lambda, InferTy::Resolved(own));
    assert!(explicit_lambda(&ctx, lambda, AttributionMode::Normal).is_none());
    ctx.in_progress.record_expr(body, InferTy::Resolved(int));
    let joined = explicit_lambda(&ctx, lambda, AttributionMode::Normal).expect("attributed lambda");
    assert_eq!(joined.params, Some(vec![int]));
    assert!(matches!(joined.results.as_slice(),[LambdaResult::Type(ty)] if *ty==int));
}

#[test]
fn generic_java_signatures_rename_owner_and_compare_bound_sets() {
    use vlie_inference_context::state::OwnTypeParams;
    let (mut fixture, file) = TestDb::single_java(
        "interface Bound1 {} interface Bound2 {} class A<T extends Bound1 & Bound2> { void f() {} } class B<U extends Bound2 & Bound1> {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let first = applied(ctx.db, class(ctx.db, "Bound1"), vec![]);
    let second = applied(ctx.db, class(ctx.db, "Bound2"), vec![]);
    let own_type = |owner| {
        Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        )
    };
    let mut left = candidate(ctx.db, a, &[own_type(a)]);
    left.type_params = Some(OwnTypeParams {
        owner: a,
        names: Box::new(["T".into()]),
        bounds: vec![vec![first, second]],
        rigid_params: None,
    });
    let mut right = candidate(ctx.db, b, &[own_type(b)]);
    right.type_params = Some(OwnTypeParams {
        owner: b,
        names: Box::new(["U".into()]),
        bounds: vec![vec![second, first]],
        rigid_params: None,
    });
    assert!(same_args(
        &ctx,
        &MethodSignature::of(&ctx, &left),
        &MethodSignature::of(&ctx, &right)
    ));
    right.type_params.as_mut().unwrap().bounds[0] = vec![second];
    assert!(!same_args(
        &ctx,
        &MethodSignature::of(&ctx, &left),
        &MethodSignature::of(&ctx, &right)
    ));
    right.type_params.as_mut().unwrap().bounds[0] = vec![first, first];
    assert!(!same_args(
        &ctx,
        &MethodSignature::of(&ctx, &left),
        &MethodSignature::of(&ctx, &right)
    ));
    right.type_params.as_mut().unwrap().bounds[0] = vec![second, first];
    right.params[0] = first;
    assert!(!same_args(
        &ctx,
        &MethodSignature::of(&ctx, &left),
        &MethodSignature::of(&ctx, &right)
    ));
}

#[test]
fn java_signature_defaults_unbounded_parameters_to_object_and_erases_generic_args() {
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_type_model::TypeArg;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class A<T> { void f() {} } class Box<T> {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "A");
    let box_id = class(ctx.db, "Box");
    let object = vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Object").unwrap();
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let boxed = applied(ctx.db, box_id, vec![TypeArg::Invariant(param)]);
    let mut generic = candidate(ctx.db, owner, &[boxed]);
    generic.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    });
    let signature = MethodSignature::of(&ctx, &generic);
    assert!(signature.generic.is_some());
    assert_eq!(
        signature.bounds,
        vec![vec![
            applied(ctx.db, object, vec![]).with_nullability_stripped(ctx.db)
        ]]
    );
    let erased = MethodSignature::erased(&ctx, &generic);
    assert!(erased.generic.is_none());
    assert!(erased.bounds.is_empty());
    let raw = applied(ctx.db, box_id, vec![]);
    assert_eq!(erased.params, vec![raw.with_nullability_stripped(ctx.db)]);
    let nongeneric = candidate(ctx.db, owner, &[raw]);
    assert!(subsignature(&ctx, &nongeneric, &generic));
    assert!(!subsignature(&ctx, &generic, &nongeneric));
}

#[test]
fn return_specificity_renames_generic_parameters_and_checks_erased_return_for_subsignature() {
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_type_model::TypeArg;
    let (mut fixture, file) =
        TestDb::single_java("class A<T> { void f() {} } class B<U> {} class Box<T> {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let box_id = class(ctx.db, "Box");
    let param = |owner| {
        Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        )
    };
    let mut left = candidate(ctx.db, a, &[]);
    let mut right = candidate(ctx.db, b, &[]);
    left.type_params = Some(OwnTypeParams {
        owner: a,
        names: Box::new(["T".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    });
    right.type_params = Some(OwnTypeParams {
        owner: b,
        names: Box::new(["U".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    });
    left.result = CandidateResult::declared(param(a));
    right.result = CandidateResult::declared(param(b));
    assert!(return_more_specific(
        &ctx,
        &left,
        &right,
        true,
        ReturnCheck::Subtype
    ));
    assert!(return_more_specific(
        &ctx,
        &left,
        &right,
        true,
        ReturnCheck::Substitutable
    ));
    let raw = applied(ctx.db, box_id, vec![]);
    left.result = CandidateResult::declared(raw);
    right.result =
        CandidateResult::declared(applied(ctx.db, box_id, vec![TypeArg::Invariant(param(b))]));
    assert!(return_more_specific(
        &ctx,
        &left,
        &right,
        false,
        ReturnCheck::Substitutable
    ));
}

#[test]
fn static_method_reference_checks_assignment_direction_and_unknown_formal() {
    use vlie_type_model::{InferVarFlavour, InferVarId};
    let (mut fixture, file) = TestDb::single_java("class A { void f() {} } class B extends A {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let exact = ExactMethodRef {
        receiver: None,
        params: Box::new([b]),
    };
    assert!(!exact_method_ref_meets(&ctx, &exact, &[a]));
    assert!(exact_method_ref_meets(&ctx, &exact, &[b]));
    assert!(!exact_method_ref_meets(&ctx, &exact, &[]));
    assert!(exact_method_ref_meets(
        &ctx,
        &exact,
        &[Type::new_unit(ctx.db)]
    ));
    let open = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    assert!(exact_method_ref_meets(&ctx, &exact, &[open]));
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: class(ctx.db, "A"),
            index: 0,
        },
        Nullability::Unknown,
    );
    assert!(exact_method_ref_meets(&ctx, &exact, &[param]));
}

#[test]
fn lambda_result_constraints_skip_null_and_functional_leaves_keep_nested_calls_and_reject_unknowns()
{
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::{LambdaResult, NestedCall};
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f() { g(x -> { if (x) return null; if (x) return y -> y; if (x) return C::f; return get(); }); g(x -> 1); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let body = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Lambda { body, .. }
                if matches!(ctx.bwsm.body.exprs[*body], Expr::Block { .. }) =>
            {
                Some(*body)
            }
            _ => None,
        })
        .unwrap();
    let null = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::Null) => {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    let get = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Call { method_name, .. } if method_name == "get" => Some(id),
            _ => None,
        })
        .unwrap();
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let unit = Type::new_unit(ctx.db);
    ctx.in_progress.record_expr(
        null,
        InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable)),
    );
    assert!(lambda_results(&ctx, body, AttributionMode::Normal).is_none());
    ctx.in_progress.record_expr(get, InferTy::Resolved(int));
    assert!(
        matches!(lambda_results(&ctx,body,AttributionMode::Normal).unwrap().as_slice(),[LambdaResult::Type(ty)] if *ty==int)
    );
    let nested = NestedCall {
        call: get,
        owner: class(ctx.db, "C"),
        declared_bounds: vec![],
        pairs: vec![],
        joined: vec![],
        ret: unit,
        throws: vec![],
        exact: vec![],
        recorded: vec![],
        pending: vec![],
    };
    ctx.nested_calls.insert(get, nested);
    assert!(
        matches!(lambda_results(&ctx,body,AttributionMode::Normal).unwrap().as_slice(),[LambdaResult::Call(call)] if call.call==get)
    );
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Literal(lit) if !matches!(lit.kind, vlie_hir_queries::LiteralKind::Null) => {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    assert!(
        matches!(lambda_results(&ctx,literal,AttributionMode::Normal).unwrap().as_slice(),[LambdaResult::Type(ty)] if *ty==int)
    );
    let fresh = ctx.table.fresh_var();
    ctx.in_progress.record_expr(literal, fresh);
    assert!(lambda_results(&ctx, literal, AttributionMode::Normal).is_none());
}

#[test]
fn anonymous_constructor_echo_emits_for_nondiamond_anonymous_creation_only() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let (mut fixture, file) = TestDb::single_java(
        "class C<T> { C(int n) {} void f() { new C<String>(1) {}; new C<>(1) {}; new C<String>(1); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 1);
    let creations: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::NewAnonymous { args, .. } | Expr::New { args, .. } => Some((id, args.to_vec())),
            _ => None,
        })
        .collect();
    assert_eq!(creations.len(), 3);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    for (creation, args) in &creations {
        report_anonymous_constructor_echo(&mut ctx, *creation, "C", args, &[int]);
    }
    let [reported] = ctx.in_progress.diagnostics.as_slice() else {
        panic!("exactly one constructor echo");
    };
    assert_eq!(
        reported.kind,
        DiagnosticKind::AnonymousClassConstructorNotFound
    );
    assert_eq!(
        reported
            .args
            .iter()
            .map(|arg| arg.as_str())
            .collect::<Vec<_>>(),
        vec!["int", "C"]
    );
    assert_eq!(reported.range, ctx.creation_head_range(creations[0].0));
}

#[test]
fn nested_unknown_argument_parts_preserve_strict_phase_and_known_constructor() {
    use vlie_type_model::TypeArg;
    let (mut fixture, file) = TestDb::single_java("class Box<T> {} class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let box_id = class(ctx.db, "Box");
    let error = Type::new_error(ctx.db);
    let nested = applied(ctx.db, box_id, vec![TypeArg::Invariant(error)]);
    let (phase, replaced) = unknown_types(&ctx, &[nested, nested], &[true, true], false).unwrap();
    assert_eq!(phase, Phase::Strict);
    assert_ne!(replaced[0], replaced[1]);
    for ty in replaced {
        assert!(
            matches!(ty.kind(ctx.db),TypeKind::Applied {base,args,..} if *base==box_id&&matches!(args.as_ref(),[TypeArg::Invariant(t)] if matches!(t.kind(ctx.db),TypeKind::Captured{..})))
        );
    }
}

#[test]
fn explicit_witness_bound_unchecked_requires_raw_conversion_not_missing_types() {
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_type_model::TypeArg;
    let (mut fixture, file) = TestDb::single_java(
        "class Box<T> {} class Value {} class Other {} class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "C");
    let box_id = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let other = applied(ctx.db, class(ctx.db, "Other"), vec![]);
    let raw = applied(ctx.db, box_id, vec![]);
    let bound = applied(ctx.db, box_id, vec![TypeArg::Invariant(value)]);
    let mut method = candidate(ctx.db, owner, &[]);
    assert!(!witness_meets_bound_only_unchecked(&ctx, &method, &[raw]));
    method.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![bound]],
        rigid_params: None,
    });
    assert!(witness_meets_bound_only_unchecked(&ctx, &method, &[raw]));
    assert!(!witness_meets_bound_only_unchecked(&ctx, &method, &[bound]));
    assert!(!witness_meets_bound_only_unchecked(&ctx, &method, &[other]));
    assert!(!witness_meets_bound_only_unchecked(&ctx, &method, &[]));
    assert!(!witness_meets_bound_only_unchecked(
        &ctx,
        &method,
        &[raw, raw]
    ));
    assert!(!witness_meets_bound_only_unchecked(
        &ctx,
        &method,
        &[Type::new_error(ctx.db)]
    ));
    method.type_params.as_mut().unwrap().bounds[0][0] = Type::new_error(ctx.db);
    assert!(!witness_meets_bound_only_unchecked(&ctx, &method, &[raw]));
}

#[test]
fn invalid_lambda_recovers_return_value_type_without_applicability_constraint() {
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::LambdaResult;
    use vlie_type_model::InferTy;
    let (mut fixture, file) =
        TestDb::single_java("class C { void f() { g(x -> { if (x) return; return 1; }); } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let body = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Lambda { body, .. } => Some(*body),
            _ => None,
        })
        .unwrap();
    let value = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    ctx.in_progress.record_expr(value, InferTy::IntLiteral);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert!(
        lambda_results(&ctx, body, AttributionMode::Normal)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        incompatible_lambda_return_values(&ctx, body),
        Some(vec![value])
    );
    assert!(incompatible_lambda_return_values(&ctx, value).is_none());
    assert!(
        matches!(lambda_results(&ctx,body,AttributionMode::Recovery).unwrap().as_slice(),[LambdaResult::Type(ty)] if *ty==int)
    );
}

#[test]
fn explicitly_typed_and_zero_parameter_lambdas_retain_mixed_returns_only_for_recovery() {
    use crate::fixtures::function;
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::LambdaResult;
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f(boolean flag) { g((int x) -> { if(flag) return; return 1; }); h(() -> { if(flag) return; return 2; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Lambda { params, body, .. } => Some((id, params.len(), *body)),
            _ => None,
        })
        .collect();
    assert_eq!(lambdas.len(), 2);
    let literals: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .collect();
    for literal in literals {
        ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    }
    for (lambda, arity, body) in lambdas {
        let params = vec![int; arity];
        let own = function(
            ctx.db,
            None,
            &params,
            Type::new_unit(ctx.db),
            Nullability::NotNull,
        );
        ctx.in_progress.record_expr(lambda, InferTy::Resolved(own));
        let strict =
            explicit_lambda(&ctx, lambda, AttributionMode::Normal).expect("attributed lambda");
        let recovery = explicit_lambda(&ctx, lambda, AttributionMode::Recovery)
            .expect("attributed recovery callback");
        assert_eq!(strict.params, Some(params.clone()), "arity {arity}");
        assert_eq!(recovery.params, Some(params), "arity {arity}");
        assert!(strict.results.is_empty(), "arity {arity}");
        assert!(
            incompatible_lambda_return_values(&ctx, body).is_some(),
            "arity {arity}"
        );
        assert!(
            matches!(recovery.results.as_slice(),[LambdaResult::Type(ty)] if *ty==int),
            "arity {arity}"
        );
    }
}

#[test]
fn falling_through_value_lambda_has_only_recovery_result_constraints() {
    use crate::fixtures::function;
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::LambdaResult;
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java(
        "class C { <T> T call(Object f) { return null; } void f(boolean flag) { call((int x) -> { if(flag) return 1; }); call((int x) -> { if(flag) return 2; else return 3; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 1);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let mut lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Lambda { body, .. } => Some((id, *body)),
            _ => None,
        })
        .collect();
    lambdas.sort_by_key(|(id, _)| ctx.expr_position(*id));
    assert_eq!(lambdas.len(), 2);
    let literals: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .collect();
    for literal in literals {
        ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    }
    for (index, (lambda, body)) in lambdas.into_iter().enumerate() {
        let own = function(
            ctx.db,
            None,
            &[int],
            Type::new_unit(ctx.db),
            Nullability::NotNull,
        );
        ctx.in_progress.record_expr(lambda, InferTy::Resolved(own));
        let normal = explicit_lambda(&ctx, lambda, AttributionMode::Normal).unwrap();
        let recovery = explicit_lambda(&ctx, lambda, AttributionMode::Recovery).unwrap();
        assert_eq!(normal.results.len(), if index == 0 { 0 } else { 2 });
        assert_eq!(recovery.results.len(), if index == 0 { 1 } else { 2 });
        assert!(
            recovery
                .results
                .iter()
                .all(|r| matches!(r,LambdaResult::Type(ty) if *ty==int))
        );
        assert_eq!(
            vlie_inference_functional::reference_targets::lambda_block_return_value_type(
                &mut ctx, body
            ),
            (index != 0).then_some(InferTy::Resolved(int))
        );
    }
}

#[test]
fn shown_arguments_preserves_functional_and_null_syntax_and_renders_other_types() {
    use vlie_hir_queries::Expr;
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f(boolean flag) { g(1, null, x -> x, C::f, flag ? C::f : C::f, flag ? x -> x : x -> x, absent); } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let args = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == "g" => Some(args),
            _ => None,
        })
        .expect("argument list");
    assert_eq!(args.len(), 7);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let error = Type::new_error(ctx.db);
    let printer = ctx.type_printer();
    assert_eq!(
        shown_arguments_with(
            &ctx,
            &printer,
            args,
            &[int, error, error, error, error, error, error]
        ),
        format!(
            "int, null, lambda, ::f, ::f, lambda, {}",
            printer.display_type(error)
        )
    );
}
