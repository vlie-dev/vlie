// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Folding of operators on constants, and the conversions of constants.

use std::hash::BuildHasher as _;

use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::Constant::{self, *};
use vlie_type_model::constant::{
    BinaryOperator as B, Operand, UnaryOperator as U, UnsignedConstant, fold_binary, fold_unary,
};

fn string(text: &str) -> Constant {
    String(text.into())
}

/// One constant of each type, all of value one or its like.
fn one_of_each() -> [Constant; 10] {
    [
        Boolean(true),
        Byte(1),
        Short(1),
        Char(1),
        Int(1),
        Long(1),
        Unsigned(UnsignedConstant::Int(1)),
        Float(1.0),
        Double(1.0),
        string("1"),
    ]
}

#[track_caller]
fn folds(op: B, l: &Constant, r: &Constant, expected: impl Into<Option<Constant>>) {
    assert_eq!(fold_binary(op, l, r), expected.into(), "{l:?} {op:?} {r:?}");
}

/// Every operator on `int`, with the signs where division and shifts differ
/// from Rust's or from `>>>` (JLS 15.17 to 15.24).
#[test]
fn int_operators_fold() {
    for (op, l, r, expected) in [
        (B::Add, i32::MAX, 1, i32::MIN),
        (B::Sub, i32::MIN, 1, i32::MAX),
        (B::Mul, 0x1_0001, 0x1_0001, 0x2_0001),
        (B::Div, -7, 2, -3),
        (B::Rem, -7, 2, -1),
        (B::Rem, 7, -2, 1),
        (B::BitAnd, 0b1100, 0b1010, 0b1000),
        (B::BitOr, 0b1100, 0b1010, 0b1110),
        (B::BitXor, 0b1100, 0b1010, 0b0110),
        (B::Shl, 1, 31, i32::MIN),
        (B::Shl, 1, -1, i32::MIN),
        (B::Shr, i32::MIN, 31, -1),
        (B::Shr, -8, 33, -4),
        (B::UShr, i32::MIN, 31, 1),
        (B::UShr, -1, 32, -1),
    ] {
        folds(op, &Int(l), &Int(r), Int(expected));
    }
    folds(B::Div, &Int(1), &Int(0), None);
    folds(B::Rem, &Int(1), &Int(0), None);
}

#[test]
fn long_operators_fold() {
    for (op, l, r, expected) in [
        (B::Add, i64::MAX, 1, i64::MIN),
        (B::Sub, i64::MIN, 1, i64::MAX),
        (B::Mul, 1 << 32, 1 << 32, 0),
        (B::Div, i64::MIN, -1, i64::MIN),
        (B::Div, -7, 2, -3),
        (B::Rem, i64::MIN, -1, 0),
        (B::Rem, -7, 2, -1),
        (B::BitAnd, -1, 1 << 40, 1 << 40),
        (B::BitOr, 1, 1 << 40, (1 << 40) + 1),
        (B::BitXor, -1, 1 << 40, !(1 << 40)),
        (B::Shl, 1, 63, i64::MIN),
        (B::Shl, 1, 64, 1),
        (B::Shr, i64::MIN, 63, -1),
        (B::UShr, i64::MIN, 63, 1),
    ] {
        folds(op, &Long(l), &Long(r), Long(expected));
    }
    folds(B::Div, &Long(1), &Long(0), None);
    folds(B::Rem, &Long(1), &Long(0), None);
}

/// A shift's distance keeps its own type: `1 << 32L` stays an `int` and uses
/// five bits of the distance, `1L << 32` stays a `long` and uses six.
#[test]
fn a_shift_masks_its_distance_by_the_type_of_the_left_operand() {
    folds(B::Shl, &Int(1), &Long(32), Int(1));
    folds(B::Shl, &Long(1), &Int(32), Long(1 << 32));
    folds(B::Shl, &Byte(1), &Byte(8), Int(256));
    folds(B::UShr, &Byte(-1), &Int(28), Int(15));
    folds(B::Shl, &Int(1), &Float(1.0), None);
    folds(B::Shr, &Boolean(true), &Int(1), None);
}

