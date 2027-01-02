// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, DefKind, Expr, ExprId, ScopeIdx, SolvedTypeArgs, SparseMap};
use vlie_inference_context::context::{Invocation, KotlinInvocationFact, LambdaReceiver};
use vlie_inference_context::state::{
    BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion, CoercionKind,
    LoweringFactsInput,
};
use vlie_inference_lowering_facts::extract_lowering_facts;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::functional::SamRule;

pub(crate) fn extract<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    rule: SamRule,
    body: &Body<'db>,
    expr_types: &[Option<Type<'db>>],
    configure: impl FnOnce(&mut LoweringFactsInput<'_, 'db>),
) -> BodyLoweringFacts<'db> {
    extract_with(
        db,
        source,
        rule,
        body,
        expr_types,
        &BorrowedFacts::default(),
        configure,
    )
}

#[derive(Default)]
pub(crate) struct BorrowedFacts<'db> {
    pub(crate) solved_postponed: FxHashMap<InferVarId, Type<'db>>,
    pub(crate) lambda_receiver_scopes: FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
    pub(crate) implicit_lambda_labels: FxHashMap<ExprId<'db>, smol_str::SmolStr>,
    pub(crate) method_type_args: SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    pub(crate) polymorphic_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) raw_method_ref_qualifiers: FxHashMap<ExprId<'db>, bool>,
    pub(crate) smart_casts: FxHashSet<ExprId<'db>>,
    pub(crate) contextual_integer_types: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) discarded_lambda_values: Vec<ExprId<'db>>,
}

pub(crate) fn extract_with<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    rule: SamRule,
    body: &Body<'db>,
    expr_types: &[Option<Type<'db>>],
    borrowed: &BorrowedFacts<'db>,
    configure: impl FnOnce(&mut LoweringFactsInput<'_, 'db>),
) -> BodyLoweringFacts<'db> {
    let mut members = Default::default();
    let mut input = LoweringFactsInput {
        db,
        file: source.file_id(db),
        view: ClassViewKey::of_file(db, source.file_id(db)),
        sam_rule: rule,
        body,
        expr_types,
        solved_postponed: &borrowed.solved_postponed,
        members: &mut members,
        method_type_args: &borrowed.method_type_args,
        java_invocations: Default::default(),
        kotlin_invocations: Default::default(),
        intrinsic_signatures: Default::default(),
        polymorphic_cast_targets: &borrowed.polymorphic_cast_targets,
        assignment_targets: Default::default(),
        functional_targets: Default::default(),
        lambda_targets: Default::default(),
        reference_sites: Default::default(),
        raw_method_ref_qualifiers: &borrowed.raw_method_ref_qualifiers,
        kotlin_callable_refs: Default::default(),
        kotlin_reference_sites: Default::default(),
        lambda_receiver_scopes: &borrowed.lambda_receiver_scopes,
        implicit_lambda_labels: &borrowed.implicit_lambda_labels,
        captured_mutable_locals: Box::new([]),
        valid_conversions: Default::default(),
        call_arg_targets: Default::default(),
        operator_targets: Default::default(),
        sam_conversions: Default::default(),
        smart_casts: &borrowed.smart_casts,
        smart_cast_declared_types: Default::default(),
        contextual_integer_types: &borrowed.contextual_integer_types,
        discarded_lambda_values: &borrowed.discarded_lambda_values,
    };
    configure(&mut input);
    extract_lowering_facts(input)
}

#[test]
fn empty_input_produces_no_facts() {
    let (mut fixture, source) = TestDb::single_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let facts = extract(db, source, SamRule::Java, &Body::default(), &[], |_| {});
    assert!(facts == BodyLoweringFacts::empty());
}

