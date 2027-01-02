// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Java expressions are constant expressions (JLS 15.29), with the
//! types and values javac gives them.

use vlie_core::{JavaVersion, TargetVersions};
use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{
    assert_java, assert_no_java, character, field, java_db, local, method, set_versions, string,
};

/// A class with a constant variable of each kind, and variables of each kind
/// that are none.
const MEMBERS: &str = r#"
    static final int TWO = 2;
    static final String S = "s";
    static final byte B = 7;
    static final short SH = 3;
    static final char CH = 'x';
    static final long L = 9;
    static final boolean T = true;
    final int INSTANCE = 4;
    static int mutable = 1;
    static final Integer BOXED = 5;
    static final Object OBJECT = "o";
    static final int CALL = Integer.parseInt("1");
    static final int BLANK;
    static final int[] ARRAY = {1};
    static { BLANK = 3; }
    enum E { ONE; static final int OF_ENUM = 8; }
    record R(int x) { static final int OF_RECORD = 10; }
    @interface An { int OF_ANNOTATION = 12; }
    interface K { int OF_INTERFACE = 6; }
    static class Base { static final int INHERITED = 20; static final int HIDDEN = 21; }
    static class Derived extends Base implements K { static int HIDDEN = 22; }
"#;

/// Every literal but `null` is a constant expression (JLS 15.29).
#[test]
fn a_literal_has_its_own_value() {
    assert_java(
        MEMBERS,
        &[
            ("0b101", C::Int(5)),
            ("017", C::Int(15)),
            ("0xffffffff", C::Int(-1)),
            ("0xffffffffffffffffL", C::Long(-1)),
            ("1.5f", C::Float(1.5)),
            ("1.5", C::Double(1.5)),
            ("'a'", character('a')),
            ("true", C::Boolean(true)),
            (r#""\u0041\t\101""#, string("A\tA")),
            (
                r#""""
               a
                 b
               """"#,
                string("a\n  b\n"),
            ),
        ],
    );
    assert_no_java(MEMBERS, &["null", "String.class", "this", "new int[0]"]);
}

/// A `String` constant keeps a surrogate that has no pair, and two halves
/// that meet are one character (JLS 3.1).
#[test]
fn a_lone_surrogate_stays_in_a_string() {
    let [lone, pair, character] = java_values_of([
        r#""a\uD83D""#,
        r#""\uD83D" + "\uDE00""#,
        r#""" + '\uD83D' + '\uDE00'"#,
    ]);
    let units = |value: &C| {
        let C::String(text) = value else {
            panic!("{value:?} is no string");
        };
        text.text().unwrap().to_units()
    };
    assert_eq!(units(&lone), [0x61, 0xD83D]);
    assert_eq!(pair, string("\u{1F600}"));
    assert_eq!(character, pair);
}

fn java_values_of<const N: usize>(expressions: [&str; N]) -> [C; N] {
    let values = crate::constant_probe::java_values(MEMBERS, &expressions);
    let values: Vec<_> = values.into_iter().map(Option::unwrap).collect();
    values.try_into().unwrap()
}

/// `int` and `long` arithmetic wraps around (JLS 15.17, 15.18).
#[test]
fn integer_arithmetic_wraps_around() {
    assert_java(
        MEMBERS,
        &[
            ("2147483647 + 1", C::Int(i32::MIN)),
            ("-2147483648 - 1", C::Int(i32::MAX)),
            ("65536 * 65536", C::Int(0)),
            ("- -2147483648", C::Int(i32::MIN)),
            ("Integer.MIN_VALUE / -1", C::Int(i32::MIN)),
            ("9223372036854775807L + 1", C::Long(i64::MIN)),
            ("-9223372036854775808L", C::Long(i64::MIN)),
            ("2147483647 + 1L", C::Long(2_147_483_648)),
        ],
    );
}

/// An operand has the type of its variable, and the result the promoted one
/// (JLS 5.6).
#[test]
fn an_operator_gives_the_promoted_type() {
    assert_java(
        MEMBERS,
        &[
            ("1 + 2 * 3", C::Int(7)),
            ("(1 + 2) * 3", C::Int(9)),
            ("B + B", C::Int(14)),
            ("-B", C::Int(-7)),
            ("+CH", C::Int(120)),
            ("CH + 1", C::Int(121)),
            ("L + B", C::Long(16)),
            ("~L", C::Long(-10)),
            ("~5", C::Int(-6)),
            ("1.0f + 1", C::Float(2.0)),
            ("16777217 + 0.0f", C::Float(16_777_216.0)),
            ("1.5f + 1.5", C::Double(3.0)),
            ("5 % -3", C::Int(2)),
            ("-5 / 2", C::Int(-2)),
            ("5.5 % 2", C::Double(1.5)),
        ],
    );
}

/// The left operand alone gives a shift its type and the bits its distance
/// counts (JLS 15.19).
#[test]
fn a_shift_has_the_type_of_its_left_operand() {
    assert_java(
        MEMBERS,
        &[
            ("1 << 33", C::Int(2)),
            ("1 << 33L", C::Int(2)),
            ("1L << 65", C::Long(2)),
            ("-8 >> 1", C::Int(-4)),
            ("-1 >>> 28", C::Int(15)),
            ("-1L >>> 60", C::Long(15)),
            ("'a' << 1", C::Int(194)),
        ],
    );
    assert_no_java(MEMBERS, &["1.0 << 1", "1 << 1.0", "true << 1"]);
}

#[test]
fn bitwise_operators_take_integers_or_booleans() {
    assert_java(
        MEMBERS,
        &[
            ("6 & 3", C::Int(2)),
            ("6 | 1", C::Int(7)),
            ("6 ^ 3", C::Int(5)),
            ("6L & 3", C::Long(2)),
            ("true & false", C::Boolean(false)),
            ("true | false", C::Boolean(true)),
            ("true ^ true", C::Boolean(false)),
        ],
    );
    assert_no_java(MEMBERS, &["1 & true", "1.0 & 1", "!1", "-true", "~1.0"]);
}

/// An integer division by zero is no constant expression, as it completes
/// abruptly (JLS 15.29); a floating-point one has a value (JLS 15.17.2).
#[test]
fn only_integers_cannot_be_divided_by_zero() {
    assert_java(
        MEMBERS,
        &[
            ("1.0 / 0", C::Double(f64::INFINITY)),
            ("-1 / 0.0f", C::Float(f32::NEG_INFINITY)),
            ("0.0 / 0 == 0.0 / 0", C::Boolean(false)),
            ("0 / 1", C::Int(0)),
        ],
    );
    assert_no_java(
        MEMBERS,
        &["1 / 0", "1 % 0", "1L / 0", "1 + 1 / 0", "'a' / 0"],
    );
}

#[test]
fn comparisons_promote_their_operands() {
    assert_java(
        MEMBERS,
        &[
            ("'a' < 98", C::Boolean(true)),
            ("1.5f <= 1.5", C::Boolean(true)),
            ("2 > 2L", C::Boolean(false)),
            ("2 >= 2L", C::Boolean(true)),
            ("1 == 1.0", C::Boolean(true)),
            ("'a' == 97", C::Boolean(true)),
            ("0.0 == -0.0", C::Boolean(true)),
            ("Float.NaN != Float.NaN", C::Boolean(true)),
            ("true != false", C::Boolean(true)),
            ("!T", C::Boolean(false)),
        ],
    );
    assert_no_java(MEMBERS, &["1 == true", "\"a\" < \"b\"", "true < false"]);
}

/// Constant strings are interned, so `==` compares what they hold
/// (JLS 15.29).
#[test]
fn equal_constant_strings_are_the_same_object() {
    assert_java(
        MEMBERS,
        &[
            (r#""a" == "a""#, C::Boolean(true)),
            (r#""a" == S"#, C::Boolean(false)),
            (r#""a" != "b""#, C::Boolean(true)),
            (r#"(S + "x") == "sx""#, C::Boolean(true)),
        ],
    );
    assert_no_java(MEMBERS, &["null == null", r#""a" == null"#]);
}

/// `&&` and `||` need two constant operands, also where the first one decides
/// (JLS 15.29).
#[test]
fn a_short_circuit_does_not_hide_an_operand_that_is_not_constant() {
    assert_java(
        MEMBERS,
        &[
            ("true || false", C::Boolean(true)),
            ("false && T", C::Boolean(false)),
            ("T && T", C::Boolean(true)),
        ],
    );
    assert_no_java(
        MEMBERS,
        &[
            "true || mutable == 1",
            "false && mutable == 1",
            "mutable == 1 || true",
            "true || 1 / 0 == 1",
        ],
    );
}

/// String conversion writes each operand as its own type prints
/// (JLS 5.1.11, 15.18.1).
#[test]
fn concatenation_converts_each_operand() {
    assert_java(
        MEMBERS,
        &[
            (r#"1 + 2 + "a" + 1 + 2"#, string("3a12")),
            (
                r#""a" + 'b' + 1L + 1.5f + 2.5 + true"#,
                string("ab11.52.5true"),
            ),
            (r#""" + (byte) 200"#, string("-56")),
            (r#"'a' + 'b' + "c""#, string("195c")),
            ("S + S", string("ss")),
            (r#""" + 1.0e10"#, string("1.0E10")),
            (r#""" + -0.0f"#, string("-0.0")),
        ],
    );
    assert_no_java(
        MEMBERS,
        &[
            r#""a" + null"#,
            r#""" + OBJECT"#,
            r#""" + ARRAY"#,
            r#""a" - "b""#,
        ],
    );
}

/// A cast to a primitive type or `String` is constant, and one to any other
/// type isn't, also where the operand is a constant of it (JLS 15.29).
#[test]
fn a_cast_is_constant_only_to_a_primitive_type_or_string() {
    assert_java(
        MEMBERS,
        &[
            ("(byte) 200", C::Byte(-56)),
            ("(short) 70000", C::Short(4464)),
            ("(char) -1", C::Char(u16::MAX)),
            ("(char) 97", character('a')),
            ("(int) 3.99", C::Int(3)),
            ("(int) -3.99", C::Int(-3)),
            ("(int) 1e20", C::Int(i32::MAX)),
            ("(long) 1e20", C::Long(i64::MAX)),
            ("(int) Float.NaN", C::Int(0)),
            ("(byte) 300.7", C::Byte(44)),
            ("(int) 0x1_0000_0001L", C::Int(1)),
            ("(long) 'a'", C::Long(97)),
            ("(float) 1.1", C::Float(1.1)),
            ("(double) 1.5f", C::Double(1.5)),
            ("(boolean) true", C::Boolean(true)),
            (r#"(String) "a""#, string("a")),
            (r#"(java.lang.String) S + "b""#, string("sb")),
        ],
    );
    assert_no_java(
        MEMBERS,
        &[
            r#"(Object) "a""#,
            r#"(CharSequence) "a""#,
            "(Integer) 5",
            "(int) (Integer) 5",
            "(int) true",
            "(boolean) 1",
            "(String) 1",
            "(int) S",
            "(Unknown) 1",
        ],
    );
}

/// A member type named `String` goes before `java.lang.String` in the class
/// that declares or inherits it (JLS 6.4.1), and types no constant.
#[test]
fn another_class_named_string_types_no_constant() {
    let source = r#"
        package p;
        class C {
            static class String {}
            static final String OWN = "a";
            static final java.lang.String QUALIFIED = "a";
            void m() {
                Object own = (String) "a";
                Object qualified = (java.lang.String) "a";
                final String variable = "a";
                Object read = variable;
            }
        }"#;
    let inherits = r#"package p; class D extends C { static final String INHERITED = "a"; }"#;
    let beside = r#"package p; class E { static final String BESIDE = "a"; }"#;
    let db = java_db(&[source, inherits, beside]);
    let func = method(db.db(), "p/C", "m");
    assert_eq!(local(db.db(), func, "own"), None);
    assert_eq!(local(db.db(), func, "qualified"), Some(string("a")));
    assert_eq!(local(db.db(), func, "read"), None);
    assert_eq!(field(db.db(), "p/C", "OWN"), None);
    assert_eq!(field(db.db(), "p/C", "QUALIFIED"), Some(string("a")));
    assert_eq!(field(db.db(), "p/D", "INHERITED"), None);
    assert_eq!(field(db.db(), "p/E", "BESIDE"), Some(string("a")));
}

/// The type of a conditional over two constants (JLS 15.25): the smaller of
/// the two types where the `int` constant fits it, else the promoted one.
#[test]
fn a_conditional_has_the_type_of_both_its_operands() {
    assert_java(
        MEMBERS,
        &[
            ("true ? 1 : 2", C::Int(1)),
            ("false ? 1 : 2", C::Int(2)),
            ("true ? 1 : 2L", C::Long(1)),
            ("true ? 1 : 2.0", C::Double(1.0)),
            ("true ? 1 : 2f", C::Float(1.0)),
            ("true ? 1 : 'a'", C::Char(1)),
            ("true ? 'a' : 1", character('a')),
            ("true ? 'a' : 70000", C::Int(97)),
            ("true ? 'a' : -1", C::Int(97)),
            ("true ? B : 100", C::Byte(7)),
            ("false ? 100 : B", C::Byte(7)),
            ("true ? B : 1000", C::Int(7)),
            ("true ? B : B", C::Byte(7)),
            ("false ? B : SH", C::Short(3)),
            ("true ? SH : B", C::Short(3)),
            ("true ? B : CH", C::Int(7)),
            ("true ? 1L : B", C::Long(1)),
            (r#"T ? "a" : S"#, string("a")),
            ("TWO > 1 ? T : false", C::Boolean(true)),
            ("(TWO > 1 ? 10 : 20) + 1", C::Int(11)),
        ],
    );
}

/// Each of the three operands has to be constant (JLS 15.29), and the two
/// results to be both primitive or both strings.
#[test]
fn a_conditional_needs_three_constants() {
    assert_no_java(
        MEMBERS,
        &[
            r#"true ? 1 : "a""#,
            r#"true ? "a" : null"#,
            "true ? true : 1",
            "true ? 1 : mutable",
            "false ? mutable : 1",
            "mutable == 1 ? 1 : 1",
            "true ? 1 : BOXED",
            "1 ? 2 : 3",
        ],
    );
}

/// Parentheses around a constant keep it constant (JLS 15.8.5).
#[test]
fn parentheses_change_nothing() {
    assert_java(MEMBERS, &[("((TWO))", C::Int(2)), ("-(1)", C::Int(-1))]);
}

/// A simple name is constant when it names a constant variable: a `final`
/// one of primitive or `String` type with a constant initializer
/// (JLS 4.12.4). It need not be `static`.
#[test]
fn a_simple_name_reads_a_constant_variable() {
    assert_java(
        MEMBERS,
        &[
            ("TWO", C::Int(2)),
            ("B", C::Byte(7)),
            ("SH", C::Short(3)),
            ("CH", character('x')),
            ("L", C::Long(9)),
            ("S", string("s")),
            ("INSTANCE", C::Int(4)),
        ],
    );
    assert_no_java(
        MEMBERS,
        &[
            "mutable",
            "BOXED",
            "BOXED + 1",
            "OBJECT",
            "CALL",
            "BLANK",
            "ARRAY",
            "missing",
        ],
    );
}

/// A name of the form `TypeName.Identifier` is constant (JLS 15.29), with the
/// type's fields being its own and those it inherits.
#[test]
fn a_type_qualifies_the_constants_it_has() {
    assert_java(
        MEMBERS,
        &[
            ("C.TWO", C::Int(2)),
            ("E.OF_ENUM", C::Int(8)),
            ("R.OF_RECORD", C::Int(10)),
            ("An.OF_ANNOTATION", C::Int(12)),
            ("K.OF_INTERFACE", C::Int(6)),
            ("C.K.OF_INTERFACE", C::Int(6)),
            ("Derived.OF_INTERFACE", C::Int(6)),
            ("Derived.INHERITED", C::Int(20)),
            ("Base.HIDDEN", C::Int(21)),
            ("Integer.MAX_VALUE", C::Int(i32::MAX)),
            ("java.lang.Integer.MAX_VALUE", C::Int(i32::MAX)),
        ],
    );
    assert_no_java(
        MEMBERS,
        &[
            "C.mutable",
            "C.INSTANCE",
            "C.BOXED",
            "C.missing",
            "Missing.TWO",
            "Derived.HIDDEN",
            "E.ONE",
        ],
    );
}

/// A field read through a value is none of the forms of JLS 15.29, also where
/// the field is a constant one.
#[test]
fn a_field_of_a_value_is_not_constant() {
    assert_no_java(
        MEMBERS,
        &[
            "this.TWO",
            "this.INSTANCE",
            "new C().TWO",
            "new C().INSTANCE",
            "E.ONE.OF_ENUM",
            "ARRAY.length",
            "ARRAY[0]",
        ],
    );
}

#[test]
fn other_expressions_are_not_constant() {
    assert_no_java(
        MEMBERS,
        &[
            r#""abc".length()"#,
            "Integer.parseInt(\"1\")",
            "OBJECT instanceof String",
            "switch (1) { default -> 1; }",
            "mutable = 1",
            "mutable++",
            "--mutable",
            "mutable += 1",
            "new C()",
            "new int[] {1}[0]",
        ],
    );
}

/// The values of locals, whose declarations `locals` are the body of one
/// method, by the name of each.
fn assert_locals(locals: &str, cases: &[(&str, Option<C>)]) {
    let db = java_db(&[&format!(
        "class C {{ {MEMBERS} void m(int parameter) {{ {locals} }} }}"
    )]);
    let func = method(db.db(), "C", "m");
    for (name, expected) in cases {
        assert_eq!(local(db.db(), func, name), *expected, "{name}");
    }
}

/// A local variable is a constant one when it is `final`, has an initializer
/// and the type its constant takes (JLS 4.12.4).
#[test]
fn a_local_is_constant_when_it_is_final_and_initialized() {
    assert_locals(
        r#"
        final int a = 1;
        final long widened = a;
        final byte narrowed = 5;
        final byte tooWide = 200;
        final String text = "t";
        final Integer boxed = 1;
        final Object object = "o";
        final int blank; blank = 1;
        int effectivelyFinal = 1;
        final int inferredFromCall = Integer.parseInt("1");
        Object readA = a + 1;
        Object readWidened = widened;
        Object readNarrowed = narrowed;
        Object readTooWide = tooWide;
        Object readText = text + a;
        Object readBoxed = boxed;
        Object readObject = object;
        Object readBlank = blank;
        Object readEffectivelyFinal = effectivelyFinal;
        Object readCall = inferredFromCall;
        Object readParameter = parameter;
        "#,
        &[
            ("readA", Some(C::Int(2))),
            ("readWidened", Some(C::Long(1))),
            ("readNarrowed", Some(C::Byte(5))),
            ("readTooWide", None),
            ("readText", Some(string("t1"))),
            ("readBoxed", None),
            ("readObject", None),
            ("readBlank", None),
            ("readEffectivelyFinal", None),
            ("readCall", None),
            ("readParameter", None),
        ],
    );
}

/// `Der.HIDDEN` and a local `TWO` read what is declared nearest, and a
/// variable named as a class takes its name (JLS 6.4.2).
#[test]
fn a_nearer_variable_hides_a_constant() {
    assert_locals(
        r#"
        Object before = TWO;
        final int TWO = 30;
        Object shadowed = TWO;
        Object qualified = C.TWO;
        { int S = 1; Object notConstant = S; Object viaClass = C.S; }
        Object again = S;
        "#,
        &[
            ("before", Some(C::Int(2))),
            ("shadowed", Some(C::Int(30))),
            ("qualified", Some(C::Int(2))),
            ("notConstant", None),
            ("viaClass", Some(string("s"))),
            ("again", Some(string("s"))),
        ],
    );
}

/// A variable of the class's name takes the qualifier whatever declares it:
/// a field, an enum constant, a local or a captured one (JLS 6.5.2).
#[test]
fn a_variable_of_a_class_name_takes_the_qualifier() {
    let source = r#"
        class K { static final int A = 1; }
        class Field { K K; void m() { Object v = K.A; } }
        enum Constant { K; void m() { Object v = K.A; } }
        class Method { void K() {} void m() { Object v = K.A; } }
        class Parameter { void m(K K) { Object v = K.A; } }
        class Package { void m() { Object v = K.A; } }"#;
    let db = java_db(&[source]);
    for (class, expected) in [
        ("Field", None),
        ("Constant", None),
        ("Method", Some(C::Int(1))),
        ("Parameter", None),
        ("Package", Some(C::Int(1))),
    ] {
        assert_eq!(
            local(db.db(), method(db.db(), class, "m"), "v"),
            expected,
            "{class}"
        );
    }
}

/// `var` infers the type of its initializer from Java 10 on. Before it, `var`
/// names a class, which types no constant (JLS 3.9).
#[test]
fn var_is_an_inferred_type_from_java_10() {
    let source = "class C { void m() { final var x = 'a'; Object read = x; } }";
    for (version, expected) in [
        (JavaVersion::MIN, None),
        (JavaVersion(9), None),
        (JavaVersion(10), Some(character('a'))),
        (JavaVersion(25), Some(character('a'))),
    ] {
        let mut db = java_db(&[source]);
        set_versions(
            &mut db,
            TargetVersions {
                java: version,
                ..TargetVersions::default()
            },
        );
        let value = local(db.db(), method(db.db(), "C", "m"), "read");
        assert_eq!(value, expected, "{version:?}");
    }
}
