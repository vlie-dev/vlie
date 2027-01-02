// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, DefKind, Expr, ExprId, ScopeIdx, SolvedTypeArgs, SparseMap};
use vlie_inference_context::context::{
    Invocation, KotlinInvocationFact, LambdaReceiver, ValidConversion,
};
use vlie_inference_context::state::{
    BodyLoweringFacts, Coercion, CoercionKind, LoweringFactsInput,
};
use vlie_inference_lowering_facts::extract_lowering_facts;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type,
    TypeKind,
};
use vlie_type_relations::functional::SamRule;

pub(super) fn extract<'db>(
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
struct BorrowedFacts<'db> {
    solved_postponed: FxHashMap<InferVarId, Type<'db>>,
    lambda_receiver_scopes: FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
    implicit_lambda_labels: FxHashMap<ExprId<'db>, smol_str::SmolStr>,
    method_type_args: SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    polymorphic_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    raw_method_ref_qualifiers: FxHashMap<ExprId<'db>, bool>,
    smart_casts: FxHashSet<ExprId<'db>>,
    contextual_integer_types: FxHashMap<ExprId<'db>, Type<'db>>,
    discarded_lambda_values: Vec<ExprId<'db>>,
}

fn extract_with<'db>(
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
fn java_primitive_conversions_distinguish_widening_constant_narrowing_and_invalid_pairs() {
    let (mut fixture, source) = TestDb::single_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    use CoercionKind::{PrimitiveNarrowing as Narrow, PrimitiveWidening as Widen};
    use PrimitiveType::{Boolean, Byte, Char, Double, Float, Int, Long, Short};
    let cases = [
        (Byte, Short, false, Some(Widen)),
        (Short, Int, false, Some(Widen)),
        (Char, Long, false, Some(Widen)),
        (Long, Float, false, Some(Widen)),
        (Float, Double, false, Some(Widen)),
        (Int, Byte, true, Some(Narrow)),
        (Int, Char, true, Some(Narrow)),
        (Char, Short, true, Some(Narrow)),
        (Int, Byte, false, None),
        (Long, Byte, true, None),
        (Double, Int, true, None),
        (Boolean, Int, false, None),
        (Int, Boolean, false, None),
        (Int, Int, true, None),
    ];
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    for (from, to, constant_narrowing, expected) in cases {
        let from = Type::new_primitive(db, from);
        let to = Type::new_primitive(db, to);
        let facts = extract(db, source, SamRule::Java, &body, &[Some(from)], |input| {
            input.valid_conversions.insert(
                expr,
                ValidConversion {
                    target: to,
                    constant_narrowing,
                },
            );
        });
        assert_eq!(
            facts.coercions_of(expr).collect::<Vec<_>>(),
            expected
                .map(|kind| Coercion { kind, from, to })
                .into_iter()
                .collect::<Vec<_>>(),
            "{from:?} -> {to:?}, constant={constant_narrowing}"
        );
    }
}

