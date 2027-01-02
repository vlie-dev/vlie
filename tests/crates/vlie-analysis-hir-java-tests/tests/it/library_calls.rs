// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, body_check, enable, fixture};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as K};

const CHECK: &str = "simplifiable-library-calls";
const INTEGER: &str = "package java.lang; public class Integer { public Integer(String text) {} public static Integer valueOf(String text) { return null; } public static Integer valueOf(int value) { return null; } public static Integer valueOf(String text, int radix) { return null; } public int intValue() { return 0; } public String toString() { return null; } public int compareTo(Integer other) { return 0; } }";
const DATE: &str = "package java.util; public class Date { public boolean before(Date d) { return false; } public boolean after(Date d) { return false; } public boolean equals(Object d) { return false; } }";

fn replacement(d: &Diagnostic) -> &str {
    &d.context
        .as_ref()
        .expect("rewrite context")
        .replacement
        .as_ref()
        .expect("rewrite")
        .text
}

#[test]
fn a_jdk_string_factory_and_unbox_call_rewrite_to_parse_with_arguments_preserved() {
    let source = "class C { int a(String s) { return Integer.valueOf(s).intValue(); } int b(String s) { return new Integer(s).intValue(); } int c(String s, int r) { return Integer.valueOf(s, r).intValue(); } int d(int n) { return Integer.valueOf(n).intValue(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, INTEGER]);
    assert!(body_check(&db, file, CHECK).is_empty());
    enable(&mut db, &[K::TemporaryObjectOnStringParse]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        found.iter().map(replacement).collect::<Vec<_>>(),
        [
            "Integer.parseInt(s)",
            "Integer.parseInt(s)",
            "Integer.parseInt(s, r)"
        ]
    );
    assert!(
        found
            .iter()
            .all(|d| d.kind == K::TemporaryObjectOnStringParse)
    );
}

#[test]
fn factory_rewrite_requires_primitive_input_and_a_non_null_comparison_argument() {
    let source = "class C { String a(int n) { return Integer.valueOf(n).toString(); } int b(int n, int m) { return Integer.valueOf(n).compareTo(m); } int c(int n) { return Integer.valueOf(n).compareTo(null); } String d(String s) { return Integer.valueOf(s).toString(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, INTEGER]);
    enable(&mut db, &[K::TemporaryObjectOnToString]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found.iter().map(replacement).collect::<Vec<_>>(),
        ["Integer.toString(n)", "Integer.compare(n, m)"]
    );
}

#[test]
fn matching_names_in_a_user_class_do_not_select_jdk_table_entries() {
    let source = "class Integer { static Integer valueOf(String s) { return null; } int intValue() { return 0; } } class C { int f(String s) { return Integer.valueOf(s).intValue(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    enable(&mut db, &[K::TemporaryObjectOnStringParse]);
    assert!(body_check(&db, file, CHECK).is_empty());
}

#[test]
fn manual_long_hash_requires_an_unsigned_shift_by_thirty_two_on_the_same_long() {
    let source = "class C { int a(long x) { return (int)(x ^ (x >>> 32)); } int b(long x) { return (int)((x >>> 32) ^ x); } int c(long x, long y) { return (int)(x ^ (y >>> 32)); } int d(long x) { return (int)(x ^ (x >> 32)); } int e(long x) { return (int)(x ^ (x >>> 31)); } int f(int x) { return (int)(x ^ (x >>> 32)); } }";
    let (mut db, file) = fixture(source, &[]);
    enable(&mut db, &[K::ManualPrimitiveHashCode]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found.iter().map(replacement).collect::<Vec<_>>(),
        ["Long.hashCode(x)", "Long.hashCode(x)"]
    );
}

#[test]
fn a_comment_in_a_recognized_rewrite_keeps_diagnostic_but_blocks_the_replacement() {
    let source = "class C { int f(long x) { return (int)(x /* hi */ ^ (x >>> 32)); } }";
    let (mut db, file) = fixture(source, &[]);
    enable(&mut db, &[K::ManualPrimitiveHashCode]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0]
            .context
            .as_ref()
            .and_then(|c| c.replacement.as_ref())
            .is_none()
    );
}

