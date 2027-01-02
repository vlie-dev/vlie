// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reference-site metadata, lambda receiver scopes, and transient capture projection.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, Expr};
use vlie_inference_context::context::{CallableRefMeta, LambdaReceiver};
use vlie_inference_context::state::ReferenceSite;
use vlie_test_mocks::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type,
    TypeKind,
};
use vlie_type_relations::functional::SamRule;

use crate::lowering_facts::{BorrowedFacts, extract, extract_with};

#[test]
fn explicit_reference_metadata_takes_precedence_over_synthetic_reference_recovery() {
    let (mut fixture, source) = TestDb::single_kotlin("class A");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let qualifier = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let explicit = body.exprs.alloc(Expr::MethodRef {
        receiver: Some(receiver),
        type_ref: None,
        method_name: "actual".into(),
        type_args: Box::new([]),
    });
    let fallback = body.exprs.alloc(Expr::MethodRef {
        receiver: Some(receiver),
        type_ref: None,
        method_name: "fallback".into(),
        type_args: Box::new([]),
    });
    let borrowed = BorrowedFacts {
        raw_method_ref_qualifiers: [(explicit, true)].into_iter().collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(qualifier)],
        &borrowed,
        |input| {
            input.reference_sites.insert(
                explicit,
                ReferenceSite {
                    tid: owner,
                    bound: false,
                    name: "declared".into(),
                    self_ty: qualifier,
                    qualifier,
                    candidates: Vec::new(),
                    arities: Vec::new(),
                    any_accessible: false,
                    exact: None,
                },
            );
            input
                .kotlin_reference_sites
                .insert(explicit, (None, true, "different".into()));
            input.kotlin_callable_refs.insert(
                explicit,
                CallableRefMeta {
                    property_mutable: Some(true),
                    adapted: true,
                    accepts_nullable_receiver: false,
                },
            );
            input.kotlin_callable_refs.insert(
                fallback,
                CallableRefMeta {
                    property_mutable: Some(false),
                    adapted: false,
                    accepts_nullable_receiver: false,
                },
            );
        },
    );
    let chosen = facts.reference_site(explicit).expect("explicit metadata");
    assert_eq!(chosen.name.as_str(), "declared");
    assert_eq!(chosen.qualifier_type, Some(qualifier));
    assert!(!chosen.bound);
    assert!(chosen.raw_qualifier);
    assert!(chosen.kotlin_adapted);
    assert_eq!(chosen.kotlin_property_mutable, Some(true));
    let fallback = facts.reference_site(fallback).expect("recovered metadata");
    assert_eq!(fallback.name.as_str(), "fallback");
    assert_eq!(fallback.qualifier_type, Some(qualifier));
    assert!(fallback.bound);
    assert!(!fallback.raw_qualifier);
    assert!(!fallback.kotlin_adapted);
    assert_eq!(fallback.kotlin_property_mutable, Some(false));
}

