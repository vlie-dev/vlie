// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's unsigned constants: their width, conversions and operators.
//! The values follow the documentation of `UByte`, `UShort`, `UInt` and
//! `ULong` in the Kotlin standard library.

use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::UnsignedConstant::{self as V};
use vlie_type_model::constant::UnsignedType::{self as T};
use vlie_type_model::constant::{BinaryOperator as B, Constant as C, UnaryOperator as U};

const TYPES: [T; 4] = [T::Byte, T::Short, T::Int, T::Long];

#[test]
fn an_unsigned_type_has_a_name_a_width_and_a_maximum() {
    for (name, ty, bits, max) in [
        ("UByte", T::Byte, 8, 255),
        ("UShort", T::Short, 16, 65_535),
        ("UInt", T::Int, 32, 4_294_967_295),
        ("ULong", T::Long, 64, 18_446_744_073_709_551_615),
    ] {
        assert_eq!(T::from_kotlin_name(name), Some(ty));
        assert_eq!((ty.bits(), ty.max_value()), (bits, max), "{name}");
        assert_eq!(ty.from_bits(u64::MAX).magnitude(), max, "{name}");
        assert_eq!(ty.from_bits(u64::MAX).ty(), ty);
    }
    for name in ["Int", "uint", "UIntArray", "kotlin.UInt", ""] {
        assert_eq!(T::from_kotlin_name(name), None, "{name}");
    }
}

#[test]
fn a_value_keeps_the_low_bits_of_its_width() {
    let bits = 0xFEDC_BA98_8765_4321;
    assert_eq!(T::Byte.from_bits(bits), V::Byte(0x21));
    assert_eq!(T::Short.from_bits(bits), V::Short(0x4321));
    assert_eq!(T::Int.from_bits(bits), V::Int(0x8765_4321));
    assert_eq!(T::Long.from_bits(bits), V::Long(bits));
}

/// `(-1).toUByte()` keeps the low bits, and so does a widening conversion of
/// a negative number, which extends its sign first.
#[test]
fn a_signed_integer_converts_by_its_bits() {
    for value in [C::Byte(-2), C::Short(-2), C::Int(-2), C::Long(-2)] {
        for ty in TYPES {
            let expected = ty.from_bits(ty.max_value() - 1);
            assert_eq!(ty.convert(&value), Some(C::Unsigned(expected)), "{value:?}");
        }
    }
    let wide = C::Unsigned(V::Long(0x1_0000_0102));
    assert_eq!(T::Byte.convert(&wide), Some(C::Unsigned(V::Byte(2))));
    assert_eq!(T::Int.convert(&wide), Some(C::Unsigned(V::Int(0x102))));
    // An unsigned number is extended with zeros.
    let narrow = C::Unsigned(V::Byte(0xFF));
    assert_eq!(T::Long.convert(&narrow), Some(C::Unsigned(V::Long(0xFF))));
}

/// `Double.toUInt()` cuts the fraction, saturates, and gives zero for `NaN`
/// and below zero. There is no conversion to the two narrow types.
#[test]
fn a_floating_number_converts_by_saturating() {
    for (value, int, long) in [
        (1.9, 1, 1),
        (-1.0, 0, 0),
        (f64::NAN, 0, 0),
        (4_294_967_296.0, u32::MAX, 1 << 32),
        (1e30, u32::MAX, u64::MAX),
    ] {
        for value in [C::Double(value), C::Float(value as f32)] {
            assert_eq!(T::Int.convert(&value), Some(C::Unsigned(V::Int(int))));
            assert_eq!(T::Long.convert(&value), Some(C::Unsigned(V::Long(long))));
            assert_eq!(T::Byte.convert(&value), None);
            assert_eq!(T::Short.convert(&value), None);
        }
    }
}

#[test]
fn a_value_that_is_no_number_does_not_convert() {
    for value in [C::Boolean(true), C::Char(1), C::String("1".into())] {
        for ty in TYPES {
            assert_eq!(ty.convert(&value), None, "{value:?} to {ty:?}");
        }
    }
}