#[test]
fn hash_of_hashcode_matches_only_one_hash_argument_and_removes_the_outer_call() {
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    let objects = "package java.util; public class Objects { public static int hash(Object... args) { return 0; } public static int hashCode(Object arg) { return 0; } }";
    let source = "import java.util.Objects; class C { int a(Object x) { return Objects.hash(x.hashCode()); } int b(Object x) { return Objects.hash(x.hashCode(), x); } int c(Object x) { return Objects.hash(x); } int d(Object x) { return Objects.hashCode(x); } }";
    let (mut db, file) = fixture(source, &[object, objects, INTEGER]);
    enable(&mut db, &[K::HashOfHashCode]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "x.hashCode()");
}

#[test]
fn date_comparison_requires_same_variables_and_unchanged_complement_dispatch() {
    let source = "import java.util.Date; class Child extends Date { public boolean after(Date d) { return true; } } class C { boolean a(Date d, Date x) { return d.before(x) || d.equals(x); } boolean b(Date d, Date x) { return d.equals(x) || d.after(x); } boolean c(Date d, Date x, Date y) { return d.before(x) || d.equals(y); } boolean e(Child d, Date x) { return d.before(x) || d.equals(x); } }";
    let (mut db, file) = fixture(source, &[OBJECT, DATE]);
    enable(&mut db, &[K::DoubleDateComparison]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found.iter().map(replacement).collect::<Vec<_>>(),
        ["!d.after(x)", "!d.before(x)"]
    );
}

#[test]
fn hash_fold_requires_two_fields_and_the_exact_accumulator() {
    let source = "class C { int a, b; public int hashCode() { int r = 1; r = 31 * r + a; r = b + r * 31; return r; } } class D { int a; public int hashCode() { int r = 1; r = 31 * r + a; return r; } } class E { int a, b; public int hashCode() { int r = 1; r = 30 * r + a; r = 31 * r + b; return r; } }";
    let (mut db, file) = fixture(source, &[]);
    enable(&mut db, &[K::ManualHashCombination]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "return Objects.hash(a, b);");
}

#[test]
fn field_identity_accepts_this_qualification_but_excludes_other_receivers() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source = "class C extends lib.BinVolatile {\n\
        long value;\n\
        volatile long sync;\n\
        int a() { return (int)(value ^ (this.value >>> 32)); }\n\
        int b(C x, C y) { return (int)(x.value ^ (y.value >>> 32)); }\n\
        int c(long value) { return (int)(value ^ (this.value >>> 32)); }\n\
        int d() { return (int)(sync ^ (this.sync >>> 32)); }\n\
        int e() { return (int)(sync ^ (sync >>> 32)); }\n\
        int f() { return (int)(binSync ^ (this.binSync >>> 32)); }\n\
    }";
    let (mut db, file) = fixture(source, &[]);
    let bin = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/BinVolatile",
        access_flags: 0x0021,
        fields: &[ClassMemberSpec {
            name: "binSync",
            descriptor: "J",
            access_flags: 0x0041, // ACC_PUBLIC | ACC_VOLATILE
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "bin-volatile.jar",
        &[("lib/BinVolatile.class", &bin)],
    );
    enable(&mut db, &[K::ManualPrimitiveHashCode]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "Long.hashCode(value)");
}

