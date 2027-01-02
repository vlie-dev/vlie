// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Kotlin expressions are constant expressions, with the types and
//! values kotlinc stores for a `const val` and computes elsewhere.

use vlie_core::KotlinVersion;
use vlie_type_model::constant::{Constant as C, UnsignedConstant as U};

use crate::constant_probe::{Kotlin, character, string, uint};

/// The oldest supported language version, whose rules every later one keeps.
fn oldest() -> Kotlin<'static> {
    Kotlin {
        version: KotlinVersion::V2_0,
        ..Kotlin::default()
    }
}

/// An integer literal is an `Int` where it fits one and a `Long` past it.
#[test]
fn a_literal_has_its_own_value() {
    oldest().assert_stored(&[
        (" = 2147483647", C::Int(i32::MAX)),
        (" = 2147483648", C::Long(2_147_483_648)),
        (" = 0x7fffffff", C::Int(i32::MAX)),
        (" = 0xffffffff", C::Long(4_294_967_295)),
        (" = 0b101", C::Int(5)),
        (" = 1_000L", C::Long(1000)),
        (" = 4294967295u", uint(u32::MAX)),
        (" = 1.5f", C::Float(1.5)),
        (" = 1.5", C::Double(1.5)),
        (" = 'a'", character('a')),
        (" = '\\u0041'", character('A')),
        (" = false", C::Boolean(false)),
        (" = \"a\\tb\"", string("a\tb")),
        (" = \"\"", string("")),
    ]);
    oldest().assert_not_stored(&[" = null", " = object {}", " = {}", " = X::class"]);
}

/// Only the literal `2147483648` itself turns into an `Int` under a minus.
#[test]
fn a_minus_makes_the_smallest_int_of_its_literal() {
    oldest().assert_stored(&[
        (" = -2147483648", C::Int(i32::MIN)),
        (" = -(2147483648)", C::Int(i32::MIN)),
        (" = -0x80000000", C::Int(i32::MIN)),
        (" = +2147483648", C::Long(2_147_483_648)),
        (" = 2147483648.unaryMinus()", C::Long(-2_147_483_648)),
        (" = -2147483649", C::Long(-2_147_483_649)),
    ]);
}

/// `Int` and `Long` arithmetic wraps around.
#[test]
fn integer_arithmetic_wraps_around() {
    oldest().assert_stored(&[
        (" = 2147483647 + 1", C::Int(i32::MIN)),
        (" = -2147483648 - 1", C::Int(i32::MAX)),
        (" = 65536 * 65536", C::Int(0)),
        (" = Int.MIN_VALUE / -1", C::Int(i32::MIN)),
        (" = Int.MIN_VALUE.floorDiv(-1)", C::Int(i32::MIN)),
        (" = -Int.MIN_VALUE", C::Int(i32::MIN)),
        (" = Long.MAX_VALUE + 1", C::Long(i64::MIN)),
        (" = Long.MIN_VALUE / -1", C::Long(i64::MIN)),
        (" = 2147483647 + 1L", C::Long(2_147_483_648)),
    ]);
}

/// A binary operator gives the wider type of its operands, at least `Int`.
#[test]
fn an_operator_gives_the_wider_type() {
    oldest().assert_stored(&[
        (" = 1.toByte() + 2.toByte()", C::Int(3)),
        (" = 1.toShort() * 2L", C::Long(2)),
        (" = -(1.toByte())", C::Int(-1)),
        (" = +(1.toShort())", C::Int(1)),
        (" = 1 + 1.5f", C::Float(2.5)),
        (" = 1.5f + 1.5", C::Double(3.0)),
        (" = 5 % -3", C::Int(2)),
        (" = -5 / 2", C::Int(-2)),
        (" = 1.0 / 0", C::Double(f64::INFINITY)),
        (" = 'c' - 'a'", C::Int(2)),
        (" = 'c' - 1", character('b')),
        (" = '\\uffff' + 1", C::Char(0)),
    ]);
    oldest().assert_not_stored(&[
        " = 1 + 'a'",
        " = 'a' + 'b'",
        " = 'a' + 1L",
        " = +'a'",
        " = -true",
        " = !1",
        " = 1 + true",
        " = 1L / 0",
        " = 1 % 0",
    ]);
}

