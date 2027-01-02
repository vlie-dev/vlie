// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use vlie_binary_declarations::InvocationKind;
use vlie_hir_queries::flow::{
    FlowEdge, FlowEdgeKind as Edge, FlowPoint, FlowSkeleton, WhenCoverage,
};
use vlie_hir_queries::{
    Body, DefId, DefKind, Expr, ExprTypeMap, InferenceExtras, InferenceResult, MemberId, SparseMap,
    SparseSet, TypeName, TypeRefSource, TypedFlow,
};
use vlie_salsa::{DeclOrigin, FqName, TypeId, VlieDatabase};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

fn id<T>(raw: u32) -> Idx<T> {
    Idx::from_raw(RawIdx::from_u32(raw))
}

fn result<'db>(extras: InferenceExtras<'db>) -> InferenceResult<'db> {
    InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    )
}

#[test]
fn inference_result_stays_compact() {
    assert!(std::mem::size_of::<InferenceResult<'static>>() <= 128);
    let empty = InferenceResult::empty();
    assert!(!empty.has_extras());
    assert!(empty.expr_types.is_empty());
    assert!(empty.call_resolutions.is_empty());
    assert!(!result(InferenceExtras::default()).has_extras());
}

#[test]
fn expression_type_slots_keep_holes_and_trim_only_the_suffix() {
    let db = VlieDatabase::new();
    let int = Type::new_primitive(&db, PrimitiveType::Int);
    let long = Type::new_primitive(&db, PrimitiveType::Long);
    let types = ExprTypeMap::from_slots(vec![None, Some(int), None, Some(long), None, None]);
    assert!(!types.is_empty());
    assert_eq!(
        types,
        ExprTypeMap::from_slots(vec![None, Some(int), None, Some(long)])
    );
    assert_eq!(types.get(id(0)), None);
    assert_eq!(types.get(id(1)), Some(int));
    assert_eq!(types.get(id(2)), None);
    assert_eq!(types.get(id(3)), Some(long));
    assert_eq!(types.get(id(4)), None);
    assert_eq!(types.get(id(u32::MAX)), None);
    assert_eq!(
        types.iter().collect::<Vec<_>>(),
        vec![(id(1), int), (id(3), long)]
    );
    assert_eq!(types.values().collect::<Vec<_>>(), vec![int, long]);
    assert_eq!(
        ExprTypeMap::from_slots(vec![None, None]),
        ExprTypeMap::empty()
    );
}

#[test]
fn explicit_type_sources_with_same_arena_index_do_not_alias() {
    let db = VlieDatabase::new();
    let types = [
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Char,
        PrimitiveType::Boolean,
    ]
    .map(|primitive| Type::new_primitive(&db, primitive));
    let sources = [
        TypeRefSource::TypeCheck { expr: id(2) },
        TypeRefSource::Pattern { pat: id(2) },
        TypeRefSource::SuperQualifier { expr: id(2) },
        TypeRefSource::ConstructorReference { expr: id(2) },
    ];
    let inferred = result(InferenceExtras {
        type_ref_resolutions: sources.into_iter().zip(types).collect(),
        ..Default::default()
    });
    for (index, (source, ty)) in sources.into_iter().zip(types).enumerate() {
        assert_eq!(source.sort_key(), (index as u8, 2));
        assert_eq!(inferred.type_ref_resolution(&source), Some(ty));
        assert_eq!(InferenceResult::empty().type_ref_resolution(&source), None);
    }
    assert_eq!(
        inferred.type_ref_resolution(&TypeRefSource::Pattern { pat: id(3) }),
        None
    );
}

#[test]
fn class_literals_have_type_identity_but_are_not_type_names() {
    let db = VlieDatabase::new();
    let ty = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let inferred = result(InferenceExtras {
        type_names: SparseMap::from_entries(vec![
            (id(0), TypeName::Type(ty)),
            (id(1), TypeName::ClassLiteral(ty)),
        ]),
        ..Default::default()
    });
    assert_eq!(inferred.type_name(id(0)).unwrap().type_id(), ty);
    assert_eq!(inferred.type_name(id(1)).unwrap().type_id(), ty);
    assert_eq!(inferred.named_type(id(0)), Some(ty));
    assert_eq!(inferred.named_type(id(1)), None);
    assert_eq!(inferred.type_name(id(2)), None);
    assert_eq!(inferred.named_type(id(2)), None);
}

#[test]
fn anonymous_creation_exceptions_distinguish_unknown_empty_and_absent() {
    let db = VlieDatabase::new();
    let exception = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let inferred = result(InferenceExtras {
        anonymous_creation_throws: SparseMap::from_entries(vec![
            (1, None),
            (2, Some(Box::new([]))),
            (3, Some(Box::new([exception]))),
        ]),
        ..Default::default()
    });
    assert_eq!(inferred.anonymous_creation_throws(0), None);
    assert_eq!(inferred.anonymous_creation_throws(1), Some(None));
    assert_eq!(inferred.anonymous_creation_throws(2), Some(Some(&[][..])));
    assert_eq!(
        inferred.anonymous_creation_throws(3),
        Some(Some(&[exception][..]))
    );
}

#[test]
fn resolution_tables_keep_callee_kinds_and_operator_multiplicity() {
    let db = VlieDatabase::new();
    let owner = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let first = DefId::new(DefKind::Function(MemberId::new(owner, 0)));
    let second = DefId::new(DefKind::Function(MemberId::new(owner, 1)));
    let constructor = DefId::new(DefKind::Constructor(MemberId::new(owner, 2)));
    let inferred = result(InferenceExtras {
        call_candidates: SparseMap::from_entries(vec![(
            id(1),
            vec![first, second].into_boxed_slice(),
        )]),
        method_ref_resolutions: SparseMap::from_entries(vec![(id(1), second)]),
        constructor_resolutions: SparseMap::from_entries(vec![(id(2), constructor)]),
        delegated_constructors: SparseMap::from_entries(vec![(id(3), constructor)]),
        operator_resolutions: Box::new([(id(1), first), (id(1), second), (id(4), first)]),
        update_setters: SparseMap::from_entries(vec![(id(5), second)]),
        ..Default::default()
    });
    assert!(inferred.call_candidates(id(1)) == [first, second]);
    assert!(inferred.call_candidates(id(2)).is_empty());
    assert!(inferred.method_ref_resolution(id(1)) == Some(&second));
    assert!(inferred.method_ref_resolutions() == [(id(1), second)]);
    assert!(inferred.method_ref_resolution(id(2)).is_none());
    assert!(inferred.constructor_resolution(id(2)) == Some(&constructor));
    assert!(inferred.constructor_resolutions() == [(id(2), constructor)]);
    assert!(inferred.constructor_resolution(id(3)).is_none());
    assert!(inferred.delegated_constructor(id(3)) == Some(&constructor));
    assert!(inferred.delegated_constructor(id(2)).is_none());
    assert!(
        inferred
            .operator_resolutions_of(id(1))
            .copied()
            .collect::<Vec<_>>()
            == [first, second]
    );
    assert_eq!(inferred.operator_resolutions_of(id(0)).count(), 0);
    assert_eq!(inferred.operator_resolutions_of(id(2)).count(), 0);
    assert_eq!(inferred.operator_resolutions_of(id(5)).count(), 0);
    assert!(inferred.update_setter(id(5)) == Some(&second));
    assert!(inferred.update_setter(id(4)).is_none());
}

#[test]
fn implicit_lambda_parameter_is_selected_from_arity_or_conversion() {
    let db = VlieDatabase::new();
    let int = Type::new_primitive(&db, PrimitiveType::Int);
    let long = Type::new_primitive(&db, PrimitiveType::Long);
    fn function<'db>(db: &'db dyn vlie_salsa::Db, params: &[Type<'db>]) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: params.into(),
                ret: Type::new_unit(db),
                suspend: false,
            },
            Nullability::NotNull,
        )
    }
    let inferred = InferenceResult::new(
        ExprTypeMap::from_slots(vec![
            Some(function(&db, &[])),
            Some(function(&db, &[int])),
            Some(function(&db, &[int, long])),
            Some(int),
            None,
        ]),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras {
            converted_lambda_params: SparseMap::from_entries(vec![
                (id(0), long),
                (id(1), long),
                (id(3), long),
            ]),
            ..Default::default()
        },
    );
    assert_eq!(inferred.implicit_lambda_param(id(0), &db), None);
    assert_eq!(inferred.implicit_lambda_param(id(1), &db), Some(int));
    assert_eq!(inferred.implicit_lambda_param(id(2), &db), None);
    assert_eq!(inferred.implicit_lambda_param(id(3), &db), Some(long));
    assert_eq!(inferred.implicit_lambda_param(id(4), &db), None);
}

