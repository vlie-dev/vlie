// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declarations and imports a rename of a member takes with it, and
//! which names of related classes it conflicts with.

use vlie_salsa::TestDb;

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_rename::rename::*;

const LANG: &[&str] = &[
    "public class Object {}",
    "public class String {}",
    "public class Number {}",
    "public class Integer extends Number {}",
];

/// The files `sources` after the rename of the `nth` name `old` of the first
/// one to `new`.
fn renamed(
    sources: &[(&str, Language)],
    (old, nth): (&str, usize),
    new: &str,
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    for (index, class) in LANG.iter().enumerate() {
        let text = format!("package java.lang;\n{class}\n");
        db.add_file_at(&format!("lang/L{index}.java"), &text, Language::Java);
    }
    let files: Vec<_> = sources
        .iter()
        .map(|(text, language)| db.add_file_lang(text, *language).0)
        .collect();
    db.seal_workspace();
    let db = db.db();
    let (offset, _) = sources[0].0.match_indices(old).nth(nth).unwrap();
    let transaction = rename(db, files[0], TextSize::try_from(offset).unwrap(), new)?;
    Ok(files
        .iter()
        .map(|file| {
            let mut text = file.content(db).to_string();
            let edits = transaction
                .file_edits
                .iter()
                .find(|f| f.file == file.file_id(db));
            let mut edits: Vec<_> = edits.iter().flat_map(|f| &f.edits).collect();
            edits.sort_by_key(|e| std::cmp::Reverse(e.range.start()));
            for edit in edits {
                text.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
            }
            text
        })
        .collect())
}

/// `text` with each `old` whose number is among `changed` written `new`.
fn replaced(text: &str, old: &str, changed: &[usize], new: &str) -> String {
    let mut parts = text.split(old);
    let mut out = parts.next().unwrap().to_owned();
    for (nth, part) in parts.enumerate() {
        out.push_str(if changed.contains(&nth) { new } else { old });
        out.push_str(part);
    }
    out
}

/// REQ-1455, JLS 7.5.3: a static import names no instance method, so the
/// rename of one leaves the import of the static method of its name alone,
/// and the rename of that one takes the import with it.
#[test]
fn an_import_follows_the_static_method_and_no_instance_method() {
    let (java, kotlin) = (Language::Java, Language::Kotlin);
    let above = "package p; public class A { public static void run() {} }";
    let below = "package p; public class B extends A { public void run(int i) {} }";
    let user = "import static p.B.run;\nclass C { void f() { run(); } }";
    let kotlin_user = "import p.B.run\nfun f() { run() }";
    let users = [(user, java), (kotlin_user, kotlin)];
    let found = renamed(
        &[(below, java), (above, java), users[0], users[1]],
        ("run", 0),
        "go",
    );
    let expected = [&below.replace("run", "go"), above, user, kotlin_user];
    assert_eq!(found.unwrap(), expected);
    let found = renamed(
        &[(above, java), (below, java), users[0], users[1]],
        ("run", 0),
        "go",
    );
    let changed = |text: &str| text.replace("run", "go");
    let expected = [
        changed(above),
        below.to_owned(),
        changed(user),
        changed(kotlin_user),
    ];
    assert_eq!(found.unwrap(), expected);
    // An object's own members are imported, and a companion's through the
    // class only where they are static on the JVM.
    let objects = "package p\nclass K {\n fun run(i: Int) {}\n\
                   companion object { @JvmStatic fun run() {} }\n}";
    let user = "import static p.K.run;\nclass C { void f() { run(); } }";
    let sources = [(objects, kotlin), (user, java)];
    let found = renamed(&sources, ("run", 0), "go").unwrap();
    assert_eq!(
        found,
        [replaced(objects, "run", &[0], "go"), user.to_owned()]
    );
    let found = renamed(&sources, ("run", 1), "go").unwrap();
    assert_eq!(found, [replaced(objects, "run", &[1], "go"), changed(user)]);
}

