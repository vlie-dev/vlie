// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Assignment conversion of Java constants (JLS 5.2), and the constants and
//! operators that HIR literals and operators stand for.

use vlie_constant_evaluation::java_conversions::{
    ConstType, assign, binary_operator, literal, unary_operator,
};
use vlie_hir_queries::{BinaryOp, LiteralKind, UnaryOp};
use vlie_salsa::JvmString;
use vlie_type_model::PrimitiveType as P;
use vlie_type_model::constant::{BinaryOperator, Constant as C, UnaryOperator, UnsignedConstant};

const PRIMITIVES: [P; 8] = [
    P::Boolean,
    P::Byte,
    P::Short,
    P::Char,
    P::Int,
    P::Long,
    P::Float,
    P::Double,
];

fn to(value: C, target: P) -> Option<C> {
    assign(value, ConstType::Primitive(target))
}

/// Seven as a constant of each numeric type.
fn seven(of: P) -> C {
    match of {
        P::Boolean => C::Boolean(true),
        P::Byte => C::Byte(7),
        P::Short => C::Short(7),
        P::Char => C::Char(7),
        P::Int => C::Int(7),
        P::Long => C::Long(7),
        P::Float => C::Float(7.0),
        P::Double => C::Double(7.0),
    }
}

/// The table of JLS 5.1.2 with the constant narrowing of JLS 5.2: which types
/// a small constant of each type may be assigned to.
#[test]
fn a_small_constant_is_assigned_where_the_jls_allows_it() {
    let allowed = |from: P| -> &'static [P] {
        match from {
            P::Boolean => &[P::Boolean],
            P::Byte | P::Short | P::Char | P::Int => &[
                P::Byte,
                P::Short,
                P::Char,
                P::Int,
                P::Long,
                P::Float,
                P::Double,
            ],
            P::Long => &[P::Long, P::Float, P::Double],
            P::Float => &[P::Float, P::Double],
            P::Double => &[P::Double],
        }
    };
    for from in PRIMITIVES {
        for target in PRIMITIVES {
            let expected = allowed(from).contains(&target).then(|| seven(target));
            assert_eq!(to(seven(from), target), expected, "{from:?} to {target:?}");
        }
    }
}

#[test]
fn a_constant_narrows_only_while_its_value_fits() {
    let cases = [
        (C::Int(127), P::Byte, Some(C::Byte(127))),
        (C::Int(128), P::Byte, None),
        (C::Int(-128), P::Byte, Some(C::Byte(-128))),
        (C::Int(-129), P::Byte, None),
        (C::Int(32_767), P::Short, Some(C::Short(32_767))),
        (C::Int(32_768), P::Short, None),
        (C::Int(-32_768), P::Short, Some(C::Short(-32_768))),
        (C::Int(-32_769), P::Short, None),
        (C::Int(65_535), P::Char, Some(C::Char(65_535))),
        (C::Int(65_536), P::Char, None),
        (C::Int(-1), P::Char, None),
        (C::Byte(-1), P::Char, None),
        (C::Short(-1), P::Char, None),
        (C::Short(200), P::Byte, None),
        (C::Char(200), P::Byte, None),
        (C::Char(40_000), P::Short, None),
    ];
    for (value, target, expected) in cases {
        assert_eq!(
            to(value.clone(), target),
            expected,
            "{value:?} to {target:?}"
        );
    }
}

/// Widening to a floating type rounds to the nearest value, and never fails.
#[test]
fn widening_rounds_where_the_target_has_fewer_digits() {
    let cases = [
        (C::Int(16_777_217), P::Float, C::Float(16_777_216.0)),
        (C::Int(16_777_217), P::Double, C::Double(16_777_217.0)),
        (
            C::Long(9_007_199_254_740_993),
            P::Double,
            C::Double(9_007_199_254_740_992.0),
        ),
        (
            C::Long(i64::MAX),
            P::Float,
            C::Float(9_223_372_036_854_775_807.0),
        ),
        (C::Byte(-1), P::Long, C::Long(-1)),
        (C::Char(65_535), P::Int, C::Int(65_535)),
        (C::Float(0.1), P::Double, C::Double(f64::from(0.1_f32))),
    ];
    for (value, target, expected) in cases {
        assert_eq!(
            to(value.clone(), target),
            Some(expected),
            "{value:?} to {target:?}"
        );
    }
}

#[test]
fn a_string_constant_is_assigned_to_a_string_alone() {
    let text = C::String("7".into());
    assert_eq!(assign(text.clone(), ConstType::String), Some(text.clone()));
    for target in PRIMITIVES {
        assert_eq!(to(text.clone(), target), None, "String to {target:?}");
        assert_eq!(
            assign(seven(target), ConstType::String),
            None,
            "{target:?} to String"
        );
    }
}

