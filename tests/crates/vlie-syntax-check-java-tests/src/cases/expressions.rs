// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind::*;

use super::{count, pair};

#[test]
fn lambda_parameter_styles_cannot_mix() {
    for rejected in ["(int x, y) -> x", "(var x, int y) -> x", "(x, var y) -> x"] {
        let source = format!("class A {{ Object f = {rejected}; }}");
        count(
            &source,
            "MixedLambdaParameterTypes",
            JMixedLambdaParameterTypes,
            1,
        );
    }
    for accepted in [
        "(int x, int y) -> x",
        "(var x, var y) -> x",
        "(x, y) -> x",
        "() -> 1",
        "x -> x",
    ] {
        let source = format!("class A {{ Object f = {accepted}; }}");
        count(
            &source,
            "MixedLambdaParameterTypes",
            JMixedLambdaParameterTypes,
            0,
        );
    }
}

#[test]
fn functional_expressions_require_target_type_context() {
    pair(
        "UnexpectedFunctionalExpression",
        UnexpectedLambda,
        "class A { Object f = ((x) -> x) + 1; }",
        "class A { Object f = (x) -> x; }",
    );
    pair(
        "UnexpectedFunctionalExpression",
        UnexpectedMethodReference,
        "class A { Object f = (String::new) + 1; }",
        "class A { Object f = String::new; }",
    );
    count(
        "class A { Object f = (((x) -> x)).field; }",
        "UnexpectedFunctionalExpression",
        UnexpectedLambda,
        1,
    );
}

#[test]
fn declarations_cannot_be_unbraced_statements() {
    pair(
        "TypeDeclInStatementPosition",
        JStatementNotExpected,
        "class A { void m() { if (true) class B {} } }",
        "class A { void m() { if (true) { class B {} } } }",
    );
    pair(
        "TypeDeclInStatementPosition",
        JVariableNotAllowed,
        "class A { void m() { while (true) int n = 0; } }",
        "class A { void m() { while (true) { int n = 0; } } }",
    );
    count(
        "class A { void m() { for (int i = 0; i < 1; i++) {} } }",
        "TypeDeclInStatementPosition",
        JVariableNotAllowed,
        0,
    );
}

#[test]
fn void_belongs_only_to_method_returns_and_class_literals() {
    pair(
        "VoidNotAllowedHere",
        JVoidNotAllowedHere,
        "class A { void m(void x) {} }",
        "class A { void m(int x) {} }",
    );
    count(
        "class A { Object x = void.class; }",
        "VoidNotAllowedHere",
        JVoidNotAllowedHere,
        0,
    );
    count(
        "class A { void x() {} }",
        "VoidNotAllowedHere",
        JVoidNotAllowedHere,
        0,
    );
    count(
        "class A { void m(void[] x) {} }",
        "VoidNotAllowedHere",
        JVoidNotAllowedHere,
        1,
    );
}

#[test]
fn array_creation_needs_dimensions_or_initializer_and_never_both() {
    pair(
        "JStructureCheck",
        JArrayCreationDimensionAndInitializer,
        "class A { int[] a = new int[1] {1}; }",
        "class A { int[] a = new int[] {1}; }",
    );
    pair(
        "JStructureCheck",
        JArrayDimensionMissing,
        "class A { int[] a = new int[]; }",
        "class A { int[] a = new int[1]; }",
    );
    pair(
        "JStructureCheck",
        JDimensionAfterEmptyBrackets,
        "class A { int[][] a = new int[][1]; }",
        "class A { int[][] a = new int[1][]; }",
    );
    pair(
        "JStructureCheck",
        JArrayCreationWithDiamond,
        "class A { Object a = new Box<>[1]; }",
        "class A { Object a = new Box<?>[1]; }",
    );
}

