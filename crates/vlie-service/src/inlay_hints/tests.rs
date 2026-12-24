// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hint tests.

use vlie_salsa::TestDb;

use super::*;

/// Each hint as the five characters of the ASCII text before it and its
/// label.
fn hints(db: &TestDb, file: SourceFile, kinds: HintKinds) -> Vec<(String, String)> {
    let text = file.content(db.db());
    let all = TextRange::up_to(TextSize::of(&**text));
    inlay_hints(db.db(), file, all, kinds)
        .into_iter()
        .map(|hint| {
            let at = usize::from(hint.offset);
            (text[at.saturating_sub(5)..at].to_owned(), hint.label())
        })
        .collect()
}

fn labels(db: &TestDb, file: SourceFile) -> Vec<String> {
    let text = file.content(db.db());
    let all = TextRange::up_to(TextSize::of(&**text));
    inlay_hints(db.db(), file, all, HintKinds::default())
        .into_iter()
        .map(|hint| hint.label())
        .collect()
}

/// REQ-8481, REQ-8482: a Java `var` local and a bare lambda parameter
/// get their types, and a typed local gets none.
#[test]
fn java_var_and_lambda_parameters_get_their_types() {
    let text = "class Box {}\ninterface Sizer { int size(Box b); }\nclass A {\n  void f() {\n    var s = new Box();\n    Box t = new Box();\n    Sizer len = x -> 1;\n  }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = hints(
        &db,
        file,
        HintKinds {
            types: true,
            parameter_names: false,
            ..HintKinds::default()
        },
    );
    assert_eq!(
        found,
        [
            ("var s".to_owned(), ": Box".to_owned()),
            ("n = x".to_owned(), ": Box".to_owned()),
        ]
    );
}

/// REQ-8481, REQ-8482: a Kotlin local, a destructuring entry and a
/// lambda parameter get their types. An implicit `it` gets none until
/// inference types it (BUG-0832), so its lambda shows no hint.
#[test]
fn kotlin_locals_and_lambdas_get_their_types() {
    let text = "class Box\nclass Pair(val a: Box, val b: Box) {\n    operator fun component1() = a\n    operator fun component2() = b\n}\nfun f(p: Pair) {\n    val n = 1\n    val typed: Int = 2\n    val (x, y) = p\n    val g: (Box) -> Int = { s -> 1 }\n    val h: (Box) -> Int = { 2 }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = labels(&db, file);
    assert_eq!(
        found,
        [": Int", ": Box", ": Box", ": Box", "it: Box"],
        "{found:?}"
    );
}

/// An `it` hint goes right after its lambda's `{`, past the trivia the
/// lambda node's range starts with.
#[test]
fn an_it_hint_goes_after_the_lambdas_brace() {
    let text =
        "fun f() {\n    val h: (Int) -> Int = /* one */ { 2 }\n    listOf(1).map  {\n it }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let root = SyntaxNode::new_root(
        vlie_parser::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let braces: Vec<usize> = text
        .match_indices('{')
        .skip(1)
        .map(|(at, _)| at + 1)
        .collect();
    let mut found = Vec::new();
    for func in crate::navigation::file_bodies(db.db(), file) {
        let body = vlie_hir::function_body(db.db(), func);
        for (expr, data) in body.body.exprs.iter() {
            if !matches!(data, Expr::Lambda { .. }) {
                continue;
            }
            let ptr = body
                .source_map
                .expr_map_back
                .get(expr)
                .unwrap()
                .as_ref()
                .unwrap();
            found.push(lambda_brace_end(&root, ptr.range).map(usize::from));
        }
    }
    found.sort();
    assert_eq!(found, braces.iter().map(|&b| Some(b)).collect::<Vec<_>>());
}

#[test]
fn library_parameter_names_come_from_method_parameters() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Client.java");
    std::fs::write(&source, "package lib; public class Client { public static void send(int timeout, boolean retry) {} }").unwrap();
    let status = std::process::Command::new("javac")
        .arg("-parameters")
        .arg("-d")
        .arg(dir.path())
        .arg(source)
        .status();
    if status
        .as_ref()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        assert!(std::env::var_os("CI").is_none(), "javac is required in CI");
        return;
    }
    assert!(status.unwrap().success());
    let jar = dir.path().join("client.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file("lib/Client.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&std::fs::read(dir.path().join("lib/Client.class")).unwrap())
        .unwrap();
    zip.finish().unwrap();
    let mut db = TestDb::new();
    let jars = vec![vlie_salsa::JarEntry::new(jar, [83; 16])].into();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let file = db
        .add_java("import lib.Client; class A { void f() { Client.send(10, true); } }")
        .0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["timeout:", "retry:"]);
}

