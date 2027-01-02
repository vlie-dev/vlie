// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::compatibility::{ClassFileLimitsCheck, NotAVariableCheck};
use vlie_diagnostics::DiagnosticKind::*;

use crate::{expect, run, selected_text};

#[test]
fn assignment_operands_must_denote_variables() {
    for operand in [
        "1",
        "get()",
        "x + 1",
        "x ? 1 : 2",
        "(int) x",
        "new C()",
        "new int[1]",
        "C.class",
    ] {
        let source =
            format!("class C {{ int get() {{return 0;}} void m(int x) {{ ({operand}) = 2; }} }}");
        let found = run(NotAVariableCheck, &source);
        assert_eq!(found.len(), 1, "{operand}: {found:?}");
        assert_eq!(found[0].kind, VariableRequired);
        assert_eq!(selected_text(&source, &found[0]).trim(), operand);
    }
    for operand in ["x", "(x)", "this.field", "array[0]"] {
        let source =
            format!("class C {{ int field; void m(int x, int[] array) {{ {operand} = 2; }} }}");
        expect(NotAVariableCheck, &source, &[]);
    }
}

#[test]
fn increment_and_compound_assignment_do_not_accept_values() {
    for expr in [
        "++(x + 1)",
        "(x + 1)++",
        "--(x + 1)",
        "(x + 1)--",
        "(x + 1) += 2",
    ] {
        let source = format!("class C {{ void m(int x) {{ {expr}; }} }}");
        let found = run(NotAVariableCheck, &source);
        assert_eq!(found.len(), 1, "{expr}: {found:?}");
        assert_eq!(found[0].kind, VariableRequired);
        assert_eq!(selected_text(&source, &found[0]).trim(), "x + 1");
    }
    expect(
        NotAVariableCheck,
        "class C { int m(int x) { x++; --x; x += 2; return -x; } }",
        &[],
    );
}

#[test]
fn array_dimensions_accept_exactly_255() {
    for count in [254, 255, 256, 257] {
        let expected = if count > 255 {
            &[TooManyArrayDimensions][..]
        } else {
            &[]
        };
        let dimensions = "[]".repeat(count);
        for declaration in [
            format!("class C {{ int{dimensions} value; }}"),
            format!("class C {{ int value{dimensions}; }}"),
            format!("class C {{ void m() {{ int{dimensions} value; }} }}"),
            format!(
                "class C {{ Object value = new int[1]{}; }}",
                "[]".repeat(count - 1)
            ),
        ] {
            expect(ClassFileLimitsCheck, &declaration, expected);
        }
        let source = format!("class C {{ void m(int{dimensions} value) {{}} }}");
        let parameter_expected = if count > 255 {
            &[TooManyArrayDimensions, TooManyArrayDimensions][..]
        } else {
            &[]
        };
        expect(ClassFileLimitsCheck, &source, parameter_expected);
    }
}

#[test]
fn array_dimensions_combine_both_sides_of_each_declarator() {
    let prefix = "[]".repeat(254);
    let source = format!("class C {{ int{prefix} fits[], over[][], alsoFits; }}");
    let found = run(ClassFileLimitsCheck, &source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, TooManyArrayDimensions);
    assert_eq!(selected_text(&source, &found[0]).trim(), "over[][]");
    let source = format!("class Box<T> {{}} class C {{ Box<int{prefix}[]>[] x; }}");
    expect(ClassFileLimitsCheck, &source, &[]);
}

