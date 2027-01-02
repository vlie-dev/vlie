// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use crate::kotlin_override_signatures::candidate;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::state::{
    Joined, JoinedKind, JoinedLambda, LambdaResult, NestedCall, OwnTypeParams, TypeArgFit,
};
use vlie_inference_functional::java_poly_arguments::*;
use vlie_inference_receiver_lookup::java_invocation_parts::Hop;
use vlie_salsa::{Db, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

fn nested<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    call: ExprId<'db>,
    joined: Vec<Joined<'db>>,
) -> NestedCall<'db> {
    NestedCall {
        call,
        owner,
        declared_bounds: vec![],
        pairs: vec![],
        joined,
        ret: Type::new_unit(db),
        throws: vec![],
        exact: vec![],
        recorded: vec![],
        pending: vec![(3, call)],
    }
}

#[test]
fn nested_argument_paths_reach_calls_and_lambda_results() {
    let (mut fixture, file) = TestDb::single_java("class C { void f() { g(); } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "C");
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let inner = nested(ctx.db, owner, call, vec![]);
    let lambda_join = Joined {
        pair: 0,
        kind: JoinedKind::Lambda(JoinedLambda {
            params: None,
            results: vec![
                LambdaResult::Type(Type::new_unit(ctx.db)),
                LambdaResult::Call(Box::new(inner)),
            ],
        }),
    };
    let mut joined = vec![Joined {
        pair: 0,
        kind: JoinedKind::Call(Box::new(nested(ctx.db, owner, call, vec![lambda_join]))),
    }];
    let path = [
        Hop {
            joined: 0,
            result: None,
        },
        Hop {
            joined: 0,
            result: Some(1),
        },
    ];
    assert_eq!(
        nested_at(&joined, &path)
            .expect("nested invocation")
            .pending
            .len(),
        1
    );
    assert!(nested_at(&joined, &[]).is_none());
    assert!(
        nested_at(
            &joined,
            &[Hop {
                joined: 1,
                result: None
            }]
        )
        .is_none()
    );
    assert!(
        nested_at(
            &joined,
            &[
                path[0],
                Hop {
                    joined: 0,
                    result: Some(0)
                }
            ]
        )
        .is_none()
    );
    nested_at_mut(&mut joined, &path).unwrap().pending.clear();
    assert!(nested_at(&joined, &path).unwrap().pending.is_empty());
    let mut scratch = vec![];
    let mut waiting = vec![];
    collect_nested_waiting(&joined, &mut scratch, &mut waiting);
    assert!(scratch.is_empty());
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].pair, 3);
    assert_eq!(waiting[0].arg, call);
}

#[test]
fn explicit_witnesses_fit_only_matching_generic_arity() {
    let (mut fixture, file) = TestDb::single_java("class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "C");
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let mut generic = candidate(ctx.db, owner, &[param]);
    generic.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    });
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let nongeneric = candidate(ctx.db, owner, &[int]);
    let checked = with_explicit_type_args(&ctx, vec![generic, nongeneric], &[int, int]);
    assert_eq!(checked[0].type_arg_fit, TypeArgFit::WrongCount);
    assert_eq!(checked[1].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(checked[0].params, vec![param]);
    assert_eq!(checked[1].params, vec![int]);
}

#[test]
fn standalone_literal_is_not_poly_and_is_its_only_leaf() {
    let (mut fixture, file) = TestDb::single_java("class C { int f() { return 1; } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .expect("literal");
    assert!(!is_poly(&ctx, literal));
    assert_eq!(split_leaves(&ctx, literal), vec![literal]);
    let int = InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Int));
    assert_eq!(polymorphic_result(&ctx, literal, int.clone()), int);
}

#[test]
fn matching_witness_arity_can_still_fail_a_declared_bound() {
    use crate::fixtures::applied;
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} class Other {} class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "C");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let other = applied(ctx.db, class(ctx.db, "Other"), vec![]);
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let mut generic = candidate(ctx.db, owner, &[param]);
    generic.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![a]],
        rigid_params: None,
    });
    let fits = with_explicit_type_args(&ctx, vec![generic.clone()], &[b]);
    assert_eq!(fits[0].type_arg_fit, TypeArgFit::Fits);
    assert_eq!(fits[0].params, vec![b]);
    let fails = with_explicit_type_args(&ctx, vec![generic.clone()], &[other]);
    assert_eq!(fails[0].type_arg_fit, TypeArgFit::OutsideBounds);
    let unknown = with_explicit_type_args(&ctx, vec![generic], &[Type::new_error(ctx.db)]);
    assert_eq!(unknown[0].type_arg_fit, TypeArgFit::Fits);
}

