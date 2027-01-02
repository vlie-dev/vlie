// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, kotlin_builtin_type_id};
use vlie_salsa::{Db, TestDb, WellKnownType};
use vlie_type_model::{IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::integer_literal::{
    accepts_constant, common_constant, default_type, is_integer_type,
};
use vlie_type_views::kotlin_view::{builtin, value_type};

fn constant<'db>(db: &'db dyn Db, value: Option<i64>) -> Type<'db> {
    constant_of(db, value, false)
}

fn constant_of<'db>(db: &'db dyn Db, value: Option<i64>, unsigned: bool) -> Type<'db> {
    let constant = IntegerConstant { value, unsigned };
    Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull)
}

fn ic(value: Option<i64>, unsigned: bool) -> IntegerConstant {
    IntegerConstant { value, unsigned }
}

/// A constant is each integer type that holds it, and an operator's
/// result an `Int` or a `Long` alone.
#[test]
fn a_constant_is_each_integer_type_that_holds_it() {
    use PrimitiveType::{Byte, Char, Double, Int, Long, Short};
    let db = TestDb::new();
    let db = db.db();
    let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
    for (value, accepted) in [
        (Some(1), &[Byte, Short, Int, Long][..]),
        (Some(-129), &[Short, Int, Long]),
        (Some(40_000), &[Int, Long]),
        (None, &[Int, Long]),
    ] {
        for target in [Byte, Short, Int, Long, Char, Double] {
            let ty = value_type(db, ClassViewKey::POOL, target);
            assert_eq!(
                checker.is_subtype(constant(db, value), ty),
                accepted.contains(&target),
                "{value:?} as {target:?}"
            );
        }
    }
}

/// An unsigned constant is each unsigned type that holds it and no signed
/// one, and has no integer type in common with a signed constant.
#[test]
fn an_unsigned_constant_is_each_unsigned_type_that_holds_it() {
    let db = TestDb::new();
    let db = db.db();
    let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
    for (value, accepted) in [
        (Some(200), &["UByte", "UShort", "UInt", "ULong"][..]),
        (Some(300), &["UShort", "UInt", "ULong"]),
        (Some(70_000), &["UInt", "ULong"]),
        (None, &["UInt", "ULong"]),
    ] {
        for target in ["UByte", "UShort", "UInt", "ULong", "Int", "Long"] {
            assert_eq!(
                checker.is_subtype(
                    constant_of(db, value, true),
                    builtin(db, ClassViewKey::POOL, target)
                ),
                accepted.contains(&target),
                "{value:?} as {target}"
            );
        }
    }
    let (signed, unsigned) = (constant(db, Some(1)), constant_of(db, Some(1), true));
    assert!(!checker.is_subtype(signed, unsigned));
    assert!(!checker.is_subtype(unsigned, signed));
    let both = checker.jls_lub(&[signed, unsigned]);
    assert!(!matches!(both.kind(db), TypeKind::IntegerLiteral(_)));
}

/// Constants join to the one fewer types hold, and take the integer type
/// beside them, in either order.
#[test]
fn a_constant_takes_the_integer_type_beside_it() {
    let db = TestDb::new();
    let db = db.db();
    let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
    let long = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
    let byte = value_type(db, ClassViewKey::POOL, PrimitiveType::Byte);
    let (one, wide) = (constant(db, Some(1)), constant(db, Some(300)));
    assert_eq!(checker.common_supertype(one, wide), wide);
    assert_eq!(checker.common_supertype(wide, one), wide);
    assert_eq!(checker.common_supertype(one, long), long);
    assert_eq!(checker.jls_lub(&[long, one]), long);
    assert_eq!(checker.jls_lub(&[one, byte]), byte);
    assert_eq!(checker.jls_lub(&[one, wide]), wide);
}