fn parameters(ty: &str, count: usize) -> String {
    (0..count)
        .map(|i| format!("{ty} p{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn instance_receiver_and_wide_primitives_consume_parameter_slots() {
    for (modifier, ty, count, overflow) in [
        ("static", "int", 255, false),
        ("static", "int", 256, true),
        ("", "int", 254, false),
        ("", "int", 255, true),
        ("static", "long", 127, false),
        ("static", "long", 128, true),
        ("static", "double", 128, true),
        ("static", "long[]", 255, false),
        ("", "double[]", 254, false),
    ] {
        let source = format!(
            "class C {{ {modifier} void method({}) {{}} }}",
            parameters(ty, count)
        );
        let found = run(ClassFileLimitsCheck, &source);
        assert_eq!(
            found.len(),
            usize::from(overflow),
            "{modifier} {ty} {count}: {found:?}"
        );
        if overflow {
            assert_eq!(found[0].kind, TooManyParameters);
            // The semantic emitter returns the name node's whole CST range;
            // composition trims leading trivia before delivery (REQ-3419).
            assert_eq!(selected_text(&source, &found[0]), " method");
            assert_eq!(found[0].args[0], "method");
        }
    }
}

#[test]
fn explicit_receiver_is_not_a_parameter_slot() {
    let source = format!(
        "class C {{ void m(C this, {}) {{}} }}",
        parameters("int", 254)
    );
    expect(ClassFileLimitsCheck, &source, &[]);
}

#[test]
fn inner_constructor_counts_enclosing_instance_but_static_member_does_not() {
    for (modifier, count, overflow) in [
        ("", 253, false),
        ("", 254, true),
        ("static", 254, false),
        ("static", 255, true),
    ] {
        let source = format!(
            "class Outer {{ {modifier} class Inner {{ Inner({}) {{}} }} }}",
            parameters("int", count)
        );
        let found = run(ClassFileLimitsCheck, &source);
        assert_eq!(found.len(), usize::from(overflow), "{source}: {found:?}");
        if overflow {
            assert_eq!(found[0].kind, TooManyParameters);
            assert_eq!(selected_text(&source, &found[0]), " Inner");
            assert_eq!(found[0].args[0], "Inner");
            assert_eq!(
                usize::from(found[0].range.start()),
                source.rfind(" Inner(").unwrap()
            );
        }
    }
}

#[test]
fn records_count_implicit_and_compact_canonical_constructor_slots() {
    for count in [127, 128] {
        let params = parameters("long", count);
        let expected = if count == 128 {
            &[TooManyParameters][..]
        } else {
            &[]
        };
        let source = format!("record R({params}) {{}}");
        expect(ClassFileLimitsCheck, &source, expected);
        let source = format!("record R({params}) {{ R {{ }} }}");
        expect(ClassFileLimitsCheck, &source, expected);
        let args = vec!["0L"; count].join(", ");
        let source = format!("record R({params}) {{ R() {{ this({args}); }} }}");
        expect(ClassFileLimitsCheck, &source, expected);
    }
}

#[test]
fn varargs_add_one_dimension_and_use_one_parameter_slot() {
    for count in [254, 255] {
        let source = format!(
            "class C {{ void m(int{}... values) {{}} }}",
            "[]".repeat(count)
        );
        let expected = if count == 255 {
            &[TooManyArrayDimensions, TooManyArrayDimensions][..]
        } else {
            &[]
        };
        expect(ClassFileLimitsCheck, &source, expected);
    }
    let source = format!(
        "class C {{ static void m({}, long... values) {{}} }}",
        parameters("int", 254)
    );
    expect(ClassFileLimitsCheck, &source, &[]);
    let source = format!(
        "class C {{ static void m({}, long... values) {{}} }}",
        parameters("int", 255)
    );
    expect(ClassFileLimitsCheck, &source, &[TooManyParameters]);
}

#[test]
fn explicit_canonical_constructor_is_checked_once_at_its_name() {
    let params = parameters("long", 128);
    let assignments = (0..128)
        .map(|i| format!("this.p{i} = p{i};"))
        .collect::<Vec<_>>()
        .join(" ");
    let source = format!("record R({params}) {{ R({params}) {{ {assignments} }} }}");
    let found = run(ClassFileLimitsCheck, &source);
    crate::assert_kinds(&found, &[TooManyParameters], &source);
    assert_eq!(selected_text(&source, &found[0]).trim(), "R");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("R(").unwrap() + 1
    );
}

#[test]
fn primitive_operand_values_after_multiple_parentheses_choose_inner_expression() {
    let source = "class C { void m(int x) { (((x + 1))) = 3; } }";
    let found = run(NotAVariableCheck, source);
    crate::assert_kinds(&found, &[VariableRequired], source);
    assert_eq!(selected_text(source, &found[0]).trim(), "x + 1");
    expect(
        NotAVariableCheck,
        "class C { void m(int x) { (((x))) = 3; } }",
        &[],
    );
}

#[test]
fn class_file_limit_recomputes_after_a_parameter_slot_changes() {
    let mut db = crate::database();
    let valid = format!(
        "class C {{ static void m({}, int value) {{}} }}",
        parameters("int", 254)
    );
    let invalid = format!(
        "class C {{ static void m({}, long value) {{}} }}",
        parameters("int", 254)
    );
    let (file, _) = db.add_java(&valid);
    assert!(crate::check_file(&mut db, file, ClassFileLimitsCheck, &[]).is_empty());
    db.set_file_text(file, &invalid);
    let finding = crate::check_file(&mut db, file, ClassFileLimitsCheck, &[]);
    crate::assert_kinds(&finding, &[TooManyParameters], &invalid);
    db.set_file_text(file, &valid);
    assert!(crate::check_file(&mut db, file, ClassFileLimitsCheck, &[]).is_empty());
}

#[test]
fn array_descriptor_checks_return_type_and_trailing_dimensions() {
    for count in [255, 256] {
        let dimensions = "[]".repeat(count);
        for source in [
            format!("class C {{ int{dimensions} method() {{return null;}} }}"),
            format!("class C {{ int method(){dimensions} {{return null;}} }}"),
            format!("abstract class C {{ abstract int{dimensions} method(); }}"),
        ] {
            let found = run(ClassFileLimitsCheck, &source);
            let expected = if count > 255 {
                &[TooManyArrayDimensions][..]
            } else {
                &[]
            };
            crate::assert_kinds(&found, expected, &source);
            if let Some(finding) = found.first() {
                assert_eq!(selected_text(&source, finding).trim(), "method");
            }
        }
    }
    let source = format!(
        "class Box<T> {{}} class C {{ Box<int{}> method() {{return null;}} }}",
        "[]".repeat(256)
    );
    expect(ClassFileLimitsCheck, &source, &[]);
}

#[test]
fn array_descriptor_checks_parameter_names_only_for_generated_bodies() {
    let dimensions = "[]".repeat(256);
    let source = format!(
        "abstract class C {{ abstract void method(int{dimensions} first, int{dimensions} second); }}"
    );
    let found = run(ClassFileLimitsCheck, &source);
    crate::assert_kinds(&found, &[TooManyArrayDimensions], &source);
    assert_eq!(selected_text(&source, &found[0]).trim(), "method");
    let source =
        format!("class C {{ void method(int{dimensions} first, int second{dimensions}) {{}} }}");
    let found = run(ClassFileLimitsCheck, &source);
    crate::assert_kinds(&found, &[TooManyArrayDimensions; 3], &source);
    let names: Vec<_> = found
        .iter()
        .map(|d| selected_text(&source, d).trim())
        .collect();
    assert_eq!(names, ["method", "first", "second"]);
}

#[test]
fn record_components_check_implicit_accessors_and_canonical_descriptors() {
    for count in [255, 256] {
        let dimensions = "[]".repeat(count);
        let source = format!("record R(int{dimensions} value) {{}} ");
        let found = run(ClassFileLimitsCheck, &source);
        let expected = if count > 255 {
            &[TooManyArrayDimensions; 2][..]
        } else {
            &[]
        };
        crate::assert_kinds(&found, expected, &source);
        if count > 255 {
            assert_eq!(selected_text(&source, &found[0]).trim(), "value");
            assert_eq!(selected_text(&source, &found[1]).trim(), "record");
        }
    }
    let dimensions = "[]".repeat(256);
    let source = format!(
        "record R(int{dimensions} value) {{ R(int{dimensions} value) {{this.value=value;}} public int{dimensions} value() {{return value;}} }}"
    );
    let found = run(ClassFileLimitsCheck, &source);
    crate::assert_kinds(&found, &[TooManyArrayDimensions; 4], &source);
    assert!(
        !found
            .iter()
            .any(|d| selected_text(&source, d).trim() == "record")
    );
    let source = format!("record R(int{dimensions} value) {{ R {{}} }}");
    expect(ClassFileLimitsCheck, &source, &[TooManyArrayDimensions; 4]);
}

#[test]
fn local_records_count_implicit_and_explicit_canonical_slots() {
    for count in [127, 128] {
        let params = parameters("long", count);
        let expected = if count > 127 {
            &[TooManyParameters][..]
        } else {
            &[]
        };
        let assignments = (0..count)
            .map(|i| format!("this.p{i} = p{i};"))
            .collect::<Vec<_>>()
            .join(" ");
        for body in [
            "".to_owned(),
            "R {}".to_owned(),
            format!("R({params}) {{ {assignments} }}"),
        ] {
            let source = format!("class C {{ void m() {{record R({params}) {{{body}}} }} }}");
            expect(ClassFileLimitsCheck, &source, expected);
        }
    }
}

#[test]
fn interface_member_constructor_and_nested_record_do_not_count_outer_instance() {
    for count in [254, 255] {
        let params = parameters("int", count);
        let expected = if count > 254 {
            &[TooManyParameters][..]
        } else {
            &[]
        };
        let source = format!("interface I {{ class C {{C({params}) {{}} }} }}");
        expect(ClassFileLimitsCheck, &source, expected);
        let source = format!("class C {{ record R({params}) {{}} }}");
        expect(ClassFileLimitsCheck, &source, expected);
    }
}
