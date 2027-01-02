// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-8778: signature help shows the instantiated signature.

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_signature::signature_help;
use vlie_salsa::{ClasspathInput, JarEntry, SourceFile};
use vlie_test_mocks::TestDb;

/// Where the `|` of `text` is, and the text without it.
fn cursor(text: &str) -> (TextSize, String) {
    let offset = TextSize::from(text.find('|').expect("a cursor") as u32);
    (offset, text.replace('|', ""))
}

fn labels_at(db: &TestDb, file: SourceFile, offset: TextSize) -> Vec<String> {
    let mut labels: Vec<String> = signature_help(db.db(), file, offset)
        .into_iter()
        .flat_map(|h| h.signatures)
        .map(|s| s.label)
        .collect();
    labels.sort();
    labels
}

/// The labels of the help at the `|` in `text`, over `jars`.
fn labels_over(language: Language, text: &str, jars: Vec<JarEntry>) -> Vec<String> {
    let (offset, text) = cursor(text);
    let mut db = TestDb::new();
    if !jars.is_empty() {
        let classpath = ClasspathInput::new(db.db(), jars.into());
        db.db_mut().set_classpath(classpath);
    }
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    labels_at(&db, file, offset)
}

/// Checks each `(source, labels)` case, `lib` before the source.
fn check(language: Language, lib: &str, cases: &[(&str, &[&str])]) {
    for (text, expected) in cases {
        let text = format!("{lib}{text}");
        assert_eq!(
            labels_over(language, &text, Vec::new()),
            *expected,
            "{text}"
        );
    }
}

#[test]
fn java_receiver_type_arguments_replace_the_class_parameters() {
    let lib = "class S {} class List<E> { void add(E e) {} void add(int i, E e) {} \
               E[] all(E... e) { return e; } }\n";
    check(
        Language::Java,
        lib,
        &[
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
                &["all(List<S>... e)"],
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
        ],
    );
}

#[test]
fn java_method_and_constructor_type_arguments_come_from_the_call() {
    check(
        Language::Java,
        "class S {} class C { <T> C(T value) {} } class Box<T> { Box(T a) {} }\n",
        &[
            (
                "class A { static <T> void two(T a, T b) {} void f(S s) { two(s, s|); } }",
                &["two(S a, S b)"],
            ),
            (
                "class A { static <T> void two(T a, T b) {} void f() { A.<S>two(|); } }",
                &["two(S a, S b)"],
            ),
            (
                "class A { static <T> void two(T a, T b) {} void f() { two(|); } }",
                &["two(T a, T b)"],
            ),
            ("class A { void f() { new Box<S>(|); } }", &["Box(S a)"]),
            ("class A { void f(S s) { new <S>C(s|); } }", &["C(S value)"]),
            ("class A { void f() { new <S>C(|); } }", &["C(S value)"]),
            (
                "class A { void f(S s) { new <S>C(s|) {}; } }",
                &["C(S value)"],
            ),
            ("class A { void f() { new <S>C(|) {}; } }", &["C(S value)"]),
        ],
    );
}

#[test]
fn a_qualified_class_is_not_the_type_parameter_of_its_name() {
    check(
        Language::Java,
        "package p; class T {} class S {} class Box<T> { void put(p.T fixed, T value) {} }\n",
        &[(
            "class A { void f(Box<S> b) { b.put(|); } }",
            &["put(T fixed, S value)"],
        )],
    );
}

/// A call still being typed offers only what its receiver can invoke.
#[test]
fn java_recovery_keeps_the_receiver_kind_and_the_static_context() {
    check(
        Language::Java,
        "class A { static void ping(int i) {} void inst(int i) {} \
         void both() {} static void both(int i) {} }\n",
        &[
            ("class U { void f(A[] arr) { arr.ping(|); } }", &[]),
            ("class U { void f() { A.inst(|); } }", &[]),
            ("class U { void f() { A.both(|); } }", &["both(int i)"]),
            ("class U { void f(A a) { a.inst(|); } }", &["inst(int i)"]),
        ],
    );
}

