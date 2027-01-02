// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::application_diagnostics as diagnostics;
use attribution::functional_targets as targets;
use diagnostics::CallDiagnosisOps;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_hir_queries::ReturnScope;
use vlie_inference_context::context::LambdaReturnFrame;
use vlie_inference_context::state::{
    Applicability, CallDiagnosis, Candidate, CandidateResult, OwnTypeParams, TypeArgFit,
};
use vlie_name_resolution::ResolvedName;

fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    params: Vec<Type<'db>>,
    varargs: bool,
) -> Candidate<'db> {
    Candidate {
        name: ResolvedName::Error,
        method_name: "call".into(),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: CandidateResult::declared(Type::new_unit(ctx.db)),
        varargs,
        polymorphic_signature: false,
        throws: vec![],
        thrown: vec![],
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: None,
        extended: None,
    }
}

#[test]
fn branch_expected_argument_targets_expand_varargs_and_preserve_spread_array() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f(a:IntArray) { call(1,2,*a,3) }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let int = int(db);
    let array = Type::new(db, TypeKind::Array(int), Nullability::NotNull);
    let varargs = candidate(&ctx, vec![int, array], true);
    assert_eq!(
        targets::expected_per_argument(&ctx, &varargs, args, &[]),
        [Some(int), Some(int), Some(array), Some(int)]
    );
    let fixed = candidate(&ctx, vec![int, array], false);
    assert_eq!(
        targets::expected_per_argument(&ctx, &fixed, args, &[]),
        [Some(int), Some(array)]
    );
    let (mut java_fixture, java_file) =
        TestDb::single_java("class T { void f() { call(1,2,3); call(1,new int[0]); } }");
    java_fixture.seal_workspace();
    let java = context(&java_fixture, java_file, 0);
    let db = java.db;
    let integer = super::int(db);
    let array = Type::new(db, TypeKind::Array(integer), Nullability::NotNull);
    let varargs = candidate(&java, vec![integer, array], true);
    for (_, expr) in java.bwsm.body.exprs.iter() {
        let Expr::Call { args, .. } = expr else {
            continue;
        };
        let expected = if args.len() == 3 {
            vec![Some(integer); 3]
        } else {
            vec![Some(integer), Some(array)]
        };
        assert_eq!(
            targets::expected_per_argument(&java, &varargs, args, &[]),
            expected
        );
    }
}

#[test]
fn branch_bottom_lambda_target_changes_descriptor_only_for_proper_contextual_return() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun f() { consume { throw error() }; consume(fun(): Nothing { throw error() }) }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            (matches!(e, Expr::Lambda { .. }) && !ctx.bwsm.is_function_expression(id)).then_some(id)
        })
        .expect("lambda literal");
    let anonymous = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            (matches!(e, Expr::Lambda { .. }) && ctx.bwsm.is_function_expression(id)).then_some(id)
        })
        .expect("anonymous function");
    let never = Type::new_never(db, Nullability::NotNull);
    let actual = function(db, None, &[], never);
    let target = function(db, None, &[], int(db));
    ctx.in_progress
        .expr_tys
        .insert(literal, InferTy::Resolved(actual));
    ctx.in_progress
        .expr_tys
        .insert(anonymous, InferTy::Resolved(actual));
    targets::finish_bottom_lambda_target(&mut ctx, literal, int(db));
    assert_eq!(ctx.recorded_ty(literal), InferTy::Resolved(actual));
    targets::finish_bottom_lambda_target(
        &mut ctx,
        literal,
        function(db, None, &[], Type::new_error(db)),
    );
    assert_eq!(ctx.recorded_ty(literal), InferTy::Resolved(actual));
    targets::finish_bottom_lambda_target(&mut ctx, literal, target);
    assert_eq!(ctx.recorded_ty(literal), InferTy::Resolved(target));
    targets::finish_bottom_lambda_target(
        &mut ctx,
        literal,
        function(db, None, &[], Type::new_unit(db)),
    );
    assert_eq!(ctx.recorded_ty(literal), InferTy::Resolved(target));
    targets::finish_bottom_lambda_target(&mut ctx, anonymous, target);
    assert_eq!(ctx.recorded_ty(anonymous), InferTy::Resolved(actual));
}

