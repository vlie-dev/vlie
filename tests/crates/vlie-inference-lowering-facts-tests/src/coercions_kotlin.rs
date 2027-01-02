// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Smart-cast, discarded-lambda, Kotlin platform/primitive, and SAM override coercions.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, Expr};
use vlie_inference_context::context::ValidConversion;
use vlie_inference_context::state::{Coercion, CoercionKind};
use vlie_test_mocks::TestDb;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::functional::SamRule;

use crate::lowering_facts::{BorrowedFacts, extract, extract_with};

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
    let error = Type::new_error(db);
    let mut body = Body::default();
    let active = body.exprs.alloc(Expr::Missing);
    let inactive = body.exprs.alloc(Expr::Missing);
    let error_declared = body.exprs.alloc(Expr::Missing);
    let error_narrowed = body.exprs.alloc(Expr::Missing);
    let identity_cast = body.exprs.alloc(Expr::Missing);
    let literal = body.exprs.alloc(Expr::Missing);
    let unchanged = body.exprs.alloc(Expr::Missing);
    let absent_int = body.exprs.alloc(Expr::Missing);
    let error_from_int = body.exprs.alloc(Expr::Missing);
    let error_to_int = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        smart_casts: [active, error_declared, error_narrowed, identity_cast]
            .into_iter()
            .collect(),
        contextual_integer_types: [
            (literal, byte),
            (unchanged, int),
            (absent_int, byte),
            (error_from_int, byte),
            (error_to_int, error),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[
            Some(narrowed),
            Some(narrowed),
            None,
            None,
            Some(narrowed),
            Some(int),
            Some(int),
            None,
            Some(error),
            Some(int),
        ],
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
                .insert(error_declared, (error, narrowed));
            input
                .smart_cast_declared_types
                .insert(error_narrowed, (declared, error));
            input
                .smart_cast_declared_types
                .insert(identity_cast, (narrowed, narrowed));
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
fn java_discarded_lambda_uses_void_target_and_skips_non_lambda_and_solver_state_tails() {
    let (mut fixture, source) = TestDb::single_java("class Box<T> {} class Payload {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let payload = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let transient = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: payload,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let mut body = Body::default();
    let direct_tail = body.exprs.alloc(Expr::Missing);
    let solver_tail = body.exprs.alloc(Expr::Missing);
    let non_lambda = body.exprs.alloc(Expr::Missing);
    let direct_lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: direct_tail,
        label: None,
        signature: None,
    });
    let solver_lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: solver_tail,
        label: None,
        signature: None,
    });
    let borrowed = BorrowedFacts {
        discarded_lambda_values: vec![direct_lambda, solver_lambda, non_lambda],
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Java,
        &body,
        &[Some(int), Some(transient), Some(int), None, None],
        &borrowed,
        |_| {},
    );
    assert_eq!(
        facts.coercions.as_ref(),
        &[(
            direct_tail,
            Coercion {
                kind: CoercionKind::UnitCoercion,
                from: int,
                to: Type::new_unit(db),
            }
        )]
    );
}

#[test]
fn kotlin_platform_and_primitive_conversions_record_only_applicable_checks() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Integer {}");
    fixture.add_kotlin("package kotlin\nopen class Any\nclass Int : Any()");
    let (source, _) = fixture.add_kotlin("class Payload\nclass Other\nclass Holder<T>");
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
    let any = named("kotlin", "Any", Nullability::NotNull);
    let nullable_any = any.with_top_nullability(db, Nullability::Nullable);
    let kotlin_int_class = named("kotlin", "Int", Nullability::NotNull);
    let kotlin_int_platform = kotlin_int_class.with_top_nullability(db, Nullability::Unknown);
    let java_integer = named("java.lang", "Integer", Nullability::Unknown);
    let holder_id = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");
    let nullable_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let platform_tp = nullable_tp.with_top_nullability(db, Nullability::Unknown);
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
        (platform_tp, nullable_tp, vec![]),
        (nullable, payload, vec![]),
        (payload, nullable, vec![]),
        (java_integer, int, vec![Unboxing, NullCheck]),
        (kotlin_int_platform, int, vec![Unboxing, NullCheck]),
        (java_integer, long, vec![]),
        (int, nullable_int, vec![Boxing]),
        (int, any, vec![Boxing]),
        (int, nullable_any, vec![Boxing]),
        (int, java_integer, vec![Boxing]),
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
    let error = Type::new_error(db);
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
    let error_callback = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([error]),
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
    let err_explicit = body.exprs.alloc(Expr::Missing);
    let non_fn_fallback = body.exprs.alloc(Expr::Missing);
    let err_fn_fallback = body.exprs.alloc(Expr::Missing);
    let absent_fallback = body.exprs.alloc(Expr::Missing);
    let facts = extract(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[
            Some(callback),
            Some(callback),
            Some(callback),
            Some(f),
            Some(callback),
            Some(not_sam),
            Some(error_callback),
            None,
        ],
        |input| {
            for expr in [
                fallback,
                explicit,
                malformed,
                same,
                err_explicit,
                non_fn_fallback,
                err_fn_fallback,
                absent_fallback,
            ] {
                input.functional_targets.insert(expr, f);
            }
            input.sam_conversions.insert(explicit, (callback, g));
            input.sam_conversions.insert(malformed, (callback, not_sam));
            input.sam_conversions.insert(same, (f, f));
            input.sam_conversions.insert(err_explicit, (error, g));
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
fn fallback_sam_and_contextual_integer_coercions_reject_solver_state_sources() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "class Box<T>\nclass Payload\nfun interface Consumer { fun accept(x: Payload) }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
    let payload = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Payload").expect("Payload"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let consumer = Type::new(
        db,
        TypeKind::Applied {
            base: consumer_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let transient = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: payload,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: vlie_type_model::InferVarId(7),
            flavour: vlie_type_model::InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let unit = vlie_type_views::kotlin_view::unit_type(db, view);
    let transient_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([transient]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let infer_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([infer_var]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let byte = Type::new_primitive(db, PrimitiveType::Byte);
    let mut body = Body::default();
    let sam_transient = body.exprs.alloc(Expr::Missing);
    let sam_infer = body.exprs.alloc(Expr::Missing);
    let int_transient = body.exprs.alloc(Expr::Missing);
    let int_infer = body.exprs.alloc(Expr::Missing);
    let borrowed = BorrowedFacts {
        contextual_integer_types: [(int_transient, byte), (int_infer, byte)]
            .into_iter()
            .collect(),
        ..Default::default()
    };
    let facts = extract_with(
        db,
        source,
        SamRule::Kotlin,
        &body,
        &[
            Some(transient_fn),
            Some(infer_fn),
            Some(transient),
            Some(infer_var),
        ],
        &borrowed,
        |input| {
            input.functional_targets.insert(sam_transient, consumer);
            input.functional_targets.insert(sam_infer, consumer);
        },
    );
    assert!(
        facts.coercions.is_empty(),
        "solver-state sources must never emit fallback SAM or contextual integer coercions: {:?}",
        facts.coercions
    );
}
