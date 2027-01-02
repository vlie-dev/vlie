// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{body_check, fixture, slices};
use vlie_diagnostics::DiagnosticKind;

const CHECK: &str = "division-by-constant-zero";

#[test]
fn integral_division_and_remainder_report_folded_zero_divisors() {
    let source =
        "class C { long f(int n, long m) { n /= (2 - 2); n %= 0; return m / 0L + n % (1 - 1); } }";
    let (db, file) = fixture(source, &[]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d.kind == DiagnosticKind::DivisionByConstantZero)
    );
    assert_eq!(
        slices(source, &found),
        [" (2 - 2)", " 0", " 0L", " (1 - 1)"]
    );
}

#[test]
fn floating_division_variable_divisors_and_nonzero_constants_are_exempt() {
    let source = "class C { double f(int n, int zero, double d) { d /= 0; return d % 0.0 + n / zero + n / 1 + n / 0.0; } }";
    let (db, file) = fixture(source, &[]);
    assert!(body_check(&db, file, CHECK).is_empty());
}

#[test]
fn editing_a_constant_divisor_recomputes_the_diagnostic() {
    let (mut db, file) = fixture("class C { int f(int n) { return n / 0; } }", &[]);
    assert_eq!(body_check(&db, file, CHECK).len(), 1);
    db.set_file_text(file, "class C { int f(int n) { return n / 1; } }");
    assert!(body_check(&db, file, CHECK).is_empty());
    db.set_file_text(file, "class C { int f(int n) { return n % 0; } }");
    assert_eq!(body_check(&db, file, CHECK).len(), 1);
}

#[test]
fn division_by_zero_uses_final_local_and_field_constants_but_not_mutable_fields() {
    let source = "class C { static final int ZERO = 0; int mutable = 0; int f(int n) { final int local = ZERO; int other = ZERO; return n / ZERO + n % local + n / mutable + n / other; } }";
    let (db, file) = fixture(source, &[]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d.kind == DiagnosticKind::DivisionByConstantZero)
    );
    assert_eq!(slices(source, &found), [" ZERO", " local"]);
}

#[test]
fn zero_divisor_follows_imported_constants_but_excludes_floating_promotion() {
    let source = "import static p.Values.ZERO; class C { long f(long n) { return n / -ZERO + n % (char)ZERO; } double g(double n) { return n / ZERO; } }";
    let values = "package p; public class Values { public static final int ZERO = 0; }";
    let (db, file) = fixture(source, &[values]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d.kind == DiagnosticKind::DivisionByConstantZero)
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["-ZERO", "(char)ZERO"]
    );
}

#[test]
fn narrow_integral_constant_divisors_and_compound_assignments_are_checked() {
    let source = "class C { void f(byte b, short s, char c, long l) { b /= (byte)0; s %= (short)0; c /= '\\0'; l %= 1L << 64; } }";
    let (db, file) = fixture(source, &[]);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["(byte)0", "(short)0", "'\\0'"]
    );
}

#[test]
fn boxed_integral_compound_assignment_uses_the_unboxed_numeric_category() {
    let stubs = [
        "package java.lang; public class Integer {}",
        "package java.lang; public class Long {}",
        "package java.lang; public class Double {}",
    ];
    let source = "class C { void f(Integer i, Long l, Double d) { i /= 0; l %= 0L; d /= 0; } }";
    let (db, file) = fixture(source, &stubs);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["0", "0L"]
    );
}

#[test]
fn division_warnings_follow_an_imported_constants_value_after_edits() {
    let (mut db, file) = fixture(
        "import p.Limits; class C { int f(int n) { return n / Limits.VALUE; } }",
        &[],
    );
    let (constants, _) =
        db.add_java("package p; public class Limits { public static final int VALUE = 0; }");
    db.seal_workspace();
    assert_eq!(body_check(&db, file, CHECK).len(), 1);
    db.set_file_text(
        constants,
        "package p; public class Limits { public static final int VALUE = 1; }",
    );
    assert!(body_check(&db, file, CHECK).is_empty());
    db.set_file_text(
        constants,
        "package p; public class Limits { public static final int VALUE = 1 - 1; }",
    );
    assert_eq!(body_check(&db, file, CHECK).len(), 1);
}

#[test]
fn division_by_zero_revalidates_replaced_binary_constant_metadata() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let source = "class C { int f(int n) { return n / p.Limits.ZERO; } }";
    let (mut db, file) = fixture(source, &[]);
    for (constant_int, expected) in [(Some(0), 1), (Some(1), 0), (Some(0), 1)] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Limits",
            fields: &[ClassMemberSpec {
                name: "ZERO",
                descriptor: "I",
                access_flags: 0x0019,
                constant_int,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "divide-edit", &[("p/Limits.class", &bytes)]);
        let found = body_check(&db, file, CHECK);
        assert_eq!(found.len(), expected, "{found:?}");
    }
}

#[test]
fn all_boxed_integral_wrappers_check_compound_division_while_boxed_float_and_conditionals_do_not() {
    let stubs = [
        "package java.lang; public class Byte {}",
        "package java.lang; public class Short {}",
        "package java.lang; public class Character {}",
        "package java.lang; public class Float {}",
    ];
    let source = "class C { void f(Byte b, Short s, Character c, Float fl, boolean flag, int n) { b /= 0; s %= (short) 0; c /= '\\0'; fl /= 0; int ok = n / (flag ? 0 : 1); if (false) { int dead = n % 0; } } }";
    let (db, file) = fixture(source, &stubs);
    let found = body_check(&db, file, CHECK);
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["0", "(short) 0", "'\\0'", "0"]
    );
}
