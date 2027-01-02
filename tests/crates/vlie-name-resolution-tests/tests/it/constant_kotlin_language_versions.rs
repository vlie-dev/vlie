// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin constant expressions a language version or compiler argument
//! turns on: each has its value with `IntrinsicConstEvaluation` and none
//! without it.

use vlie_core::KotlinVersion;
use vlie_type_model::constant::{Constant as C, UnsignedConstant as U};

use crate::constant_probe::{Kotlin, character, string, uint};

const HEADER: &str = "import kotlin.experimental.*\nenum class E { A }\nfun f() {}";

/// The versions and arguments that turn the intrinsics off, then on.
const OFF: &[(KotlinVersion, &[&str])] = &[
    (KotlinVersion::V2_0, &[]),
    (KotlinVersion::V2_4, &[]),
    (
        KotlinVersion::V2_5,
        &["-XXLanguage:-IntrinsicConstEvaluation"],
    ),
];
const ON: &[(KotlinVersion, &[&str])] = &[
    (KotlinVersion::V2_5, &[]),
    (
        KotlinVersion::V2_4,
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    ),
    (
        KotlinVersion::V2_0,
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    ),
];

fn at((version, args): (KotlinVersion, &'static [&'static str])) -> Kotlin<'static> {
    Kotlin {
        header: HEADER,
        version,
        args,
        ..Kotlin::default()
    }
}

fn assert_gated(cases: &[(&str, C)]) {
    let declarations: Vec<_> = cases.iter().map(|(declaration, _)| *declaration).collect();
    for &setting in OFF {
        for (declaration, value) in declarations.iter().zip(at(setting).stored(&declarations)) {
            assert_eq!(value, None, "{setting:?}: const val{declaration}");
        }
    }
    for &setting in ON {
        for ((declaration, expected), value) in cases.iter().zip(at(setting).stored(&declarations))
        {
            assert_eq!(
                value.as_ref(),
                Some(expected),
                "{setting:?}: const val{declaration}"
            );
        }
    }
}

#[test]
fn string_and_char_functions_are_gated() {
    assert_gated(&[
        (" = \"aB\".uppercase()", string("AB")),
        (" = \"aB\".lowercase()", string("ab")),
        (" = \" a \".trim()", string("a")),
        (" = \" a \".trimStart()", string("a ")),
        (" = \" a \".trimEnd()", string(" a")),
        (" = \"  a\\n b\".trimIndent()", string(" a\nb")),
        (" = \" |a\".trimMargin()", string("a")),
        (" = \" #a\".trimMargin(\"#\")", string("a")),
        (" = \" #a\".trimMargin(marginPrefix = \"#\")", string("a")),
        (" = Char(65)", character('A')),
        (" = Char(65).code", C::Int(65)),
    ]);
}

#[test]
fn steps_and_equals_are_gated() {
    assert_gated(&[
        (" = 1.inc()", C::Int(2)),
        (" = 1.toByte().dec()", C::Byte(0)),
        (" = Int.MAX_VALUE.inc()", C::Int(i32::MIN)),
        (" = 'a'.inc()", character('b')),
        (" = 1.5.dec()", C::Double(0.5)),
        (" = 1.equals(1)", C::Boolean(true)),
        (" = 1.equals(1L)", C::Boolean(false)),
        (" = \"a\".equals(\"b\")", C::Boolean(false)),
        (" = Double.NaN.equals(Double.NaN)", C::Boolean(true)),
    ]);
}

/// The unsigned classes have the same members, which the same feature turns
/// on: `mod` has the type of its divisor and `floorDiv` that of a division.
#[test]
fn members_of_the_unsigned_types_are_gated() {
    assert_gated(&[
        (" = 1u.inc()", uint(2)),
        (" = 1u.dec()", uint(0)),
        (" = 4294967295u.inc()", uint(0)),
        (" = 0uL.dec()", C::Unsigned(U::Long(u64::MAX))),
        (" = UByte.MAX_VALUE.inc()", C::Unsigned(U::Byte(0))),
        (" = 5u.mod(3u)", uint(2)),
        (" = 5u.mod(3.toUByte())", C::Unsigned(U::Byte(2))),
        (" = 5u.mod(3uL)", C::Unsigned(U::Long(2))),
        (" = 5u.floorDiv(3u)", uint(1)),
        (" = 5.toUByte().floorDiv(3.toUByte())", uint(1)),
        (" = 5u.floorDiv(3uL)", C::Unsigned(U::Long(1))),
        (" = 1u.equals(1u)", C::Boolean(true)),
        (" = 1u.equals(2u)", C::Boolean(false)),
        (" = 1u.equals(1)", C::Boolean(false)),
        (" = 1u.equals(1uL)", C::Boolean(false)),
        (" = 1.equals(1u)", C::Boolean(false)),
    ]);
}

#[test]
fn names_and_small_bitwise_functions_are_gated() {
    assert_gated(&[
        (" = E.A.name", string("A")),
        (" = ::f.name", string("f")),
        (" = ::E.name", string("<init>")),
        (" = 5.toByte() and 3.toByte()", C::Byte(1)),
        (" = 5.toShort().inv()", C::Short(-6)),
    ]);
}

/// What kotlinc has always evaluated has one value at every version.
#[test]
fn the_other_intrinsics_need_no_feature() {
    let cases = [
        (" = 7.floorDiv(-2)", C::Int(-4)),
        (" = (-7).mod(3)", C::Int(2)),
        (" = 1.5.mod(1.0)", C::Double(0.5)),
        (" = 1.compareTo(2)", C::Int(-1)),
        (" = 1.5f.compareTo(1)", C::Int(1)),
        (" = 'a'.code", C::Int(97)),
        (" = 5.inv()", C::Int(-6)),
    ];
    for &setting in OFF.iter().chain(ON) {
        at(setting).assert_stored(&cases);
    }
}

/// Arguments the intrinsics reject give no value even where they are on.
#[test]
fn an_intrinsic_that_fails_has_no_value() {
    for &setting in ON {
        at(setting).assert_not_stored(&[
            " = Char(-1)",
            " = Char(65536)",
            " = \"a\".trimMargin(\" \")",
            " = \"a\".trimMargin(1)",
            " = \"a\".trim(1)",
            " = \"a\".equals(null)",
            " = 5u.mod(0u)",
            " = 5u.floorDiv(0u)",
            " = 5u.mod(3)",
            " = 5.mod(3u)",
            " = 1.5.mod(1)",
            " = 7.floorDiv(1.5)",
            " = true.inc()",
            " = \"a\".inc()",
            " = 1.trim()",
        ]);
    }
}
