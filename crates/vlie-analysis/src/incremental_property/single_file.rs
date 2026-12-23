// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One-step edits of one file, with the unchanged files it depends on.

use vlie_common::Language;

use super::{assert_java_edit, target_edit};

#[test]
fn body_edit() {
    assert_java_edit(
        "body edit",
        "class A { int f() { return 1; } }",
        "class A { int f() { int x = 2; return x; } }",
    );
}

#[test]
fn final_local_loses_its_constant() {
    // The loop condition reads the local through the body's declarations,
    // so the edit that makes it mutable must reach 14.22's verdict.
    let (constant, mutable) = assert_java_edit(
        "final local loses its constant",
        "class A { int f() { final boolean go = true; while (go) { } return 1; } }",
        "class A { int f() { boolean go = true; while (go) { } return 1; } }",
    );
    assert_ne!(constant, mutable, "the edit changes what 14.22 judges");
}

#[test]
fn extends_clause_change() {
    assert_java_edit(
        "extends change",
        "class P { int v() { return 1; } } class Q {} \
             class C extends P { int u() { return v(); } }",
        "class P { int v() { return 1; } } class Q {} \
             class C extends Q { int u() { return v(); } }",
    );
}

#[test]
fn method_added() {
    assert_java_edit(
        "method added",
        "class A { int f() { return g(); } }",
        "class A { int f() { return g(); } int g() { return 1; } }",
    );
}

#[test]
fn method_removed() {
    assert_java_edit(
        "method removed",
        "class A { int f() { return g(); } int g() { return 1; } }",
        "class A { int f() { return g(); } }",
    );
}

#[test]
fn signature_changed() {
    assert_java_edit(
        "signature changed",
        "class A { int g(int x) { return x; } int f() { return g(1); } }",
        "class A { int g(String x) { return 0; } int f() { return g(1); } }",
    );
}

#[test]
fn field_type_changed() {
    assert_java_edit(
        "field type changed",
        "class A { int v = 1; int f() { return v; } }",
        "class A { String v = \"s\"; int f() { return v; } }",
    );
}

#[test]
fn same_name_binding_changes_site() {
    let (before, after) = target_edit(
        "binding",
        Language::Java,
        "class A { int f() { int x = 1; return x; } }",
        "class A { int f() { int spare = 0; int x = 1; return x; } }",
        &[],
    );
    let site = |lines: Vec<String>| {
        lines
            .into_iter()
            .find(|line| line.starts_with("lookup Value x local x@"))
            .expect("target of x")
    };
    assert_ne!(site(before), site(after));
}

#[test]
fn explicit_import_changes_owner() {
    let (before, after) = target_edit(
        "import",
        Language::Java,
        "import p.Box; class A { void f() { Box.use(); } }",
        "import q.Box; class A { void f() { Box.use(); } }",
        &[
            "package p; public class Box {}",
            "package q; public class Box {}",
        ],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("lookup Type Box type p.Box"))
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("visible Type Box type q.Box"))
    );
}

#[test]
fn class_initializer_changes_parameter() {
    let (before, after) = target_edit(
        "initializer",
        Language::Kotlin,
        "class C(seed: Int) { val n = seed }",
        "class C(other: Int) { val n = seed }",
        &[],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("lookup Value seed local seed@") && s.contains("ClassInit"))
    );
    assert!(after.iter().any(|s| s == "lookup Value seed  / "));
}

#[test]
fn script_changes_declaration_order() {
    let (before, after) = target_edit(
        "script",
        Language::KotlinScript,
        "val seed = 1\nfun helper() = seed\nfun read() = helper()",
        "fun helper() = seed\nval seed = 2\nfun read() = helper()",
        &[],
    );
    for (observations, index) in [(before, 0), (after, 1)] {
        assert!(
            observations
                .iter()
                .any(|s| s.starts_with("lookup Value seed script property")
                    && s.ends_with(&format!("#{index}")))
        );
        assert!(
            observations
                .iter()
                .any(|s| s.starts_with("visible Value helper item"))
        );
    }
}