#[test]
fn date_comparison_recognizes_mixed_field_spelling_without_conflating_objects() {
    let source = "import java.util.Date;\n\
        class C {\n\
            Date value;\n\
            Date limit;\n\
            volatile Date volatileDate;\n\
            boolean a(Date x) { return value.before(x) || this.value.equals(x); }\n\
            boolean mixedArg() { return this.value.equals(limit) || value.after(this.limit); }\n\
            boolean b(C c, Date x) { return value.before(x) || c.value.equals(x); }\n\
            boolean volMixed(Date x) { return volatileDate.before(x) || this.volatileDate.equals(x); }\n\
            boolean volSame(Date x) { return volatileDate.before(x) || volatileDate.equals(x); }\n\
            boolean volArg() { return value.before(volatileDate) || this.value.equals(this.volatileDate); }\n\
        }";
    let (mut db, file) = fixture(source, &[OBJECT, DATE]);
    enable(&mut db, &[K::DoubleDateComparison]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found.iter().map(replacement).collect::<Vec<_>>(),
        ["!value.after(x)", "!value.before(this.limit)"]
    );
}

#[test]
fn every_string_wrapper_table_entry_matches_factory_and_constructor_and_radix_where_supported() {
    for (wrapper, primitive, zero, parse, radix) in [
        ("Boolean", "boolean", "false", "parseBoolean", false),
        ("Byte", "byte", "(byte)0", "parseByte", true),
        ("Short", "short", "(short)0", "parseShort", true),
        ("Integer", "int", "0", "parseInt", true),
        ("Long", "long", "0L", "parseLong", true),
        ("Float", "float", "0F", "parseFloat", false),
        ("Double", "double", "0D", "parseDouble", false),
    ] {
        let stub = format!(
            "package java.lang; public class {wrapper} {{ public {wrapper}(String s) {{}} public static {wrapper} valueOf(String s) {{ return null; }} public static {wrapper} valueOf(String s, int radix) {{ return null; }} public {primitive} {primitive}Value() {{ return {zero}; }} }}"
        );
        let source = format!(
            "class C {{ {primitive} a(String text) {{ return {wrapper}.valueOf(text).{primitive}Value(); }} {primitive} b(String text) {{ return new {wrapper}(text).{primitive}Value(); }} {primitive} c(String text, int base) {{ return {wrapper}.valueOf(text, base).{primitive}Value(); }} }}"
        );
        let (mut db, file) = fixture(&source, &[OBJECT, STRING, &stub]);
        enable(&mut db, &[K::TemporaryObjectOnStringParse]);
        let found = body_check(&db, file, CHECK);
        assert_eq!(
            found.len(),
            if radix { 3 } else { 2 },
            "{wrapper}: {found:?}"
        );
        let expected = format!("{wrapper}.{parse}(text)");
        assert_eq!(replacement(&found[0]), expected);
        assert_eq!(replacement(&found[1]), expected);
        if radix {
            assert_eq!(
                replacement(&found[2]),
                format!("{wrapper}.{parse}(text, base)")
            );
        }
        for d in &found {
            assert_eq!(d.args[0], wrapper);
            let fix = d.context.as_ref().unwrap().replacement.as_ref().unwrap();
            assert_eq!(fix.names.len(), 1);
            assert_eq!(fix.names[0].fqn, format!("java.lang.{wrapper}"));
            assert!(!fix.names[0].import);
        }
    }
}

#[test]
fn every_primitive_wrapper_table_entry_rewrites_format_and_compare_for_both_boxing_forms() {
    for (wrapper, primitive) in [
        ("Boolean", "boolean"),
        ("Byte", "byte"),
        ("Character", "char"),
        ("Short", "short"),
        ("Integer", "int"),
        ("Long", "long"),
        ("Float", "float"),
        ("Double", "double"),
    ] {
        let stub = format!(
            "package java.lang; public class {wrapper} {{ public {wrapper}({primitive} n) {{}} public static {wrapper} valueOf({primitive} n) {{ return null; }} public String toString() {{ return null; }} public int compareTo({wrapper} n) {{ return 0; }} }}"
        );
        let source = format!(
            "class C {{ String fmt({primitive} n) {{ return {wrapper}.valueOf(n).toString(); }} String made({primitive} n) {{ return new {wrapper}(n).toString(); }} int cmp({primitive} n, {primitive} m) {{ return {wrapper}.valueOf(n).compareTo(m); }} String boxed({wrapper} n) {{ return {wrapper}.valueOf(n).toString(); }} int nullCmp({primitive} n) {{ return new {wrapper}(n).compareTo(null); }} }}"
        );
        let (mut db, file) = fixture(&source, &[OBJECT, STRING, &stub]);
        crate::checks::versions(&mut db, 8, 27, false);
        enable(&mut db, &[K::TemporaryObjectOnToString]);
        let found = body_check(&db, file, CHECK);
        assert_eq!(found.len(), 3, "{wrapper}: {found:?}");
        let expected = format!("{wrapper}.toString(n)");
        assert_eq!(replacement(&found[0]), expected);
        assert_eq!(replacement(&found[1]), expected);
        assert_eq!(replacement(&found[2]), format!("{wrapper}.compare(n, m)"));
        assert!(found.iter().all(|d| d.kind == K::TemporaryObjectOnToString));
    }
}

