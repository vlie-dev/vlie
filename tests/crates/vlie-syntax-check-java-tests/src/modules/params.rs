// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, parse_root, run_check, run_on_root, slice};

const NOT_LAST_CHECK: &str = "VarargNotLastParameter";
const MULTIPLE_CHECK: &str = "MultipleVarargParameters";
const NOT_LAST: DiagnosticKind = DiagnosticKind::JVarargNotLastParameter;
const MULTIPLE: DiagnosticKind = DiagnosticKind::JMultipleVarargParameters;

#[test]
fn constructor_varargs_order_and_multiplicity_report_exact_ranges() {
    let not_last = "class A { A(int... a, int b) {} }";
    let root = parse_root(not_last);
    let first_param = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM)
        .expect("first constructor param");
    let order = run_on_root(&root, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default());
    let mult = run_on_root(&root, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert_eq!(order.len(), 1, "{order:?}");
    assert_eq!(order[0].range, first_param.text_range());
    assert_eq!(slice(not_last, order[0].range).trim(), "int... a");
    assert!(mult.is_empty(), "{mult:?}");

    let dup = "class A { A(int... a, int... b) {} }";
    let root = parse_root(dup);
    let param_list = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)
        .expect("constructor param list");
    let order = run_on_root(&root, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default());
    let mult = run_on_root(&root, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert!(order.is_empty(), "{order:?}");
    assert_eq!(mult.len(), 1, "{mult:?}");
    assert_eq!(mult[0].range, param_list.text_range());
    assert_eq!(slice(dup, mult[0].range).trim(), "(int... a, int... b)");

    let valid = "class A { A(int a, int... b) {} }";
    assert!(run_check(valid, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default()).is_empty());
    assert!(run_check(valid, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default()).is_empty());
}