/// IEEE 754 arithmetic (JLS 15.17.2, 15.17.3): no operator throws.
#[test]
fn floating_operators_fold() {
    for (op, l, r, expected) in [
        (B::Add, 0.1, 0.2, 0.300_000_000_000_000_04),
        (B::Sub, 1.0, 0.75, 0.25),
        (B::Mul, 1e200, 1e200, f64::INFINITY),
        (B::Div, 1.0, 0.0, f64::INFINITY),
        (B::Div, -1.0, 0.0, f64::NEG_INFINITY),
        (B::Div, 0.0, 0.0, f64::NAN),
        (B::Rem, 5.5, -2.0, 1.5),
        (B::Rem, 1.0, 0.0, f64::NAN),
    ] {
        folds(op, &Double(l), &Double(r), Double(expected));
    }
    for (op, l, r, expected) in [
        (B::Add, 0.1, 0.2, 0.3),
        (B::Sub, 1.0, 0.75, 0.25),
        (B::Mul, 1e30, 1e30, f32::INFINITY),
        (B::Div, 0.0, 0.0, f32::NAN),
        (B::Rem, -5.5, 2.0, -1.5),
    ] {
        folds(op, &Float(l), &Float(r), Float(expected));
    }
    for op in [B::BitAnd, B::BitOr, B::BitXor, B::Shl, B::CondAnd] {
        folds(op, &Double(1.0), &Double(1.0), None);
        folds(op, &Float(1.0), &Float(1.0), None);
    }
}

/// The operands are promoted before the operator runs (JLS 5.6).
#[test]
fn mixed_operands_are_promoted_first() {
    folds(B::Add, &Int(i32::MAX), &Long(1), Long(1 << 31));
    folds(B::Add, &Byte(i8::MAX), &Short(1), Int(128));
    folds(B::Mul, &Char(u16::MAX), &Char(u16::MAX), Int(-131_071));
    folds(B::Div, &Int(1), &Double(2.0), Double(0.5));
    folds(B::Add, &Long(1 << 24 | 1), &Float(0.0), Float(16_777_216.0));
    folds(
        B::Add,
        &Float(0.1),
        &Double(0.0),
        Double(0.100_000_001_490_116_12),
    );
    // The `int` wraps in `int`, before the `long` is added.
    let wrapped = fold_binary(B::Add, &Int(i32::MAX), &Int(1)).expect("a constant");
    folds(B::Add, &wrapped, &Long(0), Long(i64::from(i32::MIN)));
}

#[test]
fn comparisons_fold_at_every_numeric_type() {
    let expected = |l: f64, r: f64| {
        [
            (B::Lt, l < r),
            (B::Gt, l > r),
            (B::Le, l <= r),
            (B::Ge, l >= r),
            (B::Eq, l == r),
            (B::Ne, l != r),
        ]
    };
    for (l, r) in [(1_i8, 2_i8), (2, 1), (2, 2)] {
        let (a, b) = (f64::from(l), f64::from(r));
        for (left, right) in [
            (Int(l.into()), Int(r.into())),
            (Long(l.into()), Int(r.into())),
            (Float(l.into()), Long(r.into())),
            (Byte(l), Double(b)),
        ] {
            for (op, holds) in expected(a, b) {
                folds(op, &left, &right, Boolean(holds));
            }
        }
    }
}

/// JLS 15.20.1, 15.21.1: `NaN` is unordered and unequal to itself, and the
/// zeros are equal, unlike the values as constants.
#[test]
fn floating_comparisons_follow_ieee_754() {
    for nan in [Double(f64::NAN), Float(f32::NAN)] {
        for op in [B::Lt, B::Gt, B::Le, B::Ge, B::Eq] {
            folds(op, &nan, &nan, Boolean(false));
        }
        folds(B::Ne, &nan, &nan, Boolean(true));
    }
    folds(B::Eq, &Double(0.0), &Double(-0.0), Boolean(true));
    folds(B::Lt, &Float(-0.0), &Float(0.0), Boolean(false));
}

#[test]
fn boolean_operators_fold_as_truth_tables() {
    for (op, table) in [
        (B::BitAnd, [false, false, false, true]),
        (B::CondAnd, [false, false, false, true]),
        (B::BitOr, [false, true, true, true]),
        (B::CondOr, [false, true, true, true]),
        (B::BitXor, [false, true, true, false]),
        (B::Ne, [false, true, true, false]),
        (B::Eq, [true, false, false, true]),
    ] {
        let operands = [(false, false), (false, true), (true, false), (true, true)];
        for ((l, r), expected) in operands.into_iter().zip(table) {
            folds(op, &Boolean(l), &Boolean(r), Boolean(expected));
        }
    }
    folds(B::Lt, &Boolean(false), &Boolean(true), None);
    folds(B::Add, &Boolean(false), &Boolean(true), None);
    folds(B::Eq, &Boolean(true), &Int(1), None);
}

