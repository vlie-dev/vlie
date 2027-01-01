// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::*;

use PrimitiveType as P;

/// Integer arithmetic wraps, a shift masks its distance, and a cast keeps
/// low bits or saturates, as Java 25.0.5 computed them.
#[test]
fn folding_follows_java_arithmetic() {
    let int = |v| Constant::Int(v);
    let fold = |op, l: Constant, r: Constant| fold_binary(op, &l, &r);
    use BinaryOperator as B;
    assert_eq!(fold(B::Div, int(i32::MIN), int(-1)), Some(int(i32::MIN)));
    assert_eq!(fold(B::Rem, int(i32::MIN), int(-1)), Some(int(0)));
    assert_eq!(fold(B::Shl, int(1), int(33)), Some(int(2)));
    assert_eq!(fold(B::UShr, int(-1), int(28)), Some(int(15)));
    assert_eq!(fold(B::Shr, int(-8), int(1)), Some(int(-4)));
    assert_eq!(
        fold(B::Shl, Constant::Long(1), int(65)),
        Some(Constant::Long(2))
    );
    assert_eq!(fold(B::Div, int(1), int(0)), None);
    assert_eq!(
        fold(B::Rem, Constant::Double(-5.5), int(2)),
        Some(Constant::Double(-1.5))
    );
    assert_eq!(
        fold(B::Add, Constant::String("a".into()), Constant::Double(1e7)),
        Some(Constant::String("a1.0E7".into()))
    );
    assert_eq!(
        fold(B::Add, Constant::Byte(1), Constant::Byte(2)),
        Some(int(3))
    );
    assert_eq!(Constant::Int(-1).cast(P::Char), Some(Constant::Char(65535)));
    assert_eq!(Constant::Int(200).cast(P::Byte), Some(Constant::Byte(-56)));
    assert_eq!(
        Constant::Int(70_000).cast(P::Short),
        Some(Constant::Short(4464))
    );
    assert_eq!(Constant::Double(3.9e10).cast(P::Int), Some(int(i32::MAX)));
    assert_eq!(Constant::Double(f64::NAN).cast(P::Int), Some(int(0)));
    assert_eq!(
        Constant::Double(-1e30).cast(P::Long),
        Some(Constant::Long(i64::MIN))
    );
    assert_eq!(
        Constant::Double(1e40).cast(P::Float),
        Some(Constant::Float(f32::INFINITY))
    );
}

/// The operator table promotes `byte`, `short` and `char` and rejects
/// what javac reports as `operator.cant.be.applied`.
#[test]
fn operator_table_follows_jls_15() {
    use BinaryOperator as B;
    use Operand as O;
    use OperatorResult as R;
    let p = O::Primitive;
    assert_eq!(
        binary_result(B::Add, p(P::Byte), p(P::Byte)),
        R::Primitive(P::Int)
    );
    assert_eq!(
        binary_result(B::Shl, p(P::Byte), p(P::Long)),
        R::Primitive(P::Int)
    );
    assert_eq!(
        binary_result(B::Shl, p(P::Long), p(P::Int)),
        R::Primitive(P::Long)
    );
    assert_eq!(
        binary_result(B::Add, p(P::Int), p(P::Boolean)),
        R::NotApplicable
    );
    assert_eq!(binary_result(B::Add, p(P::Int), O::String), R::String);
    assert_eq!(
        binary_result(B::BitAnd, p(P::Boolean), p(P::Boolean)),
        R::Primitive(P::Boolean)
    );
    assert_eq!(
        binary_result(B::BitAnd, p(P::Boolean), p(P::Int)),
        R::NotApplicable
    );
    assert_eq!(
        binary_result(B::Shl, p(P::Float), p(P::Int)),
        R::NotApplicable
    );
    assert_eq!(
        binary_result(B::Lt, p(P::Char), p(P::Double)),
        R::Primitive(P::Boolean)
    );
    assert_eq!(
        unary_result(UnaryOperator::Neg, p(P::Short)),
        R::Primitive(P::Int)
    );
    assert_eq!(
        unary_result(UnaryOperator::BitNot, p(P::Char)),
        R::Primitive(P::Int)
    );
    assert_eq!(
        unary_result(UnaryOperator::Neg, p(P::Boolean)),
        R::NotApplicable
    );
    assert_eq!(
        unary_result(UnaryOperator::BitNot, p(P::Double)),
        R::NotApplicable
    );
    assert_eq!(
        unary_result(UnaryOperator::Not, p(P::Int)),
        R::NotApplicable
    );
    assert_eq!(
        binary_result(B::Add, O::Boxed(P::Int), p(P::Byte)),
        R::Primitive(P::Int)
    );
}