#[test]
fn argument_targets_and_coercions_dedup_deterministically() {
    let (mut fixture, source) = TestDb::single_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut body = Body::default();
    let arg = body.exprs.alloc(Expr::Missing);
    let call1 = body.exprs.alloc(Expr::Missing);
    let call2 = body.exprs.alloc(Expr::Missing);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let double = Type::new_primitive(db, PrimitiveType::Double);
    let build = |targets| {
        extract(db, source, SamRule::Java, &body, &[Some(int)], |input| {
            input.call_arg_targets.insert(call1, targets);
            input.call_arg_targets.insert(call2, vec![(arg, long)]);
            input.operator_targets.insert(arg, long);
        })
    };
    let a = build(vec![(arg, double), (arg, long), (arg, double)]);
    let b = build(vec![(arg, long), (arg, double)]);
    assert_eq!(a.argument_targets, b.argument_targets);
    assert_eq!(a.argument_targets.len(), 2);
    assert!(a.argument_targets.contains(&(arg, long)));
    assert!(a.argument_targets.contains(&(arg, double)));
    assert_eq!(a.coercions, b.coercions);
    assert_eq!(a.coercions.len(), 2);
    for to in [long, double] {
        assert!(a.coercions.contains(&(
            arg,
            Coercion {
                kind: CoercionKind::PrimitiveWidening,
                from: int,
                to
            }
        )));
    }
}

#[test]
fn kotlin_unfinished_invocations_publish_neither_signature_nor_argument_targets() {
    let (mut fixture, source) = TestDb::single_kotlin("class A { fun f(x: Int): Long = 0L }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let mut body = Body::default();
    let arg = body.exprs.alloc(Expr::Missing);
    let incomplete = body.exprs.alloc(Expr::Missing);
    let complete = body.exprs.alloc(Expr::Missing);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let record = |awaits_completion| KotlinInvocationFact {
        member: (owner, Some(0)),
        is_constructor: false,
        vararg_element: Some(int),
        signature_parameters: Some(Box::new([int])),
        signature_result: Some(long),
        extension_receiver: None,
        suspend: true,
        awaits_completion,
    };
    let facts = extract(db, source, SamRule::Kotlin, &body, &[Some(int)], |input| {
        input.kotlin_invocations.insert(incomplete, record(true));
        input.kotlin_invocations.insert(complete, record(false));
        input.call_arg_targets.insert(incomplete, vec![(arg, long)]);
        input.call_arg_targets.insert(complete, vec![(arg, int)]);
    });
    assert!(facts.invocation(incomplete).is_none());
    let invocation = facts.invocation(complete).expect("completed invocation");
    assert_eq!(invocation.vararg_element, Some(int));
    assert_eq!(
        invocation.signature_parameters.as_deref(),
        Some([int].as_slice())
    );
    assert_eq!(invocation.signature_result, Some(long));
    assert!(invocation.suspend);
    assert_eq!(facts.argument_targets.as_ref(), &[(arg, int)]);
    assert!(facts.coercions.is_empty());
}

#[test]
fn non_functional_targets_are_excluded_but_valid_reference_metadata_is_retained() {
    let (mut fixture, source) = TestDb::single_kotlin("class A");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let facts = extract(db, source, SamRule::Kotlin, &body, &[Some(ty)], |input| {
        input.functional_targets.insert(expr, ty);
        input
            .kotlin_reference_sites
            .insert(expr, (None, false, "topLevel".into()));
        input.lambda_targets.insert(expr, ty);
    });
    assert_eq!(facts.functional_target(expr), None);
    assert_eq!(facts.lambda_target(expr), Some(ty));
    let site = facts
        .reference_site(expr)
        .expect("unqualified callable reference");
    assert_eq!(site.qualifier_type, None);
    assert_eq!(site.name.as_str(), "topLevel");
    assert!(!site.bound);
    assert!(!site.raw_qualifier);
    assert!(!site.kotlin_adapted);
    assert_eq!(site.kotlin_property_mutable, None);
}

#[test]
fn java_invocation_substitution_preserves_signature_and_unchecked_sites() {
    let (mut fixture, source) = TestDb::single_java(
        "class A { <T> T f(Box<T>... x) { return null; } } class Box<T> {} class Item {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let method_owner = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::MethodTypeParams {
            file: source.file_id(db),
            top_level: 0,
            nesting: Box::new([]),
            member_index: 0,
        },
        vlie_salsa::FqName::from_segments("", &["A", "f"]),
    );
    let param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let item_id = resolve_type_id_in_view(db, view, "", "Item").expect("Item");
    let item = Type::new(
        db,
        TypeKind::Applied {
            base: item_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let box_of = |ty| {
        Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([TypeArg::Invariant(ty)]),
                outer: None,
            },
            Nullability::Unknown,
        )
    };
    let raw = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let parameterized = box_of(param);
    let target = box_of(item);
    let mut body = Body::default();
    let argument = body.exprs.alloc(Expr::Missing);
    let call = body.exprs.alloc(Expr::Missing);
    let missing_type = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        method_type_args: SparseMap::from_entries(vec![(
            call,
            SolvedTypeArgs {
                owner: method_owner,
                args: Box::new([item]),
            },
        )]),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Java,
        &body,
        &[Some(raw)],
        &borrowed,
        |input| {
            input.java_invocations.insert(
                call,
                Invocation {
                    polymorphic_signature: false,
                    member: (owner, 0),
                    vararg_element: Some(parameterized),
                    method_type_params: Some(method_owner),
                    signature_parameters: Some(Box::new([parameterized])),
                    signature_result: Some(param),
                    unchecked_args: vec![
                        (missing_type, parameterized),
                        (argument, parameterized),
                        (argument, parameterized),
                    ],
                    unchecked_bound: false,
                },
            );
            input
                .call_arg_targets
                .insert(call, vec![(argument, parameterized)]);
        },
    );
    let invocation = facts.invocation(call).expect("selected invocation");
    assert!(!invocation.polymorphic_signature);
    assert!(!invocation.unchecked_bound);
    assert_eq!(invocation.polymorphic_cast_target, None);
    assert_eq!(invocation.vararg_element, Some(target));
    assert_eq!(
        invocation.signature_parameters.as_deref(),
        Some([target].as_slice())
    );
    assert_eq!(invocation.signature_result, Some(item));
    assert_eq!(
        invocation.unchecked_args.as_ref(),
        &[(argument, target), (missing_type, target)]
    );
    assert_eq!(
        facts
            .method_type_args(call)
            .expect("solved arguments")
            .args
            .as_ref(),
        &[item]
    );
    assert_eq!(facts.argument_targets.as_ref(), &[(argument, target)]);
    assert_eq!(
        facts.coercions_of(argument).collect::<Vec<_>>(),
        [Coercion {
            kind: CoercionKind::UncheckedErasure,
            from: raw,
            to: target
        }]
    );
    assert!(facts.coercions_of(missing_type).next().is_none());
}