#[test]
fn declaration_shape_forbids_old_array_notation_on_varargs_and_record_components() {
    pair(
        "JStructureCheck",
        JVarargsAndOldArraySyntax,
        "class A { void m(int... x[]) {} }",
        "class A { void m(int[]... x) {} }",
    );
    pair(
        "JStructureCheck",
        JRecordComponentOldArraySyntax,
        "record A(int x[]) {}",
        "record A(int[] x) {}",
    );
}

#[test]
fn annotation_values_must_use_names_when_multiple() {
    pair(
        "JStructureCheck",
        JAnnotationValueMustBeNameValue,
        "@A(1, y = 2) class B {}",
        "@A(x = 1, y = 2) class B {}",
    );
    count(
        "@A(1) class B {}",
        "JStructureCheck",
        JAnnotationValueMustBeNameValue,
        0,
    );
    count(
        "@A(1, 2) class B {}",
        "JStructureCheck",
        JAnnotationValueMustBeNameValue,
        2,
    );
}

#[test]
fn interface_initializers_are_rejected() {
    pair(
        "JStructureCheck",
        JInitializerInInterface,
        "interface A { static {} }",
        "class A { static {} }",
    );
}

#[test]
fn switch_default_and_guards_must_have_legal_label_shapes() {
    pair(
        "JStructureCheck",
        JDefaultLabelNotAllowed,
        "class A { void m(int n) { switch (n) { case default -> {} } } }",
        "class A { void m(int n) { switch (n) { default -> {} } } }",
    );
    pair(
        "JStructureCheck",
        JGuardNotAllowed,
        "class A { void m(int n) { switch (n) { case 1 when true -> {} } } }",
        "class A { void m(Object n) { switch (n) { case String s when true -> {} } } }",
    );
}

#[test]
fn creation_needs_arguments_or_dimensions() {
    pair(
        "JStructureCheck",
        JCreationArgumentsExpected,
        "class A { Object x = new Box; }",
        "class A { Object x = new Box(); }",
    );
    pair(
        "JStructureCheck",
        JCreationArgumentsExpected,
        "class A { Object x = new int; }",
        "class A { Object x = new int[1]; }",
    );
}

#[test]
fn constructor_name_matches_its_owner() {
    pair(
        "JStructureCheck",
        JInvalidMethodDeclaration,
        "class A { B() {} }",
        "class A { A() {} }",
    );
    count(
        "interface A { B() {} }",
        "JStructureCheck",
        JInvalidMethodDeclaration,
        0,
    );
}

#[test]
fn receiver_cannot_have_variable_arity() {
    pair(
        "JStructureCheck",
        JReceiverArrayOrVarargs,
        "class A { void m(A... this) {} }",
        "class A { void m(A this) {} }",
    );
}

#[test]
fn record_components_have_no_modifiers() {
    pair(
        "JStructureCheck",
        JRecordComponentModifier,
        "record A(final int x) {}",
        "record A(int x) {}",
    );
    pair(
        "JStructureCheck",
        JRecordComponentModifier,
        "record A(static int x) {}",
        "record A(@Ann int x) {}",
    );
}

#[test]
fn restricted_type_names_and_var_uses_are_rejected() {
    for name in ["var", "yield", "record", "sealed", "permits"] {
        let source = format!("class {name} {{}}");
        count(&source, "JStructureCheck", JRestrictedTypeNotAllowed, 1);
    }
    pair(
        "JStructureCheck",
        JRestrictedTypeNotAllowed,
        "class A { var x; }",
        "class A { void m() { var x = 1; } }",
    );
    pair(
        "JStructureCheck",
        JRestrictedTypeNotAllowed,
        "class A { void m(var x) {} }",
        "class A { Object f = (var x) -> x; }",
    );
}