#[test]
fn string_parse_rewrite_does_not_match_an_unbox_method_of_another_owner_or_primitive() {
    let integer = "package java.lang; public class Integer { public static Integer valueOf(String s) { return null; } public int intValue() { return 0; } public long longValue() { return 0L; } }";
    let character = "package java.lang; public class Character { public Character(String s) {} public char charValue() { return 'a'; } }";
    let source = "class C { long mismatch(String s) { return Integer.valueOf(s).longValue(); } char absent(String s) { return new Character(s).charValue(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, integer, character]);
    enable(&mut db, &[K::TemporaryObjectOnStringParse]);
    assert!(body_check(&db, file, CHECK).is_empty());
}

#[test]
fn parse_rewrite_preserves_parenthesized_arguments_and_does_not_remove_surrounding_parentheses() {
    let source = "class C { int f(String s) { return (Integer.valueOf((s)).intValue()); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, INTEGER]);
    enable(&mut db, &[K::TemporaryObjectOnStringParse]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "Integer.parseInt((s))");
    let fix = found[0]
        .context
        .as_ref()
        .unwrap()
        .replacement
        .as_ref()
        .unwrap();
    let at = usize::from(fix.range.start());
    let end = usize::from(fix.range.end());
    assert_eq!(&source[at..end], "Integer.valueOf((s)).intValue()");
    assert_eq!(&source[at - 1..at], "(");
    assert_eq!(&source[end..end + 1], ")");
}

#[test]
fn diagnostic_enablement_is_independent_between_rules_in_one_visitor() {
    let source = "class C { int parse(String s) { return Integer.valueOf(s).intValue(); } int hash(long n) { return (int)(n ^ (n >>> 32)); } String format(int n) { return Integer.valueOf(n).toString(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, INTEGER]);
    for selected in [
        K::TemporaryObjectOnStringParse,
        K::TemporaryObjectOnToString,
        K::ManualPrimitiveHashCode,
    ] {
        enable(&mut db, &[selected]);
        let found = body_check(&db, file, CHECK);
        assert_eq!(found.len(), 1, "{selected:?}: {found:?}");
        assert_eq!(found[0].kind, selected);
    }
}

#[test]
fn hash_fold_reads_guards_wrapper_hashes_and_direct_integral_fields_in_order() {
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    let objects = "package java.util; public class Objects { public static int hashCode(Object value) { return 0; } }";
    let longs = "package java.lang; public class Long { public static int hashCode(long value) { return 0; } }";
    let source = "class C { Object a, b, c; byte d; short e; char f; long g; public int hashCode() { int r = a == null ? 0 : this.a.hashCode(); r = 31 * r + (b != null ? b.hashCode() : 0); r = 31 * r + java.util.Objects.hashCode(c); r = 31 * r + d; r = 31 * r + e; r = 31 * r + f; r = 31 * r + Long.hashCode(g); return r; } }";
    let (mut db, file) = fixture(source, &[object, objects, longs]);
    enable(&mut db, &[K::ManualHashCombination]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        replacement(&found[0]),
        "return Objects.hash(a, b, c, d, e, f, g);"
    );
    assert_eq!(found[0].args[0], "7");
    let fix = found[0]
        .context
        .as_ref()
        .unwrap()
        .replacement
        .as_ref()
        .unwrap();
    assert_eq!(fix.names[0].fqn, "java.util.Objects");
    assert!(fix.names[0].import);
}