#[test]
fn absent_and_error_expression_types_do_not_generate_coercions() {
    let (mut fixture, source) = TestDb::single_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut body = Body::default();
    let absent = body.exprs.alloc(Expr::Missing);
    let invalid = body.exprs.alloc(Expr::Missing);
    let valid = body.exprs.alloc(Expr::Missing);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let error = Type::new_error(db);
    let facts = extract(
        db,
        source,
        SamRule::Java,
        &body,
        &[None, Some(error), Some(int)],
        |input| {
            for expr in [absent, invalid, valid] {
                input.assignment_targets.insert(expr, long);
                input.valid_conversions.insert(
                    expr,
                    ValidConversion {
                        target: long,
                        constant_narrowing: false,
                    },
                );
            }
            input.operator_targets.insert(valid, error);
        },
    );
    assert_eq!(facts.assignment_target(absent), Some(long));
    assert_eq!(facts.assignment_target(invalid), Some(long));
    assert_eq!(
        facts.coercions.as_ref(),
        &[(
            valid,
            Coercion {
                kind: CoercionKind::PrimitiveWidening,
                from: int,
                to: long
            }
        )]
    );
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
        member: (owner, 0),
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
fn java_boxing_unboxing_and_widening_preserve_intermediate_type() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Number extends Object {}");
    fixture.add_java("package java.lang; public class Integer extends Number {}");
    fixture.add_java("package java.lang; public class Byte extends Number {}");
    fixture.add_java("package java.lang; public class String extends Object {}");
    let (source, _) = fixture.add_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let nominal = |name| {
        let base = resolve_type_id_in_view(db, view, "java.lang", name).expect("wrapper");
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        )
    };
    let integer = nominal("Integer");
    let byte_wrapper = nominal("Byte");
    let number = nominal("Number");
    let string = nominal("String");
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let byte = Type::new_primitive(db, PrimitiveType::Byte);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let cases = [
        (
            int,
            integer,
            false,
            vec![Coercion {
                kind: CoercionKind::Boxing,
                from: int,
                to: integer,
            }],
        ),
        (
            int,
            number,
            false,
            vec![Coercion {
                kind: CoercionKind::Boxing,
                from: int,
                to: number,
            }],
        ),
        (int, string, false, vec![]),
        (
            int,
            byte_wrapper,
            true,
            vec![
                Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from: int,
                    to: byte,
                },
                Coercion {
                    kind: CoercionKind::Boxing,
                    from: byte,
                    to: byte_wrapper,
                },
            ],
        ),
        (
            integer,
            int,
            false,
            vec![Coercion {
                kind: CoercionKind::Unboxing,
                from: integer,
                to: int,
            }],
        ),
        (
            integer,
            long,
            false,
            vec![
                Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from: int,
                    to: long,
                },
                Coercion {
                    kind: CoercionKind::Unboxing,
                    from: integer,
                    to: int,
                },
            ],
        ),
        (integer, byte, false, vec![]),
        (string, int, false, vec![]),
    ];
    for (from, to, constant_narrowing, expected) in cases {
        let result = extract(db, source, SamRule::Java, &body, &[Some(from)], |input| {
            input.valid_conversions.insert(
                expr,
                ValidConversion {
                    target: to,
                    constant_narrowing,
                },
            );
        });
        assert_eq!(
            result.coercions_of(expr).collect::<Vec<_>>(),
            expected,
            "{from:?} -> {to:?}"
        );
    }
}