/// REQ-1452, JLS 8.4.2: a rename takes the overrides of a method along and
/// leaves the overloads of its name that a raw or a generic supertype tells
/// apart.
#[test]
fn a_rename_leaves_the_overloads_of_a_generic_method() {
    let (java, kotlin) = (Language::Java, Language::Kotlin);
    for (text, language, changed) in [
        (
            "class A<T extends Number> { void put(T x) {} } \
             class B extends A { void put(String x) {} void put(Number x) {} }",
            java,
            &[0, 2][..],
        ),
        (
            "class A<T> { void put(T x) {} } class B<U extends Number> extends A<U> { \
             void put(String x) {} void put(U x) {} }",
            java,
            &[0, 2],
        ),
        (
            "open class A<T> { open fun put(x: T) {} }\nopen class B<U : Number> : A<U>() {\n \
             fun put(x: String) {}\n override fun put(x: U) {}\n}",
            kotlin,
            &[0, 2],
        ),
        (
            "class A<T extends Missing> { void put(T x) {} } \
             class B extends A { void put(String x, int y) {} }",
            java,
            &[0],
        ),
        (
            "class A { void put(Missing x) {} } \
             class B extends A { void put(String x) {} void put(Missing x) {} }",
            java,
            &[0, 2],
        ),
    ] {
        let found = renamed(&[(text, language)], ("put", 0), "set").unwrap();
        assert_eq!(found, [replaced(text, "put", changed, "set")]);
    }
}

/// REQ-1452: whether the method below overrides the renamed one isn't known
/// when the argument that decides it doesn't resolve, so neither is renamed.
#[test]
fn a_rename_refuses_an_override_it_can_not_decide() {
    let unknown = "a method that may override another one, \
                   as a type of its parameters doesn't resolve";
    for text in [
        "class A<T> { void put(T x) {} } class B extends A<Missing> { void put(String x) {} }",
        "class A<T extends Missing> { void put(T x) {} } class B extends A { void put(String x) {} }",
    ] {
        for nth in [0, 1] {
            let found = renamed(&[(text, Language::Java)], ("put", nth), "set");
            assert!(
                matches!(found, Err(RenameError::NotRenamable { reason }) if reason == unknown),
                "{nth} of {text}: {found:?}"
            );
        }
    }
}

/// REQ-1452, JLS 8.4.8.3: a method takes no name under which it would
/// override one that a generic supertype declares, or have its erasure
/// without overriding it, and it may overload it.
#[test]
fn a_method_takes_the_name_of_an_overload_of_a_generic_supertype() {
    let (java, kotlin) = (Language::Java, Language::Kotlin);
    for (text, language, conflicts) in [
        (
            "class B extends A { void set(String x) {} } \
             class A<T extends Number> { void put(T x) {} }",
            java,
            false,
        ),
        (
            "class B extends A { void set(Number x) {} } \
             class A<T extends Number> { void put(T x) {} }",
            java,
            true,
        ),
        (
            "class B extends A<String> { void set(Object x) {} } class A<T> { void put(T x) {} }",
            java,
            true,
        ),
        (
            "class B extends A<String> { void set(Integer x) {} } class A<T> { void put(T x) {} }",
            java,
            false,
        ),
        (
            "class B extends A<String> { <U> void set(String x) {} } \
             class A<T> { void put(T x) {} }",
            java,
            false,
        ),
        (
            "class B<U, V> extends A<U> { void set(V x) {} } class A<T> { void put(T x) {} }",
            java,
            true,
        ),
        (
            "class B extends A<Missing> { void set(String x) {} } class A<T> { void put(T x) {} }",
            java,
            true,
        ),
        (
            "open class B : A<String>() { fun set(x: Any) {} }\n\
             open class A<T> { open fun put(x: T) {} }",
            kotlin,
            true,
        ),
        (
            "open class B<U : Number> : A<U>() { fun set(x: Number) {} }\n\
             open class A<T> { open fun put(x: T) {} }",
            kotlin,
            false,
        ),
        // The subclass inherits both.
        (
            "class A { public void set(String x) {} } interface I<T> { void put(T x); } \
             abstract class B extends A implements I<Integer> {}",
            java,
            false,
        ),
        (
            "class A { public void set(String x) {} } interface I<T> { void put(T x); } \
             abstract class B extends A implements I<Integer> {} \
             abstract class C extends A implements I<String> {}",
            java,
            true,
        ),
    ] {
        let found = renamed(&[(text, language)], ("set", 0), "put");
        match found {
            Ok(_) => assert!(!conflicts, "{text}"),
            Err(RenameError::Conflict { .. }) => assert!(conflicts, "{text}"),
            Err(other) => panic!("{text}: {other:?}"),
        }
    }
}

/// REQ-1452: a method that a subclass inherits to implement an interface keeps
/// the name of the method it implements, so the two are renamed together.
#[test]
fn a_rename_takes_along_the_method_a_subclass_implements_by_it() {
    let java = Language::Java;
    let text = "class A { public void put(String x) {} } interface I<T> { void put(T x); } ";
    let joined = format!("{text}class C extends A implements I<String> {{}}");
    let apart = format!("{text}abstract class C extends A implements I<Integer> {{}}");
    for nth in [0, 1] {
        let found = renamed(&[(&joined, java)], ("put", nth), "set").unwrap();
        assert_eq!(found, [joined.replace("put", "set")], "{nth}");
        let found = renamed(&[(&apart, java)], ("put", nth), "set").unwrap();
        assert_eq!(found, [replaced(&apart, "put", &[nth], "set")]);
    }
}

