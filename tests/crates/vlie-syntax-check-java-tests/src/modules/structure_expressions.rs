// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, end_of, offset_of, raw, run_check, run_check_all, run_on_root, slice,
};

const STRUCTURE: &str = "JStructureCheck";

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

#[test]
fn new_expr_without_arguments_anchors_end_or_anonymous_class_body() {
    let code = DiagnosticKind::JCreationArgumentsExpected;
    let bare = "class A { Object x = new Object; }";
    let diagnostics = run_check(bare, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(bare, diagnostics[0].range).trim(), "new Object");
    assert_eq!(diagnostics[0].reported_at(), end_of(bare, "new Object"));

    let anon_tight = "class A { Object x = new Object{}; }";
    let diagnostics = run_check(anon_tight, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        slice(anon_tight, diagnostics[0].range).trim(),
        "new Object{}"
    );
    assert_eq!(diagnostics[0].reported_at(), offset_of(anon_tight, "{}"));

    let anon_spaced = "class A { Object x = new Object {}; }";
    let diagnostics = run_check(anon_spaced, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, code);
    assert_eq!(diagnostics[0].reported_at(), offset_of(anon_spaced, "{}"));

    for valid in [
        "class A { Object x = new Object(); }",
        "class A { Object x = new Object() {}; }",
    ] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(22)).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn array_creation_missing_brackets_dimension_and_initializer_positions() {
    let bare_prim = "class A { Object x = new int; }";
    let diagnostics = run_check(
        bare_prim,
        STRUCTURE,
        DiagnosticKind::JCreationArgumentsExpected,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(bare_prim, diagnostics[0].range).trim(), "new int");
    assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.end());

    let dim_and_init = "class A { int[] a = new int[1] { 1 }; }";
    let diagnostics = run_check(
        dim_and_init,
        STRUCTURE,
        DiagnosticKind::JArrayCreationDimensionAndInitializer,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(dim_and_init, diagnostics[0].range).trim(), "{ 1 }");
    assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
    assert_eq!(
        diagnostics[0].checked_at(),
        Some(offset_of(dim_and_init, ";"))
    );

    let multi_dim_init = "class A { int[][] a = new int[1][] { { 1 } }; }";
    let diagnostics = run_check(
        multi_dim_init,
        STRUCTURE,
        DiagnosticKind::JArrayCreationDimensionAndInitializer,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        diagnostics[0].checked_at(),
        Some(offset_of(multi_dim_init, ";"))
    );

    let missing_dim = "class A { int[] a = new int[]; }";
    let diagnostics = run_check(
        missing_dim,
        STRUCTURE,
        DiagnosticKind::JArrayDimensionMissing,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(missing_dim, diagnostics[0].range).trim(), "new int[]");
    let semi = offset_of(missing_dim, ";");
    assert_eq!(diagnostics[0].reported_at(), semi);
    assert_eq!(diagnostics[0].checked_at(), Some(semi));

    let missing_two = "class A { int[][] a = new int[][]; }";
    assert_eq!(
        run_check(
            missing_two,
            STRUCTURE,
            DiagnosticKind::JArrayDimensionMissing,
            at_release(22),
        )
        .len(),
        1
    );
}