#[test]
fn common_constant_is_commutative_and_enforces_32_bit_bounds() {
    let db = TestDb::new();
    let db = db.db();
    let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
    let one = ic(Some(1), false);
    let two = ic(Some(2), false);
    assert_eq!(common_constant(one, two), common_constant(two, one));
    assert_eq!(common_constant(one, two), Some(two));

    let big_signed = ic(Some(i64::from(i32::MAX) + 1), false);
    let int_ty = value_type(db, ClassViewKey::POOL, PrimitiveType::Int);
    let long_ty = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
    assert!(!accepts_constant(db, int_ty, big_signed));
    assert!(accepts_constant(db, long_ty, big_signed));
    let big_ty = constant(db, big_signed.value);
    assert!(!checker.is_subtype(big_ty, int_ty));
    assert!(checker.is_subtype(big_ty, long_ty));

    let big_unsigned = ic(Some(i64::from(u32::MAX) + 1), true);
    let uint_ty = builtin(db, ClassViewKey::POOL, "UInt");
    let ulong_ty = builtin(db, ClassViewKey::POOL, "ULong");
    assert!(!accepts_constant(db, uint_ty, big_unsigned));
    assert!(accepts_constant(db, ulong_ty, big_unsigned));
    let big_u_ty = constant_of(db, big_unsigned.value, true);
    assert!(!checker.is_subtype(big_u_ty, uint_ty));
    assert!(checker.is_subtype(big_u_ty, ulong_ty));

    let small_ty = constant(db, Some(1));
    let mid_ty = constant(db, Some(300));
    assert!(checker.is_subtype(small_ty, mid_ty));
    assert!(!checker.is_subtype(mid_ty, small_ty));
    assert!(checker.is_subtype(mid_ty, big_ty));
    assert!(!checker.is_subtype(big_ty, mid_ty));

    let op = ic(None, false);
    assert_eq!(common_constant(op, big_signed), Some(big_signed));
    assert_eq!(common_constant(big_signed, op), Some(big_signed));
}

#[test]
fn default_type_and_is_integer_type_cover_signed_unsigned_views_and_nullability() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java("class Probe {}");
    let (_, kt_file) = db.add_kotlin("class KtProbe");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    // `default_type`: signed -> kotlin.Int in Kotlin view, int primitive in Java view;
    // unsigned -> kotlin.UInt in both views.
    let def_signed_kt = default_type(db, kt_view, ic(Some(1), false));
    assert!(def_signed_kt.is_bare(db, WellKnownType::KotlinInt));
    let def_signed_java = default_type(db, java_view, ic(Some(1), false));
    assert_eq!(def_signed_java, Type::new_primitive(db, PrimitiveType::Int));
    let def_unsigned_kt = default_type(db, kt_view, ic(Some(1), true));
    assert!(def_unsigned_kt.is_bare(db, WellKnownType::KotlinUInt));
    let def_unknown_signed = default_type(db, kt_view, ic(None, false));
    assert_eq!(def_unknown_signed, def_signed_kt);
    let def_unknown_unsigned = default_type(db, kt_view, ic(None, true));
    assert_eq!(def_unknown_unsigned, def_unsigned_kt);

    // `is_integer_type` for signed Kotlin classes and Java primitives.
    for prim in PrimitiveType::ALL {
        let expected_signed = matches!(
            prim,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Int | PrimitiveType::Long
        );
        let kt_ty = value_type(db, kt_view, prim);
        let java_ty = Type::new_primitive(db, prim);
        assert_eq!(
            is_integer_type(db, kt_ty, false),
            expected_signed,
            "kt {prim:?} signed"
        );
        assert!(!is_integer_type(db, kt_ty, true), "kt {prim:?} unsigned");
        assert_eq!(
            is_integer_type(db, java_ty, false),
            expected_signed,
            "java {prim:?} signed"
        );
        assert!(
            !is_integer_type(db, java_ty, true),
            "java {prim:?} unsigned"
        );
        // Nullable Kotlin integer classes are NOT bare integer types for `is_integer_type`.
        assert!(!is_integer_type(db, kt_ty.or_null(db), false));
    }

    // `is_integer_type` for unsigned Kotlin classes (non-null only).
    for name in ["UByte", "UShort", "UInt", "ULong"] {
        let ty = builtin(db, kt_view, name);
        assert!(is_integer_type(db, ty, true), "{name} unsigned");
        assert!(!is_integer_type(db, ty, false), "{name} signed");
        assert!(
            !is_integer_type(db, ty.or_null(db), true),
            "{name}? unsigned"
        );
    }

    // Non-integer types always return false.
    for other in [
        builtin(db, kt_view, "Number"),
        builtin(db, kt_view, "String"),
        builtin(db, kt_view, "Any"),
        Type::new_error(db),
        Type::new_unit(db),
    ] {
        assert!(!is_integer_type(db, other, false));
        assert!(!is_integer_type(db, other, true));
    }
}