/// REQ-1455: a `suspend` function and one that takes context parameters are
/// renamed with the Java method that implements them, from either side, and
/// without the overloads that only look alike in one of the languages.
#[test]
fn a_kotlin_function_is_renamed_with_the_java_method_that_implements_it() {
    let continuation = (
        "package kotlin.coroutines\ninterface Continuation<in T>",
        Language::Kotlin,
    );
    let suspends = "interface I { suspend fun old(x: String) }\n\
                    class K : J() { override suspend fun old(x: String) {} }\n\
                    suspend fun f(i: I) { i.old(\"\") }";
    let resumed = "import kotlin.coroutines.Continuation; class J implements I { \
                   public Object old(String x) { return x; } \
                   public Object old(String x, Continuation<Object> c) { return old(x); } \
                   void f() { old(\"\", null); } }";
    let context = "interface I { context(s: String) fun old(x: Int) }\n\
                   class K : J() { context(s: String) override fun old(x: Int) {} }";
    let listed = "class J implements I { public void old(int x) {} \
                  public void old(String s, int x) { old(x); } void f() { old(\"\", 1); } }";
    for (kotlin, java, changed) in [(suspends, resumed, &[1, 3][..]), (context, listed, &[1, 3])] {
        let expected = [
            kotlin.replace("old", "fresh"),
            replaced(java, "old", changed, "fresh"),
        ];
        let kotlin = (kotlin, Language::Kotlin);
        let java = (java, Language::Java);
        for nth in [0, 1] {
            let found = renamed(&[kotlin, java, continuation], ("old", nth), "fresh").unwrap();
            assert_eq!(found[..2], expected, "Kotlin {nth}");
        }
        let found = renamed(&[java, kotlin, continuation], ("old", 1), "fresh").unwrap();
        assert_eq!([&found[1], &found[0]], [&expected[0], &expected[1]], "Java");
        let found = renamed(&[java, kotlin, continuation], ("old", 0), "fresh").unwrap();
        assert_eq!(found[1], kotlin.0, "the overload");
    }
}

/// REQ-1455: the accessors that a Java class implements a property by have its
/// context parameters and its receiver before the value.
#[test]
fn a_property_is_renamed_with_the_accessors_that_take_its_context() {
    let kotlin = "interface I { context(a: String) var String.old: Int }";
    let java = "class J implements I { public int getOld(String s) { return 1; } \
                public int getOld(String a, String s) { return getOld(s); } \
                public void setOld(String a, String s, int v) {} }";
    let after = |text: &str| replaced(text, "Old", &[1, 3], "Fresh");
    let sources = [(kotlin, Language::Kotlin), (java, Language::Java)];
    let found = renamed(&sources, ("old", 0), "fresh").unwrap();
    assert_eq!(found, [kotlin.replace("old", "fresh"), after(java)]);
    let sources = [(java, Language::Java), (kotlin, Language::Kotlin)];
    for (old, nth, new) in [("getOld", 1, "getFresh"), ("setOld", 0, "setFresh")] {
        let found = renamed(&sources, (old, nth), new).unwrap();
        assert_eq!(
            found,
            [after(java), kotlin.replace("old", "fresh")],
            "{old}"
        );
    }
}

/// REQ-1452: two functions that differ only in `suspend`, or that the JVM
/// gives one signature, can't have one name in a hierarchy. Two that differ
/// in their context parameters can.
#[test]
fn a_function_takes_no_name_of_one_with_its_jvm_signature() {
    let continuation = "package kotlin.coroutines\ninterface Continuation<in T>";
    for (above, below, conflicts) in [
        (
            "suspend fun put(x: String) {}",
            "suspend fun set(x: String) {}",
            true,
        ),
        (
            "suspend fun put(x: String) {}",
            "fun set(x: String) {}",
            true,
        ),
        (
            "fun put(x: String) {}",
            "suspend fun set(x: String) {}",
            true,
        ),
        (
            "suspend fun put(x: String) {}",
            "suspend fun set(x: Int) {}",
            false,
        ),
        (
            "suspend fun put(x: String) {}",
            "fun set(x: String, c: kotlin.coroutines.Continuation<Unit>) {}",
            true,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "context(b: String) fun set(x: Int) {}",
            true,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "fun set(x: Int) {}",
            false,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "context(a: Int) fun set(x: Int) {}",
            false,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "fun set(a: String, x: Int) {}",
            true,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "fun String.set(x: Int) {}",
            true,
        ),
    ] {
        let text = format!("class B : A() {{ {below} }}\nopen class A {{ open {above} }}");
        let sources = [(&*text, Language::Kotlin), (continuation, Language::Kotlin)];
        match renamed(&sources, ("set", 0), "put") {
            Ok(_) => assert!(!conflicts, "{text}"),
            Err(RenameError::Conflict { .. }) => assert!(conflicts, "{text}"),
            Err(other) => panic!("{text}: {other:?}"),
        }
    }
}