#[test]
fn typed_flow_closes_normal_exit_and_adds_value_exception() {
    let mut body = Body::default();
    let value = body.exprs.alloc(Expr::Missing);
    body.body_expr = Some(value);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let plain = InferenceResult::empty();
    let attributed = result(InferenceExtras {
        dead_normal_exits: SparseSet::from_keys(vec![value]),
        ..Default::default()
    });
    let typed = TypedFlow::new(&graph, &attributed);
    let point = FlowPoint::Exit(vlie_hir_queries::HirNode::Expr(value));
    let normal = graph
        .successors(point)
        .iter()
        .find(|edge| edge.kind == Edge::Normal)
        .expect("structural normal exit");
    assert_eq!(TypedFlow::new(&graph, &plain).value_exception(value), None);
    assert_eq!(
        typed.structural_edge(point, Edge::Normal),
        Some(FlowEdge {
            target: normal.target,
            kind: Edge::Dead
        })
    );
    assert_eq!(
        typed.value_exception(value),
        Some(FlowEdge {
            target: graph.exception_exit(value),
            kind: Edge::Throw
        })
    );
    assert!(std::ptr::eq(typed.skeleton(), &graph));
    assert_eq!(attributed.dead_normal_exits(), &[value]);
}

#[test]
fn match_flow_preserves_miss_edge_for_non_exhaustive_coverage() {
    let mut body = Body::default();
    let value = body.exprs.alloc(Expr::Missing);
    let when = body.exprs.alloc(Expr::Match {
        scrutinee: value,
        arms: Box::new([]),
        is_expression: true,
    });
    body.body_expr = Some(when);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let point = FlowPoint::MatchMiss(when);
    let edge = graph
        .successors(point)
        .first()
        .copied()
        .expect("unmatched continuation");
    let mut inference = InferenceResult::empty().with_match_flow(
        vec![(when, WhenCoverage::Missing { finite: true })],
        Vec::new(),
    );
    assert_eq!(
        inference.when_coverage(),
        &[(when, WhenCoverage::Missing { finite: true })]
    );
    assert_eq!(
        TypedFlow::new(&graph, &inference).successors(point).first(),
        Some(&edge)
    );
    inference = inference.with_match_flow(vec![(when, WhenCoverage::Exhaustive)], Vec::new());
    assert_eq!(
        TypedFlow::new(&graph, &inference).structural_edge(point, edge.kind),
        Some(FlowEdge {
            target: edge.target,
            kind: Edge::Dead
        })
    );
    inference = inference.with_match_flow(Vec::new(), vec![when]);
    assert_eq!(inference.java_exhaustive_switches(), &[when]);
    assert_eq!(
        TypedFlow::new(&graph, &inference).structural_edge(point, edge.kind),
        Some(FlowEdge {
            target: edge.target,
            kind: Edge::Dead
        })
    );
    inference = inference.with_match_flow(Vec::new(), Vec::new());
    assert_eq!(
        TypedFlow::new(&graph, &inference).successors(point).first(),
        Some(&edge)
    );
}

