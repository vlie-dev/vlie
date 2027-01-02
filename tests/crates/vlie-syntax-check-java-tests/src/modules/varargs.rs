// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    direct_visit, offset_of, parse_root, raw, run_check, run_check_all, run_on_root, slice,
};

const POLLUTION_CHECK: &str = "JPossibleHeapPollutionVarargs";
const REDUNDANT_CHECK: &str = "JRedundantSafeVarargs";
const INVALID_CHECK: &str = "JSafeVarargsOnInvalidMethod";
const POLLUTION: DiagnosticKind = DiagnosticKind::PossibleHeapPollutionVarargs;
const REDUNDANT: DiagnosticKind = DiagnosticKind::RedundantSafeVarargs;
const NON_VARARGS: DiagnosticKind = DiagnosticKind::SafeVarargsOnNonVarargs;
const OVERRIDABLE: DiagnosticKind = DiagnosticKind::SafeVarargsOnOverridableMethod;
const ON_RECORD_COMP: DiagnosticKind = DiagnosticKind::SafeVarargsOnRecordComponent;

#[test]
fn qualified_java_lang_safe_varargs_and_after_type_params_on_methods_constructors_records() {
    for clean in [
        "class A<T> { @java.lang.SafeVarargs final void m(T... a) {} }",
        "class A<T> { @java.lang.SafeVarargs A(T... a) {} }",
        "class A { final <T> @SafeVarargs void m(T... a) {} }",
        "class A { static <T> @java.lang.SafeVarargs void m(T... a) {} }",
    ] {
        assert!(
            run_check(clean, POLLUTION_CHECK, POLLUTION, TargetVersions::default()).is_empty(),
            "{clean}"
        );
        assert!(
            run_check(clean, REDUNDANT_CHECK, REDUNDANT, TargetVersions::default()).is_empty(),
            "{clean}"
        );
        assert!(
            run_check_all(clean, INVALID_CHECK, NON_VARARGS, TargetVersions::default()).is_empty(),
            "{clean}"
        );
    }

    for (source, anchor) in [
        (
            "class A { @java.lang.SafeVarargs final void m(String... a) {} }",
            "m",
        ),
        ("class A { @java.lang.SafeVarargs A(String... a) {} }", "A("),
        (
            "class A { final <T> @SafeVarargs void m(String... a) {} }",
            "m",
        ),
    ] {
        let diags = run_check(
            source,
            REDUNDANT_CHECK,
            REDUNDANT,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(source, diags[0].range),
            anchor.trim_end_matches('('),
            "{source}"
        );
    }

    for (source, expected_code, anchor) in [
        (
            "class A<T> { @java.lang.SafeVarargs void m(T... a) {} }",
            OVERRIDABLE,
            "m",
        ),
        (
            "class A { <T> @SafeVarargs void m(T... a) {} }",
            OVERRIDABLE,
            "m",
        ),
        (
            "class A { @java.lang.SafeVarargs final void m(String a) {} }",
            NON_VARARGS,
            "m",
        ),
        (
            "class A { @java.lang.SafeVarargs A(String a) {} }",
            NON_VARARGS,
            "A(",
        ),
        (
            "record R(@java.lang.SafeVarargs String... a) {}",
            ON_RECORD_COMP,
            "@java.lang.SafeVarargs",
        ),
    ] {
        let diags = run_check_all(
            source,
            INVALID_CHECK,
            expected_code,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_code, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            anchor.trim_end_matches('('),
            "{source}"
        );
    }
}

#[test]
fn non_java_lang_safe_varargs_annotation_is_ignored_by_all_varargs_checks() {
    let other_method = "class A<T> { @other.SafeVarargs final void m(T... a) {} }";
    assert_eq!(
        run_check(
            other_method,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default()
        )
        .len(),
        1
    );
    assert!(
        run_check(
            other_method,
            REDUNDANT_CHECK,
            REDUNDANT,
            TargetVersions::default()
        )
        .is_empty()
    );
    assert!(
        run_check_all(
            other_method,
            INVALID_CHECK,
            NON_VARARGS,
            TargetVersions::default()
        )
        .is_empty()
    );

    let other_record = "record R(@other.SafeVarargs String... a) {}";
    assert!(
        run_check_all(
            other_record,
            INVALID_CHECK,
            ON_RECORD_COMP,
            TargetVersions::default()
        )
        .is_empty()
    );
}