#[test]
fn unchecked_result_recording_deduplicates_an_argument() {
    use crate::fixtures::applied;
    use vlie_type_model::TypeArg;
    let (mut fixture, file) =
        TestDb::single_java("class Box<T> {} class Value {} class C { void f() { g(null); } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let raw = applied(ctx.db, owner, vec![]);
    let target = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    let (call, arg) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Call { args, .. } => Some((id, args[0])),
            _ => None,
        })
        .expect("call");
    mark_if_unchecked(&mut ctx, call, arg, target, target);
    assert!(ctx.unchecked_checked_args.is_empty());
    mark_if_unchecked(&mut ctx, call, arg, raw, target);
    mark_if_unchecked(&mut ctx, call, arg, raw, target);
    assert_eq!(
        ctx.unchecked_checked_args.get(&call),
        Some(&vec![(arg, target)])
    );
}

#[test]
fn signature_polymorphic_object_result_uses_statement_or_cast_context() {
    use crate::fixtures::applied;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class C { void f() { statement(); Object v = value(); } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let object =
        vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Object").expect("Object");
    let object = applied(ctx.db, object, vec![]);
    let declared = InferTy::Resolved(object);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call { method_name, .. } => Some((id, method_name.clone())),
            _ => None,
        })
        .collect();
    let statement = calls
        .iter()
        .find(|(_, name)| name == "statement")
        .expect("statement")
        .0;
    let value = calls
        .iter()
        .find(|(_, name)| name == "value")
        .expect("value")
        .0;
    assert_eq!(
        polymorphic_result(&ctx, statement, declared.clone()),
        InferTy::Resolved(Type::new_unit(ctx.db))
    );
    assert_eq!(polymorphic_result(&ctx, value, declared.clone()), declared);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    ctx.polymorphic_cast_targets.insert(value, int);
    assert_eq!(
        polymorphic_result(&ctx, value, declared),
        InferTy::Resolved(int)
    );
}

#[test]
fn waiting_paths_preserve_depth_first_order_and_skip_non_call_results() {
    use vlie_inference_context::state::{BranchResult, JoinedReference};
    let (mut fixture, file) = TestDb::single_java("class C { void f() { g(); h(); i(); } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "C");
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .collect();
    let [g, h, i] = calls.as_slice() else {
        panic!("three calls");
    };
    let unit = Type::new_unit(ctx.db);
    let nested_inside = nested(ctx.db, owner, *h, vec![]);
    let ignored = nested(ctx.db, owner, *i, vec![]);
    let deepest_call = Joined {
        pair: 1,
        kind: JoinedKind::Lambda(JoinedLambda {
            params: None,
            results: vec![
                LambdaResult::Branches(Box::new([BranchResult {
                    value: LambdaResult::Call(Box::new(ignored)),
                    nullable_target: false,
                }])),
                LambdaResult::Type(unit),
                LambdaResult::Call(Box::new(nested_inside)),
            ],
        }),
    };
    let mut outer = nested(ctx.db, owner, *g, vec![deepest_call]);
    outer.pending.push((4, *h));
    let joined = vec![
        Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(outer)),
        },
        Joined {
            pair: 1,
            kind: JoinedKind::MethodRef(JoinedReference::Signature {
                params: Box::new([]),
                ret: unit,
            }),
        },
        Joined {
            pair: 2,
            kind: JoinedKind::Branches(vec![BranchResult {
                value: LambdaResult::Type(unit),
                nullable_target: false,
            }]),
        },
    ];
    let mut waiting = Vec::new();
    let mut scratch = vec![Hop {
        joined: 7,
        result: None,
    }];
    collect_nested_waiting(&joined, &mut scratch, &mut waiting);
    assert_eq!(scratch.len(), 1);
    assert_eq!(scratch[0].joined, 7);
    assert_eq!(waiting.len(), 3);
    assert_eq!(
        waiting.iter().map(|w| (w.pair, w.arg)).collect::<Vec<_>>(),
        vec![(3, *g), (4, *h), (3, *h)]
    );
    assert_eq!(waiting[0].path.len(), 2);
    assert_eq!(waiting[0].path[1].joined, 0);
    assert_eq!(waiting[2].path.len(), 3);
    assert_eq!(waiting[2].path[2].result, Some(2));
    assert!(
        nested_at(
            &joined,
            [Hop {
                joined: 1,
                result: None
            }]
            .as_slice()
        )
        .is_none()
    );
}