#[test]
fn class_literals_and_constructor_references_have_type_shape_rules() {
    pair(
        "JStructureCheck",
        JAnnotationOnClassLiteral,
        "class A { Object x = @Ann String.class; }",
        "class A { Object x = String.class; }",
    );
    pair(
        "JStructureCheck",
        ReferenceTypeRequired,
        "class A { Object x = int::new; }",
        "class A { Object x = int[]::new; }",
    );
    for ty in ["int", "int[]", "String[]"] {
        let source = format!("class A {{ Object x = {ty}; }}");
        count(&source, "JStructureCheck", JDotClassExpected, 1);
        count(&source, "JStructureCheck", UnexpectedType, 1);
        let source = format!("class A {{ Object x = {ty}.class; }}");
        count(&source, "JStructureCheck", JDotClassExpected, 0);
        count(&source, "JStructureCheck", UnexpectedType, 0);
    }
}

#[test]
fn unqualified_type_arguments_and_yield_calls_are_invalid() {
    pair(
        "JStructureCheck",
        JTypeArgumentsWithoutQualifier,
        "class A { void m() { <String>call(); } }",
        "class A { void m() { this.<String>call(); } }",
    );
    pair(
        "JStructureCheck",
        JInvalidYield,
        "class A { Object x = yield(1); }",
        "class A { Object x = this.yield(1); }",
    );
}

#[test]
fn non_sealed_is_one_contiguous_keyword() {
    for spaced in ["non -sealed", "non- sealed", "non - sealed"] {
        let source = format!("{spaced} class A {{}}");
        count(&source, "JStructureCheck", JNonSealedSpelling, 1);
    }
    count(
        "non-sealed class A {}",
        "JStructureCheck",
        JNonSealedSpelling,
        0,
    );
}

#[test]
fn compact_source_and_unnamed_local_shape() {
    pair(
        "JStructureCheck",
        JCompactSourceFileWithPackage,
        "package p; void main() {}",
        "void main() {}",
    );
    pair(
        "JStructureCheck",
        JUnnamedVariableWithoutInitializer,
        "class A { void m() { int _; } }",
        "class A { void m() { int _ = 1; } }",
    );
}

#[test]
fn final_on_pattern_requires_a_variable() {
    pair(
        "JStructureCheck",
        JModifierNotAllowed,
        "class A { boolean m(Object x) { return x instanceof final String; } }",
        "class A { boolean m(Object x) { return x instanceof final String s; } }",
    );
}

#[test]
fn restricted_simple_type_uses_and_record_header_positions() {
    let owner = "JStructureCheck";
    for (source, name, offset) in [
        ("class A { record field; }", "record", "field"),
        ("class A { void m() { record local; } }", "record", "local"),
        ("class A { record<String> field; }", "record", "record"),
        ("class A { yield m() { return null; } }", "yield", "yield"),
        ("class A { void m(record value) {} }", "record", "record"),
        ("class A { yield field; }", "yield", "yield"),
        ("class A { permits field; }", "permits", "permits"),
    ] {
        let diagnostics = super::check(
            source,
            owner,
            JRestrictedTypeNotAllowed,
            super::at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            name,
            "{source}"
        );
        let expected = source.find(offset).unwrap() + if offset == name { 0 } else { offset.len() };
        assert_eq!(
            usize::from(diagnostics[0].reported_at()),
            expected,
            "{source}"
        );
        super::count_at(
            source,
            owner,
            JRestrictedTypeNotAllowed,
            super::at_release(8),
            0,
        );
    }
    super::count_at(
        "class A { pkg.record field; }",
        owner,
        JRestrictedTypeNotAllowed,
        super::at_release(22),
        0,
    );
    for source in [
        "class A { boolean m(Object o) { return o instanceof var v; } }",
        "class A { void m(Object o) { switch(o) { case var v -> {} } } }",
    ] {
        super::count_at(
            source,
            owner,
            JRestrictedTypeNotAllowed,
            super::at_release(22),
            1,
        );
        super::count_at(
            source,
            owner,
            JRestrictedTypeNotAllowed,
            super::at_release(8),
            0,
        );
    }
    super::count_at(
        "class A { boolean m(Object o) { return o instanceof R(var n); } }",
        owner,
        JRestrictedTypeNotAllowed,
        super::at_release(22),
        0,
    );
}

