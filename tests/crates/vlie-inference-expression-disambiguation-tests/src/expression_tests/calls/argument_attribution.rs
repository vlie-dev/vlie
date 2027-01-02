// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn literal_argument_approximation_uses_compatible_reference_input_types_only() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass Int\nclass Byte\nclass Short\nclass Long\nclass Float\nclass Double\nclass Boolean");
    let (file, _) = db.add_kotlin("fun ref(x:Int):Int = x\nfun use() { integers(1, ::ref, { x:Int -> x }); longs(1L, ::ref); floats(1f, ::ref); doubles(1.0, ::ref) }");
    db.seal_workspace();
    let ctx = context(&db, file, 1);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "integers"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("", &["candidate"]),
    );
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let independent = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::NotNull,
    );
    let unit = ctx.unit_type();
    let callback = function(&ctx, Some(parameter), &[], unit, false);
    for (literal, accepted_primitive, expect_conversion) in [
        (InferTy::IntLiteral, PrimitiveType::Byte, true),
        (InferTy::IntLiteral, PrimitiveType::Short, true),
        (InferTy::IntLiteral, PrimitiveType::Long, true),
        (InferTy::IntLiteral, PrimitiveType::Float, false),
        (InferTy::IntLiteral, PrimitiveType::Boolean, false),
        (InferTy::LongLiteral, PrimitiveType::Long, true),
        (InferTy::LongLiteral, PrimitiveType::Int, false),
        (InferTy::FloatLiteral, PrimitiveType::Float, true),
        (InferTy::FloatLiteral, PrimitiveType::Double, false),
        (InferTy::DoubleLiteral, PrimitiveType::Double, true),
        (InferTy::DoubleLiteral, PrimitiveType::Float, false),
    ] {
        let (call_name, primitive) = match literal {
            InferTy::IntLiteral => ("integers", PrimitiveType::Int),
            InferTy::LongLiteral => ("longs", PrimitiveType::Long),
            InferTy::FloatLiteral => ("floats", PrimitiveType::Float),
            InferTy::DoubleLiteral => ("doubles", PrimitiveType::Double),
            _ => unreachable!("numeric case"),
        };
        let call = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == call_name),
        );
        let Expr::Call {
            args: literal_args, ..
        } = &ctx.bwsm.body.exprs[call]
        else {
            panic!("literal call")
        };
        let default = ctx.value_type(primitive);
        let accepted = ctx.value_type(accepted_primitive);
        let reference = function(&ctx, Some(accepted), &[], unit, false);
        let callback_ty = InferTy::Resolved(reference);
        let mut actual = [default, reference];
        qualified_call_candidates::type_literals_by_references(
            &ctx,
            &[parameter, callback],
            &literal_args[..2],
            &[literal, callback_ty],
            &mut actual,
        );
        assert_eq!(
            actual[0],
            if expect_conversion { accepted } else { default },
            "{accepted_primitive:?}"
        );
        assert_eq!(actual[1], reference);
    }
    let byte = ctx.value_type(PrimitiveType::Byte);
    let int = ctx.value_type(PrimitiveType::Int);
    let reference = function(&ctx, None, &[byte], unit, false);
    let unrelated = function(&ctx, None, &[independent], unit, false);
    let mut actual = [int, reference, reference];
    qualified_call_candidates::type_literals_by_references(
        &ctx,
        &[parameter, unrelated, callback],
        args,
        &[
            InferTy::IntLiteral,
            InferTy::Resolved(reference),
            InferTy::Resolved(reference),
        ],
        &mut actual,
    );
    assert_eq!(
        actual[0], int,
        "lambda arguments do not supply callable-reference evidence"
    );
}

#[test]
fn coverage_call_argument_types_preserve_constants_and_normalize_only_spreads() {
    use vlie_inference_expression_disambiguation::operator_argument_types;

    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass Int\nclass IntArray\nclass Boolean");
    let (file, _) = db.add_kotlin("fun use(array: IntArray) { call(1, *array, array, true) }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let args = args.clone();
    assert!(matches!(ctx.bwsm.body.exprs[args[1]], Expr::Spread(_)));
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let raw = Type::new(ctx.db, TypeKind::Array(int), Nullability::NotNull);
    let array_class = vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "IntArray")
        .expect("declared array class");
    let kotlin_array =
        vlie_test_mocks::inference::nominal(ctx.db, array_class, Nullability::NotNull);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    ctx.in_progress.record_expr(args[0], InferTy::IntLiteral);
    ctx.in_progress.record_expr(args[1], InferTy::Resolved(raw));
    ctx.in_progress.record_expr(args[2], InferTy::Resolved(raw));
    ctx.in_progress
        .record_expr(args[3], InferTy::Resolved(bool_ty));
    let constant = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    ));
    assert_eq!(
        operator_argument_types::argument_types(&ctx, &args),
        vec![
            constant.clone(),
            InferTy::Resolved(raw),
            InferTy::Resolved(raw),
            InferTy::Resolved(bool_ty)
        ]
    );
    assert_eq!(
        qualified_call_candidates::argument_types(&ctx, &args),
        vec![
            constant,
            InferTy::Resolved(kotlin_array),
            InferTy::Resolved(raw),
            InferTy::Resolved(bool_ty)
        ]
    );
    ctx.in_progress
        .record_expr(args[1], InferTy::Resolved(kotlin_array));
    assert_eq!(
        qualified_call_candidates::argument_types(&ctx, &args[1..2]),
        vec![InferTy::Resolved(kotlin_array)]
    );
    assert!(operator_argument_types::argument_types(&ctx, &[]).is_empty());
    assert!(qualified_call_candidates::argument_types(&ctx, &[]).is_empty());
}