#[test]
fn hash_fold_rejects_near_misses_before_constructing_a_rewrite() {
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    for (declaration, body) in [
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 30 * r + b; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + b; return a;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; b = 31 * r + b; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + b; r++; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + other.b; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + (int) large; return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + (first == null ? 0 : second.hashCode()); return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + (first == null ? 1 : first.hashCode()); return r;",
        ),
        (
            "public int hashCode()",
            "int r = 1; r = 31 * r + a; r = 31 * r + (first != null ? 0 : first.hashCode()); return r;",
        ),
        (
            "public int hashCode(int n)",
            "int r = 1; r = 31 * r + a; r = 31 * r + b; return r;",
        ),
        (
            "public int different()",
            "int r = 1; r = 31 * r + a; r = 31 * r + b; return r;",
        ),
    ] {
        let source = format!(
            "class C {{ int a, b; long large; Object first, second; C other; {declaration} {{ {body} }} }}"
        );
        let (mut db, file) = fixture(&source, &[object]);
        enable(&mut db, &[K::ManualHashCombination]);
        assert!(
            body_check(&db, file, CHECK).is_empty(),
            "{declaration}: {body}"
        );
    }
}

#[test]
fn annotated_hash_accumulator_is_reported_without_replacing_its_declaration() {
    let annotation = "@interface Marker {}";
    let source = "class C { int a, b; public int hashCode() { @Marker int r = 1; r = 31 * r + a; r = 31 * r + b; return r; } }";
    let (mut db, file) = fixture(source, &[annotation]);
    enable(&mut db, &[K::ManualHashCombination]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0]
            .context
            .as_ref()
            .and_then(|c| c.replacement.as_ref())
            .is_none()
    );
}

#[test]
fn a_method_declared_below_date_never_rewrites_to_its_override() {
    let source = "import java.util.Date; class Other extends Date { public boolean before(Date value) { return true; } public boolean equals(Object value) { return true; } } class Inherited extends Date {} class C { boolean first(Other d, Date x) { return d.before(x) || d.equals(x); } boolean second(Date d, Date x) { return d.before(x) && d.equals(x); } boolean third(Inherited d, Date x) { return d.after(x) || d.equals(x); } }";
    let (mut db, file) = fixture(source, &[OBJECT, DATE]);
    enable(&mut db, &[K::DoubleDateComparison]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "!d.before(x)");
}

#[test]
fn library_rewrites_are_gated_by_the_replacement_apis_and_declare_type_names() {
    let source = "class C { String a(int n) { return Integer.valueOf(n).toString(); } int b(int n, int m) { return Integer.valueOf(n).compareTo(m); } int c(long n) { return (int)(n ^ (n >>> 32L)); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, INTEGER]);
    enable(
        &mut db,
        &[K::TemporaryObjectOnToString, K::ManualPrimitiveHashCode],
    );
    for (release, expected) in [(6, 1), (7, 2), (8, 3)] {
        crate::checks::versions(&mut db, release, 27, false);
        let found = body_check(&db, file, CHECK);
        assert_eq!(found.len(), expected, "release {release}: {found:?}");
        for (index, d) in found.iter().enumerate() {
            let fix = d.context.as_ref().unwrap().replacement.as_ref().unwrap();
            assert_eq!(fix.names.len(), 1);
            let name = &fix.names[0];
            assert_eq!(
                name.fqn,
                if index < 2 {
                    "java.lang.Integer"
                } else {
                    "java.lang.Long"
                }
            );
            assert_eq!(name.at, 0);
            assert!(!name.import);
            assert_eq!(
                replacement(d),
                [
                    "Integer.toString(n)",
                    "Integer.compare(n, m)",
                    "Long.hashCode(n)"
                ][index]
            );
        }
    }
}