#[test]
fn array_creation_multidim_order_unclosed_bracket_and_qualified_diamond() {
    for (source, expected_size) in [
        ("class A { int[][][] a = new int[][1][2]; }", "1"),
        ("class A { int[][][] a = new int[1][][2]; }", "2"),
    ] {
        let diagnostics = run_check(
            source,
            STRUCTURE,
            DiagnosticKind::JDimensionAfterEmptyBrackets,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            slice(source, diagnostics[0].range).trim(),
            expected_size,
            "{source}"
        );
    }

    let unclosed = "class A { int[] a = new int[; }";
    let all_unclosed = run_check_all(
        unclosed,
        STRUCTURE,
        DiagnosticKind::JArrayDimensionMissing,
        at_release(22),
    );
    assert!(all_unclosed.is_empty(), "{all_unclosed:?}");

    let one_closed_one_open = "class A { int[][] a = new int[][; }";
    assert_eq!(
        run_check(
            one_closed_one_open,
            STRUCTURE,
            DiagnosticKind::JArrayDimensionMissing,
            at_release(22),
        )
        .len(),
        1
    );

    for source in [
        "class A { Object a = new Box<>[1]; }",
        "class A { Object a = new Outer<String>.Inner<>[3]; }",
    ] {
        let diagnostics = run_check(
            source,
            STRUCTURE,
            DiagnosticKind::JArrayCreationWithDiamond,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range), "<>", "{source}");
        assert_eq!(
            diagnostics[0].reported_at(),
            diagnostics[0].range.start(),
            "{source}"
        );
        assert_eq!(
            diagnostics[0].checked_at(),
            Some(offset_of(source, ";")),
            "{source}"
        );
    }

    for valid in [
        "class A { Object a = new Outer<String>.Inner<?>[3]; }",
        "class A { int[][][] a = new int[1][2][]; }",
        "class A { int[] a = new int[] { 1 }; }",
    ] {
        assert!(
            run_check_all(
                valid,
                STRUCTURE,
                DiagnosticKind::JArrayCreationWithDiamond,
                at_release(22),
            )
            .is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn class_literal_annotations_report_after_literal_on_arrays_and_primitives() {
    let code = DiagnosticKind::JAnnotationOnClassLiteral;
    for source in [
        "class A { Object x = @Ann String.class; }",
        "class A { Object x = @Ann String[].class; }",
        "class A { Object x = int @Ann [].class; }",
    ] {
        let diagnostics = run_check(source, STRUCTURE, code, at_release(22));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            slice(source, diagnostics[0].range).trim(),
            "@Ann",
            "{source}"
        );
        let semi = offset_of(source, ";");
        assert_eq!(diagnostics[0].reported_at(), semi, "{source}");
        assert_eq!(diagnostics[0].checked_at(), Some(semi), "{source}");
    }

    for valid in [
        "class A { Object x = String.class; }",
        "class A { Object x = int[].class; }",
        "class A { Object x = void.class; }",
    ] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(22)).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn method_ref_constructor_rejects_primitive_types_at_attribution_stage() {
    let code = DiagnosticKind::ReferenceTypeRequired;
    for primitive in [
        "boolean", "byte", "short", "int", "long", "char", "float", "double",
    ] {
        let source = format!("class A {{ Object x = {primitive}::new; }}");
        let diagnostics = run_check(&source, STRUCTURE, code, at_release(22));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(&source, diagnostics[0].range), primitive, "{source}");
        assert_eq!(arg_strs(&diagnostics[0]), [primitive], "{source}");
        assert_eq!(
            diagnostics[0].javac_stage(),
            Some(JavacStage::Attribution),
            "{source}"
        );
    }

    for unaffected in [
        "class A { Object x = int::foo; }",
        "class A { Object x = String::new; }",
        "class A { Object x = int[]::new; }",
    ] {
        assert!(
            run_check(unaffected, STRUCTURE, code, at_release(22)).is_empty(),
            "{unaffected}"
        );
    }
}