#[test]
fn variable_statement_body_is_distinct_from_for_header_and_type_feature_gates() {
    let owner = "TypeDeclInStatementPosition";
    for source in [
        "class A { void m() { for (;;) int x = 1; } }",
        "class A { void m() { for (int i : x) int y = i; } }",
    ] {
        let diagnostics = super::check(source, owner, JVariableNotAllowed, super::at_release(22));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let at = usize::from(diagnostics[0].reported_at());
        let name = if source.contains("int x") {
            "x = 1"
        } else {
            "y = i"
        };
        assert_eq!(at, source.find(name).unwrap(), "{source}");
    }
    for source in [
        "class A { void m() { for (int i = 0; i < 1; i++) {} } }",
        "class A { void m() { for (int i : x) {} } }",
        "class A { void m() { for (;;) {int x = 1;} } }",
    ] {
        super::count_at(source, owner, JVariableNotAllowed, super::at_release(22), 0);
    }
    let source = "class A { void m() { if (x) record R() {} } }";
    super::count_at(
        source,
        owner,
        JStatementNotExpected,
        super::at_release(13),
        0,
    );
    let mut preview = super::at_release(15);
    preview.java_compiler = vlie_core::JavaVersion(15);
    super::count_at(source, owner, JStatementNotExpected, preview, 0);
    preview.java_preview = true;
    super::count_at(source, owner, JStatementNotExpected, preview, 1);
    super::count_at(
        source,
        owner,
        JStatementNotExpected,
        super::at_release(16),
        1,
    );
}

#[test]
fn old_var_lambda_parameter_is_an_explicit_type() {
    let owner = "MixedLambdaParameterTypes";
    let source = "class A { Object f = (var a, String b) -> a; }";
    super::count_at(
        source,
        owner,
        JMixedLambdaParameterTypes,
        super::at_release(9),
        0,
    );
    super::count_at(
        source,
        owner,
        JMixedLambdaParameterTypes,
        super::at_release(11),
        1,
    );
    super::count_at(
        "class A { Object f = (var a, var b) -> a; }",
        owner,
        JMixedLambdaParameterTypes,
        super::at_release(11),
        0,
    );
}

#[test]
fn bare_default_uses_pattern_switch_feature() {
    let source = "class A { void m(Object o) { switch(o) { case default -> {} } } }";
    for (release, expected) in [(16, 0), (20, 0), (21, 1)] {
        super::count_at(
            source,
            "JStructureCheck",
            JDefaultLabelNotAllowed,
            super::at_release(release),
            expected,
        );
    }
    let mut preview = super::at_release(20);
    preview.java_compiler = vlie_core::JavaVersion(20);
    super::count_at(
        source,
        "JStructureCheck",
        JDefaultLabelNotAllowed,
        preview,
        0,
    );
    preview.java_preview = true;
    super::count_at(
        source,
        "JStructureCheck",
        JDefaultLabelNotAllowed,
        preview,
        1,
    );
    super::count_at(
        "class A { void m(Object o) { switch(o) { case null, default -> {} } } }",
        "JStructureCheck",
        JDefaultLabelNotAllowed,
        super::at_release(21),
        0,
    );
}

#[test]
fn record_component_contextual_modifier_spans_are_exact() {
    for (written, modifier) in [
        ("sealed final", "sealed"),
        ("non-sealed final", "non-sealed"),
        ("final", "final"),
    ] {
        let source = format!("record R({written} int n) {{}}");
        let diagnostics = super::check(
            &source,
            "JStructureCheck",
            JRecordComponentModifier,
            super::at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            modifier,
            "{source}"
        );
    }
    for source in [
        "record R(int n) {}",
        "record R(@A int n) {}",
        "record R(int... xs) {}",
    ] {
        super::count_at(
            source,
            "JStructureCheck",
            JRecordComponentModifier,
            super::at_release(22),
            0,
        );
    }
}