#[test]
fn solved_postponed_receivers_use_written_and_implicit_labels_and_open_receivers_recover_to_error()
{
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun f(): Int { val first = tag@{ 1 }; val second = { 2 }; val third = { 3 }; return 0 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::file_functions(db, source)[0];
    let bwsm = vlie_hir_queries::function_body(db, function);
    let body = &bwsm.body;
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let long = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Long);
    let variable = InferVarId(41);
    let open = InferVarId(42);
    let infer = |id| {
        Type::new(
            db,
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        )
    };
    let lambdas: Vec<_> = body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Lambda { body, .. } => Some((
                id,
                bwsm.scopes
                    .lambda_scopes(bwsm.scopes.scope_of(*body))
                    .next()
                    .expect("lambda scope"),
            )),
            _ => None,
        })
        .collect();
    let [
        (first, first_scope),
        (second, second_scope),
        (third, third_scope),
    ] = lambdas.as_slice()
    else {
        panic!("three lambda scopes");
    };
    let borrowed = BorrowedFacts {
        solved_postponed: [(variable, int)].into_iter().collect(),
        lambda_receiver_scopes: [
            (
                *first_scope,
                LambdaReceiver {
                    lambda: *first,
                    ty: infer(variable),
                },
            ),
            (
                *second_scope,
                LambdaReceiver {
                    lambda: *second,
                    ty: long,
                },
            ),
            (
                *third_scope,
                LambdaReceiver {
                    lambda: *third,
                    ty: infer(open),
                },
            ),
        ]
        .into_iter()
        .collect(),
        implicit_lambda_labels: [
            (*first, "wrongImplicit".into()),
            (*second, "selected".into()),
            (*third, "open".into()),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let facts = extract_with(db, source, SamRule::Kotlin, body, &[], &borrowed, |input| {
        input.assignment_targets.insert(*first, infer(variable));
        input.lambda_targets.insert(*second, infer(variable));
        input.intrinsic_signatures.insert(
            *first,
            Type::new(
                db,
                TypeKind::Function {
                    receiver: Some(infer(variable)),
                    params: Box::new([long]),
                    ret: infer(variable),
                    suspend: false,
                },
                Nullability::NotNull,
            ),
        );
    });
    let recorded_first = facts
        .lambda_receiver_scopes
        .get(*first_scope)
        .expect("solved receiver");
    assert_eq!(recorded_first.lambda, *first);
    assert_eq!(recorded_first.ty, int);
    assert_eq!(recorded_first.label.as_deref(), Some("tag"));
    let recorded_second = facts
        .lambda_receiver_scopes
        .get(*second_scope)
        .expect("implicit receiver");
    assert_eq!(recorded_second.lambda, *second);
    assert_eq!(recorded_second.ty, long);
    assert_eq!(recorded_second.label.as_deref(), Some("selected"));
    let recovered = facts
        .lambda_receiver_scope(*third_scope)
        .expect("error receiver");
    assert_eq!(recovered.lambda, *third);
    assert_eq!(recovered.ty, Type::new_error(db));
    assert!(!recovered.ty.has_solver_state(db));
    assert_eq!(recovered.label.as_deref(), Some("open"));
    assert_eq!(facts.lambda_receiver_scopes.iter().count(), 3);
    assert_eq!(facts.assignment_target(*first), Some(int));
    assert_eq!(facts.lambda_target(*second), Some(int));
    assert_eq!(
        facts.intrinsic_signatures.get(*first),
        Some(&Type::new(
            db,
            TypeKind::Function {
                receiver: Some(int),
                params: Box::new([long]),
                ret: int,
                suspend: false,
            },
            Nullability::NotNull
        ))
    );
}

#[test]
fn java_and_kotlin_project_transient_capture_targets_before_publishing_facts() {
    for rule in [SamRule::Java, SamRule::Kotlin] {
        let (mut fixture, source) = if rule.is_kotlin() {
            TestDb::single_kotlin("class Box<T>\nclass Payload")
        } else {
            TestDb::single_java("class Box<T> {} class Payload {}")
        };
        fixture.seal_workspace();
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, source.file_id(db));
        let owner = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let payload = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let capture = |site| {
            Type::capture_group(
                db,
                owner,
                site,
                &[CaptureBounds {
                    index: 0,
                    upper: payload,
                    lower: None,
                }],
                Nullability::NotNull,
            )[0]
        };
        let transient = capture(CaptureSite::Receiver);
        let expression = capture(CaptureSite::Expression(0));
        assert!(transient.has_transient_capture(db));
        assert!(!expression.has_transient_capture(db));
        let mut body = Body::default();
        let first = body.exprs.alloc(Expr::Missing);
        let second = body.exprs.alloc(Expr::Missing);
        let facts = extract(db, source, rule, &body, &[], |input| {
            input.assignment_targets.insert(first, transient);
            input.assignment_targets.insert(second, expression);
            input.lambda_targets.insert(first, transient);
        });
        assert_eq!(facts.assignment_target(first), Some(payload));
        assert_eq!(facts.lambda_target(first), Some(payload));
        assert_eq!(facts.assignment_target(second), Some(expression));
        assert!(!facts.assignment_target(first).unwrap().has_solver_state(db));
    }
}