/// The distance of a shift is an `Int`, of which the receiver's width counts
/// the low bits.
#[test]
fn a_shift_counts_the_low_bits_of_its_distance() {
    oldest().assert_stored(&[
        (" = 1 shl 33", C::Int(2)),
        (" = 1L shl 65", C::Long(2)),
        (" = -8 shr 1", C::Int(-4)),
        (" = -1 ushr 28", C::Int(15)),
        (" = -1L ushr 60", C::Long(15)),
        (" = 6.and(3).or(8).xor(1)", C::Int(11)),
        (" = true and false", C::Boolean(false)),
        (" = true or false", C::Boolean(true)),
        (" = true xor true", C::Boolean(false)),
        (" = true.not()", C::Boolean(false)),
    ]);
    oldest().assert_not_stored(&[
        " = 1 shl 1L",
        " = 1.toByte() shl 1",
        " = 1.5 shl 1",
        " = true and 1",
        " = true shl 1",
    ]);
}

/// `<`, `<=`, `>` and `>=` order two values of a comparable type: numbers of
/// any width, characters, strings and booleans.
#[test]
fn ordering_operators_follow_compare_to() {
    oldest().assert_stored(&[
        (" = 1 < 2L", C::Boolean(true)),
        (" = 2.5 > 2", C::Boolean(true)),
        (" = 'a' <= 'a'", C::Boolean(true)),
        (" = 'b' < 'a'", C::Boolean(false)),
        (" = \"a\" < \"b\"", C::Boolean(true)),
        (" = \"b\" <= \"a\"", C::Boolean(false)),
        (" = \"a\" > \"B\"", C::Boolean(true)),
        (" = \"a\" >= \"a\"", C::Boolean(true)),
        (" = false < true", C::Boolean(true)),
        (" = true >= true", C::Boolean(true)),
        (" = false > true", C::Boolean(false)),
        (" = true <= false", C::Boolean(false)),
    ]);
    oldest().assert_not_stored(&[
        " = 'a' < 98",
        " = \"a\" < 'b'",
        " = true < 1",
        " = 1 < \"2\"",
    ]);
}

/// Two operands of `==` have one type.
#[test]
fn equality_compares_values_of_one_type() {
    oldest().assert_stored(&[
        (" = 1 == 1", C::Boolean(true)),
        (" = 1 != 1", C::Boolean(false)),
        (" = 'a' == 'a'", C::Boolean(true)),
        (" = \"a\" == \"a\"", C::Boolean(true)),
        (" = \"a\" != \"b\"", C::Boolean(true)),
        (" = true == false", C::Boolean(false)),
    ]);
    oldest().assert_not_stored(&[
        " = 1 == 1L",
        " = 'a' == 97",
        " = 1.0 == 1.0f",
        " = \"a\" == null",
        " = 1 === 1",
    ]);
}

/// The evaluator that stores a `const val` compares floating-point values by
/// `equals` and `compareTo`: `NaN` equals itself and is above every other
/// value, and `-0.0` is below `0.0`. The code kotlinc generates for the same
/// expression elsewhere compares them by IEEE 754.
#[test]
fn a_stored_constant_orders_floats_totally_and_a_computed_one_by_ieee_754() {
    let cases = [
        (" = Float.NaN == Float.NaN", true, false),
        (" = Double.NaN != Double.NaN", false, true),
        (" = -0.0 == 0.0", false, true),
        (" = -0.0f != 0.0f", true, false),
        (" = Float.NaN < 1f", false, false),
        (" = Float.NaN > 1f", true, false),
        (" = Double.NaN >= Double.NaN", true, false),
        (" = Double.NaN <= Double.NaN", true, false),
        (" = -0.0 < 0.0", true, false),
        (" = -0.0 >= 0.0", false, true),
        (" = 1.5 == 1.5", true, true),
        (" = 1 < 1.5", true, true),
    ];
    let expressions = cases.map(|(expression, ..)| expression);
    let stored = oldest().stored(&expressions);
    let computed = oldest().computed(&expressions);
    for (((expression, in_store, at_run), stored), computed) in
        cases.into_iter().zip(stored).zip(computed)
    {
        assert_eq!(stored, Some(C::Boolean(in_store)), "const val{expression}");
        assert_eq!(computed, Some(C::Boolean(at_run)), "val{expression}");
    }
}

