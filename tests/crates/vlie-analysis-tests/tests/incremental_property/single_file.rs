// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One-step edits of one file, with the unchanged files it depends on.

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;

use super::{
    Step, assert_files_edit, assert_incremental_matches_fresh, assert_java_edit, target_edit,
};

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

/// An edit of the file that declares an operator changes the function each
/// use in another file calls: another overload, none once it isn't an
/// operator, and none once two apply.
#[test]
fn operator_declaration_edit_reaches_its_uses() {
    let selected = |name: &str, before: &str, after: &str| {
        let uses = "fun use(a: V, b: Sub) { var v = a\n v + b\n v < b\n v[1]\n v[1] = b\n v += b }";
        let (before, after) = assert_files_edit(
            name,
            &[("src/V.kt", before), ("src/Use.kt", uses)],
            &[("src/V.kt", after), ("src/Use.kt", uses)],
        );
        [before, after].map(|observed| {
            observed
                .iter()
                .filter(|s| s.starts_with("call ") || s.starts_with("operator "))
                .filter_map(|s| s.split_once(": fn "))
                .map(|(_, function)| function.to_owned())
                .collect::<Vec<_>>()
        })
    };
    let class =
        |members: &str| format!("interface I\nopen class V {{ {members} }}\nclass Sub : V(), I");
    let functions = |names: &[(&str, usize)]| {
        names
            .iter()
            .map(|(owner, index)| format!("{owner}#{index}"))
            .collect::<Vec<_>>()
    };
    let member = |index| ("V@Source(src/V.kt)", index);
    let operators = "operator fun plus(o: V): V = o; operator fun compareTo(o: V): Int = 0; \
                     operator fun get(i: Int): V = this; operator fun set(i: Int, v: V) {}";
    let [all, overloaded] = selected(
        "a more specific overload",
        &class(operators),
        &class(&format!("{operators}; operator fun plus(o: Sub): V = o")),
    );
    // The calls of `+`, `[1]` come first, then `<`, `[1] =` and `+=`.
    assert_eq!(all, functions(&[0, 2, 1, 3, 0].map(member)));
    assert_eq!(overloaded, functions(&[4, 2, 1, 3, 4].map(member)));

    let [_, ordinary] = selected(
        "no operator any more",
        &class(operators),
        &class(&operators.replace("operator ", "")),
    );
    assert_eq!(ordinary, functions(&[]));

    let [_, ambiguous] = selected(
        "two that apply",
        &class(operators),
        &class(&operators.replace(
            "operator fun plus(o: V): V = o;",
            "operator fun plus(o: V): V = o; operator fun plus(o: I): V = this;",
        )),
    );
    // `V` and `I` are unrelated, so neither overload of `plus` is chosen.
    assert_eq!(ambiguous, functions(&[3, 2, 4].map(member)));
}

/// The override table and the supertype members it is built from are
/// memoized, so an edit of a supertype's argument or signature has to reach
/// the override diagnostics of another file.
#[test]
fn kotlin_override_table_follows_its_supertypes() {
    let interface = "class A\nclass B\ninterface Sink<T> {\n    fun take(value: T)\n}\n";
    let widened = "class A\nclass B\ninterface Sink<T> {\n    fun take(value: T, more: T)\n}\n";
    let over_a = "class Impl : Sink<A> {\n    override fun take(value: A) {}\n}\n";
    let over_b = "class Impl : Sink<B> {\n    override fun take(value: A) {}\n}\n";
    let (sink, implementation) = ("src/Sink.kt", "src/Impl.kt");
    let states = assert_incremental_matches_fresh(
        "override table",
        &[(sink, interface), (implementation, over_a)],
        &[
            Step::Edit(implementation, over_b),
            Step::Edit(implementation, over_a),
            Step::Edit(sink, widened),
        ],
    );
    let reported: Vec<bool> = states
        .iter()
        .map(|state| {
            state[implementation]
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KNothingToOverride)
        })
        .collect();
    assert_eq!(
        reported,
        [false, true, false, true],
        "each edit changes whether the member overrides"
    );
}

/// The intermediate observable distinguishes supertype arguments even
/// where both versions are valid and no diagnostic can change.
#[test]
fn rendered_parameterized_supertypes_preserve_arguments() {
    let (before, after) = assert_java_edit(
        "parameterized supertype edit",
        "class Base<T> {} class First {} class Second {} class Leaf extends Base<First> {}",
        "class Base<T> {} class First {} class Second {} class Leaf extends Base<Second> {}",
    );
    let leaf = |observations: Vec<String>| {
        observations
            .into_iter()
            .find(|line| line.starts_with("supers .Leaf "))
            .expect("Leaf's supertype chain")
    };
    assert_ne!(
        leaf(before),
        leaf(after),
        "the supertype's class is unchanged but its type argument changed"
    );
}