/// REQ-1452: two functions of one class or file take no name that gives them
/// one JVM signature, nor one that leaves them to differ only in `suspend` or
/// in context parameters, where a call can mean both.
#[test]
fn a_function_takes_no_name_that_gives_two_one_jvm_signature() {
    let continuation = "package kotlin.coroutines\ninterface Continuation<in T>";
    for (first, second, conflicts) in [
        (
            "context(a: String) fun put(x: Int) {}",
            "fun set(a: String, x: Int) {}",
            true,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "fun set(a: Int, x: Int) {}",
            false,
        ),
        (
            "context(a: String) fun put(x: Int) {}",
            "fun set(x: Int) {}",
            true,
        ),
        ("suspend fun put(x: Int) {}", "fun set(x: Int) {}", true),
        (
            "suspend fun put(x: Int) {}",
            "fun set(x: Int, c: kotlin.coroutines.Continuation<Unit>) {}",
            true,
        ),
        (
            "suspend fun put(x: Int) {}",
            "suspend fun set(x: String) {}",
            false,
        ),
    ] {
        for text in [
            format!("{first}\n{second}"),
            format!("class A {{ {first}\n{second} }}"),
            format!("fun f() {{ object {{ {first}\n{second} }} }}"),
        ] {
            // A class in a body has no class file that vlie-declaration-index projects.
            if text.contains("object") && second.contains("Continuation") {
                continue;
            }
            let sources = [(&*text, Language::Kotlin), (continuation, Language::Kotlin)];
            match renamed(&sources, ("set", 0), "put") {
                Ok(_) => assert!(!conflicts, "{text}"),
                Err(RenameError::Conflict { .. }) => assert!(conflicts, "{text}"),
                Err(other) => panic!("{text}: {other:?}"),
            }
        }
    }
}

/// REQ-1452: a `suspend` function would override a Java method that has its
/// parameters and a continuation, and can't stand below one that has none.
#[test]
fn a_suspend_function_takes_no_name_of_a_java_method_with_its_parameters() {
    let continuation = "package kotlin.coroutines\ninterface Continuation<in T>";
    let kotlin = "class B : A() { suspend fun set(x: String) {} }";
    for (java, conflicts) in [
        (
            "public class A { public Object put(String x, \
             kotlin.coroutines.Continuation<? super kotlin.Unit> c) { return null; } }",
            true,
        ),
        ("public class A { public void put(String x) {} }", true),
        (
            "public class A { public void put(String x, int y) {} }",
            false,
        ),
    ] {
        let sources = [
            (kotlin, Language::Kotlin),
            (java, Language::Java),
            (continuation, Language::Kotlin),
        ];
        match renamed(&sources, ("set", 0), "put") {
            Ok(_) => assert!(!conflicts, "{java}"),
            Err(RenameError::Conflict { .. }) => assert!(conflicts, "{java}"),
            Err(other) => panic!("{java}: {other:?}"),
        }
    }
}

/// REQ-1450: a class file lists the continuation of a `suspend` function, so
/// one in source overrides it and keeps its name.
#[test]
fn a_suspend_function_of_a_library_keeps_the_name_of_its_override() {
    let text = "import kotlinx.coroutines.flow.*\n\
                class F : Flow<String> {\n\
                override suspend fun collect(collector: FlowCollector<String>) {}\n\
                fun collect(other: Int) {} }";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    vlie_ide_symbol_queries::callables::tests::use_archives(
        &mut db,
        ["stdlib-slice.jar", "coroutines-slice.jar"].map(|jar| fixtures.join(jar)),
    );
    let at = |nth: usize| {
        let (offset, _) = text.match_indices("fun collect").nth(nth).unwrap();
        TextSize::try_from(offset + 4).unwrap()
    };
    let found = rename(db.db(), file, at(0), "gather");
    assert!(
        matches!(found, Err(RenameError::NotRenamable { .. })),
        "{found:?}"
    );
    assert!(rename(db.db(), file, at(1), "gather").is_ok());
}
