// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default argument expression of an added parameter at Java and Kotlin
//! callers.

use std::collections::BTreeMap;
use std::sync::Arc;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_diagnostics::Severity;
use vlie_salsa::{
    AvailabilityLevel, ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry,
    LanguageVersions, PlatformArchive,
};
use vlie_test_mocks::TestDb;

use super::{assert_changes, assert_refuses};
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::change_signature_with_answers;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;

/// A method `f()` with a Java caller in its class and another in the package.
const JAVA: &str = "\
package p;
import java.util.*;
class T {
    T() {}
    private T(int i) {}
}
public class B {
    static final int MAX = 3;
    private static final int OWN = 4;
    int field = 5;
    public void f() {}
    void g() { f(); }
}
// file: p/C.java
package p;
class C { void h(B b) { b.f(); } }";

/// A method `f()` with a Kotlin caller.
const KOTLIN: &str = "\
package p;
import java.util.*;
import java.io.*;
public class B {
    public void f() {}
}
// file: q/K.kt
package q
fun k(b: p.B, a: Int) = b.f()";

#[test]
fn a_java_default_means_the_same_at_every_caller() {
    for (parameter, call) in [
        ("int x = 0x1E", "b.f(0x1E);"),
        ("int x = 1 + 2", "b.f(1 + 2);"),
        ("byte x = (byte) 1", "b.f((byte) 1);"),
        ("int x = MAX", "b.f(B.MAX);"),
        (
            "List<String> x = new ArrayList<>()",
            "b.f(new ArrayList<>());",
        ),
        (
            "Object x = (Object) List.of(1)",
            "b.f((Object) List.of(1));",
        ),
        ("Runnable x = () -> {}", "b.f(() -> {});"),
        ("T x = new T()", "b.f(new T());"),
    ] {
        assert_changes(
            "p/B.java",
            JAVA,
            "f()",
            &[("parameters", parameter)],
            &[call],
        );
    }
}

#[test]
fn a_default_that_some_caller_cannot_use_is_refused() {
    for (parameter, reason) in [
        ("byte x = 1", "so cast it"),
        ("String x = 1 + 2", "is not assignable"),
        ("int x = NOPE", "is no static field of `B`"),
        ("int x = B.field", "has no static field `field`"),
        ("int x = B.OWN", "can't access"),
        ("T x = new T(5)", "doesn't compile"),
        ("T x = new T(5, 6)", "doesn't compile"),
    ] {
        assert_refuses(
            "p/B.java",
            JAVA,
            "f()",
            &[("parameters", parameter)],
            reason,
        );
    }
}