#[test]
fn branch_kotlin_sam_target_and_literal_arity_read_interface_descriptor() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun interface One { fun apply(x:Int):Int }\nfun interface Two { fun apply(x:Int,y:Int):Int }\nclass Plain\nfun f() { consume({ it }, { -> 1 }, { x,y -> x }, fun(x: Int): Int = x) }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 3);
    let db = ctx.db;
    let mut lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
        .collect();
    lambdas.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(lambdas.len(), 4);
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).expect("class"),
            vec![],
        )
    };
    let one = ty("One");
    let two = ty("Two");
    let plain = ty("Plain");
    assert_eq!(targets::kotlin_sam_target(&ctx, lambdas[0], 0), None);
    ctx.push_expected(Expected::Type(InferTy::Resolved(one)));
    assert_eq!(
        targets::kotlin_sam_target(&ctx, lambdas[0], 0),
        Some((one, int(db)))
    );
    assert_eq!(targets::kotlin_sam_target(&ctx, lambdas[1], 0), None);
    assert_eq!(
        targets::kotlin_sam_target(&ctx, lambdas[3], 1),
        Some((one, int(db)))
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(two)));
    assert_eq!(
        targets::kotlin_sam_target(&ctx, lambdas[2], 2),
        Some((two, int(db)))
    );
    assert_eq!(targets::kotlin_sam_target(&ctx, lambdas[0], 0), None);
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[0], 0, one),
        Some(true)
    );
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[1], 0, one),
        Some(false)
    );
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[2], 2, two),
        Some(true)
    );
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[0], 0, plain),
        None
    );
    let extension = function(db, Some(int(db)), &[], int(db));
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[3], 1, extension),
        Some(true)
    );
    assert_eq!(
        targets::literal_meets_function_type(&ctx, lambdas[0], 0, extension),
        Some(true)
    );
    assert!(diagnostics::lambda_arity_fits(
        &ctx,
        one,
        function(db, None, &[int(db)], int(db))
    ));
    assert!(!diagnostics::lambda_arity_fits(
        &ctx,
        two,
        function(db, None, &[int(db)], int(db))
    ));
    assert!(!diagnostics::lambda_arity_fits(
        &ctx,
        plain,
        function(db, None, &[int(db)], int(db))
    ));
    assert!(diagnostics::lambda_arity_fits(&ctx, int(db), int(db)));
}

#[test]
fn branch_sam_constructor_uses_written_or_expected_type_arguments() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun interface Action<A,B> { fun run(a:A):B }\nclass Plain\nfun f() {}",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let action = vlie_declaration_index::resolve_type_id(db, "", "Action").expect("Action");
    let plain = vlie_declaration_index::resolve_type_id(db, "", "Plain").expect("Plain");
    let integer = int(db);
    let long = Type::new_primitive(db, P::Long);
    let written = targets::sam_constructor_parameter(&ctx, action, &[integer, long]);
    assert_eq!(written, Some(function(db, None, &[integer], long)));
    let expected = applied(
        db,
        action,
        vec![TypeArg::Invariant(long), TypeArg::Invariant(integer)],
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
    assert_eq!(
        targets::sam_constructor_parameter(&ctx, action, &[]),
        Some(function(db, None, &[long], integer))
    );
    assert_eq!(
        targets::sam_constructor_parameter(&ctx, action, &[integer, long]),
        written
    );
    assert_eq!(targets::sam_constructor_parameter(&ctx, plain, &[]), None);
}

#[test]
fn branch_return_frames_record_local_returns_and_leave_root_returns_to_root() {
    let (mut fixture, file) =
        TestDb::single_kotlin("fun f(): Int { run { return@run 1 }; return 2 }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mut returns: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Return { .. }).then_some(id))
        .collect();
    returns.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(returns.len(), 2);
    let local = InferTy::Resolved(Type::new_primitive(db, P::Long));
    let root = InferTy::Resolved(int(db));
    ctx.return_targets = vec![Some(root.clone())];
    ctx.lambda_return_frames.push(LambdaReturnFrame {
        lambda,
        scope: ReturnScope::KotlinLambda {
            label: None,
            call_label: Some("run".into()),
        },
        target: Expected::Type(local.clone()),
        invocation: None,
        return_exits: vec![],
        returns: vec![],
    });
    assert!(
        matches!(targets::kotlin_return_target(&ctx,returns[0]),Expected::Type(ty) if ty==local)
    );
    assert!(
        matches!(targets::kotlin_return_target(&ctx,returns[1]),Expected::Type(ty) if ty==root)
    );
    assert_eq!(
        targets::record_local_lambda_return(&mut ctx, returns[1], Some(root)),
        None
    );
    assert_eq!(
        targets::record_local_lambda_return(&mut ctx, returns[0], Some(local.clone())),
        Some(lambda)
    );
    let frame = &ctx.lambda_return_frames[0];
    assert_eq!(frame.returns.len(), 1);
    assert!(frame.returns[0].0.is_some());
    assert_eq!(frame.returns[0].1, local);
    assert_eq!(frame.return_exits.len(), 1);
}

#[test]
fn branch_java_lambda_divergence_and_independent_result_exclude_target_dependent_expressions() {
    let (mut fixture, file) = TestDb::single_java(
        "class T { void f() { consume(() -> { throw new Error(); }, () -> {}, (int x) -> 1, x -> 2, () -> call(), () -> { return 3; }); } }",
    );
    fixture.add_java("package java.lang; public class Integer {}");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let mut lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
        .collect();
    lambdas.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(lambdas.len(), 6);
    let body = |id| match ctx.bwsm.body.exprs[id] {
        Expr::Lambda { body, .. } => body,
        _ => panic!("lambda"),
    };
    assert!(
        matches!(targets::lambda_block_divergent_type(&ctx,body(lambdas[0])),Some(InferTy::Resolved(ty)) if ty.is_nothing(db))
    );
    assert_eq!(
        targets::lambda_block_divergent_type(&ctx, body(lambdas[1])),
        None
    );
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        if matches!(expr, Expr::Literal(_)) {
            ctx.in_progress.expr_tys.insert(id, InferTy::IntLiteral);
        }
    }
    let boxed =
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Integer").expect("Integer");
    for (i, expected) in [false, false, true, false, false, true]
        .into_iter()
        .enumerate()
    {
        let Expr::Lambda {
            params,
            param_types,
            body,
            ..
        } = &ctx.bwsm.body.exprs[lambdas[i]]
        else {
            panic!("lambda")
        };
        let result =
            diagnostics::lambda_result_independent_of_target(&ctx, params, param_types, *body);
        if expected {
            assert!(result.is_some_and(
                |ty| matches!(ty.kind(db),TypeKind::Applied{base,..} if *base==boxed)
            ));
        } else {
            assert_eq!(result, None);
        }
    }
}