/// JLS 5.1.11: the text of each operand, on either side.
#[test]
fn concatenation_converts_each_operand_to_its_text() {
    for (operand, text) in [
        (Boolean(true), "true"),
        (Boolean(false), "false"),
        (Byte(-128), "-128"),
        (Short(-32_768), "-32768"),
        (Char(0x41), "A"),
        (Int(i32::MIN), "-2147483648"),
        (Long(i64::MIN), "-9223372036854775808"),
        (Float(1.5), "1.5"),
        (Double(-0.0), "-0.0"),
        (string("s"), "s"),
    ] {
        assert_eq!(String(operand.java_string()), string(text));
        folds(B::Add, &string("<"), &operand, string(&format!("<{text}")));
        folds(B::Add, &operand, &string(">"), string(&format!("{text}>")));
    }
    // Two `char` halves of a pair make one character.
    let high = fold_binary(B::Add, &string(""), &Char(0xD83D)).expect("a string");
    folds(B::Add, &high, &Char(0xDE00), string("\u{1F600}"));
    // Without a string a `char` is a number.
    folds(B::Add, &Char(0x41), &Char(1), Int(0x42));
}

#[test]
fn java_folds_nothing_of_an_unsigned_constant() {
    let unsigned = Unsigned(UnsignedConstant::Int(u32::MAX));
    for other in one_of_each() {
        for op in [B::Add, B::Eq, B::Shl, B::CondAnd] {
            folds(op, &unsigned, &other, None);
            folds(op, &other, &unsigned, None);
        }
    }
    for op in [U::Plus, U::Neg, U::BitNot, U::Not] {
        assert_eq!(fold_unary(op, &unsigned), None, "{op:?}");
    }
    // Its text is that of the field that holds it.
    assert_eq!(String(unsigned.java_string()), string("-1"));
}

#[test]
fn unary_operators_fold() {
    for (op, operand, expected) in [
        (U::Plus, Byte(-1), Some(Int(-1))),
        (U::Plus, Char(0xFFFF), Some(Int(0xFFFF))),
        (U::Plus, Double(-0.0), Some(Double(-0.0))),
        (U::Neg, Int(i32::MIN), Some(Int(i32::MIN))),
        (U::Neg, Long(i64::MIN), Some(Long(i64::MIN))),
        (U::Neg, Short(-32_768), Some(Int(32_768))),
        (U::Neg, Float(0.0), Some(Float(-0.0))),
        (
            U::Neg,
            Double(f64::INFINITY),
            Some(Double(f64::NEG_INFINITY)),
        ),
        (U::BitNot, Int(0), Some(Int(-1))),
        (U::BitNot, Long(-1), Some(Long(0))),
        (U::BitNot, Char(0), Some(Int(-1))),
        (U::Not, Boolean(true), Some(Boolean(false))),
        (U::Not, Boolean(false), Some(Boolean(true))),
        (U::Plus, Boolean(true), None),
        (U::Neg, string("1"), None),
        (U::BitNot, Float(1.0), None),
        (U::Not, Int(0), None),
    ] {
        assert_eq!(fold_unary(op, &operand), expected, "{op:?} {operand:?}");
    }
}

/// JLS 5.1.2 and 5.1.3: an integer keeps its low bits, a floating value
/// saturates at `int` or `long` and is then cut down further.
#[test]
fn casts_between_numbers_follow_jls_5_1() {
    use PrimitiveType as P;
    for (from, to, expected) in [
        (Int(0x1_2345), P::Byte, Byte(0x45)),
        (Int(0x1_8000), P::Short, Short(i16::MIN)),
        (Long(0x1_0000_0001), P::Int, Int(1)),
        (Long(-1), P::Char, Char(0xFFFF)),
        (Byte(-1), P::Char, Char(0xFFFF)),
        (Byte(-1), P::Long, Long(-1)),
        (Char(0xFFFF), P::Short, Short(-1)),
        (Char(0xFFFF), P::Int, Int(0xFFFF)),
        (Short(-1), P::Double, Double(-1.0)),
        (Int(16_777_217), P::Float, Float(16_777_216.0)),
        (
            Long(i64::MAX),
            P::Double,
            Double(9_223_372_036_854_775_807.0),
        ),
        // Rounded once: through `double` it would be 2^60.
        (
            Long((1 << 60) + (1 << 36) + 1),
            P::Float,
            Float(1_152_921_642_045_800_448.0),
        ),
        (Float(1.9), P::Int, Int(1)),
        (Float(-1.9), P::Long, Long(-1)),
        (Float(1e20), P::Long, Long(i64::MAX)),
        (Float(0.1), P::Double, Double(0.100_000_001_490_116_12)),
        (Float(0.1), P::Float, Float(0.1)),
        (Double(0.1), P::Float, Float(0.1)),
        (Double(0.1), P::Double, Double(0.1)),
        (Double(1e10), P::Int, Int(i32::MAX)),
        (Double(-1e10), P::Int, Int(i32::MIN)),
        (Double(1e10), P::Byte, Byte(-1)),
        (Double(-1e10), P::Short, Short(0)),
        (Double(1e10), P::Char, Char(0xFFFF)),
        (Double(65_536.5), P::Char, Char(0)),
        (Float(f32::NAN), P::Long, Long(0)),
        (Double(f64::NAN), P::Byte, Byte(0)),
        (Double(f64::NAN), P::Float, Float(f32::NAN)),
    ] {
        assert_eq!(from.cast(to), Some(expected), "({to:?}) {from:?}");
    }
}