#[test]
fn the_jvm_field_holds_the_same_bits_with_a_sign() {
    for (value, field) in [
        (V::Byte(0xFF), C::Byte(-1)),
        (V::Short(0x8000), C::Short(i16::MIN)),
        (V::Int(u32::MAX), C::Int(-1)),
        (V::Long(1 << 63), C::Long(i64::MIN)),
        (V::Int(7), C::Int(7)),
    ] {
        assert_eq!(value.jvm_value(), field);
    }
}

#[test]
fn an_unsigned_number_converts_to_signed_ones() {
    use PrimitiveType as P;
    let max = V::Int(u32::MAX);
    for (target, expected) in [
        (P::Byte, Some(C::Byte(-1))),
        (P::Short, Some(C::Short(-1))),
        (P::Int, Some(C::Int(-1))),
        (P::Long, Some(C::Long(4_294_967_295))),
        (P::Float, Some(C::Float(4_294_967_296.0))),
        (P::Double, Some(C::Double(4_294_967_295.0))),
        (P::Char, None),
        (P::Boolean, None),
    ] {
        assert_eq!(max.to_signed(target), expected, "{target:?}");
    }
    let max = V::Long(u64::MAX);
    assert_eq!(max.to_signed(P::Long), Some(C::Long(-1)));
    let two_to_64 = 18_446_744_073_709_551_616.0;
    assert_eq!(max.to_signed(P::Double), Some(C::Double(two_to_64)));
    // Rounded to `Double` and then to `Float`: rounding once gives the next
    // `Float` up.
    let twice = V::Long((1 << 60) + (1 << 36) + 1);
    let rounded = C::Float(1_152_921_504_606_846_976.0);
    assert_eq!(twice.to_signed(P::Float), Some(rounded));
}

#[test]
fn inversion_is_the_only_unary_operator() {
    for (value, inverted) in [
        (V::Byte(1), V::Byte(0xFE)),
        (V::Short(0), V::Short(0xFFFF)),
        (V::Int(u32::MAX), V::Int(0)),
        (V::Long(0), V::Long(u64::MAX)),
    ] {
        assert_eq!(value.fold_unary(U::BitNot), Some(C::Unsigned(inverted)));
        for op in [U::Plus, U::Neg, U::Not] {
            assert_eq!(value.fold_unary(op), None, "{op:?} {value:?}");
        }
    }
}

#[track_caller]
fn folds(l: V, op: B, r: V, expected: Option<&C>) {
    let folded = l.fold_binary(op, &C::Unsigned(r));
    assert_eq!(folded.as_ref(), expected, "{l:?} {op:?} {r:?}");
}

/// `UByte + UByte` is a `UInt`, and a `ULong` on either side makes a `ULong`.
#[test]
fn arithmetic_promotes_to_uint_at_least() {
    for (l, r, sum) in [
        (V::Byte(255), V::Byte(1), V::Int(256)),
        (V::Byte(255), V::Short(1), V::Int(256)),
        (V::Short(65_535), V::Int(1), V::Int(65_536)),
        (V::Byte(1), V::Long(2), V::Long(3)),
        (V::Long(2), V::Byte(1), V::Long(3)),
    ] {
        folds(l, B::Add, r, Some(&C::Unsigned(sum)));
    }
}

#[test]
fn arithmetic_wraps_at_the_width_of_its_result() {
    let int = |v| C::Unsigned(V::Int(v));
    let long = |v| C::Unsigned(V::Long(v));
    folds(V::Int(u32::MAX), B::Add, V::Int(1), Some(&int(0)));
    folds(V::Int(0), B::Sub, V::Int(1), Some(&int(u32::MAX)));
    folds(V::Byte(0), B::Sub, V::Byte(1), Some(&int(u32::MAX)));
    folds(V::Int(1 << 31), B::Mul, V::Int(2), Some(&int(0)));
    folds(V::Int(u32::MAX), B::Div, V::Int(2), Some(&int(0x7FFF_FFFF)));
    folds(V::Int(u32::MAX), B::Rem, V::Int(10), Some(&int(5)));
    folds(V::Long(u64::MAX), B::Add, V::Long(1), Some(&long(0)));
    folds(V::Long(0), B::Sub, V::Int(1), Some(&long(u64::MAX)));
    folds(V::Long(1 << 63), B::Mul, V::Long(2), Some(&long(0)));
    folds(
        V::Long(u64::MAX),
        B::Div,
        V::Long(2),
        Some(&long(u64::MAX >> 1)),
    );
    for op in [B::Div, B::Rem] {
        folds(V::Int(1), op, V::Int(0), None);
        folds(V::Long(1), op, V::Byte(0), None);
    }
}