#[test]
fn branch_fixed_arity_diagnosis_is_suppressed_only_for_failed_generic_invocation() {
    let (mut fixture, file) = TestDb::single_java("class T { void f() { call(null); } }");
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let arg = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let obj = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").expect("Object"),
        vec![],
    );
    let array = Type::new(db, TypeKind::Array(obj), Nullability::NotNull);
    let nongeneric = candidate(&ctx, vec![array], true);
    let mut generic = nongeneric.clone();
    generic.type_params = Some(OwnTypeParams {
        owner: vlie_declaration_index::resolve_type_id(db, "", "T").expect("T"),
        names: Box::new(["A".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    });
    let null = Type::java_null_type(db);
    let failed = InferTy::Resolved(Type::new_error(db));
    let mut diagnosis = CallDiagnosis::none_applies();
    assert!(matches!(
        diagnosis.applicability,
        Applicability::NoneApplies
    ));
    assert!(diagnosis.selected.is_none());
    diagnosis.check_typed(&mut ctx, &[arg], None);
    assert!(ctx.in_progress.diagnostics.is_empty());
    diagnosis = CallDiagnosis::applies(Some(generic.clone()));
    assert!(matches!(diagnosis.applicability, Applicability::Applies));
    assert!(diagnosis.selected.is_some());
    diagnosis.fixed_arity_varargs = Some((generic, vec![null]));
    diagnosis.check_typed(&mut ctx, &[arg], Some(&failed));
    assert!(ctx.in_progress.diagnostics.is_empty());
    diagnosis.check_typed(&mut ctx, &[arg], None);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::InexactVarargsArgument
    );
    ctx.in_progress.diagnostics.clear();
    diagnosis.fixed_arity_varargs = Some((nongeneric, vec![null]));
    diagnosis.check_typed(&mut ctx, &[arg], Some(&failed));
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::InexactVarargsArgument
    );
}

#[test]
fn branch_witness_underscore_retains_declared_variable_and_literal_results_standalone() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Owner<A,B>\nfun f() { call<_, Int>(1); call<Int,Int>(2) }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let mut calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .collect();
    calls.sort_by_key(|&id| ctx.expr_position(id));
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let own = OwnTypeParams {
        owner,
        names: Box::new(["A".into(), "B".into()]),
        bounds: vec![vec![], vec![]],
        rigid_params: None,
    };
    let t = int(db);
    let long = Type::new_primitive(db, P::Long);
    let inferred = diagnostics::kotlin_witness_substitution(&ctx, calls[0], &own, &[long, t]);
    assert!(
        matches!(inferred[0].kind(db),TypeKind::TypeParam{owner:actual,index:0} if *actual==owner)
    );
    assert_eq!(inferred[1], t);
    assert_eq!(
        diagnostics::kotlin_witness_substitution(&ctx, calls[1], &own, &[long, t]),
        [long, t]
    );
    for literal in [
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ] {
        assert!(matches!(
            targets::standalone_result(&ctx, literal),
            InferTy::Resolved(_)
        ));
    }
    assert_eq!(
        targets::standalone_result(&ctx, InferTy::Resolved(t)),
        InferTy::Resolved(t)
    );
}