/// `&&` and `||` need two constant operands, also where the first decides.
#[test]
fn a_short_circuit_does_not_hide_an_operand_that_is_not_constant() {
    let kotlin = Kotlin {
        header: "val mutable = 1",
        ..oldest()
    };
    kotlin.assert_stored(&[
        (" = true || false", C::Boolean(true)),
        (" = true && false", C::Boolean(false)),
    ]);
    kotlin.assert_not_stored(&[
        " = true || mutable == 1",
        " = false && mutable == 1",
        " = true || 1 / 0 == 1",
        " = 1 && true",
    ]);
}

/// A template and `String.plus` write each value as it prints in Kotlin.
#[test]
fn concatenation_prints_each_value() {
    oldest().assert_stored(&[
        (" = \"a\" + 1 + 'b' + 2L + true", string("a1b2true")),
        (" = \"a\".plus(1)", string("a1")),
        (" = \"${1}${'b'}c${true}\"", string("1bctrue")),
        (
            " = \"${1.0e10} ${1.5f} ${-0.0}\"",
            string("1.0E10 1.5 -0.0"),
        ),
        (" = \"${200.toByte()}\"", string("-56")),
        (" = \"${4294967295u} ${1uL}\"", string("4294967295 1")),
        (" = \"$\"", string("$")),
        (" = \"\"\"a\n\\n\"\"\"", string("a\n\\n")),
    ]);
    oldest().assert_not_stored(&[
        " = 1 + \"a\"",
        " = 'a' + \"b\"",
        " = \"a\" - \"b\"",
        " = \"${listOf(1)}\"",
        " = \"a\" + listOf(1)",
    ]);
}

/// A template prints `null`, although `null` is no constant of its own and
/// `+` with one is none.
#[test]
fn a_template_prints_null() {
    oldest().assert_stored(&[
        (" = \"${null}\"", string("null")),
        (" = \"a${null}b\"", string("anullb")),
        (" = \"${null}${null}\"", string("nullnull")),
        (" = \"${1}${null}\"", string("1null")),
        (" = \"${\"${null}\"}!\"", string("null!")),
    ]);
    oldest().assert_not_stored(&[
        " = \"a\" + null",
        " = \"a\".plus(null)",
        " = null + \"a\"",
        " = \"${null}${listOf(1)}\"",
    ]);
}

#[test]
fn a_lone_surrogate_stays_in_a_string() {
    let units = |expression: &str| {
        let [Some(C::String(text))] = &oldest().stored(&[expression])[..] else {
            panic!("{expression} is no string");
        };
        text.text().unwrap().to_units()
    };
    assert_eq!(units(" = \"a\\uD83D\""), [0x61, 0xD83D]);
    assert_eq!(units(" = \"\\uD83D${'\\uDE00'}\""), [0xD83D, 0xDE00]);
    assert_eq!(
        units(" = \"${'\\uDE00'}é${'\\uD83D'}b\""),
        [0xDE00, 0xE9, 0xD83D, 0x62]
    );
    assert_eq!(
        units(" = \"a${\"\\uD83D\"}${\"\\uDE00\"}\""),
        [0x61, 0xD83D, 0xDE00]
    );
    oldest().assert_stored(&[
        (" = \"\\uD83D\\uDE00\".length", C::Int(2)),
        (" = \"\\uD83D\\uDE00\"[1]", C::Char(0xDE00)),
        (
            " = \"\\uD83D${'\\uDE00'}\" == \"\u{1F600}\"",
            C::Boolean(true),
        ),
    ]);
}