/// Java has no unsigned constant, so none is assigned to anything.
#[test]
fn an_unsigned_constant_has_no_java_conversion() {
    let value = C::Unsigned(UnsignedConstant::Int(7));
    for target in PRIMITIVES {
        assert_eq!(to(value.clone(), target), None, "{target:?}");
    }
    assert_eq!(assign(value, ConstType::String), None);
}

#[test]
fn every_operator_that_folds_has_its_constant_operator() {
    let pairs = [
        (BinaryOp::Add, BinaryOperator::Add),
        (BinaryOp::Sub, BinaryOperator::Sub),
        (BinaryOp::Mul, BinaryOperator::Mul),
        (BinaryOp::Div, BinaryOperator::Div),
        (BinaryOp::Mod, BinaryOperator::Rem),
        (BinaryOp::And, BinaryOperator::CondAnd),
        (BinaryOp::Or, BinaryOperator::CondOr),
        (BinaryOp::BitAnd, BinaryOperator::BitAnd),
        (BinaryOp::BitOr, BinaryOperator::BitOr),
        (BinaryOp::Xor, BinaryOperator::BitXor),
        (BinaryOp::Shl, BinaryOperator::Shl),
        (BinaryOp::Shr, BinaryOperator::Shr),
        (BinaryOp::UShr, BinaryOperator::UShr),
        (BinaryOp::Eq, BinaryOperator::Eq),
        (BinaryOp::Ne, BinaryOperator::Ne),
        (BinaryOp::Lt, BinaryOperator::Lt),
        (BinaryOp::Gt, BinaryOperator::Gt),
        (BinaryOp::Le, BinaryOperator::Le),
        (BinaryOp::Ge, BinaryOperator::Ge),
    ];
    for (op, expected) in pairs {
        assert_eq!(binary_operator(op), Some(expected), "{op:?}");
    }
}

/// Identity and membership depend on objects, so they are never constant.
#[test]
fn identity_and_membership_operators_have_no_constant_operator() {
    for op in [
        BinaryOp::RefEq,
        BinaryOp::RefNe,
        BinaryOp::In,
        BinaryOp::NotIn,
    ] {
        assert_eq!(binary_operator(op), None, "{op:?}");
    }
}

#[test]
fn every_unary_operator_has_its_constant_operator() {
    for (op, expected) in [
        (UnaryOp::Plus, UnaryOperator::Plus),
        (UnaryOp::Neg, UnaryOperator::Neg),
        (UnaryOp::Not, UnaryOperator::Not),
        (UnaryOp::BitNot, UnaryOperator::BitNot),
    ] {
        assert_eq!(unary_operator(op), expected, "{op:?}");
    }
}

#[test]
fn a_literal_is_the_constant_of_its_own_type() {
    let lone = JvmString::from_units(&[0xD800, 0x61]);
    let cases = [
        (LiteralKind::Bool(true), C::Boolean(true)),
        (LiteralKind::Bool(false), C::Boolean(false)),
        (LiteralKind::Int(42), C::Int(42)),
        (LiteralKind::Long(1 << 40), C::Long(1 << 40)),
        (LiteralKind::Float(1.5), C::Float(1.5)),
        (LiteralKind::Double(-0.0), C::Double(-0.0)),
        (LiteralKind::Char(0xD800), C::Char(0xD800)),
        (LiteralKind::String("a".into()), C::String("a".into())),
        (LiteralKind::String(lone.clone()), C::String(lone.into())),
    ];
    for (kind, expected) in cases {
        assert_eq!(literal(&kind), Some(expected), "{kind:?}");
    }
}

/// `0xFFFFFFFF` is -1, and `2147483648`, legal only under unary minus, is
/// `Integer.MIN_VALUE` already (JLS 3.10.1).
#[test]
fn an_int_literal_keeps_its_low_32_bits() {
    for (written, expected) in [
        (i64::from(i32::MAX), i32::MAX),
        (1 << 31, i32::MIN),
        (0xFFFF_FFFF, -1),
        (0, 0),
    ] {
        assert_eq!(
            literal(&LiteralKind::Int(written)),
            Some(C::Int(expected)),
            "{written:#x}"
        );
    }
}

#[test]
fn null_unit_and_unsigned_literals_are_no_java_constants() {
    for kind in [
        LiteralKind::Null,
        LiteralKind::Unit,
        LiteralKind::UInt(1),
        LiteralKind::ULong(1),
    ] {
        assert_eq!(literal(&kind), None, "{kind:?}");
    }
}