#[test]
fn poly_invocations_distinguish_resolved_nongeneric_calls_and_diamond_creation() {
    let (mut fixture, file) = TestDb::single_java(
        "class Box<T> {} class C { int plain() { return 1; } <T> T generic() { return null; } void f() { plain(); generic(); new Box<>(); new Box<String>(); new Box<>() {}; new Box<String>() {}; } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 2);
    let owner = class(ctx.db, "C");
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call { method_name, .. } => Some((id, method_name.clone())),
            _ => None,
        })
        .collect();
    let plain = calls.iter().find(|(_, name)| name == "plain").unwrap().0;
    let generic = calls.iter().find(|(_, name)| name == "generic").unwrap().0;
    ctx.in_progress
        .call_resolutions
        .insert(plain, Some((owner, 0)));
    ctx.in_progress
        .call_resolutions
        .insert(generic, Some((owner, 1)));
    assert!(!is_poly(&ctx, plain));
    assert!(is_poly(&ctx, generic));
    ctx.nested_calls
        .insert(plain, nested(ctx.db, owner, plain, vec![]));
    assert!(is_poly(&ctx, plain));
    let creations: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::New { .. } | Expr::NewAnonymous { .. }).then_some(id)
        })
        .collect();
    assert_eq!(creations.len(), 4);
    assert_eq!(
        creations
            .iter()
            .map(|&id| is_poly(&ctx, id))
            .collect::<Vec<_>>(),
        vec![true, false, true, false]
    );
}

#[test]
fn argument_leaves_split_for_functional_and_reference_conditionals_only() {
    use crate::fixtures::applied;
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B {} class C { void f(boolean p) { g(p ? x -> x : C::m); g(p ? new A() : new B()); g(p ? 1 : 2L); } static int m(int x) { return x; } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let branches: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => Some((id, *then_branch, *other)),
            _ => None,
        })
        .collect();
    let [
        (functional, lambda, reference),
        (references, a, b),
        (numbers, one, two),
    ] = branches.as_slice()
    else {
        panic!("three conditionals");
    };
    assert_eq!(split_leaves(&ctx, *functional), vec![*lambda, *reference]);
    assert_eq!(split_leaves(&ctx, *references), vec![*references]);
    let a_type = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b_type = applied(ctx.db, class(ctx.db, "B"), vec![]);
    ctx.in_progress.record_expr(*a, InferTy::Resolved(a_type));
    ctx.in_progress.record_expr(*b, InferTy::Resolved(b_type));
    assert_eq!(split_leaves(&ctx, *references), vec![*a, *b]);
    ctx.in_progress.record_expr(*one, InferTy::IntLiteral);
    ctx.in_progress.record_expr(*two, InferTy::LongLiteral);
    assert_eq!(split_leaves(&ctx, *numbers), vec![*numbers]);
}

#[test]
fn unchecked_arguments_also_update_selected_invocation_once() {
    use crate::fixtures::applied;
    use vlie_inference_context::context::Invocation;
    use vlie_type_model::TypeArg;
    let (mut fixture, file) = TestDb::single_java(
        "class Box<T> {} class Value {} class C { void g(Box<Value> a, Box<Value> b) {} void f() { g(null,null); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 1);
    let owner = class(ctx.db, "C");
    let generic = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let raw = applied(ctx.db, generic, vec![]);
    let target = applied(ctx.db, generic, vec![TypeArg::Invariant(value)]);
    let (call, args) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Call { args, .. } => Some((id, args.to_vec())),
            _ => None,
        })
        .unwrap();
    ctx.in_progress.invocations.insert(
        call,
        Invocation {
            polymorphic_signature: false,
            member: (owner, 0),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: vec![(args[0], target)],
            unchecked_bound: false,
        },
    );
    for arg in &args {
        mark_if_unchecked(&mut ctx, call, *arg, raw, target);
        mark_if_unchecked(&mut ctx, call, *arg, raw, target);
    }
    let expected = vec![(args[0], target), (args[1], target)];
    assert_eq!(ctx.in_progress.invocations[&call].unchecked_args, expected);
    assert_eq!(ctx.unchecked_checked_args[&call], expected);
}

