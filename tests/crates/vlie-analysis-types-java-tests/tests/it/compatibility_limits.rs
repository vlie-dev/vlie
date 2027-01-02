// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_analysis_types_java::compatibility::{ClassFileLimitsCheck, NotAVariableCheck};
use vlie_diagnostics::DiagnosticKind::*;

use crate::{assert_kinds, check_file, database, expect, run, selected_text};

fn parameters(ty: &str, count: usize) -> String {
    (0..count)
        .map(|i| format!("{ty} p{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn all_non_variable_expression_forms_and_malformed_operands_handle_assignment_and_increments() {
    assert_eq!(NotAVariableCheck.name(), "NotAVariableCheck");
    assert_eq!(NotAVariableCheck.codes(), &[VariableRequired]);

    for (operand, expected_slice) in [
        ("-x", "-x"),
        ("!flag", "!flag"),
        ("++x", "++x"),
        ("x++", "x++"),
        ("x = 1", "x = 1"),
        ("obj instanceof C", "obj instanceof C"),
        (
            "switch (x) { default -> 1; }",
            "switch (x) { default -> 1; }",
        ),
    ] {
        let source =
            format!("class C {{ void m(int x, boolean flag, Object obj) {{ ({operand}) = 2; }} }}");
        let found = run(NotAVariableCheck, &source);
        assert_kinds(&found, &[VariableRequired], &source);
        assert_eq!(selected_text(&source, &found[0]).trim(), expected_slice);
    }

    for inc in ["++(-x)", "(--x)++", "++(x++)", "(x = 1)--", "(x += 1)++"] {
        let source = format!("class C {{ void m(int x) {{ {inc}; }} }}");
        let found = run(NotAVariableCheck, &source);
        assert_kinds(&found, &[VariableRequired], &source);
    }

    // Plain non-mutating unary operators and valid parenthesized variables stay clean.
    expect(
        NotAVariableCheck,
        "class C { int f; int m(int x, boolean b, int[] a) { ((this.f))++; ((a[0]))--; return +x + ~x + (b ? 1 : 0); } }",
        &[],
    );

    // Malformed empty unary/parenthesized recovery expressions must never panic.
    expect(
        NotAVariableCheck,
        "class C { void m() { ++; --; () = 1; ()++; ++(); } }",
        &[],
    );
}

#[test]
fn declarator_initializers_with_array_indexing_do_not_inflate_dimension_count() {
    assert_eq!(ClassFileLimitsCheck.name(), "ClassFileLimitsCheck");
    assert_eq!(
        ClassFileLimitsCheck.codes(),
        &[TooManyArrayDimensions, TooManyParameters]
    );

    let dims_254 = "[]".repeat(254);
    let source = format!(
        "class C {{ int[][] matrix; int{dims_254} fits[] = matrix[0], over[][] = matrix[0]; }}"
    );
    let found = run(ClassFileLimitsCheck, &source);
    assert_kinds(&found, &[TooManyArrayDimensions], &source);
    assert!(
        selected_text(&source, &found[0])
            .trim()
            .starts_with("over[][]")
    );
}

#[test]
fn lambda_parameters_receiver_parameters_and_nameless_recovery_check_array_limits() {
    let dims_256 = "[]".repeat(256);
    let lambda_source = format!(
        "interface F {{ void accept(Object x); }} class C {{ Object f = (int{dims_256} item) -> {{}}; }}"
    );
    let found = run(ClassFileLimitsCheck, &lambda_source);
    assert_kinds(&found, &[TooManyArrayDimensions], &lambda_source);
    assert_eq!(selected_text(&lambda_source, &found[0]).trim(), "item");

    let receiver_source = format!("class C {{ void m(C{dims_256} this) {{}} }}");
    expect(ClassFileLimitsCheck, &receiver_source, &[]);

    let nameless_param = format!("class C {{ void m(int{dims_256}) {{}} }}");
    let found = run(ClassFileLimitsCheck, &nameless_param);
    assert!(!found.is_empty());
    assert!(found.iter().all(|d| d.kind == TooManyArrayDimensions));
}

#[test]
fn enum_local_and_nested_owner_constructors_follow_enclosing_slot_rules() {
    let wide_overflow = parameters("long", 128);
    expect(
        ClassFileLimitsCheck,
        &format!("enum E {{ ONE; E({wide_overflow}) {{}} }}"),
        &[],
    );
    expect(
        ClassFileLimitsCheck,
        &format!("class Host {{ void m() {{ class Local {{ Local({wide_overflow}) {{}} }} }} }}"),
        &[],
    );

    // Non-static class nested in enum or record receives an enclosing instance slot (limit 253).
    for (count, expected) in [(253, &[][..]), (254, &[TooManyParameters][..])] {
        let params = parameters("int", count);
        let in_enum = format!("enum Outer {{ ONE; class Inner {{ Inner({params}) {{}} }} }}");
        expect(ClassFileLimitsCheck, &in_enum, expected);
        let in_record = format!("record Outer() {{ class Inner {{ Inner({params}) {{}} }} }}");
        expect(ClassFileLimitsCheck, &in_record, expected);
    }

    // Class nested in an annotation interface is implicitly static (limit 254).
    for (count, expected) in [(254, &[][..]), (255, &[TooManyParameters][..])] {
        let params = parameters("int", count);
        let in_anno = format!("@interface Outer {{ class Nested {{ Nested({params}) {{}} }} }}");
        expect(ClassFileLimitsCheck, &in_anno, expected);
    }

    // Malformed constructor missing parameter list outside a record recovers cleanly.
    expect(ClassFileLimitsCheck, "class Broken { Broken {} }", &[]);
}

#[test]
fn mixed_record_components_report_only_synthesized_members_that_overflow() {
    let dims_255 = "[]".repeat(255);
    let dims_256 = "[]".repeat(256);

    // Explicit canonical constructor, implicit overflowing accessor -> `record` keyword still fires.
    let explicit_ctor_only = format!(
        "record R(int{dims_256} bad, int{dims_255} ok) {{ R(int{dims_256} bad, int{dims_255} ok) {{ this.bad = bad; this.ok = ok; }} }}"
    );
    let found = run(ClassFileLimitsCheck, &explicit_ctor_only);
    assert!(
        found
            .iter()
            .any(|d| selected_text(&explicit_ctor_only, d).trim() == "record")
    );
    assert!(
        !found
            .iter()
            .any(|d| selected_text(&explicit_ctor_only, d).trim() == "ok")
    );

    // Incremental recomputation when a field crosses 255 -> 256 -> 255 array dimensions.
    let mut db = database();
    let valid = format!("class C {{ int{dims_255} field; }}");
    let invalid = format!("class C {{ int{dims_256} field; }}");
    let (file, _) = db.add_java(&valid);
    assert!(check_file(&mut db, file, ClassFileLimitsCheck, &[]).is_empty());
    db.set_file_text(file, &invalid);
    assert_kinds(
        &check_file(&mut db, file, ClassFileLimitsCheck, &[]),
        &[TooManyArrayDimensions],
        &invalid,
    );
    db.set_file_text(file, &valid);
    assert!(check_file(&mut db, file, ClassFileLimitsCheck, &[]).is_empty());
}