#[test]
fn java_library_receiver_takes_its_type_argument() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let text = "import java.util.List;\nclass A { void f(List<String> xs) { xs.add(|) } }";
    let labels = labels_over(Language::Java, text, vec![jdk.clone()]);
    assert_eq!(labels.len(), 2, "{labels:?}");
    for label in &labels {
        assert!(label.contains("String"), "{labels:?}");
        assert!(!label.contains("E "), "{labels:?}");
    }
}

#[test]
fn kotlin_receiver_and_call_type_arguments() {
    check(
        Language::Kotlin,
        "class S\n",
        &[
            (
                "class L<E> { fun add(e: E) {} }\nfun f(l: L<S>) { l.add(|) }",
                &["add(e: S)"],
            ),
            (
                "class L<T>\nfun <T, R> L<T>.map(f: (T) -> R): L<R> = TODO()\n\
                 fun g(l: L<S>) { l.map(|) }",
                &["map(f: (S) -> R)"],
            ),
            (
                "class L<T>\nfun <T> L<T>.has(e: T) {}\nfun g(l: L<S>?) { l?.has(|) }",
                &["has(e: S)"],
            ),
            (
                "open class L<T>\nclass M<X> : L<X>()\nfun <T> L<T>.has(e: T) {}\n\
                 fun g(l: M<S>) { l.has(|) }",
                &["has(e: S)"],
            ),
            (
                "fun <T> T.same(other: T) {}\nfun g(s: S) { s.same(|) }",
                &["same(other: S)"],
            ),
            (
                "fun <T> two(a: T, b: T?) {}\nfun g(s: S) { two(s, null|) }",
                &["two(a: S, b: S?)"],
            ),
            (
                "fun <T> one(a: T) {}\nfun g() { one<S>(|) }",
                &["one(a: S)"],
            ),
            (
                "fun <T> hold(x: T?) {}\nfun g() { hold<(S) -> S>(|) }",
                &["hold(x: ((S) -> S)?)"],
            ),
        ],
    );
}

#[test]
fn kotlin_constructor_signatures_use_the_created_type() {
    check(
        Language::Kotlin,
        "class S\nclass Box<T>(val value: T)\n",
        &[
            ("fun f(s: S) = Box(s|)", &["Box(value: S)"]),
            ("fun f(s: S) = Box<S>(s|)", &["Box(value: S)"]),
        ],
    );
}

#[test]
fn kotlin_extension_bounds_exclude_a_receiver_that_misses_them() {
    check(
        Language::Kotlin,
        "open class N\nclass S\nfun <T : N> T.tag(value: T) {}\n",
        &[
            ("fun f(s: S) { s.tag(|) }", &[]),
            ("fun f(n: N) { n.tag(|) }", &["tag(value: N)"]),
        ],
    );
}

/// A call on a value lists the extensions a class around it declares, then
/// the top-level ones of every file, each with what the receiver decides.
#[test]
fn kotlin_member_and_top_level_extensions_are_listed_together() {
    check(
        Language::Kotlin,
        "class S\nclass L<T>\nfun <T> L<T>.put(at: Int, e: T) {}\n\
         fun <T : S> T.note(e: T) {}\nfun String.put(s: S) {}\n",
        &[
            (
                "class A { fun <T> L<T>.put(e: T) {}\nfun f(l: L<S>) { l.put(|) } }",
                &["put(at: Int, e: S)", "put(e: S)"],
            ),
            (
                "class A { fun <T> L<T>.put(e: T) {}\nfun f(l: L<S>) { l.put(S()|) } }",
                &["put(at: Int, e: S)", "put(e: S)"],
            ),
            ("fun f(l: L<S>?) { l.put(|) }", &[]),
            ("fun f(s: S?) { s.note(|) }", &[]),
            ("fun f(s: S?) { s?.note(|) }", &["note(e: S)"]),
        ],
    );
}