/// JLS 5.5 has no cast between `boolean` and a number, and a constant
/// string or a Kotlin unsigned number converts to no primitive type.
#[test]
fn casts_that_do_not_exist_have_no_value() {
    for from in one_of_each() {
        for to in PrimitiveType::ALL {
            let exists = match from.primitive() {
                None => false,
                Some(of) => (of == PrimitiveType::Boolean) == (to == PrimitiveType::Boolean),
            };
            assert_eq!(from.cast(to).is_some(), exists, "({to:?}) {from:?}");
            if exists {
                assert_eq!(from.cast(to).and_then(|c| c.primitive()), Some(to));
            }
        }
    }
    assert_eq!(
        Boolean(false).cast(PrimitiveType::Boolean),
        Some(Boolean(false))
    );
}

/// JLS 5.2: a constant narrows implicitly when its value fits, and only
/// from `int` or a narrower type, to `byte`, `short`, `char` or `int`.
#[test]
fn a_constant_narrows_when_its_value_fits() {
    use PrimitiveType as P;
    for (to, low, high) in [
        (P::Byte, -128, 127),
        (P::Short, -32_768, 32_767),
        (P::Char, 0, 65_535),
    ] {
        for (value, fits) in [
            (low, true),
            (high, true),
            (low - 1, false),
            (high + 1, false),
        ] {
            assert_eq!(Int(value).fits(to), fits, "{value} to {to:?}");
        }
    }
    assert!(Int(i32::MIN).fits(P::Int));
    assert!(Byte(-1).fits(P::Short));
    assert!(!Byte(-1).fits(P::Char));
    assert!(!Char(0x8000).fits(P::Short));
    assert!(Short(1).fits(P::Byte));
    for to in [P::Long, P::Float, P::Double, P::Boolean] {
        assert!(!Int(1).fits(to), "{to:?}");
    }
    for from in one_of_each() {
        let narrows = matches!(from, Byte(_) | Short(_) | Char(_) | Int(_));
        assert_eq!(from.fits(P::Byte), narrows, "{from:?}");
    }
}

#[test]
fn a_constant_knows_its_type() {
    use PrimitiveType as P;
    let primitives = [
        Some(P::Boolean),
        Some(P::Byte),
        Some(P::Short),
        Some(P::Char),
        Some(P::Int),
        Some(P::Long),
        None,
        Some(P::Float),
        Some(P::Double),
        None,
    ];
    for (constant, primitive) in one_of_each().into_iter().zip(primitives) {
        assert_eq!(constant.primitive(), primitive, "{constant:?}");
        let operand = match (&constant, primitive) {
            (_, Some(primitive)) => Operand::Primitive(primitive),
            (String(_), None) => Operand::String,
            _ => Operand::Reference,
        };
        assert_eq!(constant.operand(), operand, "{constant:?}");
    }
}

/// `1` and `1L` are two constants, though `==` of the language says they
/// compare equal.
#[test]
fn constants_are_equal_within_one_type_by_value() {
    let hash = |constant: &Constant| rustc_hash::FxBuildHasher.hash_one(constant);
    let other_values = [
        Boolean(false),
        Byte(2),
        Short(2),
        Char(2),
        Int(2),
        Long(2),
        Unsigned(UnsignedConstant::Int(2)),
        Float(2.0),
        Double(2.0),
        string("2"),
    ];
    for (i, (a, other)) in one_of_each().iter().zip(&other_values).enumerate() {
        for (j, b) in one_of_each().iter().enumerate() {
            assert_eq!(a == b, i == j, "{a:?}, {b:?}");
            if i == j {
                assert_eq!(hash(a), hash(b), "{a:?}");
            }
        }
        assert_ne!(a, other);
        assert_ne!(hash(a), hash(other), "{a:?}, {other:?}");
    }
    assert_ne!(
        Unsigned(UnsignedConstant::Int(1)),
        Unsigned(UnsignedConstant::Long(1))
    );
}