#[test]
fn constructor_varargs_checks_handle_qualified_receiver_and_first_formal_anchor() {
    for (source, anchor) in [
        ("class A<T> { A(T... args) {} }", "args"),
        ("class A<T> { A(int first, T... args) {} }", "first"),
        (
            concat!(
                "class Outer<T> { class Inner { ",
                "Inner(Outer<T> Outer.this, int first, T... args) {} } }"
            ),
            "first",
        ),
        (
            "class Outer<T> { class Inner { Inner(Outer<T> Outer.this, T... args) {} } }",
            "args",
        ),
    ] {
        let diags = run_check(
            source,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), anchor, "{source}");
        assert_eq!(
            diags[0].range.start(),
            offset_of(source, anchor),
            "{source}"
        );
    }

    let redundant_ctor = "class A { @SafeVarargs A(String... args) {} }";
    let diags = run_check(
        redundant_ctor,
        REDUNDANT_CHECK,
        REDUNDANT,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(redundant_ctor, diags[0].range), "A");
    assert_eq!(diags[0].range.start(), offset_of(redundant_ctor, "A("));

    let non_varargs_ctor = "class A { @SafeVarargs A(String args) {} }";
    let diags = run_check_all(
        non_varargs_ctor,
        INVALID_CHECK,
        NON_VARARGS,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, NON_VARARGS);
    assert_eq!(slice(non_varargs_ctor, diags[0].range), "A");
}

#[test]
fn annotated_unbounded_wildcard_is_reifiable_while_bounded_wildcard_is_not() {
    let unannotated_call = "class A { void m(List<@Ann ?>... a) {} }";
    assert!(
        run_check(
            unannotated_call,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default()
        )
        .is_empty()
    );

    let redundant = "class A { @SafeVarargs final void m(List<@Ann ?>... a) {} }";
    let diags = run_check(
        redundant,
        REDUNDANT_CHECK,
        REDUNDANT,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(redundant, diags[0].range), "m");

    let bounded = "class A { void m(List<@Ann ? extends Number>... a) {} }";
    let diags = run_check(
        bounded,
        POLLUTION_CHECK,
        POLLUTION,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(bounded, diags[0].range), "a");
}

