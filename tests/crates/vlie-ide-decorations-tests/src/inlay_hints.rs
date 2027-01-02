// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints through the service API (SPC-0860).

use rowan::{TextRange, TextSize};
use vlie_ide_decorations::inlay_hints::{HintKind, HintKinds, inlay_hints};
use vlie_salsa::{SourceFile, TestDb};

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
/// lambda parameter get their types, as each expression-bodied
/// `component` function does, and so does the implicit `it` of a lambda
/// that names no parameter, whether its body reads it or not.
#[test]
fn kotlin_locals_and_lambdas_get_their_types() {
    let text = "class Box\nclass Pair(val a: Box, val b: Box) {\n    operator fun component1() = a\n    operator fun component2() = b\n}\nfun f(p: Pair) {\n    val n = 1\n    val typed: Int = 2\n    val (x, y) = p\n    val g: (Box) -> Int = { s -> 1 }\n    val h: (Box) -> Int = { 2 }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = labels(&db, file);
    assert_eq!(
        found,
        [
            ": Box", ": Box", ": Int", ": Box", ": Box", ": Box", "it: Box"
        ],
        "{found:?}"
    );
}

/// A lambda converted to a functional interface shows the type of the
/// interface method's one parameter, and one whose method takes none
/// shows nothing.
#[test]
fn a_converted_lambda_gets_its_implicit_parameters_type() {
    let text = "class Box\n\
                fun interface Sizer { fun size(box: Box): Int }\n\
                fun interface Task { fun run() }\n\
                fun sized(s: Sizer) {}\n\
                fun later(t: Task) {}\n\
                fun f() {\n\
                sized { 1 }\n\
                later { 2 }\n\
                val s = Sizer { 3 }\n\
                }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(labels(&db, file), ["it: Box", ": Sizer", "it: Box"]);
}

/// The hint and the reports follow an edit of the interface method's
/// parameter in another file, and one of the lambda's parameter list.
#[test]
fn the_implicit_parameter_follows_an_edit() {
    let sizer =
        |parameter: &str| format!("fun interface Sizer {{ fun of(value: {parameter}): Int }}\n");
    let body = |lambda: &str| {
        format!(
            "class Box {{ fun size(): Int = 1 }}\nclass Bag\nfun sized(s: Sizer) {{}}\n\
             fun f() {{ sized {lambda} }}\n\
             fun g() {{ sized {{ object {{ fun n(): Int = it.size() }}; 1 }} }}\n"
        )
    };
    let mut db = TestDb::new();
    let target = db.add_kotlin(&sizer("Box")).0;
    let file = db.add_kotlin(&body("{ it.size() }")).0;
    db.seal_workspace();
    let state = |db: &TestDb| {
        let reported = vlie_analysis::all_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnresolvedReference)
            .count();
        (labels(db, file), reported)
    };
    let hints = |all: &[&str]| all.iter().map(|&hint| hint.to_owned()).collect::<Vec<_>>();
    assert_eq!(state(&db), (hints(&["it: Box", "it: Box"]), 0));

    db.set_file_text(target, &sizer("Bag"));
    assert_eq!(state(&db), (hints(&["it: Bag", "it: Bag"]), 2));

    db.set_file_text(target, &sizer("Box"));
    db.set_file_text(file, &body("{ -> it.size() }"));
    assert_eq!(state(&db), (hints(&["it: Box"]), 1));

    db.set_file_text(file, &body("{ box -> box.size() }"));
    assert_eq!(state(&db), (hints(&[": Box", "it: Box"]), 0));
}

