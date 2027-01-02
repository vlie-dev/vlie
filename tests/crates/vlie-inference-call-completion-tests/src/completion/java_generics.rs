// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn java_generic_call_in_argument_position_keeps_its_context_unless_result_is_ground() {
    with_body(
        "class A {} class C { void test(A x) { outer(id(x)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let candidate = generic_candidate(ctx, None);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("generic call");
            assert!(ctx.nested_calls.contains_key(&expr));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(result.type_args.len(), 1);
            let primitive = Type::new_primitive(ctx.db, PrimitiveType::Boolean);
            let candidate = generic_candidate(ctx, Some(primitive));
            ctx.nested_calls.remove(&expr);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("generic call");
            assert_eq!(result.ty, InferTy::Resolved(primitive));
            assert_eq!(result.type_args.len(), 1);
            assert!(ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn java_generic_standalone_call_publishes_the_inferred_arguments() {
    with_body(
        "class A {} class C { void test(A x) { id(x); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let candidate = generic_candidate(ctx, None);
            let inferred = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved invocation result")
            };
            assert_eq!(ret.kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.denotable, vec![true]);
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_generic_call_infers_callback_output_after_plain_input() {
    with_body(
        "class A {} class B {} interface Mapper<T, R> { R apply(T x); } class C { void test(A a, \
            B b) { map(a, x -> b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "map");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let mapper = class(ctx, "Mapper");
            let TypeKind::Applied { base, .. } = *mapper.kind(ctx.db) else {
                panic!("mapper class")
            };
            let owner = owner(ctx);
            let input = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner, index: 0 },
                Nullability::Unknown,
            );
            let output = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner, index: 1 },
                Nullability::Unknown,
            );
            let formal = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([
                        vlie_type_model::TypeArg::Invariant(input),
                        vlie_type_model::TypeArg::Invariant(output),
                    ]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            let shape = function(ctx, None, &[input, formal], output, Nullability::NotNull);
            let mut candidate = function_invoke_candidate(ctx, shape, vec![input, formal], output);
            candidate.method_name = "map".into();
            candidate.type_params = Some(OwnTypeParams {
                owner,
                names: Box::new(["T".into(), "R".into()]),
                bounds: vec![Vec::new(), Vec::new()],
                rigid_params: None,
            });
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[1]] else {
                panic!("lambda")
            };
            seed(ctx, args[0], a);
            seed(ctx, body, b);
            let error = Type::new_error(ctx.db);
            let inferred = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a, error],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved return")
            };
            assert_eq!(ret.kind(ctx.db), b.kind(ctx.db));
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), b.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.attributed_lambdas.contains_key(&args[1]));
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), b.kind(ctx.db));
            let parameter = crate::setup::binding(ctx, "x");
            let Some(InferTy::Resolved(parameter_type)) = ctx.binding_types.get(&parameter) else {
                panic!("attributed callback binding")
            };
            assert_eq!(parameter_type.kind(ctx.db), a.kind(ctx.db));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_generic_target_contradiction_reports_once_and_does_not_publish_recovery_type() {
    with_body(
        "class A {} class B {} class C { B test(A x) { return id(x); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], a);
            let candidate = generic_candidate(ctx, None);
            ctx.push_expected(Expected::Type(InferTy::Resolved(b)));
            let inferred = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            assert_eq!(inferred.ty, ctx.error_ty());
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds
            );
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(expr)
            );
            ctx.in_progress.diagnostics.clear();
            let recovering = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::NoneApplies,
            )
            .expect("recovery invocation");
            assert_eq!(recovering.ty, ctx.error_ty());
            assert!(ctx.in_progress.diagnostics.is_empty());
            ctx.pop_expected();
        },
    );
}

#[test]
fn java_generic_declared_bound_violation_remains_distinct_from_recovery() {
    with_body(
        "class A {} class B {} class C { void test(B x) { id(x); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], b);
            let mut candidate = generic_candidate(ctx, None);
            candidate
                .type_params
                .as_mut()
                .expect("generic candidate")
                .bounds = vec![vec![a]];
            java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[b],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
            );
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            ctx.in_progress.diagnostics.clear();
            let recovered = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[b],
                &args,
                Applicability::NoneApplies,
            )
            .expect("generic recovery");
            assert_eq!(recovered.ty, ctx.error_ty());
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
        },
    );
}