#[test]
fn coverage_java_operator_and_call_inputs_keep_declared_literal_types() {
    use vlie_inference_expression_disambiguation::operator_argument_types;

    let (mut db, file) = TestDb::single_java("class Test { void use() { call(1, true); } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let args = args.clone();
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    ctx.in_progress.record_expr(args[0], InferTy::IntLiteral);
    ctx.in_progress
        .record_expr(args[1], InferTy::Resolved(boolean));
    let expected = vec![InferTy::IntLiteral, InferTy::Resolved(boolean)];
    assert_eq!(
        operator_argument_types::argument_types(&ctx, &args),
        expected
    );
    assert_eq!(
        qualified_call_candidates::argument_types(&ctx, &args),
        expected
    );
}

#[test]
fn coverage_spread_known_argument_uses_element_for_vararg_candidate() {
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass Int\nclass IntArray\nclass Boolean\nclass BooleanArray");
    let (file, _) = db.add_kotlin("fun ints(vararg a:Int) {}\nfun use(a:IntArray) { ints(*a) }");
    db.seal_workspace();
    let ctx = context(&db, file, 1);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let declaration = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 0,
    };
    let candidate = Candidate::of(&ctx, &declaration, Site::ImplicitSelf).expect("vararg function");
    let int = ctx.value_type(PrimitiveType::Int);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let raw = |element| Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull);
    assert!(callback_candidate_filtering::candidate_fits_known_args(
        &ctx,
        &candidate,
        args,
        &[Some(raw(int))]
    ));
    assert!(!callback_candidate_filtering::candidate_fits_known_args(
        &ctx,
        &candidate,
        args,
        &[Some(raw(bool_ty))]
    ));
}

#[test]
fn coverage_more_local_function_value_records_argument_targets_only_when_requested() {
    use vlie_hir_queries::Pat;
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) =
        TestDb::single_kotlin("class A\nclass B\nfun use(value:(A)->B, a:A) { value(a) }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let args = args.clone();
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[ctx.bwsm.body.params[0]] else {
        panic!("binding")
    };
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let ty = function(&ctx, None, &[a], b, false);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));
    let value = Reached::declared(ResolvedName::Local(binding));
    let candidates =
        bare_call_priority::mapped_candidates_by_shape::<InferenceWalk>(&ctx, at, &args, &value);
    let [candidate] = candidates.as_slice() else {
        panic!("function value candidate")
    };
    assert_eq!(candidate.name, value.name);
    assert_eq!(candidate.params, vec![a]);
    assert_eq!(candidate.result.probe(), b);
    assert!(!ctx.record_lowering_facts);
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx, at, candidate, &args, None, None,
    );
    assert!(!ctx.kotlin_invocations.contains_key(&at));
    assert!(!ctx.call_arg_targets.contains_key(&at));
    ctx.record_lowering_facts = true;
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx, at, candidate, &args, None, None,
    );
    assert!(!ctx.kotlin_invocations.contains_key(&at));
    assert_eq!(ctx.call_arg_targets.get(&at), Some(&vec![(args[0], a)]));
}

#[test]
fn coverage_more_lowering_retains_named_parameter_declaration_order_and_suspend_flag() {
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nsuspend fun pack(first:A, second:B):A=first\nsuspend fun use(a:A,b:B) { pack(second=b, first=a) }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    ctx.record_lowering_facts = true;
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let args = args.clone();
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let declared = Reached::declared(ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 2,
    });
    let candidates =
        bare_call_priority::mapped_candidates_by_shape::<InferenceWalk>(&ctx, at, &args, &declared);
    let [candidate] = candidates.as_slice() else {
        panic!("named candidate")
    };
    assert_eq!(candidate.params, vec![b, a]);
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx, at, candidate, &args, None, None,
    );
    let fact = ctx
        .kotlin_invocations
        .get(&at)
        .expect("lowering invocation");
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("source facade");
    assert_eq!(fact.member, (facade, 2));
    assert_eq!(
        fact.signature_parameters.as_deref(),
        Some([a, b].as_slice())
    );
    assert!(fact.suspend);
    assert!(!fact.is_constructor);
    assert!(!fact.awaits_completion);
    assert_eq!(fact.vararg_element, None);
    assert_eq!(fact.extension_receiver, None);
    assert_eq!(
        ctx.call_arg_targets.get(&at),
        Some(&vec![(args[0], b), (args[1], a)])
    );
}
