// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-8778: signature help shows the instantiated signature.

use rowan::TextSize;
use vlie_common::Language;
use vlie_salsa::TestDb;

use super::signature_help;

/// The labels of the help at the `|` in `text`.
fn labels(language: Language, text: &str) -> Vec<String> {
    let offset = TextSize::from(text.find('|').unwrap() as u32);
    let text = text.replace('|', "");
    let mut db = TestDb::new();
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, offset);
    let mut labels: Vec<String> = help
        .into_iter()
        .flat_map(|h| h.signatures)
        .map(|s| s.label)
        .collect();
    labels.sort();
    labels
}

fn check(language: Language, cases: &[(&str, &[&str])]) {
    for (text, expected) in cases {
        assert_eq!(labels(language, text), *expected, "{text}");
    }
}

#[test]
fn java_receiver_type_arguments_replace_the_class_parameters() {
    let lib = "class S {} class List<E> { void add(E e) {} void add(int i, E e) {} E[] all(E... e) { return e; } }\n";
    let cases: [(&str, &[&str]); 7] = [
        (
            "class A { void f(List<S> xs) { xs.add(|) } }",
            &["add(S e)", "add(int i, S e)"],
        ),
        (
            "class A { void f(List<S> xs, S s) { xs.add(s|); } }",
            &["add(S e)", "add(int i, S e)"],
        ),
        (
            "class A { void f(List<List<S>> xs) { xs.all(|); } }",
            &["all(List<S>[] e)"],
        ),
        (
            "class B extends List<S> { void f() { add(|); } }",
            &["add(S e)", "add(int i, S e)"],
        ),
        (
            "class A { void f() { new List<S>().add(|); } }",
            &["add(S e)", "add(int i, S e)"],
        ),
        // Nothing decides `E`, so the declared form stays.
        (
            "class A { void f(List<?> xs) { xs.add(|); } }",
            &["add(E e)", "add(int i, E e)"],
        ),
        (
            "class A { void f(List xs) { xs.add(|); } }",
            &["add(E e)", "add(int i, E e)"],
        ),
    ];
    let cases = cases.map(|(text, expected)| (format!("{lib}{text}"), expected));
    check(
        Language::Java,
        &cases
            .iter()
            .map(|(t, e)| (t.as_str(), *e))
            .collect::<Vec<_>>(),
    );
}

#[test]
fn java_method_type_arguments_come_from_the_call() {
    check(
        Language::Java,
        &[
            (
                "class S {} class A { static <T> void two(T a, T b) {} void f(S s) { two(s, s|); } }",
                &["two(S a, S b)"],
            ),
            (
                "class S {} class A { static <T> void two(T a, T b) {} void f() { A.<S>two(|); } }",
                &["two(S a, S b)"],
            ),
            (
                "class S {} class A { static <T> void two(T a, T b) {} void f() { two(|); } }",
                &["two(T a, T b)"],
            ),
            (
                "class S {} class Box<T> { Box(T a) {} } class A { void f() { new Box<S>(|); } }",
                &["Box(S a)"],
            ),
        ],
    );
}

#[test]
fn kotlin_receiver_and_call_type_arguments() {
    check(
        Language::Kotlin,
        &[
            (
                "class S\nclass L<E> { fun add(e: E) {} }\nfun f(l: L<S>) { l.add(|) }",
                &["add(e: S)"],
            ),
            (
                "class S\nclass L<T>\nfun <T, R> L<T>.map(f: (T) -> R): L<R> = TODO()\nfun g(l: L<S>) { l.map(|) }",
                &["map(f: (S) -> R)"],
            ),
            (
                "class S\nclass L<T>\nclass M<X> : L<X>()\nfun <T> L<T>.has(e: T) {}\nfun g(l: M<S>) { l.has(|) }",
                &["has(e: S)"],
            ),
            (
                "class S\nfun <T> T.same(other: T) {}\nfun g(s: S) { s.same(|) }",
                &["same(other: S)"],
            ),
            (
                "class S\nfun <T> two(a: T, b: T?) {}\nfun g(s: S) { two(s, null|) }",
                &["two(a: S, b: S?)"],
            ),
            (
                "class S\nfun <T> one(a: T) {}\nfun g() { one<S>(|) }",
                &["one(a: S)"],
            ),
        ],
    );
}

/// REQ-8778: a library extension reads its type arguments from the receiver,
/// before and after its arguments are written.
#[test]
fn kotlin_library_extension_takes_the_receiver_element_type() {
    let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    for (text, expected) in [
        (
            "fun f() { listOf<Int>().map(|) }",
            &["map(transform: (Int) -> R)"][..],
        ),
        (
            "fun f(l: List<Int>) { l.map { it }.filter(|) }",
            &["filter(predicate: (Int) -> Boolean)"],
        ),
        (
            "fun f(l: List<Int>) { l.plusElement(|) }",
            &["plusElement(element: Int)", "plusElement(element: Int)"],
        ),
    ] {
        let offset = TextSize::from(text.find('|').unwrap() as u32);
        let mut db = TestDb::new();
        let jars = vec![vlie_salsa::JarEntry::new(stdlib.clone(), [84; 16])].into();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let file = db.add_kotlin(&text.replace('|', "")).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, offset).unwrap();
        let labels: Vec<_> = help.signatures.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, expected, "{text}");
    }
}