#[test]
fn manual_long_hash_ignores_non_variable_reads_non_int_casts_and_leading_comments() {
    let source = "class C { long[] values; int a(int i) { return (int)(values[i++] ^ (values[i++] >>> 32)); } short b(long n) { return (short)(n ^ (n >>> 32)); } int c(long n) { return /* preserve */ (int)(n ^ (n >>> 32)); } int d(long n) { return (int)(n ^ (n >>> 0x20)); } }";
    let (mut db, file) = fixture(source, &[]);
    enable(&mut db, &[K::ManualPrimitiveHashCode]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "Long.hashCode(n)");
    assert!(usize::from(found[0].range.start()) > source.find("int d(").unwrap());
}

#[test]
fn classfile_wrapper_rewrite_recomputes_when_the_factory_overload_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source = "class C { int f(String s) { return Integer.valueOf(s).intValue(); } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    enable(&mut db, &[K::TemporaryObjectOnStringParse]);
    let integer = |factory_descriptor| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "java/lang/Integer",
            access_flags: 0x0031,
            methods: &[
                ClassMemberSpec {
                    name: "valueOf",
                    descriptor: factory_descriptor,
                    access_flags: 0x0009,
                    ..Default::default()
                },
                ClassMemberSpec {
                    name: "intValue",
                    descriptor: "()I",
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
    };
    let bytes = integer("(Ljava/lang/String;)Ljava/lang/Integer;");
    install_class_archive(&mut db, "integer", &[("java/lang/Integer.class", &bytes)]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(replacement(&found[0]), "Integer.parseInt(s)");

    let bytes = integer("(Ljava/lang/Object;)Ljava/lang/Integer;");
    install_class_archive(&mut db, "integer", &[("java/lang/Integer.class", &bytes)]);
    assert!(body_check(&db, file, CHECK).is_empty());
}

#[test]
fn unqualified_calls_overloaded_tostring_and_static_hashcode_in_objects_hash_are_ignored() {
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } public String toString() { return null; } }";
    let integer = "package java.lang; public class Integer { public static Integer valueOf(int n) { return null; } public static String toString(int n, int radix) { return null; } public static int hashCode(int n) { return n; } public int intValue() { return 0; } public int compareTo(Integer o) { return 0; } }";
    let objects = "package java.util; public class Objects { public static int hash(Object... values) { return 0; } }";
    let source = r#"
        import java.util.Date;
        import java.util.Objects;
        class Outer {
            Date outerDate;
            int intValue() { return 0; }
            int compareTo(Outer o) { return 0; }
            void f(int n, Date x) {
                int a = intValue();
                String b = toString();
                int c = compareTo(this);
                String d = Integer.valueOf(n).toString(n, 16);
                int e = Objects.hash(Integer.hashCode(n));
                int g = Objects.hash(toString());
                boolean h = d_pair(x);
            }
            boolean d_pair(Date x) {
                return outerDate.before(x) || outerDate.after(x);
            }
            class Inner {
                boolean outerQualified(Date x) {
                    return Outer.this.outerDate.before(x) || Outer.this.outerDate.equals(x);
                }
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[object, STRING, integer, objects, DATE]);
    enable(
        &mut db,
        &[
            K::TemporaryObjectOnStringParse,
            K::TemporaryObjectOnToString,
            K::HashOfHashCode,
            K::DoubleDateComparison,
        ],
    );
    assert!(body_check(&db, file, CHECK).is_empty());
}