#[test]
fn kotlin_reference_sites_ground_qualifiers_and_fallback_handles_unbound_and_non_ref_exprs() {
    let (mut fixture, source) = TestDb::single_kotlin("class Box<T>\nclass Payload");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let payload = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let transient = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: payload,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    let solved_var = InferVarId(9);
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: solved_var,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let recv_transient = body.exprs.alloc(Expr::Missing);
    let java_site_default = body.exprs.alloc(Expr::Missing);
    let kotlin_site_qualified = body.exprs.alloc(Expr::Missing);
    let fallback_transient_bound = body.exprs.alloc(Expr::MethodRef {
        receiver: Some(recv_transient),
        type_ref: None,
        method_name: "boundTransient".into(),
        type_args: Box::new([]),
    });
    let fallback_unbound = body.exprs.alloc(Expr::MethodRef {
        receiver: None,
        type_ref: None,
        method_name: "unboundRef".into(),
        type_args: Box::new([]),
    });
    let fallback_non_ref = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        solved_postponed: [(solved_var, payload)].into_iter().collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(transient)],
        &borrowed,
        |input| {
            input.reference_sites.insert(
                java_site_default,
                ReferenceSite {
                    tid: owner,
                    bound: true,
                    name: "defaultFlags".into(),
                    self_ty: payload,
                    qualifier: infer_var,
                    candidates: Vec::new(),
                    arities: Vec::new(),
                    any_accessible: false,
                    exact: None,
                },
            );
            input.kotlin_reference_sites.insert(
                kotlin_site_qualified,
                (Some(transient), true, "ktQualified".into()),
            );
            input.kotlin_callable_refs.insert(
                kotlin_site_qualified,
                CallableRefMeta {
                    property_mutable: Some(true),
                    adapted: true,
                    accepts_nullable_receiver: false,
                },
            );
            input.kotlin_callable_refs.insert(
                fallback_transient_bound,
                CallableRefMeta {
                    property_mutable: None,
                    adapted: true,
                    accepts_nullable_receiver: false,
                },
            );
            input.kotlin_callable_refs.insert(
                fallback_unbound,
                CallableRefMeta {
                    property_mutable: Some(false),
                    adapted: false,
                    accepts_nullable_receiver: false,
                },
            );
            input.kotlin_callable_refs.insert(
                fallback_non_ref,
                CallableRefMeta {
                    property_mutable: None,
                    adapted: true,
                    accepts_nullable_receiver: false,
                },
            );
        },
    );

    let default_site = facts
        .reference_site(java_site_default)
        .expect("default reference site");
    assert_eq!(default_site.qualifier_type, Some(payload));
    assert!(!default_site.raw_qualifier);
    assert!(!default_site.kotlin_adapted);
    assert_eq!(default_site.kotlin_property_mutable, None);

    let qualified_site = facts
        .reference_site(kotlin_site_qualified)
        .expect("qualified kotlin site");
    assert_eq!(qualified_site.qualifier_type, Some(payload));
    assert!(qualified_site.bound);
    assert!(qualified_site.kotlin_adapted);
    assert_eq!(qualified_site.kotlin_property_mutable, Some(true));

    let bound_fallback = facts
        .reference_site(fallback_transient_bound)
        .expect("fallback bound ref");
    assert_eq!(bound_fallback.qualifier_type, Some(payload));
    assert!(
        !bound_fallback
            .qualifier_type
            .unwrap()
            .has_solver_state(db)
    );
    assert!(bound_fallback.bound);
    assert_eq!(bound_fallback.name.as_str(), "boundTransient");
    assert!(bound_fallback.kotlin_adapted);

    let unbound_fallback = facts
        .reference_site(fallback_unbound)
        .expect("fallback unbound ref");
    assert_eq!(unbound_fallback.qualifier_type, None);
    assert!(!unbound_fallback.bound);
    assert_eq!(unbound_fallback.name.as_str(), "unboundRef");
    assert_eq!(unbound_fallback.kotlin_property_mutable, Some(false));

    let non_ref_fallback = facts
        .reference_site(fallback_non_ref)
        .expect("non-MethodRef fallback");
    assert_eq!(non_ref_fallback.qualifier_type, None);
    assert!(!non_ref_fallback.bound);
    assert!(non_ref_fallback.name.is_empty());
    assert!(non_ref_fallback.kotlin_adapted);
}

#[test]
fn lambda_receiver_scopes_project_kotlin_transient_captures_drop_java_solver_state_and_allow_unlabeled()
{
    let (mut fixture, source) = TestDb::single_kotlin(
        "class Box<T>\nclass Payload\nfun f(): Int { val a = { 1 }; return 0 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let payload = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let transient = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: payload,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    let function = vlie_hir_queries::file_functions(db, source)[0];
    let bwsm = vlie_hir_queries::function_body(db, function);
    let (lambda, scope) = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Lambda { body, .. } => Some((
                id,
                bwsm.scopes
                    .lambda_scopes(bwsm.scopes.scope_of(*body))
                    .next()
                    .expect("lambda scope"),
            )),
            _ => None,
        })
        .expect("lambda");
    let borrowed = BorrowedFacts {
        lambda_receiver_scopes: [(
            scope,
            LambdaReceiver {
                lambda,
                ty: transient,
            },
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    };

    let kt_facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &bwsm.body,
        &[],
        &borrowed,
        |_| {},
    );
    let kt_recv = kt_facts
        .lambda_receiver_scope(scope)
        .expect("kotlin approximates transient capture");
    assert_eq!(kt_recv.lambda, lambda);
    assert_eq!(kt_recv.ty, payload);
    assert_eq!(kt_recv.label, None);

    let java_facts = extract_with(
        db,
        source,
        SamRule::Java,
        &bwsm.body,
        &[],
        &borrowed,
        |_| {},
    );
    assert_eq!(java_facts.lambda_receiver_scope(scope), None);
}

