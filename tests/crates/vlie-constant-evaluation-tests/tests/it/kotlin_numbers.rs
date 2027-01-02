// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The functions on numbers, characters and booleans that kotlinc evaluates.
//! Expected values are worked out by hand from the Kotlin standard library
//! and the JVM's arithmetic.

use vlie_constant_evaluation::kotlin_intrinsics::{
    byte_short_bitwise, byte_short_inv, compare_to, floor_div, inc_dec, kotlin_equals, kotlin_mod,
};
use vlie_type_model::constant::{Constant as C, UnsignedConstant as U};

/// One constant of every kind.
fn one_of_each() -> [C; 11] {
    [
        C::Boolean(true),
        C::Byte(1),
        C::Short(1),
        C::Char(1),
        C::Int(1),
        C::Long(1),
        C::Unsigned(U::Int(1)),
        C::Unsigned(U::Long(1)),
        C::Float(1.0),
        C::Double(1.0),
        C::String("1".into()),
    ]
}

#[test]
fn inc_and_dec_step_by_one_and_wrap_at_the_ends() {
    for (value, inc, dec) in [
        (C::Byte(5), C::Byte(6), C::Byte(4)),
        (C::Byte(i8::MAX), C::Byte(i8::MIN), C::Byte(126)),
        (C::Byte(i8::MIN), C::Byte(-127), C::Byte(i8::MAX)),
        (C::Short(i16::MAX), C::Short(i16::MIN), C::Short(32_766)),
        (C::Short(i16::MIN), C::Short(-32_767), C::Short(i16::MAX)),
        (C::Int(i32::MAX), C::Int(i32::MIN), C::Int(i32::MAX - 1)),
        (C::Int(i32::MIN), C::Int(i32::MIN + 1), C::Int(i32::MAX)),
        (C::Long(i64::MAX), C::Long(i64::MIN), C::Long(i64::MAX - 1)),
        (C::Long(i64::MIN), C::Long(i64::MIN + 1), C::Long(i64::MAX)),
        (C::Char(0x61), C::Char(0x62), C::Char(0x60)),
        (C::Char(u16::MAX), C::Char(0), C::Char(0xFFFE)),
        (C::Char(0), C::Char(1), C::Char(u16::MAX)),
        (
            C::Unsigned(U::Byte(u8::MAX)),
            C::Unsigned(U::Byte(0)),
            C::Unsigned(U::Byte(254)),
        ),
        (
            C::Unsigned(U::Short(0)),
            C::Unsigned(U::Short(1)),
            C::Unsigned(U::Short(u16::MAX)),
        ),
        (
            C::Unsigned(U::Int(u32::MAX)),
            C::Unsigned(U::Int(0)),
            C::Unsigned(U::Int(u32::MAX - 1)),
        ),
        (
            C::Unsigned(U::Long(0)),
            C::Unsigned(U::Long(1)),
            C::Unsigned(U::Long(u64::MAX)),
        ),
        (C::Float(1.5), C::Float(2.5), C::Float(0.5)),
        (C::Double(1.5), C::Double(2.5), C::Double(0.5)),
        // One is less than the distance to the next `Float`.
        (
            C::Float(16_777_216.0),
            C::Float(16_777_216.0),
            C::Float(16_777_215.0),
        ),
    ] {
        assert_eq!(inc_dec("inc", &value), Some(inc), "{value:?}");
        assert_eq!(inc_dec("dec", &value), Some(dec), "{value:?}");
    }
}

#[test]
fn inc_and_dec_exist_on_no_other_value() {
    for value in [C::Boolean(true), C::String("a".into())] {
        for name in ["inc", "dec"] {
            assert_eq!(inc_dec(name, &value), None, "{name} {value:?}");
        }
    }
    assert_eq!(inc_dec("plus", &C::Int(1)), None);
}

/// The members of `Int` and `Long` are evaluated elsewhere; these are the
/// extensions of `kotlin.experimental`, which only `Byte` and `Short` have.
#[test]
fn bitwise_extensions_work_on_two_bytes_or_two_shorts() {
    for (name, byte, short) in [
        ("and", 0b0100, 0x0F00),
        ("or", 0b0111, 0x0FF0),
        ("xor", 0b0011, 0x00F0),
    ] {
        assert_eq!(
            byte_short_bitwise(name, &C::Byte(0b0110), &C::Byte(0b0101)),
            Some(C::Byte(byte)),
            "{name}"
        );
        assert_eq!(
            byte_short_bitwise(name, &C::Short(0x0FF0), &C::Short(0x0F00)),
            Some(C::Short(short)),
            "{name}"
        );
        assert_eq!(
            byte_short_bitwise(name, &C::Byte(1), &C::Short(1)),
            None,
            "{name}"
        );
        assert_eq!(
            byte_short_bitwise(name, &C::Int(1), &C::Int(1)),
            None,
            "{name}"
        );
    }
    assert_eq!(
        byte_short_bitwise("and", &C::Byte(-1), &C::Byte(i8::MIN)),
        Some(C::Byte(i8::MIN))
    );
    assert_eq!(byte_short_bitwise("shl", &C::Byte(1), &C::Byte(1)), None);
}