/// `String.length`, `get` and the conversions are members the evaluator
/// knows, and the other members of the same classes are none.
#[test]
fn only_some_members_of_a_built_in_type_are_constant() {
    oldest().assert_stored(&[
        (" = \"abc\".length", C::Int(3)),
        (" = \"abc\"[0]", character('a')),
        (" = 1.toString()", string("1")),
        (" = 'a'.toString()", string("a")),
        (" = \"a\".toString()", string("a")),
        (" = 1.toLong()", C::Long(1)),
        (" = 300.toByte()", C::Byte(44)),
        (" = 97.toChar()", character('a')),
        (" = Double.NaN.toInt()", C::Int(0)),
        (" = 1e20.toLong()", C::Long(i64::MAX)),
        (" = 1.5.toFloat()", C::Float(1.5)),
        (" = 5.minus(2).times(3).div(4).rem(2)", C::Int(0)),
    ]);
    oldest().assert_not_stored(&[
        " = \"abc\".substring(1)",
        " = \"abc\".elementAt(1)",
        " = \"abc\".size",
        " = \"abc\"[3]",
        " = \"abc\"[0L]",
        " = \"abc\".get(0, 1)",
        " = \"1\".toInt()",
        " = 'a'.toUInt()",
        " = 1.coerceAtLeast(2)",
        " = 1.code",
        " = 1.5 to 1",
        " = 1.hashCode()",
    ]);
}

/// `as` with the type a constant has gives it back, and converts nothing.
#[test]
fn a_cast_to_the_type_of_a_constant_is_constant() {
    oldest().assert_stored(&[
        (" = 1 as Int", C::Int(1)),
        (" = (1 as Int) + 1", C::Int(2)),
        (" = \"a\" as String", string("a")),
        (" = \"x${\"y\" as String}\"", string("xy")),
        (" = 1.toByte() as Byte", C::Byte(1)),
        (" = 1u as UInt", uint(1)),
        (" = 1 as kotlin.Int", C::Int(1)),
    ]);
    oldest().assert_not_stored(&[
        " = 1 as Long",
        " = 1L as Int",
        " = 1 as Int?",
        " = 1 as? Int",
        " = 1 as Any",
        " = \"a\" as Any",
        " = 1 as UInt",
        " = 1u as Int",
        " = 1 as Missing",
    ]);
}

#[test]
fn other_expressions_are_not_constant() {
    oldest().assert_not_stored(&[
        " = if (true) 1 else 2",
        " = when { else -> 1 }",
        " = 1!!",
        " = 1 ?: 2",
        " = 1 is Int",
        " = 1 in 1..2",
        " = 1..2",
        " = run { 1 }",
        " = intArrayOf(1)[0]",
        " = missing",
        " = Missing.A",
        " = missing(1)",
        " = 1.missing",
        " = missing[0]",
    ]);
}

/// The companion objects of the numeric types and `Char` have constants.
#[test]
fn built_in_types_have_their_limits() {
    oldest().assert_stored(&[
        (" = Byte.MIN_VALUE", C::Byte(i8::MIN)),
        (" = Byte.MAX_VALUE", C::Byte(i8::MAX)),
        (" = Byte.SIZE_BYTES", C::Int(1)),
        (" = Short.MIN_VALUE", C::Short(i16::MIN)),
        (" = Short.MAX_VALUE", C::Short(i16::MAX)),
        (" = Short.SIZE_BITS", C::Int(16)),
        (" = Int.MIN_VALUE", C::Int(i32::MIN)),
        (" = Int.SIZE_BYTES", C::Int(4)),
        (" = Long.MAX_VALUE", C::Long(i64::MAX)),
        (" = Long.SIZE_BITS", C::Int(64)),
        (" = Char.MIN_VALUE", C::Char(0)),
        (" = Char.SIZE_BITS", C::Int(16)),
        (" = Char.SIZE_BYTES", C::Int(2)),
        (" = Float.MAX_VALUE", C::Float(f32::MAX)),
        (" = Float.MIN_VALUE", C::Float(f32::from_bits(1))),
        (" = Float.POSITIVE_INFINITY", C::Float(f32::INFINITY)),
        (" = Double.MAX_VALUE", C::Double(f64::MAX)),
        (" = Double.MIN_VALUE", C::Double(f64::from_bits(1))),
        (" = Double.NEGATIVE_INFINITY", C::Double(f64::NEG_INFINITY)),
        (" = Double.SIZE_BYTES", C::Int(8)),
        (" = UByte.MAX_VALUE", C::Unsigned(U::Byte(255))),
        (" = UShort.MIN_VALUE", C::Unsigned(U::Short(0))),
        (" = UInt.SIZE_BYTES", C::Int(4)),
        (" = ULong.MAX_VALUE", C::Unsigned(U::Long(u64::MAX))),
        (" = ULong.SIZE_BITS", C::Int(64)),
    ]);
    oldest().assert_not_stored(&[
        " = Int.NaN",
        " = Int.MIN_HIGH_SURROGATE",
        " = UInt.NaN",
        " = Boolean.SIZE_BITS",
        " = Boolean.MAX_VALUE",
        " = String.MAX_VALUE",
        " = Any.MAX_VALUE",
        " = 1.MAX_VALUE",
    ]);
}

