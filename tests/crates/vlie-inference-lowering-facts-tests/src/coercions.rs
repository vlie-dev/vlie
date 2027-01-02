// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Value, boxing, narrowing, smart-cast, and unchecked-erasure coercions.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, Expr};
use vlie_inference_context::context::{Invocation, ValidConversion};
use vlie_inference_context::state::{Coercion, CoercionKind};
use vlie_test_mocks::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};
use vlie_type_relations::functional::SamRule;

use crate::lowering_facts::extract;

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
        (Int, Short, true, Some(Narrow)),
        (Int, Char, true, Some(Narrow)),
        (Short, Byte, true, Some(Narrow)),
        (Short, Char, true, Some(Narrow)),
        (Byte, Char, true, Some(Narrow)),
        (Char, Short, true, Some(Narrow)),
        (Char, Byte, true, Some(Narrow)),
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
            input.operator_targets.insert(absent, long);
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
fn java_boxing_unboxing_and_widening_preserve_intermediate_type() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Number extends Object {}");
    fixture.add_java("package java.lang; public class Integer extends Number {}");
    fixture.add_java("package java.lang; public class Byte extends Number {}");
    fixture.add_java("package java.lang; public class Short extends Number {}");
    fixture.add_java("package java.lang; public class Character extends Object {}");
    fixture.add_java("package java.lang; public class Boolean extends Object {}");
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
    let object = nominal("Object");
    let integer = nominal("Integer");
    let byte_wrapper = nominal("Byte");
    let short_wrapper = nominal("Short");
    let char_wrapper = nominal("Character");
    let bool_wrapper = nominal("Boolean");
    let number = nominal("Number");
    let string = nominal("String");
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let byte = Type::new_primitive(db, PrimitiveType::Byte);
    let char_ty = Type::new_primitive(db, PrimitiveType::Char);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let double = Type::new_primitive(db, PrimitiveType::Double);
    let boolean = Type::new_primitive(db, PrimitiveType::Boolean);
    let int_array = Type::new(db, TypeKind::Array(int), Nullability::Unknown);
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
            integer,
            true,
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
        (
            int,
            object,
            false,
            vec![Coercion {
                kind: CoercionKind::Boxing,
                from: int,
                to: object,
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
            byte,
            char_wrapper,
            true,
            vec![
                Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from: byte,
                    to: char_ty,
                },
                Coercion {
                    kind: CoercionKind::Boxing,
                    from: char_ty,
                    to: char_wrapper,
                },
            ],
        ),
        (int, byte_wrapper, false, vec![]),
        (byte, short_wrapper, true, vec![]),
        (long, byte_wrapper, true, vec![]),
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
        (
            char_wrapper,
            int,
            false,
            vec![
                Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from: char_ty,
                    to: int,
                },
                Coercion {
                    kind: CoercionKind::Unboxing,
                    from: char_wrapper,
                    to: char_ty,
                },
            ],
        ),
        (
            byte_wrapper,
            double,
            false,
            vec![
                Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from: byte,
                    to: double,
                },
                Coercion {
                    kind: CoercionKind::Unboxing,
                    from: byte_wrapper,
                    to: byte,
                },
            ],
        ),
        (
            bool_wrapper,
            boolean,
            false,
            vec![Coercion {
                kind: CoercionKind::Unboxing,
                from: bool_wrapper,
                to: boolean,
            }],
        ),
        (integer, byte, false, vec![]),
        (string, int, false, vec![]),
        (int_array, int, false, vec![]),
        (int, int_array, true, vec![]),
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
            "{from:?} -> {to:?}, constant={constant_narrowing}"
        );
    }
}

#[test]
fn java_boxing_without_wrapper_declaration_does_not_fabricate_supertype_boxing() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (source, _) = fixture.add_java("class A {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let object = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.lang", "Object").expect("Object"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let facts = extract(db, source, SamRule::Java, &body, &[Some(int)], |input| {
        input.valid_conversions.insert(
            expr,
            ValidConversion {
                target: object,
                constant_narrowing: false,
            },
        );
    });
    assert!(facts.coercions.is_empty());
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
    let parameterized = nominal("Box", Box::new([TypeArg::Invariant(item)]));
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
fn unchecked_args_skip_error_identity_and_solver_state_coercions() {
    let (mut fixture, source) =
        TestDb::single_java("class A { void f(Box<Item> x) {} } class Box<T> {} class Item {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, source.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").expect("A");
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let item = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Item").expect("Item"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let raw = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let parameterized = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([TypeArg::Invariant(item)]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let error = Type::new_error(db);
    let transient = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: item,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let mut body = Body::default();
    let valid_arg = body.exprs.alloc(Expr::Missing);
    let err_from_arg = body.exprs.alloc(Expr::Missing);
    let err_to_arg = body.exprs.alloc(Expr::Missing);
    let same_arg = body.exprs.alloc(Expr::Missing);
    let solver_arg = body.exprs.alloc(Expr::Missing);
    let call = body.exprs.alloc(Expr::Missing);
    let facts = extract(
        db,
        source,
        SamRule::Java,
        &body,
        &[
            Some(raw),
            Some(error),
            Some(raw),
            Some(parameterized),
            Some(transient),
        ],
        |input| {
            input.java_invocations.insert(
                call,
                Invocation {
                    polymorphic_signature: false,
                    member: (owner, 0),
                    vararg_element: None,
                    method_type_params: None,
                    signature_parameters: None,
                    signature_result: None,
                    unchecked_args: vec![
                        (valid_arg, parameterized),
                        (err_from_arg, parameterized),
                        (err_to_arg, error),
                        (same_arg, parameterized),
                        (solver_arg, parameterized),
                    ],
                    unchecked_bound: false,
                },
            );
        },
    );
    assert_eq!(facts.invocation(call).unwrap().unchecked_args.len(), 5);
    assert_eq!(
        facts.coercions.as_ref(),
        &[(
            valid_arg,
            Coercion {
                kind: CoercionKind::UncheckedErasure,
                from: raw,
                to: parameterized,
            }
        )]
    );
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
            args: Box::new([TypeArg::Invariant(error_array)]),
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
fn value_coercions_ignore_never_unit_and_solver_state_operands() {
    for rule in [SamRule::Java, SamRule::Kotlin] {
        let (mut fixture, source) = if rule.is_kotlin() {
            TestDb::single_kotlin("class Box<T>\nclass Payload")
        } else {
            TestDb::single_java("class Box<T> {} class Payload {}")
        };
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
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let never = Type::new_never(db, Nullability::NotNull);
        let unit = Type::new_unit(db);
        let mut body = Body::default();
        let expr = body.exprs.alloc(Expr::Missing);
        let call = body.exprs.alloc(Expr::Missing);
        for (from, to) in [
            (never, int),
            (int, never),
            (unit, int),
            (int, unit),
            (transient, payload),
        ] {
            let facts = extract(db, source, rule, &body, &[Some(from)], |input| {
                input.valid_conversions.insert(
                    expr,
                    ValidConversion {
                        target: to,
                        constant_narrowing: true,
                    },
                );
            });
            assert!(
                facts.coercions.is_empty(),
                "rule={rule:?}, {from:?} -> {to:?}"
            );
        }

        let absent_arg = extract(db, source, rule, &body, &[None], |input| {
            input.call_arg_targets.insert(call, vec![(expr, long)]);
        });
        assert_eq!(absent_arg.argument_targets.as_ref(), &[(expr, long)]);
        assert!(absent_arg.coercions.is_empty());
    }
}
