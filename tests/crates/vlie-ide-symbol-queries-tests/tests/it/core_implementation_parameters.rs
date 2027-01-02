// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How `suspend` functions and context parameters take part in an override:
//! as the JVM lists them for a Java class, and as Kotlin declares them for a
//! Kotlin one.

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_symbol_queries::implementation::implementation;
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_salsa::SourceFile;

const JAVA: Language = Language::Java;
const KOTLIN: Language = Language::Kotlin;

/// What the Java files of these tests import.
const CONTINUATION: &str = "import kotlin.coroutines.Continuation; ";

/// The files `sources`, beside the classes that they name.
fn workspace(sources: &[(&str, Language)]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    for (path, text, language) in [
        (
            "lang/Object.java",
            "package java.lang; public class Object {}",
            JAVA,
        ),
        (
            "lang/String.java",
            "package java.lang; public class String {}",
            JAVA,
        ),
        (
            "kotlin/Continuation.kt",
            "package kotlin.coroutines\ninterface Continuation<in T>",
            KOTLIN,
        ),
        ("p/A.java", "public class A {}", JAVA),
    ] {
        db.add_file_at(path, text, language);
    }
    let files = sources
        .iter()
        .map(|(text, language)| db.add_file_lang(text, *language).0)
        .collect();
    db.seal_workspace();
    (db, files)
}

/// Every `name` in `sources` by its file and number there, whose range one of
/// `found` starts.
fn named(
    db: &TestDb,
    (sources, files): (&[(&str, Language)], &[SourceFile]),
    name: &str,
    found: &[(vlie_salsa::FileId, TextSize)],
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (index, ((text, _), file)) in sources.iter().zip(files).enumerate() {
        for (nth, (offset, _)) in text.match_indices(name).enumerate() {
            let at = (file.file_id(db.db()), TextSize::try_from(offset).unwrap());
            if found.contains(&at) {
                out.push((index, nth));
            }
        }
    }
    out
}

/// The names `name` that go to implementation and find references give for
/// the `nth` name `name` of the file `file` of `sources`.
fn related(
    sources: &[(&str, Language)],
    (file, name, nth): (usize, &str, usize),
) -> [Vec<(usize, usize)>; 2] {
    let (db, files) = workspace(sources);
    let (offset, _) = sources[file].0.match_indices(name).nth(nth).unwrap();
    let offset = TextSize::try_from(offset).unwrap();
    let implementations: Vec<_> = implementation(db.db(), files[file], offset)
        .iter()
        .map(|t| (t.file, t.focus_range.start()))
        .collect();
    let symbol = symbol_at(db.db(), files[file], offset).unwrap();
    let references: Vec<_> = vlie_ide_symbol_queries::find_references(db.db(), &symbol, false)
        .iter()
        .map(|r| (r.file, r.range.start()))
        .collect();
    [&implementations, &references].map(|found| named(&db, (sources, &files), name, found))
}

/// A Java method implements a `suspend` function by the continuation that the
/// JVM method takes last, and one that takes none is another overload. A
/// Kotlin class overrides that Java method with a `suspend` function.
#[test]
fn a_java_method_implements_a_suspend_function() {
    let kotlin = "interface I { suspend fun put(x: String): String }\n\
                  class K : J() { override suspend fun put(x: String) = x }\n\
                  fun f() { object : J() { override suspend fun put(x: String) = x } }\n\
                  suspend fun g(i: I) { i.put(\"\") }";
    let java = format!(
        "{CONTINUATION}public class J implements I {{ \
         public Object put(String x, Continuation<? super String> c) {{ return null; }} \
         public Object put(String x) {{ return null; }} \
         void g() {{ put(\"\", null); put(\"\"); }} }}"
    );
    let sources = [(kotlin, KOTLIN), (java.as_str(), JAVA)];
    let uses = vec![(0, 3), (1, 2)];
    assert_eq!(
        related(&sources, (0, "put", 0)),
        [vec![(0, 1), (0, 2), (1, 0)], uses.clone()]
    );
    assert_eq!(
        related(&sources, (1, "put", 0)),
        [vec![(0, 1), (0, 2)], uses.clone()]
    );
    assert_eq!(related(&sources, (0, "put", 1)), [vec![], uses]);
    assert_eq!(related(&sources, (1, "put", 1)), [vec![], vec![(1, 3)]]);
}