/// `Char.Companion` names the bounds of the surrogates (Unicode D71 to D74).
#[test]
fn char_has_the_bounds_of_the_surrogates() {
    oldest().assert_stored(&[
        (" = Char.MIN_SURROGATE", C::Char(0xD800)),
        (" = Char.MIN_HIGH_SURROGATE", C::Char(0xD800)),
        (" = Char.MAX_HIGH_SURROGATE", C::Char(0xDBFF)),
        (" = Char.MIN_LOW_SURROGATE", C::Char(0xDC00)),
        (" = Char.MAX_LOW_SURROGATE", C::Char(0xDFFF)),
        (" = Char.MAX_SURROGATE", C::Char(0xDFFF)),
    ]);
}

/// A declared type is the constant's own, and a typealias or annotation of
/// it changes nothing.
#[test]
fn a_declared_type_is_the_type_of_the_value() {
    let kotlin = Kotlin {
        header: "typealias I = Int\ntypealias S = String\nannotation class A",
        ..oldest()
    };
    kotlin.assert_stored(&[
        (": Int = 5", C::Int(5)),
        (": I = 5", C::Int(5)),
        (": S = \"q\"", string("q")),
        (": kotlin.Int = 5", C::Int(5)),
        (": (Int) = 5", C::Int(5)),
        (": @A Int = 5", C::Int(5)),
        (": Boolean = true", C::Boolean(true)),
        (": Char = 'a'", character('a')),
        (": Double = 1.5", C::Double(1.5)),
        (": Float = 1.5f", C::Float(1.5)),
    ]);
    kotlin.assert_not_stored(&[
        ": Any = 1",
        ": Comparable<Int> = 1",
        ": Int? = 1",
        ": String? = \"a\"",
        ": Double = 1",
        ": Float = 1.5",
        ": Char = 65",
        ": Int = 'a'",
        ": String = 1",
        ": Int = \"a\"",
        ": Int = 1L",
        ": Missing = 1",
    ]);
}

/// An expression of integer literals takes the type expected of it: any
/// value of `Int` becomes the `Long` it is, and a literal under signs
/// alone a `Byte` or `Short` it fits. The value is the `Int` arithmetic's.
#[test]
fn integer_literals_take_the_expected_type() {
    oldest().assert_stored(&[
        (": Long = 5", C::Long(5)),
        (": Long = -(5 + 3)", C::Long(-8)),
        (": Long = 2147483647 + 1", C::Long(-2_147_483_648)),
        (": Long = -2147483648 - 1", C::Long(2_147_483_647)),
        (": Long = 1 - -2147483648", C::Long(-2_147_483_647)),
        (": Byte = 127", C::Byte(127)),
        (": Byte = +5", C::Byte(5)),
        (": Byte = -128", C::Byte(-128)),
        (": Short = -(-7)", C::Short(7)),
    ]);
    oldest().assert_not_stored(&[
        ": Byte = 128",
        ": Byte = 1 + 1",
        ": Short = 40000",
        ": Byte = 5L",
        ": Long = 5.toInt()",
        ": Long = 5.5",
        ": Byte = 'a'.code",
    ]);
}