#[test]
fn kotlin_completed_generic_constructors_substitute_formals_results_and_varargs() {
    let (mut fixture, source) = TestDb::single_kotlin("class Box<T>(vararg val values: T)");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let param = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let generic_box = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Invariant(param)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let int_box = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Invariant(int)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let arg = body.exprs.alloc(Expr::Missing);
    let complete = body.exprs.alloc(Expr::Missing);
    let incomplete = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        method_type_args: SparseMap::from_entries(vec![(
            complete,
            SolvedTypeArgs {
                owner,
                args: Box::new([int]),
            },
        )]),
        ..Default::default()
    };
    let invocation = || KotlinInvocationFact {
        member: (owner, Some(0)),
        is_constructor: true,
        vararg_element: Some(param),
        signature_parameters: Some(Box::new([param])),
        signature_result: Some(generic_box),
        extension_receiver: None,
        suspend: false,
        awaits_completion: true,
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(int)],
        &borrowed,
        |input| {
            for call in [complete, incomplete] {
                input.kotlin_invocations.insert(call, invocation());
                input.call_arg_targets.insert(call, vec![(arg, param)]);
            }
        },
    );
    assert!(facts.invocation(incomplete).is_none());
    let resolved = facts.invocation(complete).expect("solved constructor");
    assert!(matches!(resolved.member.kind, DefKind::Constructor(member) if member.owner == owner));
    assert_eq!(resolved.vararg_element, Some(int));
    assert_eq!(
        resolved.signature_parameters.as_deref(),
        Some([int].as_slice())
    );
    assert_eq!(resolved.signature_result, Some(int_box));
    assert_eq!(resolved.extension_receiver, None);
    assert!(!resolved.suspend);
    assert_eq!(facts.argument_targets.as_ref(), &[(arg, int)]);
}