#[test]
fn standalone_primitive_and_array_type_name_expressions_emit_dot_class_and_unexpected_type() {
    for (ty, unexpected_anchor) in [
        ("int", "int"),
        ("int[]", "["),
        ("int[][]", "["),
        ("String[]", "["),
    ] {
        let source = format!("class A {{ Object x = {ty}; }}");
        let dot_class = run_check(
            &source,
            STRUCTURE,
            DiagnosticKind::JDotClassExpected,
            at_release(22),
        );
        assert_eq!(dot_class.len(), 1, "{source}: {dot_class:?}");
        assert_eq!(slice(&source, dot_class[0].range).trim(), ty, "{source}");
        let semi = offset_of(&source, ";");
        assert_eq!(dot_class[0].reported_at(), semi, "{source}");
        assert_eq!(dot_class[0].checked_at(), Some(semi), "{source}");

        let unexpected = run_check(
            &source,
            STRUCTURE,
            DiagnosticKind::UnexpectedType,
            at_release(22),
        );
        assert_eq!(unexpected.len(), 1, "{source}: {unexpected:?}");
        assert_eq!(slice(&source, unexpected[0].range).trim(), ty, "{source}");
        assert_eq!(arg_strs(&unexpected[0]), [ty], "{source}");
        assert_eq!(
            unexpected[0].reported_at(),
            offset_of(&source, unexpected_anchor),
            "{source}"
        );
        assert_eq!(
            unexpected[0].javac_stage(),
            Some(JavacStage::Attribution),
            "{source}"
        );
    }

    for valid in [
        "class A { Object x = int[]::new; }",
        "class A { Object x = String[]::new; }",
        "class A { Object x = int[].class; }",
        "class A { Object x = String[].class; }",
    ] {
        assert!(
            run_check(
                valid,
                STRUCTURE,
                DiagnosticKind::JDotClassExpected,
                at_release(22),
            )
            .is_empty(),
            "{valid}"
        );
        assert!(
            run_check(
                valid,
                STRUCTURE,
                DiagnosticKind::UnexpectedType,
                at_release(22),
            )
            .is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn reference_array_type_in_binary_expression_reports_at_operator_and_bracket() {
    let source = "class A { Object x = String[] + 3; }";
    let dot_class = run_check(
        source,
        STRUCTURE,
        DiagnosticKind::JDotClassExpected,
        at_release(22),
    );
    assert_eq!(dot_class.len(), 1, "{dot_class:?}");
    assert_eq!(slice(source, dot_class[0].range).trim(), "String[]");
    let plus = offset_of(source, "+");
    assert_eq!(dot_class[0].reported_at(), plus);
    assert_eq!(dot_class[0].checked_at(), Some(plus));

    let unexpected = run_check(
        source,
        STRUCTURE,
        DiagnosticKind::UnexpectedType,
        at_release(22),
    );
    assert_eq!(unexpected.len(), 1, "{unexpected:?}");
    assert_eq!(arg_strs(&unexpected[0]), ["String[]"]);
    assert_eq!(unexpected[0].reported_at(), offset_of(source, "["));
    assert_eq!(unexpected[0].javac_stage(), Some(JavacStage::Attribution));
}

#[test]
fn detached_name_expr_holding_primitive_or_array_emits_nothing() {
    let mut prim_builder = GreenNodeBuilder::new();
    prim_builder.start_node(raw(SyntaxKind::NAME_EXPR));
    prim_builder.token(raw(SyntaxKind::INT_KW), "int");
    prim_builder.finish_node();
    let prim_root = SyntaxNode::new_root(prim_builder.finish());
    assert!(
        run_on_root(
            &prim_root,
            STRUCTURE,
            DiagnosticKind::JDotClassExpected,
            at_release(22),
        )
        .is_empty()
    );

    let mut arr_builder = GreenNodeBuilder::new();
    arr_builder.start_node(raw(SyntaxKind::NAME_EXPR));
    arr_builder.start_node(raw(SyntaxKind::ARRAY_TYPE));
    arr_builder.start_node(raw(SyntaxKind::CLASS_TYPE));
    arr_builder.start_node(raw(SyntaxKind::NAME_REF));
    arr_builder.token(raw(SyntaxKind::IDENT), "String");
    arr_builder.finish_node();
    arr_builder.finish_node();
    arr_builder.start_node(raw(SyntaxKind::DIMENSIONS));
    arr_builder.token(raw(SyntaxKind::L_BRACKET), "[");
    arr_builder.token(raw(SyntaxKind::R_BRACKET), "]");
    arr_builder.finish_node();
    arr_builder.finish_node();
    arr_builder.finish_node();
    let arr_root = SyntaxNode::new_root(arr_builder.finish());
    assert!(
        run_on_root(
            &arr_root,
            STRUCTURE,
            DiagnosticKind::JDotClassExpected,
            at_release(22),
        )
        .is_empty()
    );
}

#[test]
fn annotation_elements_handle_trailing_comma_expression_position_and_recovery() {
    let code = DiagnosticKind::JAnnotationValueMustBeNameValue;

    let trailing = "@A(1,) class B {}";
    let diagnostics = run_check(trailing, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(trailing, diagnostics[0].range).trim(), "1");

    let binary = "@A(name == \"fred\", y = 2) class B {}";
    let diagnostics = run_check(binary, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        slice(binary, diagnostics[0].range).trim(),
        "name == \"fred\""
    );
    assert_eq!(diagnostics[0].reported_at(), offset_of(binary, "=="));

    let two_unnamed = "@A(1, 2) class B {}";
    let diagnostics = run_check(two_unnamed, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    assert_eq!(slice(two_unnamed, diagnostics[0].range).trim(), "1");
    assert_eq!(slice(two_unnamed, diagnostics[1].range).trim(), "2");

    let empty_after_named = "@A(x = 1,) class B {}";
    assert!(run_check(empty_after_named, STRUCTURE, code, at_release(22)).is_empty());

    for valid in [
        "@A class B {}",
        "@A(1) class B {}",
        "@A(a = 1, b = 2) class B {}",
    ] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(22)).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn call_expr_checks_unqualified_yield_and_unqualified_type_arguments() {
    let yield_code = DiagnosticKind::JInvalidYield;
    for source in [
        "class A { Object x = yield(1); }",
        "class A { void m() { yield(); } }",
        "class A { void m() { yield(1, 2); } }",
    ] {
        assert!(
            run_check(source, STRUCTURE, yield_code, at_release(13)).is_empty(),
            "{source} @ 13"
        );
        let diagnostics = run_check(source, STRUCTURE, yield_code, at_release(14));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range), "yield", "{source}");
    }

    for qualified in [
        "class A { Object x = this.yield(1); }",
        "class A { Object x = A.yield(1); }",
    ] {
        assert!(
            run_check(qualified, STRUCTURE, yield_code, at_release(14)).is_empty(),
            "{qualified}"
        );
    }

    let targ_code = DiagnosticKind::JTypeArgumentsWithoutQualifier;
    let unqualified = "class A { void m() { <String, Integer>call(); } }";
    let diagnostics = run_check(unqualified, STRUCTURE, targ_code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        slice(unqualified, diagnostics[0].range).trim(),
        "<String, Integer>"
    );
    let call_offset = offset_of(unqualified, "call");
    assert_eq!(diagnostics[0].reported_at(), call_offset);
    assert_eq!(diagnostics[0].checked_at(), Some(call_offset));

    for valid in [
        "class A { A() { <String>this(); } A(int x) {} }",
        "class A extends B { A() { <String>super(); } }",
        "class A { void m() { this.<String>call(); } }",
    ] {
        assert!(
            run_check(valid, STRUCTURE, targ_code, at_release(22)).is_empty(),
            "{valid}"
        );
    }
}
