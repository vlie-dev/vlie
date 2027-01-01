// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::intrinsics::{string_intrinsic_unary, trim_margin};
use super::*;
use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};
use vlie_salsa::{LanguageVersions, TestDb};

/// The built-in types a declared type or a call names, which the test
/// database has no library for.
const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\nclass UByte\nclass UShort\nclass UInt\nclass ULong\n";

fn versions_for(kotlin: KotlinVersion, args: &[&str]) -> TargetVersions {
    TargetVersions {
        kotlin,
        kotlin_features: KotlinFeatures::from_compiler_args(args),
        ..TargetVersions::default()
    }
}

fn constant_with(
    source: &str,
    extra_java: Option<&str>,
    class: Option<&str>,
    name: &str,
    versions: TargetVersions,
) -> Option<Constant> {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    if let Some(java) = extra_java {
        db.add_java(java);
    }
    let (file, _) = db.add_kotlin(source);
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
    db.seal_workspace();
    let db = db.db();
    match class {
        Some(class) => {
            let mut path = class.split('.');
            let mut owner = vlie_def::resolve_type_id(db, "", path.next()?)?;
            for nested in path {
                owner = vlie_def::declared_nested_type_id(db, owner, nested)?;
            }
            let index = vlie_def::type_decl(db, owner)
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)?
                .member_index;
            super::super::field_constant(db, file.file_id(db), owner, index)
        }
        None => {
            let owner = vlie_def::source_facade(db, file)?;
            let index = item_tree(db, file)
                .items
                .iter()
                .position(|item| matches!(item, Item::Property(p) if p.name.as_str() == name))?;
            super::super::field_constant(db, file.file_id(db), owner, index as u32)
        }
    }
}

/// The value of the `const val` `name` of the Kotlin file `source`, a
/// member of `class` or a top-level one.
fn constant(source: &str, class: Option<&str>, name: &str) -> Option<Constant> {
    constant_with(source, None, class, name, TargetVersions::default())
}

fn top_level(declaration: &str) -> Option<Constant> {
    constant(&format!("const val X{declaration}\n"), None, "X")
}

fn top_level_at(declaration: &str, versions: TargetVersions) -> Option<Constant> {
    constant_with(
        &format!("const val X{declaration}\n"),
        None,
        None,
        "X",
        versions,
    )
}

#[test]
fn operators_and_members_fold_as_kotlinc_folds_them() {
    use Constant as C;
    for (written, value) in [
        (" = 1 + 2 * 3", C::Int(7)),
        (" = 0xFF112233.toInt()", C::Int(0xFF11_2233_u32 as i32)),
        (" = 1 shl 4 or 3", C::Int(19)),
        (" = 5.inv() and 0xF", C::Int(10)),
        (" = 7L % 4", C::Long(3)),
        (" = 'a' + 1", C::Char(u16::from(b'b'))),
        (" = 'c' - 'a'", C::Int(2)),
        (" = 'a'.code", C::Int(97)),
        (" = \"ab\".length", C::Int(2)),
        (" = \"ab\"[1]", C::Char(u16::from(b'b'))),
        (" = \"ab\".get(0)", C::Char(u16::from(b'a'))),
        (" = \"abc\".compareTo(\"abd\")", C::Int(-1)),
        (" = \"a\" + 1 + 'c'", C::String("a1c".into())),
        (" = \"n=${1 + 2}\"", C::String("n=3".into())),
        (" = !(1 < 2) || 'a' < 'b'", C::Boolean(true)),
        (" = 1.5 == 1.5", C::Boolean(true)),
        (" = 3.9.toInt()", C::Int(3)),
        (" = Int.MAX_VALUE + 1", C::Int(i32::MIN)),
        (" = Long.MIN_VALUE", C::Long(i64::MIN)),
        (" = Char.MAX_VALUE", C::Char(u16::MAX)),
        (" = Byte.SIZE_BITS", C::Int(8)),
        (": Long = 5", C::Long(5)),
        (": Long = 2147483647 + 1", C::Long(-2_147_483_648)),
        (": Long = 2147483648 + 1", C::Long(2_147_483_649)),
        (": Long = 2147483647 + 1 + 2147483648", C::Long(0)),
        (": Long = 365 * 24 * 3600 * 1000", C::Long(1_471_228_928)),
        (": Byte = -(-5)", C::Byte(5)),
        (": Byte = -128", C::Byte(-128)),
        (": Short = 7", C::Short(7)),
    ] {
        assert_eq!(top_level(written), Some(value), "{written}");
    }
}