/// The continuation comes behind the receiver, the values and what a type
/// argument stands for.
#[test]
fn a_continuation_follows_every_parameter() {
    for (kotlin, java, expected) in [
        (
            "interface I<T> { suspend fun <R> put(x: T, r: R): R }",
            "class J implements I<String> { \
             public <R> Object put(String x, R r, Continuation<? super R> c) { return r; } \
             public <R> Object put(A x, R r, Continuation<? super R> c) { return r; } }",
            &[0][..],
        ),
        (
            "interface I { suspend fun String.put(x: Int) }",
            "class J implements I { \
             public Object put(String s, int x, Continuation c) { return s; } \
             public Object put(int x, String s, Continuation c) { return s; } }",
            &[0],
        ),
        (
            "interface I { suspend fun put() }",
            "class J { void f() { new I() { \
             public Object put() { return null; } \
             public Object put(Continuation<Object> c) { return c; } }; } }",
            &[1],
        ),
        (
            "interface I { fun put() }",
            "abstract class J implements I { \
             public Object put(Continuation<Object> c) { return c; } }",
            &[],
        ),
    ] {
        let java = format!("{CONTINUATION}{java}");
        let found = related(&[(kotlin, KOTLIN), (&java, JAVA)], (0, "put", 0));
        let found: Vec<_> = found[0].iter().map(|&(_, nth)| nth).collect();
        assert_eq!(found, expected, "{kotlin} {java}");
    }
}

/// A Java method lists the context parameters first, before the receiver. In
/// Kotlin, a function that takes other ones, or takes them as values, is
/// another overload.
#[test]
fn context_parameters_come_before_the_others() {
    let kotlin = "interface I { context(a: A) fun put(x: Int) }\n\
                  class K : J() { context(b: A) override fun put(x: Int) {} }\n\
                  abstract class L : I { fun put(x: Int) {}\n\
                  context(b: String) fun put(x: Int) {}\n\
                  context(b: A) override fun put(x: Int) {} }";
    let java = "public class J implements I { public void put(A a, int x) {} \
                public void put(int x, A a) {} public void put(int x) {} \
                void f(A a) { put(a, 1); put(1, a); put(1); } }";
    let sources = [(kotlin, KOTLIN), (java, JAVA)];
    let uses = vec![(1, 3)];
    assert_eq!(
        related(&sources, (0, "put", 0)),
        [vec![(0, 1), (0, 4), (1, 0)], uses.clone()]
    );
    assert_eq!(
        related(&sources, (1, "put", 0)),
        [vec![(0, 1)], uses.clone()]
    );
    assert_eq!(related(&sources, (0, "put", 1)), [vec![], uses]);
    assert_eq!(related(&sources, (0, "put", 2)), [vec![], vec![]]);
    assert_eq!(related(&sources, (0, "put", 3)), [vec![], vec![]]);

    let kotlin = "interface I { context(a: A) suspend fun String.put(x: Int) }";
    let java = format!(
        "{CONTINUATION}class J implements I {{ \
         public Object put(String s, A a, int x, Continuation c) {{ return c; }} \
         public Object put(A a, String s, int x, Continuation c) {{ return c; }} }}"
    );
    let sources = [(kotlin, KOTLIN), (java.as_str(), JAVA)];
    assert_eq!(related(&sources, (0, "put", 0))[0], [(1, 1)]);
}