#[test]
fn library_parameter_names_come_from_method_parameters() {
    let mut reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive(
        "virtual/client.jar".into(),
        include_bytes!("../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    let mut db = TestDb::new();
    reader.install(db.db_mut(), vec![jar]);
    let file = db
        .add_java("import fixture.Client; class A { void f() { Client.send(10, true); } }")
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
    let mut db = TestDb::new();
    let mut reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive(
        "virtual/pair.jar".into(),
        include_bytes!("../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    reader.install(db.db_mut(), vec![jar]);
    let file = db
        .add_kotlin("import fixture.Pair\nfun f() { Pair(1, 2) }")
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

/// Only an argument list gets parameter names: an infix call or an operator
/// writes none, even around a parenthesized operand, and a parenthesized
/// argument has its name before the parenthesis.
#[test]
fn a_parenthesized_literal_is_named_only_in_an_argument_list() {
    let text = "class V {\n  infix fun foo(bar: Int) = bar\n  operator fun plus(baz: Int) = baz\n  \
                operator fun get(ix: Int) = ix\n  fun call(one: Int, two: Int) = one\n}\n\
                fun g(v: V) {\n  v foo (2)\n  v + (3)\n  v[(4)]\n  v.call((5), ((6)))\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let kinds = HintKinds {
        types: false,
        ..HintKinds::default()
    };
    let owned = |(a, b): (&str, &str)| (a.to_owned(), b.to_owned());
    assert_eq!(
        hints(&db, file, kinds),
        [("call(", "one:"), ("(5), ", "two:")].map(owned)
    );

    let text = "class A { void f(int one, int two) { f((1), ((2))); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        hints(&db, file, kinds),
        [(" { f(", "one:"), ("(1), ", "two:")].map(owned)
    );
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

/// A workspace with deterministic standard-library and builder fixtures.
fn with_stdlib(text: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String { public int length() { return 0; } }");
    db.add_java("package java.lang; public class StringBuilder {}");
    db.add_java("package java.lang; public interface Runnable { void run(); }");
    let mut reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let stdlib = reader.insert_archive(
        "virtual/stdlib-slice.jar".into(),
        include_bytes!("../../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar"),
    );
    let fixture = reader.insert_archive(
        "virtual/builder.jar".into(),
        include_bytes!("../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    reader.install(db.db_mut(), vec![stdlib, fixture]);
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    (db, file)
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
    let text = "import fixture.buildString
fun f(x: String) {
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
    let (db, file) = with_stdlib(text);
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
object Nested { fun interface Task { fun run() } }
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
    Nested.Task {
        5
    }
    val expected: Source<Unit> = Source {
        6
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

#[test]
fn local_class_calls_get_the_source_parameter_names_in_both_languages() {
    for (language, source) in [
        (
            vlie_salsa::Language::Java,
            "class A { void f() { class Local { void send(int amount) {} } Local local = new Local(); local.send(42); } }",
        ),
        (
            vlie_salsa::Language::Kotlin,
            "fun f() { class Local { fun send(amount: Int) {} }; val local = Local(); local.send(42) }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let hints = inlay_hints(
            db.db(),
            file,
            TextRange::up_to(TextSize::of(source)),
            HintKinds {
                types: false,
                parameter_names: true,
                lambda_receivers: false,
                lambda_returns: false,
            },
        );
        assert_eq!(hints.len(), 1, "{language:?}: {hints:?}");
        assert_eq!(hints[0].kind, HintKind::Parameter);
        assert_eq!(hints[0].label(), "amount:");
        assert_eq!(&source[usize::from(hints[0].offset)..][..2], "42");
    }
}

#[test]
fn a_local_java_vararg_hints_only_the_first_literal_in_its_slot() {
    let source = "class A { void f() { class Local { void send(int amount, int... flags) {} } Local local = new Local(); local.send(1, 2, 3); } }";
    let (db, file) = TestDb::single_java(source);
    let hints = inlay_hints(
        db.db(),
        file,
        TextRange::up_to(TextSize::of(source)),
        HintKinds {
            types: false,
            parameter_names: true,
            lambda_receivers: false,
            lambda_returns: false,
        },
    );
    assert_eq!(
        hints
            .iter()
            .map(|hint| (hint.label(), &source[usize::from(hint.offset)..][..1]))
            .collect::<Vec<_>>(),
        [("amount:".to_owned(), "1"), ("flags:".to_owned(), "2")]
    );
}