#[test]
fn absent_witnesses_and_unresolved_polymorphic_result_remain_unchanged() {
    let (mut fixture, file) = TestDb::single_java("class C { void f() { g(); } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "C");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let c = candidate(ctx.db, owner, &[int]);
    assert_eq!(
        with_explicit_type_args(&ctx, vec![c], &[])[0].params,
        vec![int]
    );
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .unwrap();
    assert_eq!(
        polymorphic_result(&ctx, call, InferTy::IntLiteral),
        InferTy::IntLiteral
    );
}

#[test]
fn poly_switch_splits_functional_arms_and_preserves_numeric_switch() {
    let (mut fixture, file) = TestDb::single_java(
        "class X { void f(int n) { g(switch(n) { case 0 -> x -> x; default -> X::id; }); g(switch(n) { case 0 -> 1; default -> 2; }); } static int id(int x){return x;} }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let mut switches: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(
                e,
                Expr::Match {
                    is_expression: true,
                    ..
                }
            )
            .then_some(id)
        })
        .collect();
    switches.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(switches.len(), 2);
    let arms: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::Lambda { .. } | Expr::MethodRef { .. }).then_some(id)
        })
        .collect();
    assert_eq!(arms.len(), 2);
    let mut actual = split_leaves(&ctx, switches[0]);
    actual.sort_by_key(|id| id.into_raw().into_u32());
    assert_eq!(actual, arms);
    let literals: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .collect();
    for id in literals {
        ctx.in_progress.record_expr(id, InferTy::IntLiteral);
    }
    assert_eq!(split_leaves(&ctx, switches[1]), vec![switches[1]]);
}

#[test]
fn mixed_callback_leaves_distinguish_normal_and_recovery_constraints() {
    use vlie_inference_functional::functional_applicability::{
        AttributionMode, incompatible_lambda_return_values, lambda_results,
    };
    use vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility;
    let (mut fixture, file) = TestDb::single_java(
        "class C { <R> R read(Object f) { return null; } void f(boolean b, int n) { read(b ? x -> { if(b) return; return 1; } : x -> 2); read(switch(n) { case 0 -> x -> { if(b) return; return 1; }; default -> x -> 2; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 1);
    let args: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == "read" => Some(args[0]),
            _ => None,
        })
        .collect();
    assert_eq!(args.len(), 2);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    for arg in args {
        let leaves = split_leaves(&ctx, arg);
        assert_eq!(leaves.len(), 2);
        for leaf in leaves {
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[leaf] else {
                panic!("lambda result");
            };
            assert!(
                vlie_inference_receiver_lookup::callback_signatures::lambda_is_argument(&ctx, leaf)
            );
            if let Some(values) = incompatible_lambda_return_values(&ctx, body) {
                assert_eq!(lambda_body_compatibility(&ctx, body), (false, false));
                assert_eq!(values.len(), 1);
                ctx.in_progress.record_expr(values[0], InferTy::IntLiteral);
                assert!(
                    lambda_results(&ctx, body, AttributionMode::Normal)
                        .unwrap()
                        .is_empty()
                );
                assert!(
                    matches!(lambda_results(&ctx, body, AttributionMode::Recovery).unwrap().as_slice(), [LambdaResult::Type(ty)] if *ty == int)
                );
            } else {
                assert_eq!(lambda_body_compatibility(&ctx, body), (true, false));
                ctx.in_progress.record_expr(body, InferTy::IntLiteral);
                assert!(
                    matches!(lambda_results(&ctx, body, AttributionMode::Normal).unwrap().as_slice(), [LambdaResult::Type(ty)] if *ty == int)
                );
            }
        }
    }
}

#[test]
fn lone_candidate_records_only_callback_result_leaves() {
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f(boolean b, int n) { g(b ? (String x) -> { if(b) return; return x; } : x -> x); g(switch(n) { case 0 -> x -> { if(b) return; return x; }; default -> x -> {}; }); g(x -> { g(() -> 1); return x; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let mut calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call { args, .. } if !args.is_empty() => Some((id, args[0])),
            _ => None,
        })
        .collect();
    calls.sort_by_key(|(id, _)| ctx.expr_position(*id));
    let args: Vec<_> = calls.iter().map(|(_, arg)| *arg).collect();
    assert_eq!(args.len(), 4);
    let expected: Vec<_> = args
        .iter()
        .take(3)
        .flat_map(|&arg| split_leaves(&ctx, arg))
        .collect();
    assert_eq!(expected.len(), 5);
    record_lone_candidate_lambdas(&mut ctx, &args[..3]);
    assert_eq!(ctx.lone_candidate_lambdas.len(), 5);
    assert!(
        expected
            .iter()
            .all(|leaf| ctx.lone_candidate_lambdas.contains(leaf))
    );
    assert!(!ctx.lone_candidate_lambdas.contains(&args[3]));
}