#[test]
fn java_raw_conversion_records_erasure_only_for_the_parameterized_target() {
    let (mut fixture, source) =
        TestDb::single_java("class Box<T> {} class Item {} class Other {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let nominal = |name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "", name).expect("class"),
                args,
                outer: None,
            },
            Nullability::Unknown,
        )
    };
    let item = nominal("Item", Box::new([]));
    let raw = nominal("Box", Box::new([]));
    let parameterized = nominal("Box", Box::new([vlie_type_model::TypeArg::Invariant(item)]));
    let other = nominal("Other", Box::new([]));
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    for (from, to, expected) in [
        (raw, parameterized, Some(CoercionKind::UncheckedErasure)),
        (parameterized, raw, None),
        (other, parameterized, None),
    ] {
        let facts = extract(db, source, SamRule::Java, &body, &[Some(from)], |input| {
            input.valid_conversions.insert(
                expr,
                ValidConversion {
                    target: to,
                    constant_narrowing: false,
                },
            );
        });
        assert_eq!(
            facts.coercions_of(expr).collect::<Vec<_>>(),
            expected
                .map(|kind| Coercion { kind, from, to })
                .into_iter()
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn conversion_targets_reject_nested_missing_types() {
    let (mut fixture, source) = TestDb::single_kotlin("class Box<T>");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let error = Type::new_error(db);
    let error_array = Type::new(db, TypeKind::Array(error), Nullability::NotNull);
    let applied = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Box").expect("Box"),
            args: Box::new([vlie_type_model::TypeArg::Invariant(error_array)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let error_function = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(applied),
            params: Box::new([int]),
            ret: int,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    for bad in [error_array, applied, error_function] {
        for (from, to) in [(bad, int), (int, bad)] {
            let facts = extract(db, source, SamRule::Kotlin, &body, &[Some(from)], |input| {
                input.valid_conversions.insert(
                    expr,
                    ValidConversion {
                        target: to,
                        constant_narrowing: false,
                    },
                );
            });
            assert!(facts.coercions.is_empty(), "{from:?} -> {to:?}");
        }
    }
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
                args: Box::new([vlie_type_model::TypeArg::Invariant(ty)]),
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
        },]
    );
    assert!(facts.coercions_of(missing_type).next().is_none());
}

#[test]
fn smart_casts_require_active_facts_and_integer_adaptation_requires_a_type_change() {
    let (mut fixture, source) = TestDb::single_kotlin("class A");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let declared = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let byte = Type::new_primitive(db, PrimitiveType::Byte);
    let mut body = Body::default();
    let active = body.exprs.alloc(Expr::Missing);
    let inactive = body.exprs.alloc(Expr::Missing);
    let error = body.exprs.alloc(Expr::Missing);
    let literal = body.exprs.alloc(Expr::Missing);
    let unchanged = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        smart_casts: [active, error].into_iter().collect(),
        contextual_integer_types: [(literal, byte), (unchanged, int)].into_iter().collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(narrowed), Some(narrowed), None, Some(int), Some(int)],
        &borrowed,
        |input| {
            input
                .smart_cast_declared_types
                .insert(active, (declared, narrowed));
            input
                .smart_cast_declared_types
                .insert(inactive, (declared, narrowed));
            input
                .smart_cast_declared_types
                .insert(error, (Type::new_error(db), narrowed));
        },
    );
    assert_eq!(
        facts.coercions.as_ref(),
        &[
            (
                active,
                Coercion {
                    kind: CoercionKind::SmartCast,
                    from: declared,
                    to: narrowed
                }
            ),
            (
                literal,
                Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from: int,
                    to: byte
                }
            ),
        ]
    );
}

#[test]
fn discarded_lambda_value_is_recorded_on_the_innermost_value_tail() {
    let (mut fixture, source) = TestDb::single_kotlin("class A");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let unit = vlie_type_views::kotlin_view::unit_type(db, view);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let nothing = Type::new_never(db, Nullability::NotNull);
    let mut body = Body::default();
    let mut types = Vec::new();
    let mut discarded = Vec::new();
    let mut tails = Vec::new();
    for value in [
        Some(int),
        Some(unit),
        Some(nothing),
        Some(Type::new_error(db)),
        None,
    ] {
        let tail = body.exprs.alloc(Expr::Missing);
        types.push(value);
        tails.push(tail);
        let block = body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(tail),
            label: None,
        });
        types.push(value);
        let block = body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(block),
            label: None,
        });
        types.push(value);
        let lambda = body.exprs.alloc(Expr::Lambda {
            params: Box::new([]),
            param_types: Box::new([]),
            return_type: None,
            body: block,
            label: None,
            signature: None,
        });
        types.push(None);
        discarded.push(lambda);
    }
    let empty = body.exprs.alloc(Expr::Block {
        stmts: Box::new([]),
        tail: None,
        label: None,
    });
    types.push(Some(unit));
    discarded.push(body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: empty,
        label: None,
        signature: None,
    }));
    types.push(None);
    let borrowed = BorrowedFacts {
        discarded_lambda_values: discarded,
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &types,
        &borrowed,
        |_| {},
    );
    assert_eq!(
        facts.coercions.as_ref(),
        &[(
            tails[0],
            Coercion {
                kind: CoercionKind::UnitCoercion,
                from: int,
                to: unit
            }
        )]
    );
}