#[test]
fn a_default_keeps_its_value_in_kotlin() {
    for (parameter, call) in [
        ("int x = 010", "b.f(8)"),
        ("int x = 0xFFFFFFF0", "b.f(-16)"),
        ("double x = 1d", "b.f(1.0)"),
        ("double x = 0", "b.f(0.0)"),
        ("char x = '\\0'", r"b.f('\u0000')"),
        ("String x = \"$a\"", r#"b.f("\$a")"#),
        ("String x = \"\"\"\n  a\n  b\"\"\"", r#"b.f("a\nb")"#),
        (
            "long x = Integer.MAX_VALUE",
            "b.f(java.lang.Integer.MAX_VALUE.toLong())",
        ),
        (
            "String x = String.valueOf(1)",
            "b.f(java.lang.String.valueOf(1))",
        ),
        (
            "Optional<String> x = Optional.empty()",
            "b.f(Optional.empty())",
        ),
        ("List<String> x = List.of()", "b.f(java.util.List.of())"),
        ("InputStream x = System.in", "b.f(System.`in`)"),
    ] {
        assert_changes(
            "p/B.java",
            KOTLIN,
            "f()",
            &[("parameters", parameter)],
            &[call],
        );
    }
}

#[test]
fn a_default_nested_without_measure_is_refused() {
    let sum = |terms: usize| format!("int x = {}", vec!["1"; terms].join(" + "));
    for terms in [1_900, 5_000] {
        let deep = sum(terms);
        assert_refuses(
            "p/B.java",
            JAVA,
            "f()",
            &[("parameters", &deep)],
            "nests too deeply",
        );
    }
    let shallow = sum(100);
    assert_changes(
        "p/B.java",
        JAVA,
        "f()",
        &[("parameters", &shallow)],
        &["b.f(1 + 1"],
    );
}

/// A method `f()` beside the members that a default can call and read.
const TYPED: &str = "\
package p;
import java.io.*;
import java.util.*;
import java.util.function.*;
public class B {
    static int[] all = {1};
    static Object any = \"a\";
    static int d(String s) { return 1; }
    static int d(Integer i) { return 2; }
    static <X> X same(X x) { return x; }
    record R(String s) {}
    static class Plain {}
    static class Two { Two(String s) {} Two(Integer i) {} }
    static int read() throws IOException { return 1; }
    public void f() {}
    void g() { f(); }
}";

#[test]
fn a_default_that_does_not_compile_is_refused() {
    for (parameter, reason) in [
        ("int x = 1 ? 2 : 3", "doesn't compile"),
        ("int[] x = new int[\"x\"]", "doesn't compile"),
        ("Runnable x = () -> 1", "doesn't compile"),
        ("int x = d(null)", "doesn't compile"),
        ("Two x = new Two(null)", "doesn't compile"),
        ("Plain x = new Plain(1)", "doesn't compile"),
        ("R x = new R(1)", "doesn't compile"),
        ("Supplier<Two> x = Two::new", "can't be checked"),
        ("Function<Boolean, Two> x = Two::new", "can't be checked"),
        ("Function<Integer, Plain> x = Plain::new", "doesn't compile"),
        ("int x = -\"a\"", "doesn't compile"),
        ("boolean x = !1", "doesn't compile"),
        ("int x = ~1.5", "doesn't compile"),
        ("int x = 1 << 2.0", "doesn't compile"),
        ("boolean x = \"a\" == 1", "doesn't compile"),
        ("Integer x = (Integer) \"a\"", "doesn't compile"),
        ("int[] x = new int[] {1, \"a\"}", "doesn't compile"),
        ("int x = all[\"i\"]", "doesn't compile"),
        ("Supplier<String> x = Object::missing", "doesn't compile"),
        ("Function<String, Integer> x = s -> s", "doesn't compile"),
        ("Supplier<Integer> x = () -> \"a\"", "doesn't compile"),
        ("Runnable x = a -> {}", "doesn't compile"),
        ("boolean x = \"a\" instanceof Integer", "doesn't compile"),
        (
            "boolean x = new ArrayList<String>() instanceof List<Integer>",
            "doesn't compile",
        ),
        (
            "boolean x = any instanceof R(Integer i)",
            "can't be checked",
        ),
        ("Runnable x = () -> { read(); }", "doesn't compile"),
        ("Runnable x = B::read", "doesn't compile"),
        ("int x = same(\"a\")", ""),
        (
            "List<String> x = new ArrayList<Integer>()",
            "is not assignable",
        ),
        ("byte x = true ? 1 : 2", "so cast it"),
        ("Byte x = true ? 1 : null", "so cast it"),
        ("Comparator<String> x = (a, a) -> 0", "can't be checked"),
        ("Supplier<Integer> x = () -> { }", "doesn't compile"),
        (
            "Supplier<Integer> x = () -> { int i = 1; }",
            "doesn't compile",
        ),
        (
            "Supplier<Integer> x = (() -> { return; })",
            "doesn't compile",
        ),
        (
            "Supplier<Integer> x = true ? () -> { } : null",
            "doesn't compile",
        ),
        ("Runnable x = () -> { return 1; }", "doesn't compile"),
        ("Object x = B", "doesn't compile"),
        ("Object x = p.B", "can't be checked"),
        (
            "int x = switch (1) { case 1 -> 2; default -> 3; }",
            "can't be checked",
        ),
    ] {
        assert_refuses(
            "p/B.java",
            TYPED,
            "f()",
            &[("parameters", parameter)],
            reason,
        );
    }
}

#[test]
fn a_default_of_any_form_is_checked_as_a_whole() {
    for (parameter, call) in [
        ("int x = true ? 2 : 3", "{ f(true ? 2 : 3); }"),
        ("int[] x = new int[2]", "{ f(new int[2]); }"),
        ("int[] x = new int[] {1, 2}", "{ f(new int[] {1, 2}); }"),
        ("int x = all[0]", "{ f(B.all[0]); }"),
        ("int x = d((String) null)", "{ f(B.d((String) null)); }"),
        ("long x = 1 + 2L", "{ f(1 + 2L); }"),
        ("Integer x = (Integer) any", "{ f((Integer) B.any); }"),
        ("String x = same(\"a\")", "{ f(B.same(\"a\")); }"),
        ("byte x = same((byte) 1)", "{ f(B.same((byte) 1)); }"),
        ("Runnable x = () -> same(1)", "{ f(() -> B.same(1)); }"),
        (
            "Function<String, Integer> x = Integer::parseInt",
            "{ f(Integer::parseInt); }",
        ),
        (
            "Function<String, String> x = s -> { String t = s; return t; }",
            "{ f(s -> { String t = s; return t; }); }",
        ),
        (
            "boolean x = any instanceof String s && s.isEmpty()",
            "{ f(B.any instanceof String s && s.isEmpty()); }",
        ),
        ("Two x = new Two(\"a\")", "{ f(new Two(\"a\")); }"),
        ("Plain x = new Plain()", "{ f(new Plain()); }"),
        ("R x = new R(\"a\")", "{ f(new R(\"a\")); }"),
        ("Supplier<Plain> x = Plain::new", "{ f(Plain::new); }"),
        ("Function<String, R> x = R::new", "{ f(R::new); }"),
        ("Function<Integer, Two> x = Two::new", "{ f(Two::new); }"),
        ("IntFunction<int[]> x = int[]::new", "{ f(int[]::new); }"),
        ("boolean x = any instanceof R", "{ f(B.any instanceof R); }"),
        ("Object x = int.class", "{ f(int.class); }"),
    ] {
        assert_changes(
            "p/B.java",
            TYPED,
            "f()",
            &[("parameters", parameter)],
            &[call],
        );
    }
}

#[test]
fn a_default_names_a_class_with_its_package() {
    let source = "\
package p;
public class Service { public void f() {} void g() { f(); } }
// file: p/Tag.java
package p;
public class Tag {
    public static final Tag NONE = new Tag();
    public static Tag empty() { return new Tag(); }
    public static <T> T same(T value) { return value; }
    public static class Inner { public static Tag make() { return new Tag(); } }
}
// file: q/Use.java
package q;
class Use { void h(p.Service s) { s.f(); } }
// file: q/use.kt
package q
import p.Service
fun run(s: Service) = s.f()";
    for (added, java, kotlin) in [
        (
            "p.Tag x = p.Tag.empty()",
            "s.f(Tag.empty())",
            "s.f(Tag.empty())",
        ),
        ("p.Tag x = p.Tag.NONE", "s.f(Tag.NONE)", "s.f(Tag.NONE)"),
        ("p.Tag x = new p.Tag()", "s.f(new Tag())", "s.f(Tag())"),
        (
            "p.Tag x = p.Tag.Inner.make()",
            "Inner.make())",
            "Inner.make())",
        ),
    ] {
        let answers = &[("parameters", added)];
        assert_changes("p/Service.java", source, "f()", answers, &[java, kotlin]);
    }
    let java = &source[..source.find("// file: q/use.kt").unwrap()];
    for (added, expected) in [
        (
            "p.Tag x = p.Tag.<p.Tag>same(p.Tag.NONE)",
            "s.f(Tag.<Tag>same(Tag.NONE))",
        ),
        (
            "java.util.function.Supplier<p.Tag> x = p.Tag::empty",
            "s.f(Tag::empty)",
        ),
    ] {
        assert_changes(
            "p/Service.java",
            java,
            "f()",
            &[("parameters", added)],
            &[expected],
        );
    }
}

#[test]
fn a_default_does_not_declare_a_name_its_caller_has() {
    let source = |parameter: &str| {
        format!("package p;\nclass B {{ public void f() {{}} void g({parameter}) {{ f(); }} }}",)
    };
    let default = &[(
        "parameters",
        "java.util.function.Function<String, String> x = s -> s",
    )];
    assert_refuses(
        "p/B.java",
        &source("int s"),
        "f()",
        default,
        "already has a variable `s`",
    );
    assert_changes(
        "p/B.java",
        &source("int t"),
        "f()",
        default,
        &["f(s -> s);"],
    );
    // A local that keeps the order of evaluation gets another name.
    let source = "\
package p;
class B {
    static int next() { return 1; }
    void f(int s, int t) {}
    void g() { f(next(), next()); }
}";
    let parameters = "int t, int s, java.util.function.Function<String, String> x = s -> s";
    let answers = &[("parameters", parameters)];
    let expected = &["int s0 = next();", "s0, s -> s);"];
    assert_changes("p/B.java", source, "f(int s, int t)", answers, expected);
    // The delegating overload has the old parameters around its call.
    let overload = |name: &str| {
        let source = format!("package p;\nclass B {{ public void f(int {name}) {{}} }}");
        let parameters =
            format!("int {name}, java.util.function.Function<String, String> x = s -> s");
        (source, parameters)
    };
    let (source, parameters) = overload("s");
    let answers = &[
        ("parameters", &*parameters),
        ("keep_delegating_overload", "true"),
    ];
    let reason = "already has a variable `s`";
    assert_refuses("p/B.java", &source, "f(int s)", answers, reason);
    let (source, parameters) = overload("t");
    let answers = &[
        ("parameters", &*parameters),
        ("keep_delegating_overload", "true"),
    ];
    assert_changes(
        "p/B.java",
        &source,
        "f(int t)",
        answers,
        &["{ f(t, s -> s); }"],
    );
}

/// Adds the parameter `added` to `f()` of the first of `files`, each of which
/// a compilation at its own Java release compiles against that release's
/// class library. Checks that the result has no error.
fn change_at_releases(
    files: &[(&str, &str, u8)],
    added: &str,
) -> Result<Vec<String>, TransactionError> {
    let image = vlie_binary_archives::jdk_jar_entry().expect("a JDK");
    let mut db = TestDb::new();
    let mut jars = vec![image.clone()];
    let mut sources = Vec::new();
    let mut versions = BTreeMap::new();
    let mut by_file = BTreeMap::new();
    let mut compilations = BTreeMap::new();
    let id = |release: u8| CompilationId {
        module: format!("m{release}").into(),
        name: "main".into(),
    };
    for &(path, text, release) in files {
        let (file, id_of_file) = db.add_file_at(path, text, Language::Java);
        sources.push((file, id_of_file));
        let java = JavaVersion(release);
        versions.insert(
            id_of_file,
            TargetVersions {
                java,
                ..Default::default()
            },
        );
        by_file.insert(id_of_file, id(release));
        let archive = vlie_library_index::jdk_release_view(&image.path, u16::from(release))
            .expect("the class library of an older release");
        jars.push(JarEntry::at_release(
            archive.clone(),
            [release; 16],
            u16::from(release),
        ));
        compilations.insert(
            id(release),
            Compilation {
                archives: Some(Arc::from([])),
                depends_on: files.iter().map(|(_, _, other)| id(*other)).collect(),
                platform: Some(PlatformArchive {
                    path: archive,
                    release: Some(u16::from(release)),
                }),
                ..Default::default()
            },
        );
    }
    db.seal_workspace();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    let versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(versions);
    let compilations = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(compilations);

    let tx = {
        let db = db.db();
        let file = sources[0].0;
        let at = files[0].1.find("f()").unwrap();
        let symbol = symbol_at(db, file, TextSize::try_from(at).unwrap()).unwrap();
        let target = SymbolId::of(db, &symbol).unwrap();
        let answers = BTreeMap::from([("parameters".into(), SmolStr::new(added))]);
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())?
    };
    let mut texts = Vec::new();
    for &(file, id) in &sources {
        let edits = tx.file_edits.iter().find(|edits| edits.file == id);
        let text = edits.map_or_else(
            || file.content(db.db()).to_string(),
            |edits| apply(file.content(db.db()), &edits.edits),
        );
        db.set_file_text(file, &text);
        texts.push(text);
    }
    for &(file, id) in &sources {
        let report =
            vlie_analysis::compute_file_diagnostics(db.db(), file, AvailabilityLevel::FullSemantic);
        let errors: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|found| {
                vlie_salsa::diagnostic_level(db.db(), id, found.kind) == Severity::Error
            })
            .map(|found| (found.kind, found.args.clone()))
            .collect();
        assert!(errors.is_empty(), "{added}: {errors:?}\n{texts:?}");
    }
    Ok(texts)
}