#[test]
fn type_variable_scope_stops_at_static_boundaries_and_inherits_through_inner_classes() {
    for stopped in [
        "class A<T> { static void m(T... a) {} }",
        "class A<T> { static class B { void m(T... a) {} } }",
        "class A<T> { interface I { default void m(T... a) {} } }",
        "interface I<T> { class B { void m(T... a) {} } }",
        "class A<T> { enum E { X; void m(T... a) {} } }",
        "class A<T> { record R() { void m(T... a) {} } }",
        "class A<T> { static { class Local { void m(T... a) {} } } }",
        "class A<T> { static void outer() { class Local { void m(T... a) {} } } }",
    ] {
        let diags = run_check(
            stopped,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{stopped}: {diags:?}");
    }

    let static_redundant = "class A<T> { @SafeVarargs static void m(T... a) {} }";
    assert_eq!(
        run_check(
            static_redundant,
            REDUNDANT_CHECK,
            REDUNDANT,
            TargetVersions::default()
        )
        .len(),
        1
    );

    for in_scope in [
        "class A<U> { static <T> void m(T... a) {} }",
        "class A<T> { class B { class C { void m(T... a) {} } } }",
        "class A<T> { { class Local { void m(T... a) {} } } }",
        "interface I<U> { default void m(U... a) {} }",
        "record R<U>() { void m(U... a) {} }",
    ] {
        let diags = run_check(
            in_scope,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{in_scope}: {diags:?}");
    }

    let outer_method = concat!(
        "class A<T> { <U> void outer() { ",
        "class Local { void m(T... a) {} void n(U... b) {} } } }"
    );
    let diags = run_check(
        outer_method,
        POLLUTION_CHECK,
        POLLUTION,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 2, "{diags:?}");

    let outer_ctor = concat!(
        "class A<T> { <U> A() { ",
        "class Local { void m(T... a) {} void n(U... b) {} } ",
        "Object o = new Object() { void p(U... c) {} }; } }"
    );
    let diags = run_check(
        outer_ctor,
        POLLUTION_CHECK,
        POLLUTION,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 3, "{diags:?}");
    let spans: Vec<&str> = diags.iter().map(|d| slice(outer_ctor, d.range)).collect();
    assert_eq!(spans, ["a", "b", "c"]);

    let ctor_static_method = "class A { <U> A() { class Local { static void m(U... a) {} } } }";
    assert!(
        run_check(
            ctor_static_method,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn reifiability_distinguishes_qualified_multi_arg_nested_multidim_and_empty_type_args() {
    for reifiable_src in [
        "class A<T> { void m(pkg.T... a) {} }",
        "class A { void m(Map<?, ?>... a) {} }",
        "class A { void m(Outer<?>.Inner... a) {} }",
        "class A { void m(String[][]... a) {} }",
        "class A { void m(int[][]... a) {} }",
        "class A { void m(List<?>[][]... a) {} }",
    ] {
        let diags = run_check(
            reifiable_src,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{reifiable_src}: {diags:?}");
    }

    for non_reifiable_src in [
        "class A { void m(Map<?, String>... a) {} }",
        "class A { void m(Map<String, ?>... a) {} }",
        "class A { void m(Outer<String>.Inner... a) {} }",
        "class A { void m(Outer.Inner<String>... a) {} }",
        "class A<T> { void m(T[][]... a) {} }",
        "class A { void m(List<String>[][]... a) {} }",
    ] {
        let diags = run_check(
            non_reifiable_src,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{non_reifiable_src}: {diags:?}");
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::METHOD_DECL));
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "m");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::PARAM_LIST));
    builder.token(raw(SyntaxKind::L_PAREN), "(");
    builder.start_node(raw(SyntaxKind::PARAM));
    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
    builder.start_node(raw(SyntaxKind::NAME_REF));
    builder.token(raw(SyntaxKind::IDENT), "List");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::TYPE_ARG_LIST));
    builder.token(raw(SyntaxKind::LT), "<");
    builder.token(raw(SyntaxKind::GT), ">");
    builder.finish_node();
    builder.finish_node();
    builder.token(raw(SyntaxKind::ELLIPSIS), "...");
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "a");
    builder.finish_node();
    builder.finish_node();
    builder.token(raw(SyntaxKind::R_PAREN), ")");
    builder.finish_node();
    builder.finish_node();
    let empty_args = SyntaxNode::new_root(builder.finish());
    assert!(
        run_on_root(
            &empty_args,
            POLLUTION_CHECK,
            POLLUTION,
            TargetVersions::default()
        )
        .is_empty()
    );
}

#[test]
fn safe_varargs_on_invalid_method_exact_ranges_record_components_and_unrelated_visits() {
    let overridable = "class A { @SafeVarargs void target(String... a) {} }";
    let diags = run_check_all(
        overridable,
        INVALID_CHECK,
        OVERRIDABLE,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, OVERRIDABLE);
    assert_eq!(slice(overridable, diags[0].range), "target");
    assert_eq!(diags[0].range.start(), offset_of(overridable, "target"));

    let non_varargs = "class A { @SafeVarargs static void target(String a) {} }";
    let diags = run_check_all(
        non_varargs,
        INVALID_CHECK,
        NON_VARARGS,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, NON_VARARGS);
    assert_eq!(slice(non_varargs, diags[0].range), "target");

    let non_varargs_comp = "record R(@SafeVarargs String a) {}";
    let diags = run_check_all(
        non_varargs_comp,
        INVALID_CHECK,
        ON_RECORD_COMP,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, ON_RECORD_COMP);
    assert_eq!(
        slice(non_varargs_comp, diags[0].range).trim(),
        "@SafeVarargs"
    );

    let other_comp_ann = "record R(@Deprecated String... a) {}";
    assert!(
        run_check_all(
            other_comp_ann,
            INVALID_CHECK,
            ON_RECORD_COMP,
            TargetVersions::default()
        )
        .is_empty()
    );

    let root = parse_root("class A { @SafeVarargs int field; void m(int p) {} }");
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::PARAM,
        SyntaxKind::ANNOTATION,
    ] {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        assert!(direct_visit(&node, &root, POLLUTION_CHECK, POLLUTION).is_empty());
        assert!(direct_visit(&node, &root, REDUNDANT_CHECK, REDUNDANT).is_empty());
        assert!(direct_visit(&node, &root, INVALID_CHECK, NON_VARARGS).is_empty());
    }
}