#[test]
fn lambda_invocation_bound_distinguishes_escaping_unknown_and_required() {
    let escaping = id(0);
    let unknown = id(1);
    let at_most_once = id(2);
    let exactly_once = id(3);
    let at_least_once = id(4);
    let inference = result(InferenceExtras {
        lambda_invocations: SparseMap::from_entries(vec![
            (unknown, None),
            (at_most_once, Some(InvocationKind::Optional)),
            (exactly_once, Some(InvocationKind::ExactlyOnce)),
            (at_least_once, Some(InvocationKind::AtLeastOnce)),
        ]),
        lambda_outcomes: SparseMap::from_entries(vec![
            (exactly_once, false),
            (at_least_once, true),
        ]),
        ..Default::default()
    });
    assert_eq!(inference.lambda_invocation(escaping), None);
    assert_eq!(inference.lambda_invocation(unknown), Some(None));
    assert_eq!(
        inference.lambda_invocation(at_most_once),
        Some(Some(InvocationKind::Optional))
    );
    for lambda in [escaping, unknown, at_most_once] {
        assert!(!inference.is_called_in_place(lambda));
    }
    for lambda in [exactly_once, at_least_once] {
        assert!(inference.is_called_in_place(lambda));
    }
    assert_eq!(inference.lambda_completes_normally(escaping), None);
    assert_eq!(
        inference.lambda_completes_normally(exactly_once),
        Some(false)
    );
    assert_eq!(
        inference.lambda_completes_normally(at_least_once),
        Some(true)
    );
}