#[test]
fn a_trailing_parameter_is_not_a_second_vararg_hint() {
    let mut db = TestDb::new();
    let file = db
        .add_kotlin(
            "fun join(vararg values: Int, end: String) {}\nfun f() { join(1, 2, end = \"\") }",
        )
        .0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["values:"]);
}

#[test]
fn kotlin_library_constructors_use_metadata_names() {
    let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let jars = vec![vlie_salsa::JarEntry::new(stdlib, [84; 16])].into();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let file = db
        .add_kotlin("import kotlin.Pair\nfun f() { Pair(1, 2) }")
        .0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["first:", "second:"]);
}

/// REQ-9935: literals get hints while variable and named arguments do not.
#[test]
fn literal_arguments_get_parameter_names() {
    let java = "class A {\n  void connect(String host, int timeout) {}\n  void f(String h) { connect(h, 30); }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(java).0;
    db.seal_workspace();
    let found = hints(
        &db,
        file,
        HintKinds {
            types: false,
            parameter_names: true,
            ..HintKinds::default()
        },
    );
    assert_eq!(found, [("t(h, ".to_owned(), "timeout:".to_owned())]);
    let kotlin = "fun connect(host: String, timeout: Int, retry: Boolean) {}\nfun f(h: String) { connect(h, 30, retry = true) }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["timeout:"]);
}

/// BUG-0927: a Kotlin string with no template is a literal argument
/// (REQ-9935).
#[test]
fn kotlin_string_arguments_get_parameter_names() {
    let kotlin = "fun greet(name: String, times: Int) {}\nfun f() { greet(\"x\", 2) }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["name:", "times:"]);
}

/// REQ-9937: each kind turns off on its own.
#[test]
fn each_kind_turns_off_on_its_own() {
    let text = "class A {\n  void take(int n) {}\n  void f() { var s = \"x\"; take(1); }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let all = TextRange::up_to(TextSize::of(text));
    let only = |types, parameter_names| {
        inlay_hints(
            db.db(),
            file,
            all,
            HintKinds {
                types,
                parameter_names,
                lambda_receivers: false,
                lambda_returns: false,
            },
        )
        .into_iter()
        .map(|h| h.kind)
        .collect::<Vec<_>>()
    };
    assert_eq!(only(true, false), [HintKind::Type]);
    assert_eq!(only(false, true), [HintKind::Parameter]);
    assert!(only(false, false).is_empty());
}

/// ADR-0466: a type part names its class, so the editor can lead to it.
#[test]
fn a_type_part_names_its_class() {
    let text = "class Helper {}\nclass Bag<T> { T first() { return null; } }\nclass A {\n  void f(Bag<Helper> given) { var h = given; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let all = TextRange::up_to(TextSize::of(text));
    let found = inlay_hints(db.db(), file, all, HintKinds::default());
    let hint = found.iter().find(|h| h.kind == HintKind::Type).unwrap();
    let named: Vec<(&str, bool)> = hint
        .parts
        .iter()
        .map(|p| (p.text.as_str(), p.names.is_some()))
        .collect();
    assert_eq!(
        named,
        [
            (": ", false),
            ("Bag", true),
            ("<", false),
            ("Helper", true),
            (">", false)
        ]
    );
}

/// A workspace with `text` as a Kotlin file and the JDK and standard library
/// on its classpath, or `None` where one isn't there to find outside CI.
fn with_stdlib(text: &str) -> Option<(TestDb, SourceFile)> {
    let (Some(jdk), Some(stdlib)) = (
        vlie_stubs::detect_jdk()
            .path()
            .map(std::path::Path::to_path_buf),
        vlie_stubs::detect_kotlin_stdlib(),
    ) else {
        assert!(std::env::var_os("CI").is_none());
        return None;
    };
    let mut db = TestDb::new();
    let jars = vec![
        vlie_salsa::JarEntry::new(jdk, [85; 16]),
        vlie_salsa::JarEntry::new(stdlib, [86; 16]),
    ]
    .into();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    Some((db, file))
}

