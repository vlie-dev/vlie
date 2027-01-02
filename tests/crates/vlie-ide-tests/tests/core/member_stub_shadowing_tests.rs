// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stubs in a file that gives the name of a built-in class to one of its own:
//! what a signature leaves out depends on the class, not on its spelling.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_test_mocks::TestDb;

use vlie_ide_completion::completion::completion;

/// The text of each stub offered at `|` in `text` for a member `name`.
fn stubs(others: &[(Language, &str)], language: Language, text: &str, name: &str) -> Vec<String> {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_kotlin("package kotlin\nopen class Any\nobject Unit\nclass Int\nclass Boolean");
    for (language, source) in others {
        db.add_file_lang(source, *language);
    }
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let file = db.add_file_lang(&text.replace('|', ""), language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
        .items
        .iter()
        .filter(|item| item.label == name)
        .filter_map(|item| Some(item.stub.as_ref()?.text("")))
        .collect()
}

/// One of those stubs has the declaration `line`.
#[track_caller]
fn declares(others: &[(Language, &str)], language: Language, text: &str, name: &str, line: &str) {
    let stubs = stubs(others, language, text, name);
    let mut lines = stubs.iter().flat_map(|stub| stub.lines());
    assert!(lines.any(|found| found == line), "{line}\n{stubs:#?}");
}

#[test]
fn kotlin_overrides_equals_where_the_file_shadows_any() {
    let base = "package p; public class S { public boolean equals(Object o) { return true; } }";
    for (shadow, line) in [
        ("", "override fun equals(o: Any?): Boolean {"),
        (
            "class Any\n",
            "override fun equals(o: kotlin.Any?): Boolean {",
        ),
        (
            "typealias Any = Int\n",
            "override fun equals(o: kotlin.Any?): Boolean {",
        ),
    ] {
        let text = format!("package q\nimport p.S\n{shadow}class C : S() {{\n    override |\n}}\n");
        declares(&[(Java, base)], Kotlin, &text, "equals", line);
    }
    // A method that takes another class overrides no `Any.equals`.
    let base = "package p; public class S { public boolean equals(Any o) { return true; } }";
    let others = [(Java, base), (Java, "package p; public class Any {}")];
    let text = "package p\nclass C : S() {\n    override |\n}\n";
    declares(
        &others,
        Kotlin,
        text,
        "equals",
        "override fun equals(o: Any): Boolean {",
    );
}

#[test]
fn a_result_of_a_class_named_unit_is_written() {
    let base = "package p\nclass Unit\ninterface S {\n    fun f(): Unit\n    fun g()\n    \
                fun h(): kotlin.Unit\n    fun i(): kotlin.Unit?\n}\n";
    let text = "package p\nclass C : S {\n    override |\n}\n";
    for (name, line) in [
        ("f", "override fun f(): Unit {"),
        ("g", "override fun g() {"),
        ("h", "override fun h() {"),
        ("i", "override fun i(): kotlin.Unit? {"),
    ] {
        declares(&[(Kotlin, base)], Kotlin, text, name, line);
    }
}

#[test]
fn a_bound_of_a_class_named_any_or_object_is_written() {
    let kotlin = "package p\nopen class Any\ninterface S {\n    fun <T : Any?> f(t: T)\n    \
                  fun <T : kotlin.Any?> g(t: T)\n    fun <T : kotlin.Any> h(t: T)\n}\n";
    let text = "package p\nclass C : S {\n    override |\n}\n";
    for (name, line) in [
        ("f", "override fun <T : Any?> f(t: T) {"),
        ("g", "override fun <T> g(t: T) {"),
        ("h", "override fun <T : kotlin.Any> h(t: T) {"),
    ] {
        declares(&[(Kotlin, kotlin)], Kotlin, text, name, line);
    }
    let java = "package p; public interface S { <T extends Object> void f(T t); \
                <T extends java.lang.Object> void g(T t); }";
    let others = [(Java, java), (Java, "package p; public class Object {}")];
    let text = "package p;\nclass C implements S {\n    |\n}\n";
    for (name, line) in [
        ("f", "public <T extends Object> void f(T t) {"),
        ("g", "public <T> void g(T t) {"),
    ] {
        declares(&others, Java, text, name, line);
    }
}

/// Java writes no `kotlin.Unit` for a function without a result.
#[test]
fn java_overrides_an_inferred_unit_function_as_void() {
    let base = "package p\nfun run() {}\nabstract class S {\n    open fun f() = run()\n    \
                open fun g() {}\n}\n";
    let text = "package p;\nclass C extends S {\n    |\n}\n";
    for name in ["f", "g"] {
        assert_eq!(
            stubs(&[(Kotlin, base)], Java, text, name),
            [format!(
                "@Override\npublic void {name}() {{\nsuper.{name}();\n}}"
            )]
        );
    }
}