/// An implicit Kotlin default constructor has the class declaration as its
/// identity and a real empty parameter list, without a synthetic member slot.
#[test]
fn kotlin_implicit_default_constructor_publishes_class_identity_without_member() {
    let (mut fixture, source) = TestDb::single_kotlin("class Empty");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let class = resolve_type_id_in_view(db, view, "", "Empty").expect("Empty");
    let result = Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let call = body.exprs.alloc(Expr::Missing);
    let facts = extract(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(result)],
        |input| {
            input.kotlin_invocations.insert(
                call,
                KotlinInvocationFact {
                    member: (class, None),
                    is_constructor: true,
                    vararg_element: None,
                    signature_parameters: Some(Box::new([])),
                    signature_result: Some(result),
                    extension_receiver: None,
                    suspend: false,
                    awaits_completion: false,
                },
            );
        },
    );
    let invocation = facts.invocation(call).expect("implicit constructor");
    assert!(matches!(invocation.member.kind, DefKind::Type(owner) if owner == class));
    assert_eq!(
        invocation.signature_parameters.as_deref(),
        Some([].as_slice())
    );
    assert_eq!(invocation.signature_result, Some(result));
    assert_eq!(invocation.vararg_element, None);
    assert!(facts.argument_targets.is_empty());
}

#[test]
fn java_polymorphic_invocation_preserves_cast_target_and_distinct_method_owner() {
    let (mut fixture, source) =
        TestDb::single_java("class A { <T> T call(T x) { return x; } } class Other<T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let other = resolve_type_id_in_view(db, view, "", "Other").expect("Other");
    let method_owner = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::MethodTypeParams {
            file: source.file_id(db),
            top_level: 0,
            nesting: Box::new([]),
            member_index: 0,
        },
        vlie_salsa::FqName::from_segments("", &["A", "call"]),
    );
    let param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let mut body = Body::default();
    let call = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        method_type_args: SparseMap::from_entries(vec![(
            call,
            SolvedTypeArgs {
                owner: other,
                args: Box::new([int]),
            },
        )]),
        polymorphic_cast_targets: [(call, long)].into_iter().collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Java,
        &body,
        &[Some(long)],
        &borrowed,
        |input| {
            input.java_invocations.insert(
                call,
                Invocation {
                    polymorphic_signature: true,
                    member: (owner, 0),
                    vararg_element: None,
                    method_type_params: Some(method_owner),
                    signature_parameters: Some(Box::new([param])),
                    signature_result: Some(param),
                    unchecked_args: Vec::new(),
                    unchecked_bound: true,
                },
            );
        },
    );
    let invocation = facts.invocation(call).expect("selected invocation");
    assert!(invocation.polymorphic_signature);
    assert!(invocation.unchecked_bound);
    assert_eq!(invocation.polymorphic_cast_target, Some(long));
    assert_eq!(
        invocation.signature_parameters.as_deref(),
        Some([param].as_slice())
    );
    assert_eq!(invocation.signature_result, Some(param));
    assert_eq!(invocation.vararg_element, None);
    assert!(invocation.unchecked_args.is_empty());
}

#[test]
fn kotlin_extension_signature_substitutes_receiver_return_and_array_parameter() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "class Host { suspend fun <T> T.pick(vararg items: T): T = this }\nclass Payload",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    let payload = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let method = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::MethodTypeParams {
            file: source.file_id(db),
            top_level: 0,
            nesting: Box::new([]),
            member_index: 0,
        },
        vlie_salsa::FqName::from_segments("", &["Host", "pick"]),
    );
    let variable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method,
            index: 0,
        },
        Nullability::NotNull,
    );
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    let mut body = Body::default();
    let arg = body.exprs.alloc(Expr::Missing);
    let call = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        method_type_args: SparseMap::from_entries(vec![(
            call,
            SolvedTypeArgs {
                owner: method,
                args: Box::new([payload]),
            },
        )]),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(payload)],
        &borrowed,
        |input| {
            input.kotlin_invocations.insert(
                call,
                KotlinInvocationFact {
                    member: (owner, Some(0)),
                    is_constructor: false,
                    vararg_element: Some(variable),
                    signature_parameters: Some(Box::new([array(variable)])),
                    signature_result: Some(variable),
                    extension_receiver: Some(variable),
                    suspend: true,
                    awaits_completion: true,
                },
            );
            input.call_arg_targets.insert(call, vec![(arg, variable)]);
        },
    );
    let recorded = facts.invocation(call).expect("selected extension");
    assert!(matches!(recorded.member.kind, DefKind::Function(member) if member.owner == owner));
    assert_eq!(recorded.extension_receiver, Some(payload));
    assert_eq!(recorded.signature_result, Some(payload));
    assert_eq!(
        recorded.signature_parameters.as_deref(),
        Some([array(payload)].as_slice())
    );
    assert_eq!(recorded.vararg_element, Some(payload));
    assert!(recorded.suspend);
    assert_eq!(facts.argument_targets.as_ref(), &[(arg, payload)]);
}