/// Each receiver and result hint as the text of its line before it and its
/// label.
fn lambda_hints(db: &TestDb, file: SourceFile) -> Vec<(String, String)> {
    let text = file.content(db.db());
    let kinds = HintKinds {
        types: false,
        parameter_names: false,
        ..HintKinds::default()
    };
    let all = TextRange::up_to(TextSize::of(&**text));
    inlay_hints(db.db(), file, all, kinds)
        .into_iter()
        .map(|hint| {
            let before = &text[..usize::from(hint.offset)];
            let line = before.rsplit('\n').next().unwrap_or(before);
            (line.trim_start().to_owned(), hint.label())
        })
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|&(before, label)| (before.to_owned(), label.to_owned()))
        .collect()
}

/// REQ-8485, REQ-8493: the standard library's builders and scope functions.
#[test]
fn builders_and_scope_functions_show_their_receiver_and_result() {
    let text = "fun f(x: String) {
    val built = buildString { }
    val length = x.let {
        val n = it.length
        n + 1
    }
    val one = x.let { it.length }
    with(x) {
        length
    }
    x.apply {
        length
    }
    Runnable {
        x.length
    }
}
";
    let Some((db, file)) = with_stdlib(text) else {
        return;
    };
    assert_eq!(
        lambda_hints(&db, file),
        pairs(&[
            ("val built = buildString {", "this: StringBuilder"),
            ("", "^let"),
            ("with(x) {", "this: String"),
            ("", "^with"),
            ("x.apply {", "this: String"),
        ])
    );
}

/// REQ-8485, REQ-8493: a declared builder, a written label, and the lambdas
/// that give no value or leave by a jump.
#[test]
fn only_a_labeled_lambda_with_a_value_shows_a_result() {
    let text = "class Dsl
fun dsl(block: Dsl.() -> Unit) {}
fun <T> run1(block: () -> T): T = block()
fun interface Action { fun act() }
fun interface Source { fun get(): Int }
fun action(a: Action) {}
fun source(s: Source) {}
fun f() {
    dsl {
        1
    }
    run1 outer@{
        1
    }
    val unlabeled = {
        1
    }
    action {
        1
    }
    source {
        2
    }
    run1<Int> {
        throw RuntimeException()
    }
    run1 {
        val last = 1
    }
    run1(fun(): Int {
        return 1
    })
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = hints(
        &db,
        file,
        HintKinds {
            types: false,
            parameter_names: false,
            ..HintKinds::default()
        },
    );
    let labels: Vec<&str> = found.iter().map(|(_, label)| label.as_str()).collect();
    assert_eq!(labels, ["this: Dsl", "^outer", "^source"], "{found:?}");
}

/// REQ-9937: each lambda kind turns off on its own.
#[test]
fn each_lambda_kind_turns_off_on_its_own() {
    let text = "class Dsl
fun <T> dsl(block: Dsl.() -> T) {}
fun f() {
    dsl {
        1
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let only = |lambda_receivers, lambda_returns| {
        let kinds = HintKinds {
            types: false,
            parameter_names: false,
            lambda_receivers,
            lambda_returns,
        };
        let all = TextRange::up_to(TextSize::of(text));
        inlay_hints(db.db(), file, all, kinds)
            .into_iter()
            .map(|h| h.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(only(true, false), [HintKind::Receiver]);
    assert_eq!(only(false, true), [HintKind::Return]);
    assert!(only(false, false).is_empty());
}

/// REQ-8493: the resolved call says whether a lambda implements a constructed
/// interface, so a factory function of the interface's name keeps the value
/// its parameter takes.
#[test]
fn a_constructed_interface_discards_a_value_and_its_factory_does_not() {
    let constructed = "fun interface Action { fun act() }
annotation class Marked
fun interface Source<T> { fun get(): T }
fun f() {
    Action {
        1
    }
    Action(@Marked {
        2
    })
    Source<Unit> {
        3
    }
    Source<Int> {
        4
    }
}
";
    let factory = "fun interface Action { fun act() }
fun Action(block: () -> Int): Action = Action { println(block()) }
fun f() {
    Action {
        1
    }
}
";
    for (text, expected) in [(constructed, "^Source"), (factory, "^Action")] {
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), [expected], "{text}");
    }
}