#[test]
fn typed_lambda_invocation_edges_follow_the_invocation_bound() {
    let mut body = Body::default();
    let lambda_body = body.exprs.alloc(Expr::Missing);
    let lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: lambda_body,
        label: None,
        signature: None,
    });
    let call = body.exprs.alloc(Expr::Call {
        receiver: None,
        method_name: "consume".into(),
        args: Box::new([lambda]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    });
    body.body_expr = Some(call);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let invoke = FlowPoint::InvokeLambda(lambda);
    let returned = FlowPoint::LambdaReturn(lambda);
    let thrown = FlowPoint::LambdaAbruptExit(lambda);
    let entry = graph.lambda_entry(lambda).expect("lambda entry");
    let call_exit = FlowPoint::Exit(vlie_hir_queries::HirNode::Expr(call));
    for (bound, normal) in [
        (None, true),
        (Some(None), true),
        (Some(Some(InvocationKind::Optional)), true),
        (Some(Some(InvocationKind::ExactlyOnce)), true),
        (Some(Some(InvocationKind::AtLeastOnce)), true),
        (Some(Some(InvocationKind::AtLeastOnce)), false),
    ] {
        let inference = result(InferenceExtras {
            lambda_invocations: SparseMap::from_entries(
                bound.into_iter().map(|kind| (lambda, kind)).collect(),
            ),
            lambda_outcomes: SparseMap::from_entries(vec![(lambda, normal)]),
            ..Default::default()
        });
        let typed = TypedFlow::new(&graph, &inference);
        let required = matches!(
            bound,
            Some(Some(
                InvocationKind::ExactlyOnce | InvocationKind::AtLeastOnce
            ))
        );
        assert_eq!(
            typed.structural_edge(invoke, Edge::Normal),
            Some(FlowEdge {
                target: call_exit,
                kind: if required { Edge::Dead } else { Edge::Normal },
            })
        );
        assert_eq!(
            typed.structural_edge(invoke, Edge::LambdaEntry),
            Some(FlowEdge {
                target: entry,
                kind: if bound.is_some() {
                    Edge::LambdaEntry
                } else {
                    Edge::Dead
                },
            })
        );
        assert_eq!(
            typed.structural_edge(returned, Edge::LambdaExit),
            Some(FlowEdge {
                target: call_exit,
                kind: if normal && bound.is_some() {
                    Edge::LambdaExit
                } else {
                    Edge::Dead
                },
            })
        );
        assert_eq!(
            typed.structural_edge(thrown, Edge::Throw),
            Some(FlowEdge {
                target: graph.exception_exit(call),
                kind: if bound.is_some() {
                    Edge::Throw
                } else {
                    Edge::Dead
                },
            })
        );
        let repeat = normal && matches!(bound, Some(None | Some(InvocationKind::AtLeastOnce)));
        assert_eq!(
            typed.successors(returned).contains(&FlowEdge {
                target: entry,
                kind: Edge::Back
            }),
            repeat
        );
    }
}

#[test]
fn each_capture_environment_component_participates_in_revalidation() {
    use vlie_hir_queries::{
        ClassImplicitParams, ImplicitParam, InnerClass, NarrowTarget, Narrowing,
    };
    let db = VlieDatabase::new();
    let int = Type::new_primitive(&db, PrimitiveType::Int);
    let local = InnerClass::Local(0);
    let first = NarrowTarget::Local(id(1));
    let second = NarrowTarget::Local(id(2));
    let empty = InferenceResult::empty();
    let changes = [
        InferenceExtras {
            capture_in_place_closures: SparseSet::from_keys(vec![id(1)]),
            ..Default::default()
        },
        InferenceExtras {
            class_facts: Box::new([(local, Box::new([(first.clone(), Narrowing::NotNull)]))]),
            ..Default::default()
        },
        InferenceExtras {
            class_aliases: Box::new([(local, Box::new([(first, second)]))]),
            ..Default::default()
        },
        InferenceExtras {
            class_implicit_params: Box::new([(
                local,
                ClassImplicitParams {
                    read: ImplicitParam::Typed(int),
                    calls: Box::new([]),
                },
            )]),
            ..Default::default()
        },
        InferenceExtras {
            assignment_value_types: SparseMap::from_entries(vec![(id(1), int)]),
            ..Default::default()
        },
    ];
    for change in changes {
        let inferred = result(change.clone());
        assert!(inferred.has_extras());
        assert!(!inferred.same_capture_environment(&empty));
        assert!(!empty.same_capture_environment(&inferred));
        assert!(inferred.same_capture_environment(&result(change)));
    }
    let bound = InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::from_entries(vec![(id(1), int)]),
        Vec::new(),
        InferenceExtras::default(),
    );
    assert!(!empty.same_capture_environment(&bound));
}