/// `==` and `!=` as javac 25 decides them (JLS 15.21): a boxed operand
/// is a reference unless the other side is a primitive.
#[test]
fn equality_follows_jls_15_21() {
    use BinaryOperator as B;
    use Operand as O;
    use OperatorResult as R;
    let eq = |l, r| binary_result(B::Eq, l, r);
    let (int, boolean) = (O::Primitive(P::Int), O::Primitive(P::Boolean));
    let (boxed_int, boxed_boolean) = (O::Boxed(P::Int), O::Boxed(P::Boolean));
    assert_eq!(eq(boxed_int, int), R::Primitive(P::Boolean));
    assert_eq!(eq(boxed_boolean, boolean), R::Primitive(P::Boolean));
    assert_eq!(eq(boxed_int, boxed_int), R::ReferenceComparison);
    assert_eq!(eq(O::String, boxed_int), R::ReferenceComparison);
    assert_eq!(eq(boxed_int, boxed_boolean), R::ReferenceComparison);
    assert_eq!(eq(int, O::String), R::NotApplicable);
    assert_eq!(eq(O::Reference, int), R::NotApplicable);
    assert_eq!(eq(int, boxed_boolean), R::Incomparable);
    assert_eq!(eq(boolean, boxed_int), R::Incomparable);
    assert_eq!(eq(boolean, int), R::Incomparable);
}

/// javac 27 folds `==` and `!=` of two constant strings by their
/// contents, as the interned strings of JLS 15.29 compare at run time.
#[test]
fn constant_strings_compare_by_their_contents() {
    let text = |s: &str| Constant::String(s.into());
    use BinaryOperator as B;
    for (op, right, equal) in [
        (B::Eq, "a", true),
        (B::Eq, "b", false),
        (B::Ne, "a", false),
        (B::Ne, "b", true),
    ] {
        assert_eq!(
            fold_binary(op, &text("a"), &text(right)),
            Some(Constant::Boolean(equal)),
            "a {op:?} {right}"
        );
    }
    assert_eq!(fold_binary(B::Lt, &text("a"), &text("b")), None);
    assert_eq!(fold_binary(B::Eq, &text("1"), &Constant::Int(1)), None);
}

/// The JVM has one `NaN` for a program to see: kotlinc 2.5.0 folds
/// `-(0.0 / 0.0) == 0.0 / 0.0` to `true`. The bits of a computed `NaN`
/// differ between processors.
#[test]
fn every_nan_is_one_constant() {
    use std::hash::BuildHasher as _;
    let hasher = rustc_hash::FxBuildHasher;
    for nan in [Constant::Double(f64::NAN), Constant::Float(f32::NAN)] {
        let negated = fold_unary(UnaryOperator::Neg, &nan);
        assert_eq!(negated.as_ref(), Some(&nan));
        assert_eq!(hasher.hash_one(negated), hasher.hash_one(Some(nan)));
    }
    assert_ne!(Constant::Double(0.0), Constant::Double(-0.0));
    assert_ne!(Constant::Float(0.0), Constant::Float(-0.0));
}

/// javac folds strings of any length: one too long to keep is still a
/// constant, and `==` still compares the contents.
#[test]
fn a_string_far_beyond_what_a_class_file_holds_is_still_a_constant() {
    use BinaryOperator as B;
    let text = |s: &str| Constant::String(s.into());
    let long = |s: &str| (0..30).try_fold(text(s), |text, _| fold_binary(B::Add, &text, &text));
    let (a, b) = (long("a").expect("a string"), long("b").expect("a string"));
    for (op, right, equal) in [
        (B::Eq, long("a").as_ref(), true),
        (B::Eq, Some(&b), false),
        (B::Ne, Some(&b), true),
        (B::Eq, Some(&text("a")), false),
    ] {
        assert_eq!(
            right.and_then(|right| fold_binary(op, &a, right)),
            Some(Constant::Boolean(equal))
        );
    }
    assert_eq!(
        fold_binary(B::Add, &Constant::Int(1), &a).and_then(|c| match c {
            Constant::String(text) => Some(text.utf16_len()),
            _ => None,
        }),
        Some((1 << 30) + 1)
    );
}