#[test]
fn inv_flips_every_bit_of_a_byte_or_a_short() {
    for (value, expected) in [
        (C::Byte(0), C::Byte(-1)),
        (C::Byte(i8::MAX), C::Byte(i8::MIN)),
        (C::Short(0x00FF), C::Short(-0x0100)),
    ] {
        assert_eq!(byte_short_inv(&value), Some(expected), "{value:?}");
    }
    for value in one_of_each() {
        let defined = matches!(value, C::Byte(_) | C::Short(_));
        assert_eq!(byte_short_inv(&value).is_some(), defined, "{value:?}");
    }
}

#[test]
fn integers_compare_by_value_whatever_their_width() {
    for (a, b, expected) in [
        (C::Byte(1), C::Long(2), -1),
        (C::Long(2), C::Byte(1), 1),
        (C::Short(-1), C::Int(-1), 0),
        (C::Int(i32::MIN), C::Int(i32::MAX), -1),
        (C::Long(i64::MAX), C::Long(i64::MIN), 1),
    ] {
        assert_eq!(compare_to(&a, &b), Some(C::Int(expected)), "{a:?}, {b:?}");
    }
}

/// `Float.compareTo` and `Double.compareTo` are `java.lang.Float.compare` and
/// `java.lang.Double.compare`, a total order.
#[test]
fn floating_values_compare_in_the_total_order_of_the_jvm() {
    let ordered = [
        f64::NEG_INFINITY,
        -1.0,
        -f64::MIN_POSITIVE,
        -0.0,
        0.0,
        f64::MIN_POSITIVE,
        1.0,
        f64::INFINITY,
        f64::NAN,
    ];
    for (i, a) in ordered.into_iter().enumerate() {
        for (j, b) in ordered.into_iter().enumerate() {
            let expected = Some(C::Int(match i.cmp(&j) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }));
            assert_eq!(
                compare_to(&C::Double(a), &C::Double(b)),
                expected,
                "{a}, {b}"
            );
            // The smallest normal `Double` is zero as a `Float`.
            let narrow = |v: f64| {
                if v.abs() == f64::MIN_POSITIVE {
                    f32::MIN_POSITIVE.copysign(v as f32)
                } else {
                    v as f32
                }
            };
            assert_eq!(
                compare_to(&C::Float(narrow(a)), &C::Float(narrow(b))),
                expected,
                "{a}f, {b}f"
            );
        }
    }
    let negative_nan = f64::from_bits(f64::NAN.to_bits() | 1 << 63);
    assert_eq!(
        compare_to(&C::Double(negative_nan), &C::Double(f64::NAN)),
        Some(C::Int(0))
    );
}

/// `Long.compareTo(Float)` converts to `Float`, and anything with a `Double`
/// to `Double`.
#[test]
fn a_mixed_comparison_converts_to_the_wider_type() {
    for (a, b, expected) in [
        (C::Int(16_777_217), C::Float(16_777_216.0), 0),
        (C::Int(16_777_217), C::Double(16_777_216.0), 1),
        (C::Float(0.1), C::Double(0.1), 1),
        (C::Double(0.5), C::Byte(1), -1),
        (C::Long(3), C::Float(2.5), 1),
        (C::Short(0), C::Double(-0.0), 1),
    ] {
        assert_eq!(compare_to(&a, &b), Some(C::Int(expected)), "{a:?}, {b:?}");
    }
}

#[test]
fn characters_booleans_and_unsigned_values_compare_with_their_own_kind() {
    for (a, b, expected) in [
        (C::Char(0x61), C::Char(0x64), -3),
        (C::Char(u16::MAX), C::Char(0), 65_535),
        (C::Boolean(false), C::Boolean(true), -1),
        (C::Boolean(true), C::Boolean(true), 0),
        (C::Boolean(true), C::Boolean(false), 1),
        (C::Unsigned(U::Int(u32::MAX)), C::Unsigned(U::Int(1)), 1),
        (C::Unsigned(U::Int(1)), C::Unsigned(U::Long(u64::MAX)), -1),
        (C::Unsigned(U::Byte(200)), C::Unsigned(U::Short(200)), 0),
    ] {
        assert_eq!(compare_to(&a, &b), Some(C::Int(expected)), "{a:?}, {b:?}");
    }
}