/// A Kotlin function that takes a context parameter overrides no method of a
/// Java class that overrides none either.
#[test]
fn a_java_method_has_the_context_parameters_of_what_it_overrides() {
    let kotlin = "class K : J() { context(a: A) fun put(x: Int) {} }\n\
                  class L : J() { override fun put(a: A, x: Int) {} }\n\
                  class M : J() { fun A.put(x: Int) {} }";
    let java = "public class J { public void put(A a, int x) {} }";
    let sources = [(java, JAVA), (kotlin, KOTLIN)];
    assert_eq!(related(&sources, (0, "put", 0))[0], [(1, 1)]);

    // A Java class passes on the context parameters and the receiver of what
    // it implements.
    let java = "public class J implements I { public void put(A a, int x) {} }";
    for kotlin in [
        "interface I { context(a: A) fun put(x: Int) }\n\
         class K : J() { context(a: A) override fun put(x: Int) {} }",
        "interface I { fun A.put(x: Int) }\n\
         class K : J() { override fun A.put(x: Int) {} }",
    ] {
        let sources = [(java, JAVA), (kotlin, KOTLIN)];
        assert_eq!(related(&sources, (0, "put", 0))[0], [(1, 1)], "{kotlin}");
    }
}

/// Kotlin functions override each other when both are `suspend` or neither is.
#[test]
fn a_suspend_function_overrides_a_suspend_function() {
    let text = "interface I { suspend fun put(x: String); fun put(x: Int) }\n\
                abstract class K : I { override suspend fun put(x: String) {}\n\
                override fun put(x: Int) {} }\n\
                abstract class L : I { fun put(x: String) {}\n\
                suspend fun put(x: Int) {} }\n\
                suspend fun f(i: I, k: K) { i.put(\"\"); k.put(\"\"); i.put(1); k.put(1) }";
    let sources = [(text, KOTLIN)];
    let first = vec![(0, 6), (0, 7)];
    let second = vec![(0, 8), (0, 9)];
    assert_eq!(
        related(&sources, (0, "put", 0)),
        [vec![(0, 2)], first.clone()]
    );
    assert_eq!(
        related(&sources, (0, "put", 1)),
        [vec![(0, 3)], second.clone()]
    );
    assert_eq!(related(&sources, (0, "put", 2)), [vec![], first]);
    assert_eq!(related(&sources, (0, "put", 3)), [vec![], second]);
}

/// The accessors of a property take its context parameters and its receiver,
/// and a property with other ones is another property.
#[test]
fn an_accessor_takes_the_context_parameters_and_the_receiver() {
    let java = "public class J implements I { \
                public int getPut(A a) { return 1; } public int getPut() { return 1; } \
                public int getPut(A a, String s) { return 1; } \
                public void setPut(A a, String s, int v) {} public void setPut(int v) {} \
                public int getPut(String s) { return 1; } }";
    for (property, expected) in [
        ("context(a: A) val put: Int", &["getPut(A a)"][..]),
        ("val put: Int", &["getPut()"]),
        ("val String.put: Int", &["getPut(String s)"]),
        (
            "context(a: A) var String.put: Int",
            &["getPut(A a, String s)", "setPut(A a, String s, int v)"],
        ),
    ] {
        let kotlin = format!("interface I {{ {property} }}");
        let (db, files) = workspace(&[(&kotlin, KOTLIN), (java, JAVA)]);
        let offset = TextSize::try_from(kotlin.find("put").unwrap()).unwrap();
        let found: Vec<_> = implementation(db.db(), files[0], offset)
            .iter()
            .map(|t| usize::from(t.focus_range.start()))
            .collect();
        let expected: Vec<_> = expected.iter().map(|m| java.find(m).unwrap()).collect();
        assert_eq!(found, expected, "{property}");
    }
    let text = "open class I { context(a: A) open val put: Int get() = 1 }\n\
                class K : I() { val put: Int = 1 }\n\
                class L : I() { context(b: String) val put: Int get() = 1 }\n\
                class M : I() { context(b: A) override val put: Int get() = 1 }";
    assert_eq!(related(&[(text, KOTLIN)], (0, "put", 0))[0], [(0, 3)]);
}
