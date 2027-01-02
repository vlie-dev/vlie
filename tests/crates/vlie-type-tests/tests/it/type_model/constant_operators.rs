// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type rules of Java's operators, as whole tables.

use vlie_type_model::PrimitiveType::{self, *};
use vlie_type_model::constant::{
    BinaryOperator as B, Operand, OperatorResult, UnaryOperator as U, binary_promotion,
    binary_result, unary_promotion, unary_result,
};

const INTEGRAL: [PrimitiveType; 5] = [Byte, Short, Char, Int, Long];
const ARITHMETIC: [B; 5] = [B::Add, B::Sub, B::Mul, B::Div, B::Rem];
const SHIFTS: [B; 3] = [B::Shl, B::Shr, B::UShr];
const BITWISE: [B; 3] = [B::BitAnd, B::BitOr, B::BitXor];
const RELATIONAL: [B; 4] = [B::Lt, B::Gt, B::Le, B::Ge];
const CONDITIONAL: [B; 2] = [B::CondAnd, B::CondOr];

fn all_but_equality() -> impl Iterator<Item = B> {
    ARITHMETIC
        .into_iter()
        .chain(SHIFTS)
        .chain(BITWISE)
        .chain(RELATIONAL)
        .chain(CONDITIONAL)
}

/// JLS 5.6 by operand pair, `-` where `boolean` takes part.
fn promoted(a: PrimitiveType, b: PrimitiveType) -> Option<PrimitiveType> {
    let column = |p| match p {
        Boolean => 0,
        Byte => 1,
        Short => 2,
        Char => 3,
        Int => 4,
        Long => 5,
        Float => 6,
        Double => 7,
    };
    let rows = [
        "--------", "-IIIILFD", "-IIIILFD", "-IIIILFD", "-IIIILFD", "-LLLLLFD", "-FFFFFFD",
        "-DDDDDDD",
    ];
    match rows[column(a)].as_bytes()[column(b)] {
        b'I' => Some(Int),
        b'L' => Some(Long),
        b'F' => Some(Float),
        b'D' => Some(Double),
        _ => None,
    }
}

fn result(of: Option<PrimitiveType>) -> OperatorResult {
    of.map_or(OperatorResult::NotApplicable, OperatorResult::Primitive)
}

fn pairs() -> impl Iterator<Item = (PrimitiveType, PrimitiveType)> {
    PrimitiveType::ALL
        .into_iter()
        .flat_map(|a| PrimitiveType::ALL.map(|b| (a, b)))
}

#[test]
fn unary_promotion_widens_what_is_narrower_than_int() {
    for (from, to) in [
        (Boolean, None),
        (Byte, Some(Int)),
        (Short, Some(Int)),
        (Char, Some(Int)),
        (Int, Some(Int)),
        (Long, Some(Long)),
        (Float, Some(Float)),
        (Double, Some(Double)),
    ] {
        assert_eq!(unary_promotion(from), to, "{from:?}");
    }
}

#[test]
fn binary_promotion_takes_the_widest_operand_and_at_least_int() {
    for (a, b) in pairs() {
        assert_eq!(binary_promotion(a, b), promoted(a, b), "{a:?}, {b:?}");
    }
}

#[test]
fn arithmetic_gives_the_promoted_type() {
    for (a, b) in pairs() {
        for op in ARITHMETIC {
            assert_eq!(
                binary_result(op, Operand::Primitive(a), Operand::Primitive(b)),
                result(promoted(a, b)),
                "{a:?} {op:?} {b:?}"
            );
        }
    }
}

/// JLS 15.19: each operand is promoted on its own, so a `long` distance
/// doesn't widen an `int`.
#[test]
fn a_shift_has_the_promoted_type_of_its_left_operand() {
    for (a, b) in pairs() {
        let expected = match a {
            _ if !INTEGRAL.contains(&a) || !INTEGRAL.contains(&b) => None,
            Long => Some(Long),
            _ => Some(Int),
        };
        for op in SHIFTS {
            assert_eq!(
                binary_result(op, Operand::Primitive(a), Operand::Primitive(b)),
                result(expected),
                "{a:?} {op:?} {b:?}"
            );
        }
    }
}

/// JLS 15.22: both operands are integral or both are `boolean`.
#[test]
fn bitwise_operators_take_two_integers_or_two_booleans() {
    for (a, b) in pairs() {
        let expected = if (a, b) == (Boolean, Boolean) {
            Some(Boolean)
        } else if INTEGRAL.contains(&a) && INTEGRAL.contains(&b) {
            promoted(a, b)
        } else {
            None
        };
        for op in BITWISE {
            assert_eq!(
                binary_result(op, Operand::Primitive(a), Operand::Primitive(b)),
                result(expected),
                "{a:?} {op:?} {b:?}"
            );
        }
    }
}