#[test]
fn accepts_constant_exhaustive_signed_and_unsigned_boundary_values() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;

    let kt_byte = value_type(db, view, PrimitiveType::Byte);
    let kt_short = value_type(db, view, PrimitiveType::Short);
    let kt_int = value_type(db, view, PrimitiveType::Int);
    let kt_long = value_type(db, view, PrimitiveType::Long);
    let signed_types = [kt_byte, kt_short, kt_int, kt_long];

    let kt_ubyte = builtin(db, view, "UByte");
    let kt_ushort = builtin(db, view, "UShort");
    let kt_uint = builtin(db, view, "UInt");
    let kt_ulong = builtin(db, view, "ULong");
    let unsigned_types = [kt_ubyte, kt_ushort, kt_uint, kt_ulong];

    // Exact signed boundary table: [Byte, Short, Int, Long].
    let signed_cases: [(Option<i64>, [bool; 4]); 15] = [
        (Some(0), [true, true, true, true]),
        (Some(i64::from(i8::MIN)), [true, true, true, true]),
        (Some(i64::from(i8::MAX)), [true, true, true, true]),
        (Some(i64::from(i8::MIN) - 1), [false, true, true, true]),
        (Some(i64::from(i8::MAX) + 1), [false, true, true, true]),
        (Some(i64::from(i16::MIN)), [false, true, true, true]),
        (Some(i64::from(i16::MAX)), [false, true, true, true]),
        (Some(i64::from(i16::MIN) - 1), [false, false, true, true]),
        (Some(i64::from(i16::MAX) + 1), [false, false, true, true]),
        (Some(i64::from(i32::MIN)), [false, false, true, true]),
        (Some(i64::from(i32::MAX)), [false, false, true, true]),
        (Some(i64::from(i32::MIN) - 1), [false, false, false, true]),
        (Some(i64::from(i32::MAX) + 1), [false, false, false, true]),
        (Some(i64::MIN), [false, false, false, true]),
        (None, [false, false, true, true]),
    ];
    for (val, expected) in signed_cases {
        let c = ic(val, false);
        for (ty, exp) in signed_types.iter().zip(expected) {
            assert_eq!(
                accepts_constant(db, *ty, c),
                exp,
                "signed {val:?} vs {ty:?}"
            );
        }
        for u_ty in unsigned_types {
            assert!(
                !accepts_constant(db, u_ty, c),
                "signed {val:?} rejected by unsigned"
            );
        }
    }
    assert!(accepts_constant(db, kt_long, ic(Some(i64::MAX), false)));
    assert!(!accepts_constant(db, kt_int, ic(Some(i64::MAX), false)));

    // Exact unsigned boundary table: [UByte, UShort, UInt, ULong].
    let unsigned_cases: [(Option<i64>, [bool; 4]); 10] = [
        (Some(0), [true, true, true, true]),
        (Some(i64::from(u8::MAX)), [true, true, true, true]),
        (Some(i64::from(u8::MAX) + 1), [false, true, true, true]),
        (Some(i64::from(u16::MAX)), [false, true, true, true]),
        (Some(i64::from(u16::MAX) + 1), [false, false, true, true]),
        (Some(i64::from(u32::MAX)), [false, false, true, true]),
        (Some(i64::from(u32::MAX) + 1), [false, false, false, true]),
        (Some(i64::MAX), [false, false, false, true]),
        (Some(-1), [false, false, false, true]),
        (None, [false, false, true, true]),
    ];
    for (val, expected) in unsigned_cases {
        let c = ic(val, true);
        for (ty, exp) in unsigned_types.iter().zip(expected) {
            assert_eq!(
                accepts_constant(db, *ty, c),
                exp,
                "unsigned {val:?} vs {ty:?}"
            );
        }
        for s_ty in signed_types {
            assert!(
                !accepts_constant(db, s_ty, c),
                "unsigned {val:?} rejected by signed"
            );
        }
    }
}