/// Numbers compare with numbers. Every other kind compares with itself.
#[test]
fn values_of_two_kinds_do_not_compare() {
    let kind = |value: &C| match value {
        C::Boolean(_) => 0,
        C::Char(_) => 1,
        C::String(_) => 2,
        C::Unsigned(_) => 3,
        _ => 4,
    };
    for a in one_of_each() {
        for b in one_of_each() {
            assert_eq!(
                compare_to(&a, &b).is_some(),
                kind(&a) == kind(&b),
                "{a:?}, {b:?}"
            );
        }
    }
}

/// `equals` of a boxed value: the type counts, one `NaN` equals another, and
/// the two zeros differ.
#[test]
fn equals_is_that_of_the_boxed_values() {
    for (a, b, expected) in [
        (C::Int(1), C::Int(1), true),
        (C::Int(1), C::Int(2), false),
        (C::Int(1), C::Long(1), false),
        (C::Double(f64::NAN), C::Double(f64::NAN), true),
        (C::Double(0.0), C::Double(-0.0), false),
        (C::Float(f32::NAN), C::Float(f32::NAN), true),
        (C::Float(0.0), C::Float(-0.0), false),
        (C::String("a".into()), C::String("a".into()), true),
        (C::String("a".into()), C::Char(0x61), false),
        (C::Boolean(true), C::Boolean(true), true),
        (C::Int(1), C::Unsigned(U::Int(1)), false),
        (C::Unsigned(U::Int(1)), C::Int(1), false),
        (C::Unsigned(U::Int(1)), C::Unsigned(U::Int(1)), true),
        (C::Unsigned(U::Int(1)), C::Unsigned(U::Int(2)), false),
        (C::Unsigned(U::Int(1)), C::Unsigned(U::Long(1)), false),
    ] {
        assert_eq!(kotlin_equals(&a, &b), C::Boolean(expected), "{a:?}, {b:?}");
    }
}

#[test]
fn floor_div_rounds_toward_negative_infinity() {
    for (a, b, expected) in [
        (7, 2, 3),
        (-7, 2, -4),
        (7, -2, -4),
        (-7, -2, 3),
        (6, 2, 3),
        (-6, 2, -3),
        (0, -5, 0),
        (1, i32::MIN, -1),
        (i32::MIN, 1, i32::MIN),
        // The quotient is one past the largest `Int`.
        (i32::MIN, -1, i32::MIN),
    ] {
        assert_eq!(
            floor_div(&C::Int(a), &C::Int(b)),
            Some(C::Int(expected)),
            "{a}, {b}"
        );
    }
    for (a, b, expected) in [
        (i64::MIN, -1, i64::MIN),
        (i64::MIN, 2, i64::MIN / 2),
        (i64::MIN + 1, 2, i64::MIN / 2),
        (i64::MAX, -1, -i64::MAX),
    ] {
        assert_eq!(
            floor_div(&C::Long(a), &C::Long(b)),
            Some(C::Long(expected)),
            "{a}, {b}"
        );
    }
}

/// `floorDiv` gives an `Int` unless one side is a `Long`, and `mod` the type
/// of its divisor.
#[test]
fn the_result_types_of_integer_division_differ() {
    let values = [C::Byte(-7), C::Short(-7), C::Int(-7), C::Long(-7)];
    for a in &values {
        for (b, rem) in [
            (C::Byte(4), C::Byte(1)),
            (C::Short(4), C::Short(1)),
            (C::Int(4), C::Int(1)),
            (C::Long(4), C::Long(1)),
        ] {
            let long = matches!(a, C::Long(_)) || matches!(b, C::Long(_));
            let quotient = if long { C::Long(-2) } else { C::Int(-2) };
            assert_eq!(floor_div(a, &b), Some(quotient), "{a:?}, {b:?}");
            assert_eq!(kotlin_mod(a, &b), Some(rem), "{a:?}, {b:?}");
        }
    }
}

/// On unsigned values the quotient is a `UInt` unless one side is a `ULong`,
/// and the remainder again has the type of the divisor.
#[test]
fn unsigned_integers_divide_by_their_magnitude() {
    let large = C::Unsigned(U::Int(u32::MAX));
    for (b, quotient, rem) in [
        (U::Byte(200), U::Int(21_474_836), U::Byte(95)),
        (U::Short(200), U::Int(21_474_836), U::Short(95)),
        (U::Int(200), U::Int(21_474_836), U::Int(95)),
        (U::Long(200), U::Long(21_474_836), U::Long(95)),
    ] {
        let b = C::Unsigned(b);
        assert_eq!(floor_div(&large, &b), Some(C::Unsigned(quotient)), "{b:?}");
        assert_eq!(kotlin_mod(&large, &b), Some(C::Unsigned(rem)), "{b:?}");
    }
    let zero = C::Unsigned(U::Int(0));
    assert_eq!(floor_div(&large, &zero), None);
    assert_eq!(kotlin_mod(&large, &zero), None);
}