/// `and`, `or` and `xor` are declared for two values of one type only.
#[test]
fn bitwise_functions_keep_the_one_type_of_their_operands() {
    for ty in TYPES {
        let (a, b) = (ty.from_bits(0b1100), ty.from_bits(0b1010));
        for (op, bits) in [(B::BitAnd, 0b1000), (B::BitOr, 0b1110), (B::BitXor, 0b0110)] {
            folds(a, op, b, Some(&C::Unsigned(ty.from_bits(bits))));
            let wider = if ty == T::Long { T::Int } else { T::Long };
            folds(a, op, wider.from_bits(1), None);
        }
    }
}

/// Ordering is declared across widths, equality within one.
#[test]
fn comparisons_read_the_whole_magnitude() {
    let (small, big) = (V::Byte(1), V::Long(1 << 63));
    for (op, small_first, big_first, same) in [
        (B::Lt, true, false, false),
        (B::Gt, false, true, false),
        (B::Le, true, false, true),
        (B::Ge, false, true, true),
    ] {
        folds(small, op, big, Some(&C::Boolean(small_first)));
        folds(big, op, small, Some(&C::Boolean(big_first)));
        folds(big, op, big, Some(&C::Boolean(same)));
    }
    for (op, same) in [(B::Eq, true), (B::Ne, false)] {
        folds(V::Int(1), op, V::Int(1), Some(&C::Boolean(same)));
        folds(V::Int(1), op, V::Int(2), Some(&C::Boolean(!same)));
        folds(V::Int(1), op, V::Long(1), None);
    }
}

/// `shl` and `shr` exist on `UInt` and `ULong`, take an `Int` and fill with
/// zeros.
#[test]
fn shifts_take_an_int_distance_and_fill_with_zeros() {
    for (value, op, distance, shifted) in [
        (V::Int(1), B::Shl, 31, V::Int(1 << 31)),
        (V::Int(1), B::Shl, 32, V::Int(1)),
        (V::Int(3), B::Shl, 31, V::Int(1 << 31)),
        (V::Int(1 << 31), B::Shr, 31, V::Int(1)),
        (V::Int(1 << 31), B::Shr, -1, V::Int(1)),
        (V::Long(1), B::Shl, 32, V::Long(1 << 32)),
        (V::Long(1 << 63), B::Shr, 63, V::Long(1)),
        (V::Long(5), B::Shr, 64, V::Long(5)),
    ] {
        let folded = value.fold_binary(op, &C::Int(distance));
        assert_eq!(
            folded,
            Some(C::Unsigned(shifted)),
            "{value:?} {op:?} {distance}"
        );
    }
    for op in [B::Shl, B::Shr] {
        assert_eq!(V::Byte(1).fold_binary(op, &C::Int(1)), None);
        assert_eq!(V::Short(1).fold_binary(op, &C::Int(1)), None);
        assert_eq!(V::Int(1).fold_binary(op, &C::Long(1)), None);
        folds(V::Int(1), op, V::Int(1), None);
    }
}

#[test]
fn other_operators_and_signed_operands_have_no_value() {
    for op in [B::UShr, B::CondAnd, B::CondOr] {
        folds(V::Int(1), op, V::Int(1), None);
    }
    for right in [C::Int(1), C::Double(1.0), C::String("1".into())] {
        for op in [B::Add, B::Lt, B::Eq, B::BitAnd, B::UShr] {
            assert_eq!(V::Int(1).fold_binary(op, &right), None, "{op:?} {right:?}");
        }
    }
}