#[test]
fn typed_facts_distinguish_expression_binding_pattern_and_class_keys() {
    use vlie_hir_queries::{CompoundAssignOperator, SolvedTypeArgs};
    let db = VlieDatabase::new();
    let owner = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let int = Type::new_primitive(&db, PrimitiveType::Int);
    let long = Type::new_primitive(&db, PrimitiveType::Long);
    let solved = SolvedTypeArgs {
        owner,
        args: Box::new([int, long]),
    };
    let infer = result(InferenceExtras {
        contextual_integer_types: SparseMap::from_entries(vec![(id(1), long)]),
        record_component_types: SparseMap::from_entries(vec![(id(1), int)]),
        anonymous_supertypes: SparseMap::from_entries(vec![(1, long)]),
        final_bindings: SparseSet::from_keys(vec![id(1)]),
        serializable_functions: SparseSet::from_keys(vec![id(2), id(1), id(2)]),
        smart_casts: SparseSet::from_keys(vec![id(1)]),
        self_recursive_calls: SparseSet::from_keys(vec![id(1)]),
        discarded_lambda_values: SparseSet::from_keys(vec![id(1)]),
        java_property_calls: SparseSet::from_keys(vec![id(1)]),
        method_type_args: SparseMap::from_entries(vec![(id(1), solved.clone())]),
        compound_assign_operators: SparseMap::from_entries(vec![
            (id(1), CompoundAssignOperator::Assign),
            (id(2), CompoundAssignOperator::Value),
        ]),
        ..Default::default()
    });
    assert_eq!(infer.contextual_integer_type(id(1)), Some(long));
    assert_eq!(infer.contextual_integer_type(id(2)), None);
    assert_eq!(infer.record_component_type(id(1)), Some(int));
    assert_eq!(infer.record_component_type(id(2)), None);
    assert_eq!(infer.anonymous_supertype(1), Some(long));
    assert_eq!(infer.anonymous_supertype(2), None);
    assert!(infer.is_final_binding(id(1)));
    assert!(!infer.is_final_binding(id(2)));
    assert_eq!(infer.serializable_functions(), &[id(1), id(2)]);
    assert_eq!(infer.smart_casts(), &[id(1)]);
    assert!(infer.is_self_recursive_call(id(1)));
    assert!(!infer.is_self_recursive_call(id(2)));
    assert!(infer.discards_lambda_value(id(1)));
    assert!(!infer.discards_lambda_value(id(2)));
    assert!(infer.calls_java_property(id(1)));
    assert!(!infer.calls_java_property(id(2)));
    assert_eq!(infer.method_type_args(id(1)), Some(&solved));
    assert!(infer.method_type_args(id(2)).is_none());
    assert_eq!(
        infer.compound_assign_operator(id(1)),
        Some(CompoundAssignOperator::Assign)
    );
    assert_eq!(
        infer.compound_assign_operator(id(2)),
        Some(CompoundAssignOperator::Value)
    );
    assert_eq!(infer.compound_assign_operator(id(3)), None);
}

#[test]
fn implicit_return_read_and_capture_values_retain_their_body_owner() {
    use vlie_hir_queries::{FileId, FunctionLoc, ImplicitReturnRead, ItemLoc};
    let db = VlieDatabase::new();
    let int = Type::new_primitive(&db, PrimitiveType::Int);
    let first = FunctionLoc::of_member(&db, FileId::new(0), ItemLoc::top_level(0), 0);
    let second = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let read = ImplicitReturnRead {
        function: second,
        smart_cast: true,
    };
    let local = DefId::new(DefKind::Local {
        body_owner: first,
        binding: id(2),
    });
    let infer = result(InferenceExtras {
        implicit_returns_read: Box::new([second]),
        implicit_return_calls: SparseMap::from_entries(vec![(id(2), read)]),
        value_callees: SparseMap::from_entries(vec![(id(2), local)]),
        assignment_value_types: SparseMap::from_entries(vec![(id(2), int)]),
        capture_value_types: Box::new([(first, id(2), int)]),
        capture_in_place_closures: SparseSet::from_keys(vec![id(2)]),
        has_capture_candidates: true,
        ..Default::default()
    });
    assert_eq!(infer.implicit_returns_read(), &[second]);
    assert_eq!(
        infer.implicit_return_calls().collect::<Vec<_>>(),
        vec![(id(2), read)]
    );
    assert_eq!(infer.implicit_return_read(id(2)), Some(read));
    assert_eq!(infer.implicit_return_read(id(1)), None);
    assert!(infer.value_callee(id(2)) == Some(&local));
    assert!(infer.value_callee(id(1)).is_none());
    assert_eq!(infer.assignment_value_type(id(2)), Some(int));
    assert_eq!(infer.assignment_value_type(id(1)), None);
    assert_eq!(infer.capture_value_types(), &[(first, id(2), int)]);
    assert_eq!(infer.capture_in_place_closures(), &[id(2)]);
    assert!(infer.has_capture_candidates());
}