#[test]
fn comparisons_take_numbers_and_conditional_operators_take_booleans() {
    for (a, b) in pairs() {
        let (l, r) = (Operand::Primitive(a), Operand::Primitive(b));
        let numbers = a != Boolean && b != Boolean;
        for op in RELATIONAL {
            let expected = result(numbers.then_some(Boolean));
            assert_eq!(binary_result(op, l, r), expected, "{a:?} {op:?} {b:?}");
        }
        for op in CONDITIONAL {
            let expected = result(((a, b) == (Boolean, Boolean)).then_some(Boolean));
            assert_eq!(binary_result(op, l, r), expected, "{a:?} {op:?} {b:?}");
        }
    }
}

/// JLS 5.1.8: a wrapper unboxes on either side of every operator but
/// equality.
#[test]
fn a_wrapper_is_read_as_its_primitive() {
    for (a, b) in pairs() {
        let (p, q) = (Operand::Primitive(a), Operand::Primitive(b));
        for op in all_but_equality() {
            let expected = binary_result(op, p, q);
            for (l, r) in [
                (Operand::Boxed(a), q),
                (p, Operand::Boxed(b)),
                (Operand::Boxed(a), Operand::Boxed(b)),
            ] {
                assert_eq!(binary_result(op, l, r), expected, "{l:?} {op:?} {r:?}");
            }
        }
        for op in [U::Plus, U::Neg, U::BitNot, U::Not] {
            assert_eq!(unary_result(op, Operand::Boxed(a)), unary_result(op, p));
        }
    }
}

/// JLS 15.18.1: one string makes `+` a concatenation, and nothing else
/// takes a string or another reference.
#[test]
fn plus_alone_takes_a_string() {
    let others = [
        Operand::Primitive(Int),
        Operand::Primitive(Boolean),
        Operand::Boxed(Char),
        Operand::String,
        Operand::Reference,
    ];
    for other in others {
        for (l, r) in [(Operand::String, other), (other, Operand::String)] {
            for op in all_but_equality() {
                let expected = if op == B::Add {
                    OperatorResult::String
                } else {
                    OperatorResult::NotApplicable
                };
                assert_eq!(binary_result(op, l, r), expected, "{l:?} {op:?} {r:?}");
            }
        }
        if other != Operand::String {
            for op in all_but_equality() {
                for (l, r) in [(Operand::Reference, other), (other, Operand::Reference)] {
                    let result = binary_result(op, l, r);
                    assert_eq!(result, OperatorResult::NotApplicable, "{l:?} {op:?} {r:?}");
                }
            }
        }
    }
}

#[test]
fn unary_operators_follow_jls_15_15() {
    for p in PrimitiveType::ALL {
        let promoted = unary_promotion(p);
        for (op, expected) in [
            (U::Plus, promoted),
            (U::Neg, promoted),
            (U::BitNot, promoted.filter(|_| INTEGRAL.contains(&p))),
            (U::Not, (p == Boolean).then_some(Boolean)),
        ] {
            let operand = Operand::Primitive(p);
            assert_eq!(unary_result(op, operand), result(expected), "{op:?} {p:?}");
        }
    }
    for operand in [Operand::String, Operand::Reference] {
        for op in [U::Plus, U::Neg, U::BitNot, U::Not] {
            assert_eq!(unary_result(op, operand), OperatorResult::NotApplicable);
        }
    }
}

/// JLS 15.21, for both operators and with the operands either way round.
#[test]
fn equality_is_symmetric_and_the_same_for_both_operators() {
    use OperatorResult::{Incomparable, NotApplicable, ReferenceComparison};
    let operands = PrimitiveType::ALL
        .into_iter()
        .map(Operand::Primitive)
        .chain(PrimitiveType::ALL.into_iter().map(Operand::Boxed))
        .chain([Operand::String, Operand::Reference]);
    let operands: Vec<_> = operands.collect();
    for &a in &operands {
        for &b in &operands {
            let expected = match (a, b) {
                (Operand::Primitive(a), Operand::Primitive(b) | Operand::Boxed(b))
                | (Operand::Boxed(a), Operand::Primitive(b)) => {
                    if (a == Boolean) == (b == Boolean) {
                        OperatorResult::Primitive(Boolean)
                    } else {
                        Incomparable
                    }
                }
                (Operand::Primitive(_), _) | (_, Operand::Primitive(_)) => NotApplicable,
                _ => ReferenceComparison,
            };
            for op in [B::Eq, B::Ne] {
                assert_eq!(binary_result(op, a, b), expected, "{a:?} {op:?} {b:?}");
            }
        }
    }
}