/// The class of the changed method, with what the defaults read.
const RELEASED: &str = "\
package p;
import java.util.*;
import java.util.function.*;
public class B {
    public static Object any = \"a\";
    public static String text = \"a\";
    public static ArrayList<String> list = new ArrayList<>();
    public void f() {}
}";
const RELEASED_CALL: &str = "package q; class C { void h(p.B b) { b.f(); } }";

#[test]
fn a_default_is_written_only_where_the_release_has_its_language() {
    for (added, below, from) in [
        ("String x = \"\"\"\n  a\"\"\"", 8, 17),
        ("String x = \"\"\"\n  a\"\"\"", 11, 17),
        ("String x = \"\\s\"", 11, 17),
        ("boolean x = any instanceof String s && s.isEmpty()", 11, 17),
        ("boolean x = list instanceof List<String>", 11, 17),
        ("boolean x = text instanceof String s", 17, 21),
        ("BinaryOperator<String> x = (var l, var r) -> l", 8, 11),
        (
            "Supplier<String> x = () -> { var t = \"a\"; return t; }",
            8,
            11,
        ),
        ("Function<String, String> x = _ -> \"\"", 21, 22),
    ] {
        let files = |release| {
            [
                ("p/B.java", RELEASED, 25),
                ("q/C.java", RELEASED_CALL, release),
            ]
        };
        match change_at_releases(&files(below), added) {
            Err(error @ TransactionError::Refused(_)) => {
                let message = error.to_string();
                assert!(
                    message.contains(&format!("Java {below}")),
                    "{added}: {message}"
                );
                assert!(message.contains("q/C.java"), "{added}: {message}");
            }
            other => panic!("{added} at Java {below}: {other:?}"),
        }
        let texts = change_at_releases(&files(from), added)
            .unwrap_or_else(|error| panic!("{added} at Java {from}: {error}"));
        assert!(!texts[1].contains("b.f()"), "{texts:?}");
    }
    // A caller at the oldest release takes what that has.
    let files = [("p/B.java", RELEASED, 25), ("q/C.java", RELEASED_CALL, 8)];
    let texts = change_at_releases(&files, "Supplier<String> x = () -> \"a\"").unwrap();
    assert!(texts[1].contains("b.f(() -> \"a\")"), "{texts:?}");
}

#[test]
fn a_default_is_written_only_where_the_class_library_has_its_members() {
    for (added, below, from) in [
        ("List<Integer> x = List.of(1)", 8, 11),
        ("boolean x = new String().isBlank()", 8, 11),
        ("Supplier<Boolean> x = () -> \"\".isBlank()", 8, 11),
        ("Function<String, String> x = String::strip", 8, 11),
        ("Object x = StackWalker.getInstance()", 8, 11),
        ("Object x = Optional.empty().isEmpty()", 8, 11),
    ] {
        let files = |release| {
            [
                ("p/B.java", RELEASED, 25),
                ("q/C.java", RELEASED_CALL, release),
            ]
        };
        match change_at_releases(&files(below), added) {
            Err(error @ TransactionError::Refused(_)) => {
                assert!(error.to_string().contains("q/C.java"), "{added}: {error}");
            }
            other => panic!("{added} at Java {below}: {other:?}"),
        }
        change_at_releases(&files(from), added)
            .unwrap_or_else(|error| panic!("{added} at Java {from}: {error}"));
    }
}