#[test]
fn java_generic_self_cyclic_callback_uses_default_input_before_its_output() {
    with_body(
        "class A {} interface Unary<T> { T apply(T x); } \
         class C { void test(A a) { run(x -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let unary = class(ctx, "Unary");
            let TypeKind::Applied { base, .. } = *unary.kind(ctx.db) else {
                panic!("Unary class")
            };
            let mut candidate = generic_candidate(ctx, None);
            let variable = candidate.params[0];
            let formal = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([vlie_type_model::TypeArg::Invariant(variable)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            candidate.params = vec![formal];
            candidate.method_name = "run".into();
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[0]] else {
                panic!("lambda")
            };
            seed(ctx, body, a);
            let error = Type::new_error(ctx.db);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            let object_id = vlie_declaration_index::workspace_type_index(ctx.db)
                .lookup("java.lang", "Object")[0];
            let is_object = |ty: Type<'_>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == object_id);
            assert!(matches!(result.ty, InferTy::Resolved(ty) if is_object(ty)));
            assert!(is_object(result.type_args[0]));
            let x = crate::setup::binding(ctx, "x");
            assert!(
                matches!(ctx.binding_types.get(&x), Some(InferTy::Resolved(ty)) if is_object(*ty))
            );
            assert!(ctx.attributed_lambdas.contains_key(&args[0]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_generic_dependency_order_attributes_producer_before_earlier_mapper() {
    with_body(
        "class A {} class B {} interface Mapper<T,R> { R apply(T x); } \
         interface Source<T> { T get(A y); } class C { void test(A a, B b) \
         { map(x -> b, y -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "map");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let owner = owner(ctx);
            let variable = |index| {
                Type::new(
                    ctx.db,
                    TypeKind::TypeParam { owner, index },
                    Nullability::Unknown,
                )
            };
            let (input, output) = (variable(0), variable(1));
            let applied = |name, type_args: Vec<_>| {
                let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: type_args
                            .into_iter()
                            .map(vlie_type_model::TypeArg::Invariant)
                            .collect(),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let formals = vec![
                applied("Mapper", vec![input, output]),
                applied("Source", vec![input]),
            ];
            let signature = function(ctx, None, &formals, output, Nullability::NotNull);
            let mut candidate = function_invoke_candidate(ctx, signature, formals, output);
            candidate.method_name = "map".into();
            candidate.type_params = Some(OwnTypeParams {
                owner,
                names: Box::new(["T".into(), "R".into()]),
                bounds: vec![Vec::new(), Vec::new()],
                rigid_params: None,
            });
            for (arg, result) in [(args[0], b), (args[1], a)] {
                let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[arg] else {
                    panic!("lambda")
                };
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, error],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            assert!(
                matches!(result.ty, InferTy::Resolved(ret) if ret.kind(ctx.db) == b.kind(ctx.db))
            );
            assert_eq!(result.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(result.type_args[1].kind(ctx.db), b.kind(ctx.db));
            let parameter = crate::setup::binding(ctx, "x");
            assert!(
                matches!(ctx.binding_types.get(&parameter), Some(InferTy::Resolved(ty))
                if ty.kind(ctx.db) == a.kind(ctx.db))
            );
            assert!(
                args.iter()
                    .all(|arg| ctx.attributed_lambdas.contains_key(arg))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_generic_varargs_callback_mismatch_names_instantiated_formal() {
    with_body(
        "class A {} class B {} interface Fn<T,R> { R apply(T x); } \
         class C { void test(A a, B b) { run(a, x -> a, y -> b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let mut candidate = generic_candidate(ctx, Some(ctx.unit_type()));
            let variable = candidate.params[0];
            let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Fn")[0];
            let functional = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([
                        vlie_type_model::TypeArg::Invariant(variable),
                        vlie_type_model::TypeArg::Invariant(a),
                    ]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            candidate.params.push(Type::new(
                ctx.db,
                TypeKind::Array(functional),
                Nullability::NotNull,
            ));
            candidate.varargs = true;
            candidate.method_name = "run".into();
            seed(ctx, args[0], a);
            for (arg, result) in [(args[1], a), (args[2], b)] {
                let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[arg] else {
                    panic!("lambda")
                };
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a, error, error],
                &args,
                Applicability::Applies,
            )
            .expect("generic invocation");
            let diagnostic = ctx
                .in_progress
                .diagnostics
                .iter()
                .find(|diag| diag.kind == vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch)
                .expect("J11003");
            assert_eq!(diagnostic.args[0].as_str(), "3");
            assert!(!diagnostic.args[2].is_empty());
            assert!(!diagnostic.message().contains("<error>"));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
        },
    );
}

#[test]
fn java_non_diamond_constructor_inference_ignores_enclosing_target() {
    with_body(
        "class A {} class B {} class Box { <T> Box(T x) {} } \
         class C { void test(A a) { new Box(a); } }",
        Language::Java,
        |ctx| {
            let (creation, args) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::New {
                        args,
                        diamond: false,
                        ..
                    } => Some((id, args.to_vec())),
                    _ => None,
                })
                .expect("ordinary construction");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let mut candidate = generic_candidate(ctx, None);
            candidate.method_name = vlie_item_tree::CONSTRUCTOR_NAME.into();
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(InferTy::Resolved(b)));
            let inferred = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                creation,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("constructor inference");
            ctx.pop_expected();
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&creation].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&creation));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_diamond_constructor_inference_uses_expected_class_parameter() {
    with_body(
        "class A {} class Box<T> { Box() {} } class C { void test() { new Box<>(); } }",
        Language::Java,
        |ctx| {
            let (creation, args) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::New {
                        args,
                        diamond: true,
                        ..
                    } => Some((id, args.to_vec())),
                    _ => None,
                })
                .expect("diamond construction");
            let a = class(ctx, "A");
            let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Box")[0];
            let mut candidate = generic_candidate(ctx, None);
            let variable = candidate.params[0];
            let box_type = |ty| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([vlie_type_model::TypeArg::Invariant(ty)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let ret = box_type(variable);
            let expected = box_type(a);
            let shape = function(ctx, None, &[], ret, Nullability::NotNull);
            let own = candidate.type_params.take();
            candidate = function_invoke_candidate(ctx, shape, Vec::new(), ret);
            candidate.type_params = own;
            candidate.method_name = vlie_item_tree::CONSTRUCTOR_NAME.into();
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                creation,
                &candidate,
                &[],
                &args,
                Applicability::Applies,
            )
            .expect("diamond inference");
            ctx.pop_expected();
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let InferTy::Resolved(ty) = inferred.ty else {
                panic!("resolved diamond result");
            };
            assert!(
                matches!(ty.kind(ctx.db), TypeKind::Applied { base: actual, args, .. }
                if *actual == base && matches!(args.as_ref(),
                    [vlie_type_model::TypeArg::Invariant(arg)] if arg.kind(ctx.db) == a.kind(ctx.db)))
            );
            assert!(!ctx.in_progress.method_type_args.contains_key(&creation));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_generic_unchecked_argument_completes_erased_result_in_argument_position() {
    with_body(
        "class Box<T> {} class C { void test(Box box) { outer(id(box)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let raw = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *raw.kind(ctx.db) else {
                panic!("Box class");
            };
            let mut candidate = generic_candidate(ctx, None);
            let variable = candidate.params[0];
            let formal = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([vlie_type_model::TypeArg::Invariant(variable)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            candidate.params = vec![formal];
            seed(ctx, args[0], raw);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[raw],
                &args,
                Applicability::Applies,
            )
            .expect("unchecked generic call");
            assert!(vlie_inference_receiver_lookup::call_site::invocation_is_unchecked(ctx, expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert_eq!(ctx.in_progress.method_type_args[&expr].1, result.type_args);
            let object_id = vlie_declaration_index::workspace_type_index(ctx.db)
                .lookup("java.lang", "Object")[0];
            assert!(matches!(result.ty, InferTy::Resolved(ty)
                if matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == object_id)));
        },
    );
}