#[test]
fn common_constant_covers_all_tiers_tiebreaks_and_signedness_mismatch() {
    // Cross-signedness always returns None.
    assert_eq!(common_constant(ic(Some(1), false), ic(Some(1), true)), None);
    assert_eq!(common_constant(ic(None, false), ic(None, true)), None);

    // Signed fit-set tiers: 8-bit (4 types) > 16-bit (3) > 32-bit / None (2) > 64-bit (1).
    let c8 = ic(Some(10), false);
    let c16 = ic(Some(1_000), false);
    let c32 = ic(Some(100_000), false);
    let c_none = ic(None, false);
    let c64 = ic(Some(i64::from(i32::MAX) + 10), false);

    for (wider_fit, narrower_fit) in [
        (c8, c16),
        (c8, c32),
        (c8, c_none),
        (c8, c64),
        (c16, c32),
        (c16, c_none),
        (c16, c64),
        (c32, c64),
        (c_none, c64),
    ] {
        assert_eq!(common_constant(wider_fit, narrower_fit), Some(narrower_fit));
        assert_eq!(common_constant(narrower_fit, wider_fit), Some(narrower_fit));
    }

    // Equal fit set (32-bit & None both fit 32 and 64): `None` wins in both orders.
    assert_eq!(common_constant(c32, c_none), Some(c_none));
    assert_eq!(common_constant(c_none, c32), Some(c_none));

    // Equal fit set with two known values: `max` wins deterministically.
    assert_eq!(
        common_constant(ic(Some(-5), false), ic(Some(12), false)),
        Some(ic(Some(12), false))
    );
    assert_eq!(
        common_constant(ic(Some(12), false), ic(Some(-5), false)),
        Some(ic(Some(12), false))
    );

    // Unsigned tiers and tiebreaks.
    let u8c = ic(Some(10), true);
    let u16c = ic(Some(500), true);
    let u32c = ic(Some(70_000), true);
    let u_none = ic(None, true);
    let u64c = ic(Some(i64::from(u32::MAX) + 5), true);
    assert_eq!(common_constant(u8c, u16c), Some(u16c));
    assert_eq!(common_constant(u16c, u32c), Some(u32c));
    assert_eq!(common_constant(u32c, u_none), Some(u_none));
    assert_eq!(common_constant(u_none, u32c), Some(u_none));
    assert_eq!(common_constant(u_none, u64c), Some(u64c));
    assert_eq!(
        common_constant(ic(Some(5), true), ic(Some(200), true)),
        Some(ic(Some(200), true))
    );
}