#[test]
fn parameterized_var_signatures_leave_the_restriction_to_attribution() {
    use vlie_core::{FileId, Language};
    use vlie_parser_java::parse_java_raw;
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::{ParseMode, SyntaxNode};
    use vlie_syntax_check_java::all_checks;
    use vlie_syntax_kind::SyntaxKind;

    let owner = all_checks()
        .iter()
        .find(|check| check.name() == "JStructureCheck")
        .expect("registered structure check");
    for (before, after) in [
        ("class A{", " field;}"),
        ("class A{void m(", " parameter){}}"),
        ("class A{A(", " parameter){}}"),
    ] {
        for (written, parameterized) in [("var", false), ("var<String>", true)] {
            let source = format!("{before}{written}{after}");
            let parse = parse_java_raw(&source, ParseMode::Full);
            let root = SyntaxNode::new_root(parse.green().clone());
            let ty = root
                .descendants()
                .find(|node| node.kind() == SyntaxKind::VAR_TYPE)
                .expect("the declaration preserves the var type node");
            assert_eq!(ty.text().to_string(), written, "{source}");
            assert_eq!(
                ty.children()
                    .any(|node| node.kind() == SyntaxKind::TYPE_ARG_LIST),
                parameterized,
                "{source}"
            );
            let parents = ParentMap::build(&root);
            for release in [9, 10, 22] {
                let diagnostics = run_checks(
                    &root,
                    &parents,
                    FileId::new(0),
                    Language::Java,
                    std::slice::from_ref(owner),
                    super::at_release(release),
                );
                let expected = release >= 10 && !parameterized;
                assert_eq!(
                    diagnostics.len(),
                    usize::from(expected),
                    "{source} at {release}: {diagnostics:?}"
                );
                if expected {
                    assert_eq!(diagnostics[0].kind, JRestrictedTypeNotAllowed, "{source}");
                    assert_eq!(diagnostics[0].range, ty.text_range(), "{source}");
                    assert_eq!(
                        diagnostics[0].reported_at(),
                        ty.text_range().start(),
                        "{source}"
                    );
                }
            }
        }
    }
}

#[test]
fn anonymous_and_enum_constant_bodies_cannot_declare_named_constructors() {
    for (source, expected) in [
        (
            "class A { Object x = new Object() { A() {} }; }",
            &["A"][..],
        ),
        ("enum E { X { E() {} }; }", &["E"][..]),
        ("enum E { X; E() {} }", &[][..]),
        (
            "class A { Object x = new Object() { void A() {} }; }",
            &[][..],
        ),
    ] {
        let diagnostics = super::check(
            source,
            "JStructureCheck",
            JInvalidMethodDeclaration,
            super::at_release(22),
        );
        let actual: Vec<_> = diagnostics.iter().map(|d| &source[d.range]).collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn mixed_lambda_parameter_diagnostics_are_independent_of_parameter_order() {
    // A three-parameter lambda has one parameter style only. Before Java
    // 10, `var` is a written class type, so it belongs with explicit types.
    for release in [8, 10, 11, 22] {
        for mut combination in 0..3usize.pow(3) {
            let mut params = Vec::new();
            let mut styles = Vec::new();
            for name in ["a", "b", "c"] {
                let (prefix, style) = match combination % 3 {
                    0 => ("", 0),
                    1 => ("String ", 1),
                    _ => ("var ", if release < 10 { 1 } else { 2 }),
                };
                combination /= 3;
                params.push(format!("{prefix}{name}"));
                styles.push(style);
            }
            let parameters = format!("({})", params.join(", "));
            let source = format!("class A {{ Object f = {parameters} -> a; }}");
            let expected = styles.iter().any(|&style| style != styles[0]);
            let diagnostics = super::check(
                &source,
                "MixedLambdaParameterTypes",
                JMixedLambdaParameterTypes,
                super::at_release(release),
            );
            assert_eq!(
                diagnostics.len(),
                usize::from(expected),
                "{source}, Java {release}"
            );
            if expected {
                assert_eq!(
                    source[diagnostics[0].range].trim(),
                    parameters,
                    "Java {release}"
                );
            }
        }
    }
}