#[test]
fn hash_fold_supports_reversed_null_guards_all_wrapper_hashes_var_accumulators_and_skips_inner_or_static_methods()
 {
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    let boolean = "package java.lang; public class Boolean { public static int hashCode(boolean v) { return 0; } }";
    let floats = "package java.lang; public class Float { public static int hashCode(float v) { return 0; } }";
    let doubles = "package java.lang; public class Double { public static int hashCode(double v) { return 0; } }";
    let arrays = "package java.util; public class Arrays { public static int hashCode(int[] a) { return 0; } }";
    let source = r#"
        class Valid {
            int first;
            Object left, right;
            boolean flag;
            float ratio;
            double scale;
            public int hashCode() {
                var r = first;
                r = 31 * r + (null == left ? 0 : left.hashCode());
                r = (null != right ? right.hashCode() : 0) + 31 * r;
                r = 31 * r + Boolean.hashCode(flag);
                r = 31 * r + Float.hashCode(ratio);
                r = 31 * r + Double.hashCode(scale);
                return r;
            }
        }
        class Skipped {
            int a, b;
            int[] arr;
            public static int hashCode() {
                int r = 1;
                r = 31 * r + 2;
                return r;
            }
            Object anon() {
                return new Object() {
                    public int hashCode() {
                        int r = 1;
                        r = 31 * r + a;
                        r = 31 * r + b;
                        return r;
                    }
                };
            }
        }
        class ArrayFold {
            int a;
            int[] arr;
            public int hashCode() {
                int r = 1;
                r = 31 * r + a;
                r = 31 * r + java.util.Arrays.hashCode(arr);
                return r;
            }
        }
        class UninitAccumulator {
            int a, b;
            public int hashCode() {
                int r;
                r = a;
                r = 31 * r + b;
                return r;
            }
        }
        class LongAccumulator {
            int a, b;
            public int hashCode() {
                long r = 1;
                r = 31 * r + a;
                r = 31 * r + b;
                return (int) r;
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[object, boolean, floats, doubles, arrays]);
    crate::checks::versions(&mut db, 17, 27, false);
    enable(&mut db, &[K::ManualHashCombination]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        replacement(&found[0]),
        "return Objects.hash(first, left, right, flag, ratio, scale);"
    );
}

#[test]
fn hash_fold_folds_single_read_volatile_fields_and_skips_null_guarded_volatile_reads() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    let objects = "package java.util; public class Objects { public static int hashCode(Object value) { return 0; } }";
    let longs = "package java.lang; public class Long { public static int hashCode(long value) { return 0; } }";
    let source = r#"
        import java.util.Objects;
        class SingleReadVolatile {
            volatile int count;
            volatile Object label;
            volatile long stamp;
            public int hashCode() {
                int r = 1;
                r = 31 * r + count;
                r = 31 * r + Objects.hashCode(label);
                r = 31 * r + Long.hashCode(stamp);
                return r;
            }
        }
        class NullGuardedVolatile {
            int count;
            volatile Object label;
            public int hashCode() {
                int r = 1;
                r = 31 * r + count;
                r = 31 * r + (label != null ? label.hashCode() : 0);
                return r;
            }
        }
        class NullGuardedVolatileMixed {
            int count;
            volatile Object label;
            public int hashCode() {
                int r = 1;
                r = 31 * r + count;
                r = 31 * r + (label == null ? 0 : this.label.hashCode());
                return r;
            }
        }
        class NullGuardedBinaryVolatile extends lib.BinVolatileRef {
            int count;
            public int hashCode() {
                int r = 1;
                r = 31 * r + count;
                r = 31 * r + (binLabel != null ? binLabel.hashCode() : 0);
                return r;
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[object, objects, longs]);
    let bin = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/BinVolatileRef",
        access_flags: 0x0021,
        fields: &[ClassMemberSpec {
            name: "binLabel",
            descriptor: "Ljava/lang/Object;",
            access_flags: 0x0041, // ACC_PUBLIC | ACC_VOLATILE
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "bin-volatile-ref.jar",
        &[("lib/BinVolatileRef.class", &bin)],
    );
    enable(&mut db, &[K::ManualHashCombination]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        replacement(&found[0]),
        "return Objects.hash(count, label, stamp);"
    );
}