#[test]
fn integer_literal_subtyping_against_nullable_supertypes_number_comparable_and_lub_settling() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let mut chk = SubtypeChecker::new(db, view);

    let kt_byte = value_type(db, view, PrimitiveType::Byte);
    let kt_short = value_type(db, view, PrimitiveType::Short);
    let kt_int = value_type(db, view, PrimitiveType::Int);
    let kt_long = value_type(db, view, PrimitiveType::Long);
    let kt_uint = builtin(db, view, "UInt");
    let kt_ulong = builtin(db, view, "ULong");
    let kt_number = builtin(db, view, "Number");
    let kt_any = builtin(db, view, "Any");
    let kt_string = builtin(db, view, "String");
    let comp_id = kotlin_builtin_type_id(db, "Comparable").unwrap();
    let comp_of = |arg| {
        Type::new(
            db,
            TypeKind::Applied {
                base: comp_id,
                args: Box::new([TypeArg::Invariant(arg)]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };

    let one = constant(db, Some(1));
    let three_hundred = constant(db, Some(300));
    let huge = constant(db, Some(i64::from(i32::MAX) + 1));
    let op = constant(db, None);
    let one_u = constant_of(db, Some(1), true);
    let huge_u = constant_of(db, Some(i64::from(u32::MAX) + 1), true);

    // Nullable integer targets strip nullability during `check_integer_literal_subtype`.
    assert!(chk.is_subtype(one, kt_byte.or_null(db)));
    assert!(!chk.is_subtype(three_hundred, kt_byte.or_null(db)));
    assert!(chk.is_subtype(three_hundred, kt_short.or_null(db)));
    assert!(chk.is_subtype(huge, kt_long.or_null(db)));
    assert!(!chk.is_subtype(huge, kt_int.or_null(db)));
    assert!(chk.is_subtype(one_u, kt_uint.or_null(db)));
    assert!(!chk.is_subtype(huge_u, kt_uint.or_null(db)));
    assert!(chk.is_subtype(huge_u, kt_ulong.or_null(db)));

    // Non-integer targets fall back to `default_type` (`Int` or `UInt`).
    assert!(chk.is_subtype(one, kt_number));
    assert!(chk.is_subtype(one, kt_any));
    assert!(chk.is_subtype(one, kt_any.or_null(db)));
    assert!(chk.is_subtype(one, comp_of(kt_int)));
    assert!(!chk.is_subtype(one, comp_of(kt_long)));
    assert!(!chk.is_subtype(one, kt_string));

    assert!(!chk.is_subtype(one_u, kt_number));
    assert!(chk.is_subtype(one_u, kt_any));
    assert!(chk.is_subtype(one_u, comp_of(kt_uint)));
    assert!(!chk.is_subtype(one_u, comp_of(kt_int)));

    // Fit-set mutual subtyping between 32-bit known constant and `None` operator result.
    let mid32 = constant(db, Some(40_000));
    assert!(chk.is_subtype(mid32, op));
    assert!(chk.is_subtype(op, mid32));
    assert!(chk.is_subtype(one, op));
    assert!(!chk.is_subtype(op, one));
    assert!(chk.is_subtype(op, huge));
    assert!(!chk.is_subtype(huge, op));

    // `common_supertype` with non-fitting integer type settles constant to `Int` first,
    // yielding `Number & Comparable<...>` (a subtype of `Number`, NOT `Byte`).
    let wide_and_byte = chk.common_supertype(three_hundred, kt_byte);
    assert_eq!(wide_and_byte, chk.common_supertype(kt_byte, three_hundred));
    assert_ne!(wide_and_byte, kt_byte);
    assert!(chk.is_subtype(wide_and_byte, kt_number));

    // Constant + nullable target `Long?` absorbs into `Long?`.
    assert_eq!(
        chk.common_supertype(one, kt_long.or_null(db)),
        kt_long.or_null(db)
    );
    assert_eq!(
        chk.common_supertype(kt_long.or_null(db), one),
        kt_long.or_null(db)
    );

    // Multi-operand `jls_lub` settling (`settle_integer_literals`):
    // `[1, 5, Short]` -> `Short`, `[1, 300, Short]` -> `Short`,
    // `[1, 300, Byte]` -> settles to `lub(Int, Byte)` (subtype of Number, not Byte).
    assert_eq!(
        chk.jls_lub(&[one, constant(db, Some(5)), kt_short]),
        kt_short
    );
    assert_eq!(chk.jls_lub(&[one, three_hundred, kt_short]), kt_short);
    let settled_byte = chk.jls_lub(&[one, three_hundred, kt_byte]);
    assert!(chk.is_subtype(settled_byte, kt_number));
    assert_ne!(settled_byte, kt_byte);

    // `jls_lub` with only integer literals preserves the merged `IntegerLiteral`
    // (and with `null` preserves `IntegerLiteral` on `jls_lub` per `lub.rs` contract).
    assert_eq!(chk.jls_lub(&[one, three_hundred]), three_hundred);
    assert_eq!(
        chk.jls_lub(&[one, Type::new_never(db, Nullability::Nullable)]),
        one
    );
}