#[test]
fn record_component_varargs_order_and_multiplicity_regression() {
    let not_last = "record R(int... a, int b) {}";
    let root = parse_root(not_last);
    let first_comp = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::RECORD_COMPONENT)
        .expect("first record component");
    let order = run_on_root(&root, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default());
    let mult = run_on_root(&root, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert_eq!(order.len(), 1, "{order:?}");
    assert_eq!(order[0].range, first_comp.text_range());
    assert_eq!(slice(not_last, order[0].range).trim(), "int... a");
    assert!(mult.is_empty(), "{mult:?}");

    let dup = "record R(int... a, int... b) {}";
    let root = parse_root(dup);
    let param_list = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)
        .expect("record param list");
    let order = run_on_root(&root, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default());
    let mult = run_on_root(&root, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert!(order.is_empty(), "{order:?}");
    assert_eq!(mult.len(), 1, "{mult:?}");
    assert_eq!(mult[0].range, param_list.text_range());
    assert_eq!(slice(dup, mult[0].range).trim(), "(int... a, int... b)");

    let mixed = "record R(int... a, int b, int... c) {}";
    let order = run_check(mixed, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default());
    let mult = run_check(mixed, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert_eq!(order.len(), 1, "{order:?}");
    assert_eq!(slice(mixed, order[0].range).trim(), "int... a");
    assert_eq!(mult.len(), 1, "{mult:?}");

    for valid in [
        "record R(int a, int... b) {}",
        "record R(String... a) {}",
        "record R() {}",
    ] {
        assert!(
            run_check(valid, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default()).is_empty(),
            "{valid}"
        );
        assert!(
            run_check(valid, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default()).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn all_varargs_and_mixed_three_plus_varargs_respect_last_fixed_boundary() {
    let all_two = "class A { void m(int... a, String... b) {} }";
    assert!(run_check(all_two, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default()).is_empty());
    let mult = run_check(all_two, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default());
    assert_eq!(mult.len(), 1, "{mult:?}");
    assert_eq!(
        slice(all_two, mult[0].range).trim(),
        "(int... a, String... b)"
    );

    let all_three = "class A { void m(int... a, String... b, long... c) {} }";
    assert!(
        run_check(
            all_three,
            NOT_LAST_CHECK,
            NOT_LAST,
            TargetVersions::default()
        )
        .is_empty()
    );
    let mult = run_check(
        all_three,
        MULTIPLE_CHECK,
        MULTIPLE,
        TargetVersions::default(),
    );
    assert_eq!(mult.len(), 1, "{mult:?}");

    let mixed_trailing_vararg = "class A { void m(int... a, int b, int... c) {} }";
    let order = run_check(
        mixed_trailing_vararg,
        NOT_LAST_CHECK,
        NOT_LAST,
        TargetVersions::default(),
    );
    let mult = run_check(
        mixed_trailing_vararg,
        MULTIPLE_CHECK,
        MULTIPLE,
        TargetVersions::default(),
    );
    assert_eq!(order.len(), 1, "{order:?}");
    assert_eq!(
        slice(mixed_trailing_vararg, order[0].range).trim(),
        "int... a"
    );
    assert_eq!(mult.len(), 1, "{mult:?}");

    let interleaved = "class A { void m(int... a, int b, int... c, int d) {} }";
    let order = run_check(
        interleaved,
        NOT_LAST_CHECK,
        NOT_LAST,
        TargetVersions::default(),
    );
    let mult = run_check(
        interleaved,
        MULTIPLE_CHECK,
        MULTIPLE,
        TargetVersions::default(),
    );
    let spans: Vec<_> = order
        .iter()
        .map(|d| slice(interleaved, d.range).trim())
        .collect();
    assert_eq!(spans, ["int... a", "int... c"], "{order:?}");
    assert_eq!(mult.len(), 1, "{mult:?}");

    let three_before_fixed = "class A { void m(int... a, int... b, int... c, int d) {} }";
    let order = run_check(
        three_before_fixed,
        NOT_LAST_CHECK,
        NOT_LAST,
        TargetVersions::default(),
    );
    let mult = run_check(
        three_before_fixed,
        MULTIPLE_CHECK,
        MULTIPLE,
        TargetVersions::default(),
    );
    let spans: Vec<_> = order
        .iter()
        .map(|d| slice(three_before_fixed, d.range).trim())
        .collect();
    assert_eq!(spans, ["int... a", "int... b", "int... c"], "{order:?}");
    assert_eq!(mult.len(), 1, "{mult:?}");
}

#[test]
fn empty_single_vararg_and_receiver_parameters_behave_accurately() {
    for valid in [
        "class A { void m() {} }",
        "class A { A() {} }",
        "class A { void m(int... a) {} }",
        "class A { A(int... a) {} }",
        "class A { void m(A this, int... a) {} }",
        "class A { class B { B(A A.this, int... a) {} } }",
    ] {
        assert!(
            run_check(valid, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default()).is_empty(),
            "{valid}"
        );
        assert!(
            run_check(valid, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default()).is_empty(),
            "{valid}"
        );
    }

    let receiver_bad = "class A { void m(A this, int... a, int b) {} }";
    let order = run_check(
        receiver_bad,
        NOT_LAST_CHECK,
        NOT_LAST,
        TargetVersions::default(),
    );
    assert_eq!(order.len(), 1, "{order:?}");
    assert_eq!(slice(receiver_bad, order[0].range).trim(), "int... a");
    assert!(
        run_check(
            receiver_bad,
            MULTIPLE_CHECK,
            MULTIPLE,
            TargetVersions::default()
        )
        .is_empty()
    );
}

#[test]
fn lambda_detached_param_list_and_unrelated_kinds_emit_nothing() {
    let lambda = "class A { Object f = (int... a, int b) -> a; }";
    assert!(run_check(lambda, NOT_LAST_CHECK, NOT_LAST, TargetVersions::default()).is_empty());
    assert!(run_check(lambda, MULTIPLE_CHECK, MULTIPLE, TargetVersions::default()).is_empty());

    let parsed = parse_root("class A { void m(int... a, int b, int... c) {} }");
    let param_list = parsed
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)
        .expect("param list");
    let detached = SyntaxNode::new_root(param_list.green().to_owned());
    assert!(
        run_on_root(
            &detached,
            NOT_LAST_CHECK,
            NOT_LAST,
            TargetVersions::default()
        )
        .is_empty()
    );
    assert!(
        run_on_root(
            &detached,
            MULTIPLE_CHECK,
            MULTIPLE,
            TargetVersions::default()
        )
        .is_empty()
    );

    for kind in [SyntaxKind::METHOD_DECL, SyntaxKind::PARAM] {
        let node = parsed
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("target node");
        assert!(direct_visit(&node, &parsed, NOT_LAST_CHECK, NOT_LAST).is_empty());
        assert!(direct_visit(&node, &parsed, MULTIPLE_CHECK, MULTIPLE).is_empty());
    }
}