/// Java calls a Kotlin file's functions as static methods of its facade, an
/// extension's receiver first.
#[test]
fn a_java_call_lists_the_methods_of_a_kotlin_facade() {
    let (offset, text) = cursor("class A { void f() { ToolsKt.shout(|); } }");
    let mut db = TestDb::new();
    let tools = "fun String.shout(times: Int) {}\nfun shout(loud: Boolean) {}\n";
    db.add_file_at("Tools.kt", tools, Language::Kotlin);
    let file = db.add_file_lang(&text, Language::Java).0;
    db.seal_workspace();
    let labels = labels_at(&db, file, offset);
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert!(
        labels.iter().any(|l| l.contains("boolean loud")),
        "{labels:?}"
    );
    assert!(labels.iter().any(|l| l.contains("String")), "{labels:?}");
}

/// REQ-8778: a library extension reads its type arguments from the receiver,
/// before and after its arguments are written.
#[test]
fn kotlin_library_extensions_take_the_receiver_element_type() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let stdlib = vec![JarEntry::new(stdlib, [84; 16])];
    let cases: [(&str, &[&str]); 3] = [
        (
            "fun f() { listOf<Int>().map(|) }",
            &["inline fun <R> Iterable<Int>.map(transform: (Int) -> R): List<R>"],
        ),
        (
            "fun f(l: List<Int>) { l.map { it }.filter(|) }",
            &["inline fun Iterable<Int>.filter(predicate: (Int) -> Boolean): List<Int>"],
        ),
        (
            "fun f(l: List<Int>) { l.plusElement(|) }",
            &[
                "inline fun Collection<Int>.plusElement(element: Int): List<Int>",
                "inline fun Iterable<Int>.plusElement(element: Int): List<Int>",
            ],
        ),
    ];
    for (text, expected) in cases {
        let labels = labels_over(Language::Kotlin, text, stdlib.clone());
        assert_eq!(labels, expected, "{text}");
    }
    // `SetsKt` and `CollectionsKt` both declare a `plus` a set takes.
    let text = "fun f(s: Set<Int>) { s.plus(|) }";
    let labels = labels_over(Language::Kotlin, text, stdlib);
    for expected in [
        "operator fun Set<Int>.plus(element: Int): Set<Int>",
        "operator fun Iterable<Int>.plus(element: Int): List<Int>",
    ] {
        assert!(labels.iter().any(|label| label == expected), "{labels:?}");
    }
}

/// The type arguments inference keeps for a call follow an edit.
#[test]
fn an_edit_solves_the_type_arguments_again() {
    let text = "class S {} class U {} class A { static <T> void two(T a, T b) {} \
                void f(S s) { two(s, s|); } }";
    let (offset, text) = cursor(text);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&text, Language::Java).0;
    db.seal_workspace();
    assert_eq!(labels_at(&db, file, offset), ["two(S a, S b)"]);
    db.set_file_text(file, &text.replace("f(S s)", "f(U s)"));
    assert_eq!(labels_at(&db, file, offset), ["two(U a, U b)"]);
}

/// REQ-9917: `j.isReady(1)` calls the value of the property of a Java getter,
/// so the getter, which takes no argument, isn't offered for it.
#[test]
fn a_call_of_a_java_propertys_value_shows_no_getter() {
    let java = "package p;\npublic class J { public interface Hook { int invoke(int a); } \
                public Hook getHook() { return null; } public Hook isReady() { return null; } }";
    let shown = |call: &str| {
        let (offset, kotlin) = cursor(&format!("package q\nimport p.J\nfun f(j: J) {{ {call} }}"));
        let mut db = TestDb::new();
        db.add_file_at("src/p/J.java", java, Language::Java);
        let (file, _) = db.add_file_at("src/q/F.kt", &kotlin, Language::Kotlin);
        db.seal_workspace();
        labels_at(&db, file, offset)
    };
    assert_eq!(shown("j.hook(|1)"), [""; 0]);
    assert_eq!(shown("j.isReady(|1)"), [""; 0]);
    assert_eq!(shown("j.getHook(|)"), ["fun getHook(): Hook!"]);
}
