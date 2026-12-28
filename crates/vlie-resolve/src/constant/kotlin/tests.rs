// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::*;
use vlie_common::{KotlinFeatures, KotlinVersion, TargetVersions};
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
        (" = (-7).floorDiv(3)", C::Int(-3)),
        (" = (-7L).floorDiv(3)", C::Long(-3)),
        (" = (-7).mod(3)", C::Int(2)),
        (" = (-7).mod(3L)", C::Long(2)),
        (" = (-7.5).mod(2.0)", C::Double(0.5)),
    ] {
        assert_eq!(top_level(written), Some(value), "{written}");
    }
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
        (r#" = "  abc \t\n ".trim()"#, C::String("abc".into())),
        (r#" = "  abc  ".trimStart()"#, C::String("abc  ".into())),
        (r#" = "  abc  ".trimEnd()"#, C::String("  abc".into())),
        (
            " = \"\"\"\n            ABC\n            123\n        \"\"\".trimIndent()",
            C::String("ABC\n123".into()),
        ),
        (
            " = \"\"\"ABC\n                |123\n                |456\"\"\".trimMargin()",
            C::String("ABC\n123\n456".into()),
        ),
        (
            " = \"\"\"\n    #XYZ\n    #foo\n\"\"\".trimMargin(\"#\")",
            C::String("XYZ\nfoo".into()),
        ),
        (" = Char(65)", C::Char(u16::from(b'A'))),
        (" = 2.inc()", C::Int(3)),
        (" = 2.dec()", C::Int(1)),
        (" = Int.MAX_VALUE.inc()", C::Int(i32::MIN)),
        (" = Long.MIN_VALUE.dec()", C::Long(i64::MAX)),
        (" = 2.toByte().inc()", C::Byte(3)),
        (" = 2.toShort().dec()", C::Short(1)),
        (" = 'a'.inc()", C::Char(u16::from(b'b'))),
        (" = 1.5.inc()", C::Double(2.5)),
        (" = 1.5f.dec()", C::Float(0.5)),
        (r#" = "abc".equals("abc")"#, C::Boolean(true)),
        (r#" = "abc".equals(1)"#, C::Boolean(false)),
        (" = Float.NaN.equals(Float.NaN)", C::Boolean(true)),
        (" = 0.toByte().inv()", C::Byte(-1)),
        (" = 0.toShort().inv()", C::Short(-1)),
        (" = 12.toByte().and(10.toByte())", C::Byte(8)),
        (" = 1.toByte().or(2.toByte())", C::Byte(3)),
        (" = 3.toShort().xor(2.toShort())", C::Short(1)),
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

    // Blank trimMargin prefix and out-of-range Char(Int) are non-constant even at 2.5.
    for invalid in [
        r#" = "a".trimMargin(" ")"#,
        r#" = "a".trimMargin("")"#,
        " = Char(-1)",
        " = Char(65536)",
        r#" = "ab"[2]"#,
        r#" = "ab"[-1]"#,
        " = 1.floorDiv(0)",
        " = 1.mod(0)",
    ] {
        assert_eq!(top_level_at(invalid, v25), None, "invalid: {invalid}");
    }

    // floorDiv and mod require Kotlin 1.5+.
    let v14 = versions_for(KotlinVersion::V1_4, &[]);
    let v15 = versions_for(KotlinVersion::V1_5, &[]);
    assert_eq!(top_level_at(" = (-7).floorDiv(3)", v14), None);
    assert_eq!(top_level_at(" = (-7).mod(3)", v14), None);
    assert_eq!(top_level_at(" = (-7).floorDiv(3)", v15), Some(C::Int(-3)));
    assert_eq!(top_level_at(" = (-7).mod(3)", v15), Some(C::Int(2)));
}

#[test]
fn enum_name_and_callable_reference_name_fold_at_kotlin_2_5() {
    let v25 = versions_for(KotlinVersion::V2_5, &[]);
    let v24 = versions_for(KotlinVersion::V2_4, &[]);

    let source = "\
enum class Color { RED, DARK_BLUE }
class Box(val value: Int) {
    fun open() {}
}
val topProp = 1
fun Int.ext() {}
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
        assert_eq!(
            constant_with(source, None, None, name, v25),
            Some(Constant::String(expected.into())),
            "2.5: {name}"
        );
        assert_eq!(
            constant_with(source, None, None, name, v24),
            None,
            "2.4 gated: {name}"
        );
    }
    assert_eq!(constant_with(source, None, None, "K6", v25), None);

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