#[test]
fn primitive_and_string_compare_to_follow_jvm_ordering() {
    use Constant as C;
    let v20 = versions_for(KotlinVersion::V2_0, &[]);
    for (written, expected) in [
        (r#" = "abc".compareTo("abd")"#, C::Int(-1)),
        (r#" = "abc".compareTo("abc")"#, C::Int(0)),
        (r#" = "ab".compareTo("a")"#, C::Int(1)),
        (" = false.compareTo(true)", C::Int(-1)),
        (" = true.compareTo(true)", C::Int(0)),
        (" = 'a'.compareTo('c')", C::Int(-2)),
        (" = 1.toByte().compareTo(2.toByte())", C::Int(-1)),
        (" = 5.toShort().compareTo(3.toByte())", C::Int(1)),
        (" = 1.compareTo(2L)", C::Int(-1)),
        (" = 2L.compareTo(2)", C::Int(0)),
        (" = 1.5f.compareTo(1.5)", C::Int(0)),
        (" = (-0.0f).compareTo(0.0f)", C::Int(-1)),
        (" = (0.0).compareTo(-0.0)", C::Int(1)),
        (" = Float.NaN.compareTo(Float.POSITIVE_INFINITY)", C::Int(1)),
        (
            " = (-Float.NaN).compareTo(Float.POSITIVE_INFINITY)",
            C::Int(1),
        ),
        (" = (-Float.NaN).compareTo(Float.NaN)", C::Int(0)),
        (
            " = (-Double.NaN).compareTo(Double.POSITIVE_INFINITY)",
            C::Int(1),
        ),
        (" = (-Double.NaN).compareTo(Double.NaN)", C::Int(0)),
        (
            " = Double.POSITIVE_INFINITY.compareTo(-Double.NaN)",
            C::Int(-1),
        ),
    ] {
        assert_eq!(top_level_at(written, v20), Some(expected), "{written}");
    }
}

#[test]
fn floor_div_and_mod_cover_overloads_and_shadowing() {
    use Constant as C;
    let v20 = versions_for(KotlinVersion::V2_0, &[]);

    for (written, expected) in [
        (" = (-7).toByte().floorDiv(3.toByte())", C::Int(-3)),
        (" = (-7).toShort().floorDiv(3.toShort())", C::Int(-3)),
        (" = (-7).floorDiv(3)", C::Int(-3)),
        (" = (-7L).floorDiv(3)", C::Long(-3)),
        (" = (-7).floorDiv(3L)", C::Long(-3)),
        (" = (-7).toByte().mod(3.toByte())", C::Byte(2)),
        (" = (-7).toShort().mod(3.toShort())", C::Short(2)),
        (" = (-7).mod(3)", C::Int(2)),
        (" = (-7).mod(3L)", C::Long(2)),
        (" = (-7L).mod(3)", C::Int(2)),
        (" = (-7.5f).mod(2.0f)", C::Float(0.5)),
        (" = (-7.5).mod(2.0)", C::Double(0.5)),
        (" = (-7.5f).mod(2.0)", C::Double(0.5)),
        (" = (-7.5).mod(2.0f)", C::Double(0.5)),
    ] {
        assert_eq!(top_level_at(written, v20), Some(expected), "{written}");
    }

    assert_eq!(top_level_at(" = 1.floorDiv(0)", v20), None);
    assert_eq!(top_level_at(" = 1L.floorDiv(0L)", v20), None);
    assert_eq!(top_level_at(" = 1.mod(0)", v20), None);

    // Shadowed extension must not fold; explicit alias to `kotlin.floorDiv` folds.
    let shadowed = "fun Int.floorDiv(other: Int): Int = 0\nconst val X = (-7).floorDiv(3)\n";
    assert_eq!(constant_with(shadowed, None, None, "X", v20), None);
    let aliased = "import kotlin.floorDiv as fdiv\nconst val X = (-7).fdiv(3)\n";
    assert_eq!(
        constant_with(aliased, None, None, "X", v20),
        Some(C::Int(-3))
    );
}

#[test]
fn unsigned_operators_and_conversions_preserve_width_and_value() {
    use Constant as C;
    use UnsignedConstant as U;
    for (written, expected) in [
        (" = 1u", C::Unsigned(U::Int(1))),
        (" = 4294967296u", C::Unsigned(U::Long(4_294_967_296))),
        (": UByte = (255u)", C::Unsigned(U::Byte(255))),
        (": UShort = 65535u", C::Unsigned(U::Short(65_535))),
        (": ULong = 1u", C::Unsigned(U::Long(1))),
        (" = 1uL", C::Unsigned(U::Long(1))),
        (" = 1u.toLong()", C::Long(1)),
        (" = 0xFFu shl 24", C::Unsigned(U::Int(0xFF00_0000))),
        (" = UInt.MAX_VALUE", C::Unsigned(U::Int(u32::MAX))),
        (" = ULong.MIN_VALUE", C::Unsigned(U::Long(0))),
        (" = UShort.SIZE_BITS", C::Int(16)),
        (" = UInt.MAX_VALUE.toLong()", C::Long(4_294_967_295)),
        (" = ULong.MAX_VALUE.toLong()", C::Long(-1)),
        (" = UInt.MAX_VALUE.toInt()", C::Int(-1)),
        (
            " = ULong.MAX_VALUE.toDouble()",
            C::Double(18_446_744_073_709_551_616.0),
        ),
        (
            " = 9_223_372_586_610_589_697uL.toFloat()",
            C::Float(f32::from_bits(0x5F00_0000)),
        ),
        (" = (-1).toUInt()", C::Unsigned(U::Int(u32::MAX))),
        (" = (-1).toULong()", C::Unsigned(U::Long(u64::MAX))),
        (" = 4.5.toUInt()", C::Unsigned(U::Int(4))),
        (" = 1u.toUByte() + 2uL", C::Unsigned(U::Long(3))),
        (" = UInt.MAX_VALUE + 1u", C::Unsigned(U::Int(0))),
        (
            " = ULong.MAX_VALUE - 1u",
            C::Unsigned(U::Long(u64::MAX - 1)),
        ),
        (" = 0xffffffffu * 2u", C::Unsigned(U::Int(4_294_967_294))),
        (" = UInt.MAX_VALUE / 2u", C::Unsigned(U::Int(2_147_483_647))),
        (" = ULong.MAX_VALUE % 7u", C::Unsigned(U::Long(1))),
        (" = UInt.MAX_VALUE shr 31", C::Unsigned(U::Int(1))),
        (
            " = ULong.MAX_VALUE xor 1uL",
            C::Unsigned(U::Long(u64::MAX - 1)),
        ),
        (" = 0xffu and 0x7fu", C::Unsigned(U::Int(127))),
        (
            " = 0xff000000u or 0xff0000u",
            C::Unsigned(U::Int(0xFFFF_0000)),
        ),
        (" = 1u.inv()", C::Unsigned(U::Int(4_294_967_294))),
        (" = 0u.toUByte().inv()", C::Unsigned(U::Byte(255))),
        (" = 3u.toUByte() and 1u", C::Unsigned(U::Byte(1))),
        (" = 3u.toUShort() or 4u", C::Unsigned(U::Short(7))),
        (" = 3uL and (1u or 2u)", C::Unsigned(U::Long(3))),
        (" = 0uL or (1u shl 2)", C::Unsigned(U::Long(4))),
        (" = 0uL or 1u.plus(2u)", C::Unsigned(U::Long(3))),
        (
            " = 0xFFFF0000uL xor (1u + 2u)",
            C::Unsigned(U::Long(0xFFFF_0003)),
        ),
        (" = 0uL or (0xFFFFFFFFu + 1u)", C::Unsigned(U::Long(0))),
        (" = 3uL xor 1u", C::Unsigned(U::Long(2))),
        (" = 0u.toUShort().inv()", C::Unsigned(U::Short(65_535))),
        (
            " = 241u.toUByte() and 15u.toUByte()",
            C::Unsigned(U::Byte(1)),
        ),
        (
            " = 1uL shl 127",
            C::Unsigned(U::Long(9_223_372_036_854_775_808)),
        ),
        (" = 0x8000000000000000uL shr 63", C::Unsigned(U::Long(1))),
        (" = UByte.MAX_VALUE.toByte()", C::Byte(-1)),
        (" = UShort.MAX_VALUE.toShort()", C::Short(-1)),
        (" = 1.0e30.toULong()", C::Unsigned(U::Long(u64::MAX))),
        (" = (-1.0).toUInt()", C::Unsigned(U::Int(0))),
        (" = 1u < 2uL", C::Boolean(true)),
        (" = UInt.MAX_VALUE > 1u", C::Boolean(true)),
        (" = 2uL >= 2u", C::Boolean(true)),
        (" = 2u <= 2uL", C::Boolean(true)),
        (" = 1u == 1u", C::Boolean(true)),
        (" = 1u != 2u", C::Boolean(true)),
        (r#" = "${UInt.MAX_VALUE}""#, C::String("4294967295".into())),
        (
            r#" = "argb=" + UInt.MAX_VALUE"#,
            C::String("argb=4294967295".into()),
        ),
    ] {
        assert_eq!(top_level(written), Some(expected), "{written}");
    }
}

#[test]
fn string_and_numeric_intrinsics_fold_at_kotlin_2_5_and_are_gated_below() {
    use Constant as C;
    let v25 = versions_for(KotlinVersion::V2_5, &[]);
    let v24 = versions_for(KotlinVersion::V2_4, &[]);
    let v24_opt_in = versions_for(
        KotlinVersion::V2_4,
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    );
    let v25_off = versions_for(
        KotlinVersion::V2_5,
        &["-XXLanguage:-IntrinsicConstEvaluation"],
    );

    let cases = [
        (r#" = "hEllO".lowercase()"#, C::String("hello".into())),
        (r#" = "World".uppercase()"#, C::String("WORLD".into())),
        (r#" = "ß".uppercase()"#, C::String("SS".into())),
        (r#" = "  abc \t\n ".trim()"#, C::String("abc".into())),
        (
            " = \"\u{00A0}abc\u{2000}\".trim()",
            C::String("\u{00A0}abc".into()),
        ),
        (
            " = \"\u{2007}x\u{3000}\".trim()",
            C::String("\u{2007}x".into()),
        ),
        (r#" = "  abc  ".trimStart()"#, C::String("abc  ".into())),
        (r#" = "  abc  ".trimEnd()"#, C::String("  abc".into())),
        (
            " = \"\"\"\n            ABC\n\n            123\n        \"\"\".trimIndent()",
            C::String("ABC\n\n123".into()),
        ),
        (
            " = \"\"\"ABC\n                |123\n                no-margin\n                |456\"\"\".trimMargin()",
            C::String("ABC\n123\n                no-margin\n456".into()),
        ),
        (
            " = \"\"\"\n    #XYZ\n    #foo\n\"\"\".trimMargin(\"#\")",
            C::String("XYZ\nfoo".into()),
        ),
        (" = Char(0)", C::Char(0)),
        (" = Char(65)", C::Char(u16::from(b'A'))),
        (" = Char(65535)", C::Char(u16::MAX)),
        (" = kotlin.Char(65)", C::Char(u16::from(b'A'))),
        (" = 2.toByte().inc()", C::Byte(3)),
        (" = 2.toByte().dec()", C::Byte(1)),
        (" = Byte.MAX_VALUE.inc()", C::Byte(i8::MIN)),
        (" = Byte.MIN_VALUE.dec()", C::Byte(i8::MAX)),
        (" = 2.toShort().inc()", C::Short(3)),
        (" = 2.toShort().dec()", C::Short(1)),
        (" = Short.MAX_VALUE.inc()", C::Short(i16::MIN)),
        (" = Short.MIN_VALUE.dec()", C::Short(i16::MAX)),
        (" = 2.inc()", C::Int(3)),
        (" = 2.dec()", C::Int(1)),
        (" = Int.MAX_VALUE.inc()", C::Int(i32::MIN)),
        (" = Int.MIN_VALUE.dec()", C::Int(i32::MAX)),
        (" = 2L.inc()", C::Long(3)),
        (" = 2L.dec()", C::Long(1)),
        (" = Long.MAX_VALUE.inc()", C::Long(i64::MIN)),
        (" = Long.MIN_VALUE.dec()", C::Long(i64::MAX)),
        (" = 'a'.inc()", C::Char(u16::from(b'b'))),
        (" = 'b'.dec()", C::Char(u16::from(b'a'))),
        (" = Char.MAX_VALUE.inc()", C::Char(0)),
        (" = Char.MIN_VALUE.dec()", C::Char(u16::MAX)),
        (" = 1.5f.inc()", C::Float(2.5)),
        (" = 1.5f.dec()", C::Float(0.5)),
        (" = 1.5.inc()", C::Double(2.5)),
        (" = 1.5.dec()", C::Double(0.5)),
        (" = true.equals(true)", C::Boolean(true)),
        (" = false.equals(1)", C::Boolean(false)),
        (" = 'a'.equals('a')", C::Boolean(true)),
        (" = 1.toByte().equals(1.toByte())", C::Boolean(true)),
        (" = 1.toShort().equals(2.toShort())", C::Boolean(false)),
        (" = 1.equals(1)", C::Boolean(true)),
        (" = 1.equals(1L)", C::Boolean(false)),
        (" = 1L.equals(1L)", C::Boolean(true)),
        (" = 1.0f.equals(1.0f)", C::Boolean(true)),
        (" = 1.0.equals(2.0)", C::Boolean(false)),
        (" = (-0.0).equals(0.0)", C::Boolean(false)),
        (" = Float.NaN.equals(-Float.NaN)", C::Boolean(true)),
        (" = Double.NaN.equals(Double.NaN)", C::Boolean(true)),
        (r#" = "abc".equals("abc")"#, C::Boolean(true)),
        (r#" = "abc".equals(1)"#, C::Boolean(false)),
    ];

    for (written, expected) in cases {
        assert_eq!(
            top_level_at(written, v25),
            Some(expected.clone()),
            "2.5: {written}"
        );
        assert_eq!(
            top_level_at(written, v24_opt_in),
            Some(expected),
            "2.4+opt-in: {written}"
        );
        assert_eq!(top_level_at(written, v24), None, "2.4 gated: {written}");
        assert_eq!(top_level_at(written, v25_off), None, "2.5 off: {written}");
    }

    // Invalid inputs and `equals(null)` are non-constant even at 2.5.
    for invalid in [
        r#" = "a".trimMargin(" ")"#,
        r#" = "a".trimMargin("")"#,
        " = Char(-1)",
        " = Char(65536)",
        r#" = "ab"[2]"#,
        r#" = "ab"[-1]"#,
        " = 1.equals(null)",
        r#" = "a".equals(null)"#,
    ] {
        assert_eq!(top_level_at(invalid, v25), None, "invalid: {invalid}");
    }
}

#[test]
fn extension_imports_aliases_and_shadowing_are_respected() {
    use Constant as C;
    let v25 = versions_for(KotlinVersion::V2_5, &[]);
    let v24 = versions_for(KotlinVersion::V2_4, &[]);

    // `kotlin.experimental.{and,or,xor,inv}` require importing `kotlin.experimental`.
    for written in [
        " = 0.toByte().inv()",
        " = 0.toShort().inv()",
        " = 12.toByte().and(10.toByte())",
        " = 1.toByte().or(2.toByte())",
        " = 3.toByte().xor(2.toByte())",
        " = 12.toShort().and(10.toShort())",
        " = 1.toShort().or(2.toShort())",
        " = 3.toShort().xor(2.toShort())",
    ] {
        assert_eq!(
            top_level_at(written, v25),
            None,
            "missing kotlin.experimental import: {written}"
        );
    }

    let with_star = "\
import kotlin.experimental.*
const val B_INV = 0.toByte().inv()
const val S_INV = 0.toShort().inv()
const val B_AND = 12.toByte().and(10.toByte())
const val B_OR = 1.toByte().or(2.toByte())
const val B_XOR = 3.toByte().xor(2.toByte())
const val S_AND = 12.toShort().and(10.toShort())
const val S_OR = 1.toShort().or(2.toShort())
const val S_XOR = 3.toShort().xor(2.toShort())
";
    for (name, expected) in [
        ("B_INV", C::Byte(-1)),
        ("S_INV", C::Short(-1)),
        ("B_AND", C::Byte(8)),
        ("B_OR", C::Byte(3)),
        ("B_XOR", C::Byte(1)),
        ("S_AND", C::Short(8)),
        ("S_OR", C::Short(3)),
        ("S_XOR", C::Short(1)),
    ] {
        assert_eq!(
            constant_with(with_star, None, None, name, v25),
            Some(expected),
            "2.5 with import: {name}"
        );
        assert_eq!(
            constant_with(with_star, None, None, name, v24),
            None,
            "2.4 gated: {name}"
        );
    }

    // Aliased imports fold to their canonical stdlib intrinsic.
    let aliases = "\
import kotlin.Char as MyChar
import kotlin.text.uppercase as up
import kotlin.experimental.and as band
const val C1 = MyChar(65)
const val S1 = \"hi\".up()
const val B1 = 12.toByte().band(10.toByte())
";
    assert_eq!(
        constant_with(aliases, None, None, "C1", v25),
        Some(C::Char(u16::from(b'A')))
    );
    assert_eq!(
        constant_with(aliases, None, None, "S1", v25),
        Some(C::String("HI".into()))
    );
    assert_eq!(
        constant_with(aliases, None, None, "B1", v25),
        Some(C::Byte(8))
    );

    // User-defined shadowing declarations must not fold as stdlib intrinsics.
    let shadowed_upper = "\
fun String.uppercase(): String = \"custom\"
const val X = \"hi\".uppercase()
";
    assert_eq!(constant_with(shadowed_upper, None, None, "X", v25), None);

    let shadowed_char = "\
fun Char(code: Int): Char = 'x'
const val X = Char(65)
";
    assert_eq!(constant_with(shadowed_char, None, None, "X", v25), None);

    let shadowed_and = "\
import kotlin.experimental.and
fun Byte.and(other: Byte): Byte = 0
const val X = 12.toByte().and(10.toByte())
";
    assert_eq!(constant_with(shadowed_and, None, None, "X", v25), None);
}

#[test]
fn trim_and_case_intrinsics_preserve_lone_utf16_surrogates() {
    let lone_high: u16 = 0xD83D;
    let space = u16::from(b' ');
    let nl = u16::from(b'\n');
    let bar = u16::from(b'|');
    let lower_a = u16::from(b'a');
    let upper_a = u16::from(b'A');

    let padded =
        Constant::String(JvmString::from_units(&[space, lone_high, lower_a, space]).into());
    assert_eq!(
        string_intrinsic_unary("trim", &padded),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("trimStart", &padded),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a, space]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("trimEnd", &padded),
        Some(Constant::String(
            JvmString::from_units(&[space, lone_high, lower_a]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("uppercase", &padded),
        Some(Constant::String(
            JvmString::from_units(&[space, lone_high, upper_a, space]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary(
            "lowercase",
            &Constant::String(JvmString::from_units(&[lone_high, upper_a]).into())
        ),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a]).into()
        ))
    );

    let indented = Constant::String(
        JvmString::from_units(&[nl, space, space, lone_high, nl, space, space, lower_a, nl]).into(),
    );
    assert_eq!(
        string_intrinsic_unary("trimIndent", &indented),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, nl, lower_a]).into()
        ))
    );

    let margined = JvmString::from_units(&[nl, space, bar, lone_high, nl, space, bar, lower_a, nl]);
    assert_eq!(
        trim_margin(&margined, &JvmString::from("|")),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, nl, lower_a]).into()
        ))
    );
}

#[test]
fn enum_name_and_callable_reference_name_fold_at_kotlin_2_5() {
    let v25 = versions_for(KotlinVersion::V2_5, &[]);
    let v24 = versions_for(KotlinVersion::V2_4, &[]);
    let v24_opt_in = versions_for(
        KotlinVersion::V2_4,
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    );
    let v25_off = versions_for(
        KotlinVersion::V2_5,
        &["-XXLanguage:-IntrinsicConstEvaluation"],
    );

    let source = "\
enum class Color { RED, DARK_BLUE }
class Box(val value: Int) {
    fun open() {}
    fun dup() {}
    fun dup(x: Int) {}
}
val topProp = 1
fun Int.ext() {}
fun ambig() {}
fun ambig(x: Int) {}
val nonConst = Box(1)

const val E1 = Color.RED.name
const val E2 = Color.DARK_BLUE.name
const val E3 = Color.RED.name.lowercase()
const val K1 = Box::value.name
const val K2 = Box::open.name
const val K3 = ::topProp.name
const val K4 = ::Box.name
const val K5 = 42::ext.name
const val K6 = nonConst::open.name
const val K7 = Box::missing.name
const val K8 = 42::missing.name
const val K9 = ::missing.name
const val K10 = Box::dup.name
const val K11 = ::ambig.name
";

    for (name, expected) in [
        ("E1", "RED"),
        ("E2", "DARK_BLUE"),
        ("E3", "red"),
        ("K1", "value"),
        ("K2", "open"),
        ("K3", "topProp"),
        ("K4", "<init>"),
        ("K5", "ext"),
    ] {
        let expected = Some(Constant::String(expected.into()));
        assert_eq!(
            constant_with(source, None, None, name, v25),
            expected,
            "2.5: {name}"
        );
        assert_eq!(
            constant_with(source, None, None, name, v24_opt_in),
            expected,
            "2.4+opt-in: {name}"
        );
        assert_eq!(
            constant_with(source, None, None, name, v24),
            None,
            "2.4 gated: {name}"
        );
        assert_eq!(
            constant_with(source, None, None, name, v25_off),
            None,
            "2.5 off: {name}"
        );
    }
    for invalid in ["K6", "K7", "K8", "K9", "K10", "K11"] {
        assert_eq!(
            constant_with(source, None, None, invalid, v25),
            None,
            "invalid ref: {invalid}"
        );
    }

    // Java enum with a shadowing `name` field is not constant.
    let java_shadow = "\
public enum Shadowed {
    OK;
    public final String name = \"override\";
}
public enum Plain {
    YES;
}
";
    let kt_java_enum = "\
const val SHADOW = Shadowed.OK.name
const val PLAIN = Plain.YES.name
";
    assert_eq!(
        constant_with(kt_java_enum, Some(java_shadow), None, "SHADOW", v25),
        None
    );
    assert_eq!(
        constant_with(kt_java_enum, Some(java_shadow), None, "PLAIN", v25),
        Some(Constant::String("YES".into()))
    );
}

#[test]
fn what_kotlinc_does_not_evaluate_has_no_value() {
    for written in [
        " = 1 / 0",
        " = 1u / 0u",
        " = 1uL % 0u",
        " = 1 + 1u",
        " = 1u + 1",
        " = 1u == 1uL",
        " = 1u == 1",
        " = -1u",
        " = 1u.toUByte() and (1u + 2u)",
        " = 1u.toUShort() and (1u or 2u)",
        " = 3uL and 1u.inv()",
        " = 1u ushr 1",
        " = 1u.toUByte() and 256u",
        " = 1u.toUByte() and 1uL",
        ": UByte = 256u",
        ": UByte = 1uL",
        ": UInt = 1",
        ": ULong = 1u + 2u",
        " = 1 + 'a'",
        " = 'a' * 2",
        " = 1 + \"a\"",
        " = -'a'",
        " = if (true) 1 else 2",
        " = listOf(1)",
        ": Byte = 200",
        ": Byte = 1 + 2",
        ": Int = 1L",
        " = X",
    ] {
        assert_eq!(top_level(written), None, "{written}");
    }
    assert_eq!(constant("val X = 1\n", None, "X"), None);
}

#[test]
fn a_const_val_reads_others_by_simple_and_qualified_names() {
    let source = "const val A = 2\n\
        object O { const val B = A + 1 }\n\
        class C { companion object { const val D = O.B * 2 }\n\
            object N { const val E = D + C.D + C.Companion.D } }\n\
        const val F = C.N.E + O.B\n";
    assert_eq!(constant(source, Some("O"), "B"), Some(Constant::Int(3)));
    assert_eq!(constant(source, Some("C.N"), "E"), Some(Constant::Int(18)));
    assert_eq!(constant(source, None, "F"), Some(Constant::Int(21)));
}

/// Two constants that read each other have no value, whichever is asked
/// for first.
#[test]
fn constants_that_read_each_other_have_no_value() {
    let source = "const val A = B + 1\nconst val B = A + 1\n";
    assert_eq!(constant(source, None, "A"), None);
    assert_eq!(constant(source, None, "B"), None);
}

#[test]
fn annotation_gold_fixture_verdict_hash_matches_source() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/diagnostics/kotlin/15-annotations/IntrinsicConstantsAreClean.kt");
    let bytes = std::fs::read(&path).unwrap();
    let expected_hash = vlie_fixtures::fixture_source_hash(&bytes);
    let text = std::str::from_utf8(&bytes).unwrap();
    let verdict_line = text
        .lines()
        .find_map(|line| vlie_fixtures::fixture_header_line(line).filter(|(k, _)| *k == "verdict"))
        .map(|(_, v)| v)
        .unwrap();
    let verdict = vlie_fixtures::Verdict::parse(verdict_line).unwrap();
    assert_eq!(verdict.compiler, "kotlinc");
    let pins = vlie_fixtures::ReferencePins::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    )
    .unwrap();
    assert_eq!(
        verdict.version,
        pins.version_for(vlie_fixtures::FixtureCompiler::Kotlinc(None))
    );
    assert!(verdict.accepts);
    assert_eq!(verdict.source_hash, expected_hash);
}

#[test]
fn kotlin_float_equality_follows_ieee754_for_nan_and_signed_zero() {
    use Constant as C;
    for (written, expected) in [
        (" = Float.NaN == Float.NaN", C::Boolean(false)),
        (" = Float.NaN != Float.NaN", C::Boolean(true)),
        (" = Double.NaN == Double.NaN", C::Boolean(false)),
        (" = Double.NaN != Double.NaN", C::Boolean(true)),
        (" = -0.0f == 0.0f", C::Boolean(true)),
        (" = -0.0f != 0.0f", C::Boolean(false)),
        (" = -0.0 == 0.0", C::Boolean(true)),
        (" = -0.0 != 0.0", C::Boolean(false)),
    ] {
        assert_eq!(top_level(written), Some(expected), "{written}");
    }
}

#[test]
fn kotlin_int_min_value_literal_folds_to_int() {
    use Constant as C;
    assert_eq!(top_level(" = -2147483648"), Some(C::Int(i32::MIN)));
    assert_eq!(top_level(": Int = -2147483648"), Some(C::Int(i32::MIN)));
    assert_eq!(
        top_level(": Long = -2147483648"),
        Some(C::Long(i64::from(i32::MIN)))
    );
    assert_eq!(
        top_level(": Long = -2147483648L"),
        Some(C::Long(i64::from(i32::MIN)))
    );
    assert_eq!(top_level(" = -2147483648 + 1"), Some(C::Int(i32::MIN + 1)));
}

#[test]
fn kotlin_deeply_nested_addition_does_not_overflow_stack() {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (sf, _) = db.add_kotlin("const val X = 1\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
    let mut bwsm = (*vlie_hir::function_body(db, func)).clone();
    let one = bwsm.body.body_expr.unwrap();
    let mut root = one;
    for _ in 1..10_000 {
        let rhs = bwsm.body.exprs.alloc(bwsm.body.exprs[one].clone());
        root = bwsm.body.exprs.alloc(Expr::BinaryOp {
            lhs: root,
            rhs,
            op: BinaryOp::Add,
        });
    }
    let fim = file_import_map(db, sf);
    assert_eq!(
        value_in(db, func, &bwsm, &fim, root),
        Some(Constant::Int(10_000))
    );
    assert!(is_of_integer_literals(&bwsm, root, true));
}

#[test]
fn kotlin_unsigned_compare_to_and_script_const_and_qualified_limit() {
    use Constant as C;

    // Unsigned.compareTo across all unsigned widths.
    for (written, expected) in [
        (" = 1u.compareTo(2u)", C::Int(-1)),
        (" = 2u.compareTo(2u)", C::Int(0)),
        (" = 3u.compareTo(2u)", C::Int(1)),
        (" = 1u.toUByte().compareTo(2u.toUShort())", C::Int(-1)),
        (" = ULong.MAX_VALUE.compareTo(1u)", C::Int(1)),
        (" = kotlin.Int.MAX_VALUE", C::Int(i32::MAX)),
        (" = kotlin.Long.MIN_VALUE", C::Long(i64::MIN)),
        (
            " = kotlin.UInt.MAX_VALUE",
            C::Unsigned(UnsignedConstant::Int(u32::MAX)),
        ),
    ] {
        assert_eq!(top_level(written), Some(expected), "{written}");
    }
    assert_eq!(top_level(" = 1u.compareTo(1)"), None);

    // Shadowing `object Int { val MAX_VALUE = 99 }` must not fall back to `kotlin.Int.MAX_VALUE`.
    let shadowed = "object Int { val MAX_VALUE = 99 }\nconst val X = Int.MAX_VALUE\n";
    assert_eq!(constant(shadowed, None, "X"), None);

    // Enclosing-class scope for `Inner::f.name` and `GenericInner<Int>::g.name` inside `Outer`.
    let v25 = versions_for(KotlinVersion::V2_5, &[]);
    let nested_ref = "\
class Outer {
    class Inner {
        fun f() {}
    }
    class GenericInner<T> {
        fun g() {}
    }
    companion object {
        const val NAME = Inner::f.name
        const val GENERIC_NAME = GenericInner<Int>::g.name
    }
}
";
    assert_eq!(
        constant_with(nested_ref, None, Some("Outer.Companion"), "NAME", v25),
        Some(C::String("f".into()))
    );
    assert_eq!(
        constant_with(
            nested_ref,
            None,
            Some("Outer.Companion"),
            "GENERIC_NAME",
            v25,
        ),
        Some(C::String("g".into()))
    );

    // Kotlin script `const val` folding via `ResolvedName::ScriptProperty`.
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (script, script_id) = db.add_file_at(
        "/w/script.kts",
        "const val A = 40\nconst val B = A + 2\n",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let db_ref = db.db();
    let tree = item_tree(db_ref, script);
    let b_idx = tree
        .items
        .iter()
        .position(|item| matches!(item, Item::Property(p) if p.name.as_str() == "B"))
        .unwrap() as u32;
    let b_func = FunctionLoc::of_member(db_ref, script_id, vlie_def::ItemLoc::top_level(b_idx), 0);
    let b_init = vlie_hir::function_body(db_ref, b_func)
        .body
        .body_expr
        .unwrap();
    assert_eq!(value(db_ref, b_func, b_init), Some(C::Int(42)));

    // Nullable parameter default narrows integer literal (`fun f(x: Byte? = 1)`).
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (_, sf_id) = db.add_kotlin("fun f(x: Byte? = 1) {}\n");
    db.seal_workspace();
    let db_ref = db.db();
    let func = FunctionLoc::of_member(db_ref, sf_id, vlie_def::ItemLoc::top_level(0), 0);
    let bwsm = vlie_hir::function_body(db_ref, func);
    let default_expr = bwsm.body.param_defaults[0].1;
    let mut detached = (*bwsm).clone();
    detached.body.body_expr = Some(default_expr);
    let expected = TypeRef::Named {
        qualifier: Box::default(),
        name: vlie_def::Name::new("Byte"),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: Nullability::Nullable,
    };
    assert_eq!(
        default_value(db_ref, func, &detached, &expected),
        Some(C::Byte(1))
    );
    assert_eq!(constant("const val N: Byte? = 1\n", None, "N"), None);
}

#[test]
fn kotlin_string_concat_folds_many_parts_linearly() {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (sf, _) = db.add_kotlin("const val X = \"a\"\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
    let mut bwsm = (*vlie_hir::function_body(db, func)).clone();
    let lit = bwsm.body.body_expr.unwrap();
    let part_expr = match &bwsm.body.exprs[lit] {
        Expr::StringConcat(parts) => bwsm.body.exprs[parts[0]].clone(),
        other => other.clone(),
    };
    let parts: Box<[ExprId<'_>]> = (0..5_000)
        .map(|_| bwsm.body.exprs.alloc(part_expr.clone()))
        .collect();
    let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
    let fim = file_import_map(db, sf);
    STRING_CONCAT_PART_STEPS.with(|steps| steps.set(0));
    STRING_CONCAT_UNITS_COPIED.with(|copied| copied.set(0));
    assert_eq!(
        value_in(db, func, &bwsm, &fim, root),
        Some(Constant::String("a".repeat(5_000).into()))
    );
    assert_eq!(STRING_CONCAT_PART_STEPS.with(|steps| steps.get()), 5_000);
    assert_eq!(
        STRING_CONCAT_UNITS_COPIED.with(|copied| copied.get()),
        5_000
    );
}

/// Parts that are kept can make a value that isn't. The buffer stops
/// growing there, and the parts after it still count.
#[test]
fn kotlin_string_concat_past_the_kept_length_copies_no_more_units() {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (sf, _) = db.add_kotlin("const val X = \"a\"\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
    let mut bwsm = (*vlie_hir::function_body(db, func)).clone();
    let half = "ab".repeat(MAX_KEPT_UNITS / 4);
    let parts: Box<[ExprId<'_>]> = [half.as_str(), half.as_str(), "c", "d"]
        .map(|text| {
            let kind = LiteralKind::String(text.into());
            bwsm.body
                .exprs
                .alloc(Expr::Literal(vlie_hir::Literal { kind }))
        })
        .into();
    let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
    let fim = file_import_map(db, sf);
    STRING_CONCAT_UNITS_COPIED.with(|copied| copied.set(0));
    let value = value_in(db, func, &bwsm, &fim, root);
    assert_eq!(
        value,
        Some(Constant::String(format!("{half}{half}cd").into()))
    );
    assert_eq!(
        STRING_CONCAT_UNITS_COPIED.with(|copied| copied.get()),
        MAX_KEPT_UNITS
    );
}

#[test]
fn kotlin_overflowing_2_to_63_literals_do_not_fold_to_long_min_value() {
    use Constant as C;
    assert_eq!(
        top_level(" = -9223372036854775807L - 1L"),
        Some(C::Long(i64::MIN))
    );
    assert_eq!(
        top_level(" = 9223372036854775807L"),
        Some(C::Long(i64::MAX))
    );
    assert_eq!(
        top_level(" = 18446744073709551615uL"),
        Some(C::Unsigned(UnsignedConstant::Long(u64::MAX)))
    );
    for literal in [
        "9223372036854775808",
        "-9223372036854775808",
        "-9223372036854775808L",
        "99999999999999999999",
        "99999999999999999999u",
        "99999999999999999999uL",
    ] {
        assert_eq!(
            top_level(&format!(" = {literal}")),
            None,
            "overflowing literal {literal} must not fold"
        );
    }
}