#[test]
fn mod_has_the_sign_of_its_divisor() {
    for (a, b, expected) in [
        (7, 4, 3),
        (-7, 4, 1),
        (7, -4, -1),
        (-7, -4, -3),
        (8, 4, 0),
        (-8, 4, 0),
        (i64::MIN, -1, 0),
        (i64::MIN, i64::MAX, i64::MAX - 1),
        (1, i64::MIN, i64::MIN + 1),
    ] {
        assert_eq!(
            kotlin_mod(&C::Long(a), &C::Long(b)),
            Some(C::Long(expected)),
            "{a}, {b}"
        );
    }
    assert_eq!(
        kotlin_mod(&C::Long(-1), &C::Byte(i8::MAX)),
        Some(C::Byte(126))
    );
}

#[test]
fn integer_division_by_zero_has_no_value() {
    for zero in [C::Byte(0), C::Short(0), C::Int(0), C::Long(0)] {
        for a in [C::Byte(1), C::Int(0), C::Long(1)] {
            assert_eq!(floor_div(&a, &zero), None, "{a:?}, {zero:?}");
            assert_eq!(kotlin_mod(&a, &zero), None, "{a:?}, {zero:?}");
        }
    }
}

#[test]
fn a_floating_mod_has_the_sign_of_its_divisor_too() {
    for (a, b, expected) in [
        (7.5, 2.0, 1.5),
        (-7.5, 2.0, 0.5),
        (7.5, -2.0, -0.5),
        (-7.5, -2.0, -1.5),
        (4.0, 2.0, 0.0),
        (-4.0, 2.0, -0.0),
        (5.0, f64::INFINITY, 5.0),
        (5.0, f64::NEG_INFINITY, f64::NEG_INFINITY),
        (1.0, 0.0, f64::NAN),
        (f64::INFINITY, 2.0, f64::NAN),
        (f64::NAN, 2.0, f64::NAN),
        (1.0, f64::NAN, f64::NAN),
    ] {
        let (fa, fb) = (C::Float(a as f32), C::Float(b as f32));
        let (da, db) = (C::Double(a), C::Double(b));
        let double = Some(C::Double(expected));
        assert_eq!(
            kotlin_mod(&fa, &fb),
            Some(C::Float(expected as f32)),
            "{a}f, {b}f"
        );
        assert_eq!(kotlin_mod(&da, &db), double, "{a}, {b}");
        assert_eq!(kotlin_mod(&fa, &db), double, "{a}f, {b}");
        assert_eq!(kotlin_mod(&da, &fb), double, "{a}, {b}f");
    }
}

/// The remainder of two `Float` values is a `Float`; the sum with the divisor
/// is rounded to one.
#[test]
fn a_float_mod_rounds_its_sum_to_a_float() {
    let tiny = f32::from_bits(1);
    assert_eq!(
        kotlin_mod(&C::Float(-tiny), &C::Float(1.0)),
        Some(C::Float(1.0))
    );
    assert_eq!(
        kotlin_mod(&C::Float(-tiny), &C::Double(1.0)),
        Some(C::Double(1.0))
    );
    assert_eq!(
        kotlin_mod(&C::Float(-0.1), &C::Float(3.0)),
        Some(C::Float(3.0_f32 - 0.1_f32))
    );
}

#[test]
fn floor_div_and_mod_exist_on_numbers_of_one_family() {
    for other in [
        C::Boolean(true),
        C::Char(1),
        C::String("1".into()),
        C::Unsigned(U::Int(1)),
    ] {
        for number in [C::Int(1), C::Long(1), C::Double(1.0)] {
            assert_eq!(kotlin_mod(&number, &other), None, "{number:?}, {other:?}");
            assert_eq!(kotlin_mod(&other, &number), None, "{other:?}, {number:?}");
            assert_eq!(floor_div(&number, &other), None, "{number:?}, {other:?}");
            assert_eq!(floor_div(&other, &number), None, "{other:?}, {number:?}");
        }
    }
    for float in [C::Float(1.0), C::Double(1.0)] {
        assert_eq!(kotlin_mod(&C::Int(1), &float), None, "{float:?}");
        assert_eq!(kotlin_mod(&float, &C::Int(1)), None, "{float:?}");
        assert_eq!(floor_div(&float, &float), None, "{float:?}");
    }
}