#[test]
fn java_invocation_takes_precedence_over_kotlin_entry_and_preserves_captured_locals() {
    let (mut fixture, source) = TestDb::single_java("class A { void f() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let func = vlie_hir_queries::file_functions(db, source)[0];
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let mut body = Body::default();
    let shared_call = body.exprs.alloc(Expr::Missing);
    let write_expr = body.exprs.alloc(Expr::Missing);
    let binding = body.bindings.alloc(vlie_hir_queries::Binding {
        name: "counter".into(),
        is_mutable: true,
        annotations: Box::new([]),
    });
    let captured = CapturedMutableLocal {
        binding,
        writes: Box::new([CapturedWrite {
            body: func,
            expr: write_expr,
            value_type: Some(int),
        }]),
    };
    let facts = extract(db, source, SamRule::Java, &body, &[], |input| {
        input.java_invocations.insert(
            shared_call,
            Invocation {
                polymorphic_signature: false,
                member: (owner, 0),
                vararg_element: None,
                method_type_params: None,
                signature_parameters: None,
                signature_result: None,
                unchecked_args: Vec::new(),
                unchecked_bound: false,
            },
        );
        input.kotlin_invocations.insert(
            shared_call,
            KotlinInvocationFact {
                member: (owner, Some(0)),
                is_constructor: true,
                vararg_element: Some(int),
                signature_parameters: Some(Box::new([int])),
                signature_result: Some(int),
                extension_receiver: Some(int),
                suspend: true,
                awaits_completion: false,
            },
        );
        input.captured_mutable_locals = Box::new([captured.clone()]);
    });
    let selected = facts.invocation(shared_call).expect("java invocation wins");
    assert!(matches!(selected.member.kind, DefKind::Function(_)));
    assert_eq!(selected.vararg_element, None);
    assert_eq!(selected.signature_parameters, None);
    assert_eq!(selected.signature_result, None);
    assert_eq!(selected.extension_receiver, None);
    assert!(!selected.suspend);
    assert_eq!(facts.captured_mutable_locals(), &[captured]);
}

#[test]
fn functional_targets_distinguish_non_applied_and_java_versus_kotlin_sam_rules() {
    let mut fixture = TestDb::new();
    let (java_sf, _) = fixture.add_java("public interface JavaSam { void run(); }");
    let (kt_sf, _) =
        fixture.add_kotlin("interface PlainKt { fun run() }\nfun interface FunKt { fun run() }");
    fixture.seal_workspace();
    let db = fixture.db();
    let kt_view = ClassViewKey::of_file(db, kt_sf.file_id(db));
    let applied = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, kt_view, "", name).expect(name),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let java_sam = applied("JavaSam");
    let plain_kt = applied("PlainKt");
    let fun_kt = applied("FunKt");
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let e_prim = body.exprs.alloc(Expr::Missing);
    let e_fn = body.exprs.alloc(Expr::Missing);
    let e_plain = body.exprs.alloc(Expr::Missing);
    let e_fun = body.exprs.alloc(Expr::Missing);
    let e_java = body.exprs.alloc(Expr::Missing);

    let kt_facts = extract(db, kt_sf, SamRule::Kotlin, &body, &[], |input| {
        input.functional_targets.insert(e_prim, int);
        input.functional_targets.insert(e_fn, fn_ty);
        input.functional_targets.insert(e_plain, plain_kt);
        input.functional_targets.insert(e_fun, fun_kt);
        input.functional_targets.insert(e_java, java_sam);
    });
    assert_eq!(kt_facts.functional_target(e_prim), None);
    assert_eq!(kt_facts.functional_target(e_fn), None);
    assert_eq!(kt_facts.functional_target(e_plain), None);
    assert_eq!(kt_facts.functional_target(e_fun), Some(fun_kt));
    assert_eq!(kt_facts.functional_target(e_java), Some(java_sam));

    let java_facts = extract(db, java_sf, SamRule::Java, &body, &[], |input| {
        input.functional_targets.insert(e_prim, int);
        input.functional_targets.insert(e_java, java_sam);
    });
    assert_eq!(java_facts.functional_target(e_prim), None);
    assert_eq!(java_facts.functional_target(e_java), Some(java_sam));
}
