// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, Pat};
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, CompletionMode, KotlinCompletionMode,
};
use vlie_inference_expression_disambiguation::callback_candidate_filtering;
use vlie_inference_overload_applicability::call_constraints::Problem;
use vlie_inference_receiver_lookup::callback_signatures::Callback;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, InferVarFlavour, Nullability, Type, TypeKind};

use super::{context, expression, function, nominal};

fn assert_context_bindings(source: &str, ordinary_already_bound: bool) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let lambda = expression(&ctx, |expr| {
        matches!(
            expr,
            Expr::Lambda {
                signature: Some(_),
                ..
            }
        )
    });
    let Expr::Lambda {
        params,
        signature: Some(signature),
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        panic!("function has a written signature")
    };
    assert_eq!(signature.context_params.len(), 2);
    assert_eq!(params.len(), 1);
    let binding = |pattern| match ctx.bwsm.body.pats[pattern] {
        Pat::Bind { binding, .. } => binding,
        _ => panic!("parameter pattern binds a name"),
    };
    let known = binding(signature.context_params[0].0);
    let unresolved = binding(signature.context_params[1].0);
    let ordinary = binding(params[0]);
    assert_ne!(ordinary, known);
    assert_ne!(ordinary, unresolved);
    let expected = InferTy::Resolved(nominal(&ctx, "Known"));
    let error = ctx.error_ty();
    let original_ordinary = ordinary_already_bound.then(|| ctx.error_ty());
    if let Some(ty) = &original_ordinary {
        ctx.binding_types.insert(ordinary, ty.clone());
    }
    callback_candidate_filtering::bind_lambda_context_params::<InferenceWalk>(&mut ctx, lambda);
    assert_eq!(ctx.binding_types.get(&known), Some(&expected));
    assert_eq!(ctx.binding_types.get(&unresolved), Some(&error));
    assert_eq!(ctx.binding_types.get(&ordinary), original_ordinary.as_ref());
    assert_eq!(
        ctx.binding_types.len(),
        2 + usize::from(ordinary_already_bound)
    );
}

#[test]
fn review_anonymous_function_binds_written_context_types_only() {
    assert_context_bindings(
        "class Known\nclass Ordinary\nfun use() {\n    val callback = context(value: Known, missing: Absent) fun (ordinary: Ordinary) { value }\n}",
        false,
    );
}

#[test]
fn review_named_local_function_binds_context_types_without_overwriting_positional_binding() {
    assert_context_bindings(
        "class Known\nclass Ordinary\nfun use() {\n    context(value: Known, missing: Absent)\n    fun callback(ordinary: Ordinary) { value }\n}",
        true,
    );
}

#[derive(Clone, Copy)]
enum OutputBounds {
    Upper,
    Agreeing,
    ConflictingUppers,
    ConflictingEquality,
    NonEnclosing,
}

fn assert_function_output_bound(case: OutputBounds) {
    let (mut db, file) = TestDb::single_kotlin(
        "fun <R> relay(block: () -> R): R = block()\nfun use() { side(); outer { relay { { x -> x } } } }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 1);
    let call_named = |name| {
        expression(
            &ctx,
            |expr| matches!(expr, Expr::Call { method_name, .. } if method_name == name),
        )
    };
    let outer = call_named("outer");
    let sibling = call_named("side");
    let relay = call_named("relay");
    assert!(ctx.encloses(outer, relay));
    assert!(!ctx.encloses(sibling, relay));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[relay] else {
        panic!("relay call")
    };
    let [lambda] = args.as_ref() else {
        panic!("one callback argument")
    };
    let lambda = *lambda;
    assert!(matches!(ctx.bwsm.body.exprs[lambda], Expr::Lambda { .. }));

    let enclosing = ctx.pcla.variable(outer, 0);
    let separate = ctx.pcla.variable(sibling, 0);
    let output = ctx.pcla.variable(relay, 0);
    let open = |id| {
        Type::new(
            ctx.db,
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        )
    };
    let nested = function(&ctx, None, &[open(enclosing)], open(enclosing), false);
    let conflicting = function(&ctx, None, &[], open(enclosing), false);
    let non_enclosing = function(&ctx, None, &[open(separate)], open(separate), false);
    let owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        file.file_id(ctx.db),
        &ItemLoc::top_level(0),
        0,
        "relay",
    );
    let r = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let callback = Callback {
        arg: lambda,
        param: function(&ctx, None, &[], r, false),
        has_inputs: true,
    };
    let (constraints, expected) = match case {
        OutputBounds::Upper => (vec![(BoundKind::Upper, nested)], Some(nested)),
        OutputBounds::Agreeing => (
            vec![(BoundKind::Upper, nested), (BoundKind::Equal, nested)],
            Some(nested),
        ),
        OutputBounds::ConflictingUppers => (
            vec![(BoundKind::Upper, nested), (BoundKind::Upper, conflicting)],
            None,
        ),
        OutputBounds::ConflictingEquality => (
            vec![(BoundKind::Equal, nested), (BoundKind::Equal, conflicting)],
            None,
        ),
        OutputBounds::NonEnclosing => (vec![(BoundKind::Upper, non_enclosing)], None),
    };
    let recorded = constraints
        .into_iter()
        .map(|(kind, ty)| {
            (
                output,
                Bound {
                    kind,
                    ty,
                    source: BoundSource::Receiver,
                },
            )
        })
        .collect();
    let problem = Problem {
        call: Some(relay),
        owner,
        declared_bounds: vec![vec![]],
        pairs: vec![],
        return_target: None,
        recorded,
        exact: vec![],
        mode: CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
        exceptions: Default::default(),
    };
    let result =
        callback_candidate_filtering::partial_instantiation(&ctx, &problem, r, &[callback], &[]);
    assert_eq!(result.types, vec![expected]);
    assert!(result.input_fixations.is_empty());
    assert!(result.input_aliases.is_empty());
    assert!(ctx.pcla.bounds(output).next().is_none());
}

#[test]
fn review_postponed_output_preserves_enclosing_function_upper_bound() {
    assert_function_output_bound(OutputBounds::Upper);
}

#[test]
fn review_postponed_output_preserves_agreeing_function_upper_and_equality_bounds() {
    assert_function_output_bound(OutputBounds::Agreeing);
}

#[test]
fn review_postponed_output_does_not_pick_between_conflicting_function_bounds() {
    assert_function_output_bound(OutputBounds::ConflictingUppers);
    assert_function_output_bound(OutputBounds::ConflictingEquality);
}

#[test]
fn review_postponed_output_rejects_function_containing_separate_call_variable() {
    assert_function_output_bound(OutputBounds::NonEnclosing);
}