/// The operators of the integer literal type are its member functions too,
/// written as calls: the arithmetic, bitwise and shift ones, and the signs.
#[test]
fn a_call_of_an_integer_literal_operator_takes_the_expected_type() {
    let kotlin = Kotlin {
        header: "const val FAR = 3",
        ..oldest()
    };
    kotlin.assert_stored(&[
        (": Long = 1 shl 3", C::Long(8)),
        (": Long = 1 shl 40", C::Long(256)),
        (": Long = -8 shr 1", C::Long(-4)),
        (": Long = 5 ushr 1", C::Long(2)),
        (": Long = 5 and 3", C::Long(1)),
        (": Long = 5 or 3", C::Long(7)),
        (": Long = 5 xor 3", C::Long(6)),
        (": Long = 5.plus(3)", C::Long(8)),
        (": Long = 5.minus(3)", C::Long(2)),
        (": Long = 5.times(3).plus(1)", C::Long(16)),
        (": Long = 5.div(3)", C::Long(1)),
        (": Long = 5.rem(3)", C::Long(2)),
        (": Long = 2147483647.plus(1)", C::Long(-2_147_483_648)),
        (": Long = 5.unaryMinus()", C::Long(-5)),
        (": Long = 5.unaryPlus()", C::Long(5)),
        (": Long = 5.inv()", C::Long(-6)),
        (": Long = (5 + 3).inv()", C::Long(-9)),
    ]);
    kotlin.assert_not_stored(&[
        ": Long = 1 shl 3L",
        ": Long = 5.inc()",
        ": Long = 5.toInt()",
        ": Long = 7.floorDiv(2)",
        ": Long = 5.compareTo(3)",
        ": Long = FAR",
        ": Long = FAR + 1",
        ": Long = 1 + FAR",
        ": Long = 5.plus(FAR)",
        ": Byte = 5.unaryMinus()",
        ": Byte = 5.inv()",
        ": Byte = 5.plus(1)",
        ": Short = 1 shl 3",
    ]);
}

/// Only an unsigned literal takes its width from the expected type.
#[test]
fn an_unsigned_literal_takes_the_expected_width() {
    oldest().assert_stored(&[
        (": UByte = 255u", C::Unsigned(U::Byte(255))),
        (": UShort = 1u", C::Unsigned(U::Short(1))),
        (": ULong = 5u", C::Unsigned(U::Long(5))),
        (": UInt = UInt.MAX_VALUE", uint(u32::MAX)),
    ]);
    oldest().assert_not_stored(&[
        ": UByte = 256u",
        ": ULong = 5u + 1u",
        ": ULong = 5u shl 1",
        ": ULong = 5u.inv()",
        ": UInt = 5uL",
        ": UByte = 5u + 1u",
        ": UInt = 5",
        ": Int = 5u",
        ": Long = 5u",
    ]);
}

/// Both operands of an unsigned operator are unsigned, and a shift keeps the
/// type of its receiver.
#[test]
fn unsigned_arithmetic_wraps_in_its_own_width() {
    Kotlin::default().assert_stored(&[
        (": UInt = 5u + 1u", uint(6)),
        (": ULong = 5uL + 1u", C::Unsigned(U::Long(6))),
        (" = 1.toUInt()", uint(1)),
        (" = 4294967295u + 1u", uint(0)),
        (" = 0u - 1u", uint(u32::MAX)),
        (" = 0uL - 1u", C::Unsigned(U::Long(u64::MAX))),
        (" = 4294967295u / 2u", uint(2_147_483_647)),
        (" = 4294967295u % 2u", uint(1)),
        (" = 1u shl 33", uint(2)),
        (" = 4294967295u > 1u", C::Boolean(true)),
        (
            " = 4294967295u >= 18446744073709551615uL",
            C::Boolean(false),
        ),
        (" = 1u == 2u", C::Boolean(false)),
    ]);
    Kotlin::default().assert_not_stored(&[
        " = 1u + 1",
        " = 1 + 1u",
        " = 1u < 1",
        " = -1u",
        " = 1u / 0u",
    ]);
}