#[test]
fn explicit_reference_metadata_takes_precedence_over_synthetic_reference_recovery() {
    use vlie_inference_context::{context::CallableRefMeta, state::ReferenceSite};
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
fn kotlin_platform_and_primitive_conversions_record_only_applicable_checks() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Integer {}");
    let (source, _) = fixture.add_kotlin("class Payload\nclass Other");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let named = |pkg, name, nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, pkg, name).expect(name),
                args: Box::new([]),
                outer: None,
            },
            nullability,
        )
    };
    let payload = named("", "Payload", Nullability::NotNull);
    let platform = payload.with_top_nullability(db, Nullability::Unknown);
    let nullable = payload.with_top_nullability(db, Nullability::Nullable);
    let other = named("", "Other", Nullability::NotNull);
    let java_integer = named("java.lang", "Integer", Nullability::Unknown);
    let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let nullable_int = int.with_top_nullability(db, Nullability::Nullable);
    let long = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Long);
    let mut body = Body::default();
    let id = body.exprs.alloc(Expr::Missing);
    use CoercionKind::{Boxing, NullCheck, Unboxing};
    for (from, to, kinds) in [
        (platform, payload, vec![NullCheck]),
        (platform, nullable, vec![]),
        (platform, other, vec![]),
        (nullable, payload, vec![]),
        (payload, nullable, vec![]),
        (java_integer, int, vec![Unboxing, NullCheck]),
        (java_integer, long, vec![]),
        (int, nullable_int, vec![Boxing]),
        (nullable_int, int, vec![]),
        (int, long, vec![]),
    ] {
        let facts = extract(db, source, SamRule::Kotlin, &body, &[Some(from)], |input| {
            input.valid_conversions.insert(
                id,
                ValidConversion {
                    target: to,
                    constant_narrowing: false,
                },
            );
        });
        let mut expected = kinds
            .into_iter()
            .map(|kind| Coercion { kind, from, to })
            .collect::<Vec<_>>();
        expected.sort_by_key(|c| c.kind);
        assert_eq!(
            facts.coercions_of(id).collect::<Vec<_>>(),
            expected,
            "{from:?} -> {to:?}"
        );
    }
}

#[test]
fn explicit_sam_conversion_facts_override_implicit_functional_target_recovery() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun interface F { fun f(x: Int): Long }\nfun interface G { fun g(x: Int): Long }\nclass NotSam",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let nominal = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "", name).expect(name),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let f = nominal("F");
    let g = nominal("G");
    let not_sam = nominal("NotSam");
    let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let long = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Long);
    let callback = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int]),
            ret: long,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut body = Body::default();
    let fallback = body.exprs.alloc(Expr::Missing);
    let explicit = body.exprs.alloc(Expr::Missing);
    let malformed = body.exprs.alloc(Expr::Missing);
    let same = body.exprs.alloc(Expr::Missing);
    let facts = extract(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[Some(callback), Some(callback), Some(callback), Some(f)],
        |input| {
            for expr in [fallback, explicit, malformed, same] {
                input.functional_targets.insert(expr, f);
            }
            input.sam_conversions.insert(explicit, (callback, g));
            input.sam_conversions.insert(malformed, (callback, not_sam));
            input.sam_conversions.insert(same, (f, f));
        },
    );
    assert_eq!(facts.functional_target(explicit), Some(f));
    assert_eq!(
        facts.coercions.as_ref(),
        &[
            (
                fallback,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from: callback,
                    to: f
                }
            ),
            (
                explicit,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from: callback,
                    to: g
                }
            ),
        ]
    );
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
            args: Box::new([vlie_type_model::TypeArg::Invariant(param)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let int_box = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([vlie_type_model::TypeArg::Invariant(int)]),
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
        member: (owner, 0),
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
                    member: (owner, 0),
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
