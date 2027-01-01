// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_signature::signature_help;
use vlie_salsa::TestDb;

fn at(text: &str, needle: &str) -> TextSize {
    TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
}

/// The labels of the signature help at `needle`'s end in `text`, over the
/// nameless jar, beside a source archive when `source` is given.
fn nameless_labels(text: &str, needle: &str, source: Option<&str>) -> Vec<String> {
    let (db, file, _dir) = vlie_ide_tests::test_jar::nameless_box(text, source);
    let help = signature_help(db.db(), file, at(text, needle)).unwrap();
    let mut labels: Vec<String> = help.signatures.into_iter().map(|s| s.label).collect();
    labels.sort();
    labels
}

/// REQ-8706: signature help names a library method's or constructor's
/// parameters from the class's source archive, and shows their types
/// where it has none, never `argN`.
#[test]
fn a_library_signature_shows_source_names_or_else_types() {
    let method = "import p.Box;\nclass U { void f(Box box) { box.put(\"k\", 1); } }";
    let constructor = "import p.Box;\nclass U { void f() { new Box(\"a\", 1); } }";
    assert_eq!(
        nameless_labels(method, "box.put(", None),
        ["void put(String, int)"]
    );
    assert_eq!(
        nameless_labels(constructor, "new Box(", None),
        ["Box(String, int)"]
    );
    let source = Some(vlie_ide_tests::test_jar::BOX_SOURCE);
    assert_eq!(
        nameless_labels(method, "box.put(", source),
        ["void put(String key, int count)"]
    );
    assert_eq!(
        nameless_labels(constructor, "new Box(", source),
        ["Box(String label, int size)"]
    );
}

/// The labels at the end of `needle` in the last of the Kotlin `files`,
/// over the fixture archives.
fn kotlin_labels(files: &[&str], needle: &str) -> Vec<String> {
    let mut db = TestDb::new();
    let mut last = None;
    for text in files {
        last = Some((db.add_kotlin(text).0, *text));
    }
    db.seal_workspace();
    let fixtures = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../vlie-binary-library-tests/tests/fixtures/"
    );
    let archives = [
        "stdlib-slice.jar",
        "kotlin-callables.jar",
        "kotlin-renamed-facade.jar",
    ];
    vlie_ide_symbol_queries::callables::tests::use_archives(
        &mut db,
        archives.map(|jar| std::path::Path::new(fixtures).join(jar)),
    );
    let (file, text) = last.unwrap();
    signature_help(db.db(), file, at(text, needle))
        .into_iter()
        .flat_map(|help| help.signatures)
        .map(|signature| signature.label)
        .collect()
}

/// REQ-1369: a call on a value lists the library's extensions in scope as
/// Kotlin declares them, without the receiver and under their Kotlin
/// name, from an import, an alias, a star import or the default imports.
#[test]
fn a_call_lists_the_library_extensions_in_scope() {
    let calls = |import: &str, call: &str| {
        let text = format!("package u\n{import}\nfun f() {{ {call}) }}\n");
        kotlin_labels(&[&text], call)
    };
    let shout = "import lib.calls.shout";
    assert_eq!(calls(shout, "\"a\".shout("), ["fun String.shout(): String"]);
    let alias = "import lib.calls.shout as yell";
    assert_eq!(calls(alias, "\"a\".yell("), ["fun String.shout(): String"]);
    assert_eq!(
        calls("import lib.calls.*", "\"a\".shout("),
        ["fun String.shout(): String"]
    );
    let total = "import lib.calls.total";
    assert_eq!(
        calls(total, "listOf(1).total("),
        ["fun Iterable<Int>.total(): Int"]
    );
    let clamp = "import lib.calls.clampTo";
    assert_eq!(
        calls(clamp, "1.clampTo("),
        ["fun Int.clampTo(limit: Int): Int"]
    );
    assert_eq!(
        calls("", "\"a\".let("),
        ["inline fun <R> String.let(block: (String) -> R): R"]
    );
    assert_eq!(calls("", "\"a\".shout("), [""; 0]);
    let nullable = "import lib.calls.*\nval s: String? = null";
    assert_eq!(calls(nullable, "s?.shout("), ["fun String.shout(): String"]);
    assert_eq!(
        calls(nullable, "s.orDash("),
        ["fun String?.orDash(): String"]
    );
}

/// REQ-1369, REQ-1370: a call whose arguments aren't typed yet lists the
/// members of its receiver, a safe call's as well.
#[test]
fn a_member_call_without_its_arguments_lists_the_member() {
    for (declared, call) in [("C", "c.m("), ("C?", "c?.m("), ("C?", "c?.n(")] {
        let text = format!(
            "package u\nclass C {{ fun m(a: Int) {{}}\n fun n() {{}} }}\n\
             fun f(c: {declared}) {{ {call}) }}\n"
        );
        let expected = if call.contains('m') {
            "m(a: Int)"
        } else {
            "n()"
        };
        assert_eq!(kotlin_labels(&[&text], call), [expected], "{call}");
    }
    // Without a receiver, those of the classes around the call and the
    // top-level functions, never an extension.
    let text = "package u\nfun m(a: Int) {}\nfun Int.m(b: Int) {}\n\
        class C { fun m(c: Int) {}\n fun f() { m() } }\nfun g() { m() }\n";
    assert_eq!(
        kotlin_labels(&[text], "f() { m("),
        ["m(c: Int)", "m(a: Int)"]
    );
    assert_eq!(kotlin_labels(&[text], "g() { m("), ["m(a: Int)"]);
}

/// REQ-1369: a generic extension takes a receiver of its class, and one
/// on a bounded type parameter only a value of each bound.
#[test]
fn a_generic_extension_is_listed_for_a_receiver_that_fits() {
    let text = "package u\nopen class Base\nclass Derived : Base()\n\
        fun <T> List<T>.go(a: Int) {}\nfun <T : Base> T.go(b: Int) {}\n\
        fun <T> T.go(c: Int) {}\nfun String.go(d: Int) {}\n\
        fun f(l: List<Int>, x: Derived) { l.go(1); x.go(2) }\n";
    assert_eq!(
        kotlin_labels(&[text], "l.go("),
        ["go(a: Int)", "go(c: Int)"]
    );
    assert_eq!(
        kotlin_labels(&[text], "x.go("),
        ["go(b: Int)", "go(c: Int)"]
    );
}

/// REQ-1369: the overloads of a top-level function come from every file
/// of its package, and from no package the caller doesn't import.
#[test]
fn a_top_level_call_lists_the_overloads_of_every_file() {
    let labels = kotlin_labels(
        &[
            "package p\nfun go(a: Int) {}\nprivate fun go(hidden: Long) {}\n",
            "package p\nfun go(b: String) {}\nfun Int.go(c: Int) {}\n",
            "package other\nfun go(d: Int) {}\n",
            "package u\nimport p.go\nfun f() { go(1) }\n",
        ],
        " go(",
    );
    assert_eq!(labels, ["go(a: Int)", "go(b: String)"]);
    let library = "package u\nimport lib.calls.launch\nfun f() { launch(1) }\n";
    assert_eq!(
        kotlin_labels(&[library], " launch("),
        ["fun launch(count: Int): Int"]
    );
}

/// REQ-1369: a call through a package's name lists every overload of the
/// package, from every file and archive, whether or not one of them takes
/// the arguments, and neither an extension nor another package's function.
#[test]
fn a_package_qualified_call_lists_the_overloads_of_the_package() {
    let source = [
        "package p.q\nfun go(a: Int) {}\nprivate fun go(hidden: Long) {}\n",
        "package p.q\nfun go(b: String) {}\nfun go(b: String, c: Int) {}\n\
         fun Int.go(d: Int) {}\n",
        "package p\nfun go(e: Int) {}\n",
    ];
    let expected = ["go(a: Int)", "go(b: String)", "go(b: String, c: Int)"];
    for arguments in ["1", "\"\", 1", "", "true, true, true", "missing"] {
        let caller =
            format!("package u\nfun go(own: Int) {{}}\nfun f() {{ p.q.go({arguments}) }}\n");
        let files = [source[0], source[1], source[2], &caller];
        assert_eq!(kotlin_labels(&files, "p.q.go("), expected, "{arguments}");
    }
    let library = |arguments: &str| {
        let caller = format!("package u\nfun f() {{ lib.tools.pick({arguments}) }}\n");
        kotlin_labels(&[&caller], "lib.tools.pick(")
    };
    assert_eq!(library("\"\", 1").len(), 5);
    assert_eq!(library("").len(), 5);
}

/// REQ-1369: an extension is listed for a receiver that its bounds, its
/// type arguments and its nullability take, and for no other, whether
/// source or an archive declares it.
#[test]
fn an_extension_is_listed_only_for_a_receiver_it_takes() {
    let calls = |receiver: &str, name: &str| {
        let text = format!(
            "package u\nimport lib.tools.*\n\
             fun <T : Any> T.own(a: Int) {{}}\nfun <T> Map<String, T>.own(b: Int) {{}}\n\
             fun <T : Comparable<T>> List<T>.own(c: Int) {{}}\nfun String?.own(d: Int) {{}}\n\
             fun <T : Any> Map<T, Int?>.second() {{}}\n\
             fun f(x: {receiver}) {{ x.{name}() }}\n"
        );
        kotlin_labels(&[&text], &format!("x.{name}("))
    };
    for (receiver, own) in [
        ("String", vec!["own(d: Int)", "own(a: Int)"]),
        ("String?", vec!["own(d: Int)"]),
        ("Map<String, Int>", vec!["own(b: Int)", "own(a: Int)"]),
        ("Map<Int, Boolean>", vec!["own(a: Int)"]),
        ("List<Int>", vec!["own(c: Int)", "own(a: Int)"]),
        ("List<Any>", vec!["own(a: Int)"]),
    ] {
        assert_eq!(calls(receiver, "own"), own, "{receiver}");
    }
    for (receiver, name, listed) in [
        ("String", "present", true),
        ("String?", "present", false),
        ("Map<String, Int>", "named", true),
        ("Map<Int, Boolean>", "named", false),
        ("Map<String, Int?>", "second", true),
        ("Map<String?, Int>", "second", false),
    ] {
        let found = calls(receiver, name);
        assert_eq!(!found.is_empty(), listed, "{receiver}.{name}: {found:?}");
    }
    // A value the code around the call shows not to be null is taken, and
    // so is an implicit receiver.
    for body in [
        "if (x != null) { x.present() }",
        "x?.present()",
        "with(\"\") { present() }",
    ] {
        let text = format!("package u\nimport lib.tools.present\nfun f(x: String?) {{ {body} }}\n");
        assert_eq!(
            kotlin_labels(&[&text], "present("),
            ["fun String.present(): String"],
            "{body}"
        );
    }
}

#[test]
fn early_signatures_use_source_overloads_and_named_arguments() {
    use vlie_salsa::AvailabilityLevel::*;
    for (language, source, caller, needle, index) in [
        (
            Language::Java,
            "class Pair { Pair(int a) {} Pair(int a, int b) {} }",
            "class Use { Pair f() { return new Pair(1, 2); } }",
            "Pair(1, ",
            1,
        ),
        (
            Language::Java,
            "class Pair<T> { Pair(int a, int b) {} }",
            "class Use { Pair<Integer> f() { return new Pair<Integer>(1, 2); } }",
            "Pair<Integer>(1, ",
            0,
        ),
        (
            Language::Kotlin,
            "fun pair(a: Int, b: Int) {}",
            "fun f() { pair(b = 2, a = 1) }",
            "pair(b = ",
            0,
        ),
    ] {
        for same_file in [true, false] {
            let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
            let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
            let text = if same_file {
                format!("{source}\n{caller}")
            } else {
                db.add_file_lang(source, language);
                caller.to_owned()
            };
            let file = db.add_file_lang(&text, language).0;
            db.seal_workspace();
            let help = |db: &TestDb| signature_help(db.db(), file, at(&text, needle));
            assert!(help(&db).is_none());
            *logs.lock() = Some(Vec::new());
            db.set_availability(OpenFilesParsed);
            assert_eq!(help(&db).is_some(), same_file, "{text}");
            db.set_availability(FullyParsed);
            let found = help(&db).unwrap();
            assert_eq!(
                (
                    found.active_signature,
                    found.signatures[index].active_parameter
                ),
                (index, Some(1))
            );
            let queries = logs.lock().take().unwrap().join("");
            assert!(!queries.contains("inference("), "{queries}");
        }
    }
}

/// REQ-1369, REQ-8777: before inference a qualified call lists the
/// overloads of the class its qualifier names, never a same-named
/// method of the class around the call, an unqualified one those of the
/// classes around it, and the overload whose arity is exact is active
/// whatever the order they are declared in, at both levels before
/// `FullSemantic`, in Java and Kotlin.
#[test]
fn early_signatures_list_the_callee_overloads_and_rank_exact_arity() {
    use vlie_salsa::AvailabilityLevel::*;
    let java_lib = "class Lib { static void f(int n) {} }";
    let kotlin_lib = "object Lib { fun f(n: Int) {} }";
    // (language, the file declaring the callee, the caller, the call,
    // the expected labels and active signature)
    let cases = [
        (
            Language::Java,
            java_lib,
            "class Use { void f(String s) {} void g() { Lib.f(1); } }",
            "Lib.f(",
            vec!["f(int n)"],
            0,
        ),
        (
            Language::Kotlin,
            kotlin_lib,
            "class Use { fun f(s: String) {}\n fun g() { Lib.f(1) } }",
            "Lib.f(",
            vec!["f(n: Int)"],
            0,
        ),
        (
            Language::Java,
            "",
            "class A { void f(int a, int b) {} void f(int a) {} void g() { f(1); } }",
            "f(1",
            vec!["f(int a, int b)", "f(int a)"],
            1,
        ),
        (
            Language::Kotlin,
            "",
            "class A { fun f(a: Int, b: Int) {}\n fun f(a: Int) {}\n fun g() { f(1) } }",
            "f(1",
            vec!["f(a: Int, b: Int)", "f(a: Int)"],
            1,
        ),
        (
            Language::Java,
            "",
            "class Other { void f(int a) {} }\nclass A { void g() { f(1); } }",
            "f(1",
            vec![],
            0,
        ),
    ];
    for (language, declaring, caller, needle, labels, active) in cases {
        for same_file in [true, false] {
            if declaring.is_empty() && !same_file {
                continue;
            }
            for level in [OpenFilesParsed, FullyParsed] {
                let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
                let mut db = TestDb::with_logs_at(logs.clone(), level);
                let text = if same_file {
                    format!("{declaring}\n{caller}")
                } else {
                    db.add_file_lang(declaring, language);
                    caller.to_owned()
                };
                let file = db.add_file_lang(&text, language).0;
                db.seal_workspace();
                *logs.lock() = Some(Vec::new());
                let help = signature_help(db.db(), file, at(&text, needle));
                let queries = logs.lock().take().unwrap().join("");
                assert!(!queries.contains("inference("), "{queries}");
                // Another file's class is found from `FullyParsed` on.
                let expected = if same_file || level == FullyParsed {
                    labels.clone()
                } else {
                    Vec::new()
                };
                let found: Vec<String> = help
                    .iter()
                    .flat_map(|h| h.signatures.iter().map(|s| s.label.clone()))
                    .collect();
                assert_eq!(found, expected, "{level:?}: {text}");
                if let Some(help) = help {
                    assert_eq!(help.active_signature, active, "{level:?}: {text}");
                }
            }
        }
    }
}

/// A file two compilations compile has a view in each one's module.
/// Before inference its overloads still come once each, not once a
/// view, in Java and Kotlin.
#[test]
fn a_file_two_modules_compile_gives_each_overload_once() {
    use std::collections::BTreeMap;

    use smol_str::SmolStr;

    for (language, path, source, caller, needle, labels) in [
        (
            Language::Java,
            "shared/Pair.java",
            "class Pair { Pair(int a) {} Pair(int a, int b) {} }",
            "class Use { Pair f() { return new Pair(1, 2); } }",
            "Pair(1, ",
            ["Pair(int a)", "Pair(int a, int b)"],
        ),
        (
            Language::Kotlin,
            "shared/pair.kt",
            "fun pair(a: Int) {}\nfun pair(a: Int, b: Int) {}",
            "fun f() { pair(1, 2) }",
            "pair(1, ",
            ["pair(a: Int)", "pair(a: Int, b: Int)"],
        ),
    ] {
        let mut db = TestDb::at_availability(vlie_salsa::AvailabilityLevel::FullyParsed);
        let first = db.add_file_at(path, source, language).1;
        let (file, user) = db.add_file_lang(caller, language);
        let second = db.add_file_at(path, source, language).1;
        db.seal_workspace();
        // The user's module sits between the two views' modules, so the
        // views aren't neighbors in the declaring files.
        let by_file = BTreeMap::from([
            (first, SmolStr::new("a")),
            (user, SmolStr::new("b")),
            (second, SmolStr::new("c")),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let help = signature_help(db.db(), file, at(caller, needle)).unwrap();
        let found: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(found, labels, "{path}");
    }
}

/// An extension of a common file comes once to a call from a source set
/// that refines the common one and so reads the file as well.
#[test]
fn an_extension_of_a_common_file_comes_once_to_a_refining_source_set() {
    use std::collections::BTreeMap;

    use smol_str::SmolStr;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let source = "package p\nfun Box.pad(a: Int) {}\nfun Box.pad(a: Int, b: Int) {}";
    let caller = "package p\nfun f(box: Box) { box.pad(1, 2) }";
    let mut db = TestDb::new();
    let class = db
        .add_file_at("lib/Box.kt", "package p\nclass Box", Language::Kotlin)
        .1;
    let common = db.add_file_at("common/pad.kt", source, Language::Kotlin).1;
    let platform = db.add_file_at("common/pad.kt", source, Language::Kotlin).1;
    let (file, user) = db.add_file_lang(caller, Language::Kotlin);
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: SmolStr::new(":app"),
        name: name.into(),
    };
    let common_set = Compilation {
        depends_on: vec![id("lib")],
        ..Compilation::default()
    };
    let refining = Compilation {
        kmp_depends_on: vec![id("commonMain")],
        ..Compilation::default()
    };
    let by_file = BTreeMap::from([
        (class, id("lib")),
        (common, id("commonMain")),
        (platform, id("jvmMain")),
        (user, id("jvmMain")),
    ]);
    let compilations = BTreeMap::from([
        (id("lib"), Compilation::default()),
        (id("commonMain"), common_set),
        (id("jvmMain"), refining),
    ]);
    let table = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(table);
    let help = signature_help(db.db(), file, at(caller, "pad(1, ")).unwrap();
    let found: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(found, ["pad(a: Int)", "pad(a: Int, b: Int)"]);
}

/// A Kotlin named argument marks the parameter it names
/// (REQ-8777).
#[test]
fn a_named_argument_marks_the_parameter_it_names() {
    let text = "fun greet(greeting: String, name: String, times: Int) {}\n\
                fun f() { greet(\"hi\", times = 2, name = \"x\") }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "times = ")).unwrap();
    assert_eq!(
        help.signatures[help.active_signature].active_parameter,
        Some(2)
    );
    let help = signature_help(db.db(), file, at(text, "name = ")).unwrap();
    assert_eq!(
        help.signatures[help.active_signature].active_parameter,
        Some(1)
    );
    let help = signature_help(db.db(), file, at(text, "greet(\"h")).unwrap();
    assert_eq!(
        help.signatures[help.active_signature].active_parameter,
        Some(0)
    );
}

#[test]
fn the_innermost_call_and_the_argument_at_the_cursor_are_active() {
    let text = "class A { int pick(int a) { return a; } int pick(int a, int b) { return b; } \
                int wrap(int x) { return x; } int f() { return wrap(pick(1, 2)); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "pick(1, ")).unwrap();
    let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["pick(int a)", "pick(int a, int b)"]);
    assert_eq!(
        (
            help.active_signature,
            help.signatures[help.active_signature].active_parameter
        ),
        (1, Some(1))
    );
    let (start, end) = help.signatures[1].parameters[1];
    assert_eq!(
        &help.signatures[1].label[start as usize..end as usize],
        "int b"
    );

    let outer = signature_help(db.db(), file, at(text, "return wrap(")).unwrap();
    assert_eq!(outer.signatures[0].label, "wrap(int x)");
}

#[test]
fn a_constructor_call_lists_the_constructors() {
    let text =
        "class P { P(int x) {} P(int x, int y) {} }\nclass A { P f() { return new P(1, 2); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "new P(")).unwrap();
    let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["P(int x)", "P(int x, int y)"]);
    assert_eq!(help.active_signature, 1);
}

/// REQ-1369: of two constructors with one parameter each, the active one is
/// the one inference chose for the argument, not the first that takes
/// one argument.
#[test]
fn a_constructor_call_marks_the_constructor_inference_chose() {
    let text = "class P { P(int x) {} P(String s) {} }\nclass A { P f() { return new P(\"a\"); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "new P(")).unwrap();
    assert_eq!(help.signatures[help.active_signature].label, "P(String s)");
}

#[test]
fn documented_overloads_carry_their_commonmark_documentation() {
    for (language, text, needle, expected) in [
        (
            Language::Java,
            "class A {\n  /** Adds {@code a}. */\n  int add(int a) { return a; }\n  /// Adds **both**.\n  int add(int a, int b) { return a; }\n  int f() { return add(1, 2); }\n}\n",
            "add(1, ",
            ["Adds `a`.", "Adds **both**."],
        ),
        (
            Language::Kotlin,
            "/** Adds [a]. */\nfun add(a: Int): Int = a\n/**\n * Adds both.\n */\nfun add(a: Int, b: Int): Int = a\nfun f() = add(1, 2)\n",
            "add(1, ",
            ["Adds [a].", "Adds both."],
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, needle)).unwrap();
        let docs: Vec<_> = help
            .signatures
            .iter()
            .map(|signature| signature.documentation.as_deref())
            .collect();
        assert_eq!(docs.len(), 2, "{language:?}: {docs:?}");
        for expected in expected {
            assert!(docs.contains(&Some(expected)), "{language:?}: {docs:?}");
        }
    }
}

/// REQ-8777: a Kotlin lambda after the parentheses is part of the call.
#[test]
fn a_trailing_lambda_keeps_signature_help() {
    let text = "fun run(a: Int = 0, block: () -> Unit) {}\nfun f() { run() {} }\n";
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, Language::Kotlin).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "{ run(")).unwrap();
    assert_eq!(help.signatures[0].label, "run(a: Int, block: () -> Unit)");
}

/// REQ-1369: the methods and constructors of a class a body declares are
/// listed as those of any other class.
#[test]
fn a_class_declared_in_a_body_lists_its_overloads() {
    let java = Language::Java;
    let kotlin = Language::Kotlin;
    for (language, text, needle, labels) in [
        (
            java,
            "class A { void f() { class L { L(int a) {} L(int a, int b) {} } new L(1, 2); } }",
            "new L(1, ",
            &["L(int a)", "L(int a, int b)"][..],
        ),
        (
            java,
            "class A { void f() { class L { private void g(int a) {} void g(String... b) {} } \
             new L().g(1); } }",
            ".g(",
            &["g(int a)", "g(String... b)"],
        ),
        (
            java,
            "class B { void g(int a) {} void g(long a) {} } class A { void f() { \
             new B() { void g(int b) {} void h() { g(1); } }; } }",
            "h() { g(",
            &["g(int b)", "g(long a)"],
        ),
        (
            kotlin,
            "fun f() { class L(a: Int, b: Int); L(1, 2) }",
            "L(1, ",
            &["L(a: Int, b: Int)"],
        ),
        (
            kotlin,
            "fun f() { val o = object { fun g(a: Int) {}\n fun g(vararg b: String) {} }\n o.g(1) }",
            "o.g(",
            &["g(a: Int)", "g(vararg b: String)"],
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, needle));
        let found: Vec<String> = help
            .into_iter()
            .flat_map(|help| help.signatures)
            .map(|s| s.label)
            .collect();
        assert_eq!(found, labels, "{text}");
    }
}

/// REQ-1369: a Kotlin class's name before the dot is its companion object.
#[test]
fn a_call_through_a_class_name_lists_the_companions_functions() {
    let declared = "class A { companion object { fun g(a: Int) {}\n fun g(a: String) {} } }\n";
    for call in ["A.g(1)", "A.g()", "A.Companion.g(1)"] {
        let text = format!("{declared}fun f() {{ {call} }}");
        let mut db = TestDb::new();
        let file = db.add_kotlin(&text).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(&text, ".g("));
        let labels: Vec<String> = help
            .into_iter()
            .flat_map(|help| help.signatures)
            .map(|s| s.label)
            .collect();
        assert_eq!(labels, ["g(a: Int)", "g(a: String)"], "{call}");
    }
}

/// The labels, the active signature's index and its active parameter at the
/// `|` of the Kotlin `text`, with every signature's label.
fn kotlin_help(text: &str) -> Option<(Vec<String>, usize, usize)> {
    let offset = u32::try_from(text.find('|').unwrap()).unwrap();
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text.replacen('|', "", 1)).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, offset.into())?;
    let labels = help.signatures.iter().map(|s| s.label.clone()).collect();
    let active = help.signatures[help.active_signature].active_parameter?;
    Some((labels, help.active_signature, active))
}

/// REQ-1369, REQ-8777: a call of a function a Kotlin body declares shows its
/// parameters, before every argument is written too, and lists it before the
/// function of its name outside the body.
#[test]
fn a_call_of_a_local_function_shows_its_parameters() {
    let g = "g(a: Int, vararg b: String)";
    for (text, labels, parameter) in [
        (
            "fun f() { fun g(a: Int, vararg b: String) {}\n g(1, \"\", |\"\") }",
            &[g][..],
            1,
        ),
        (
            "fun f() { fun g(a: Int, vararg b: String) {}\n g(|) }",
            &[g],
            0,
        ),
        (
            "fun f() { fun g(a: Int, vararg b: String) {}\n g(b = |\"\") }",
            &[g],
            1,
        ),
        (
            "fun f() { fun g(a: Int, vararg b: String) {}\n object { fun h() { g(1, |) } } }",
            &[g],
            1,
        ),
        (
            "fun g(a: String) {}\nfun f() { fun g(a: Int) {}\n g(|1) }",
            &["g(a: Int)", "g(a: String)"],
            0,
        ),
    ] {
        let expected = Some((
            labels.iter().map(ToString::to_string).collect(),
            0,
            parameter,
        ));
        assert_eq!(kotlin_help(text), expected, "{text}");
    }
}

/// REQ-1369, REQ-8777: a call of a value of a function type shows the type's
/// parameters, with the names it gives them, whatever holds the value.
#[test]
fn a_call_of_a_function_value_shows_the_parameters_of_its_type() {
    for (text, label, parameter) in [
        (
            "fun f(b: (Int, s: String) -> Unit) { b(1, |) }",
            "b(Int, s: String)",
            1,
        ),
        (
            "fun f() { val b: ((n: Int) -> Unit) = {}\n b(|1) }",
            "b(n: Int)",
            0,
        ),
        ("fun f() { val b = { n: Int -> n }\n b(|) }", "b(Int)", 0),
        ("val b: (Int) -> Unit = {}\nfun f() { b(|1) }", "b(Int)", 0),
        (
            "class A(val b: (n: Int) -> Unit) { fun f() { b(|1) } }",
            "b(n: Int)",
            0,
        ),
        (
            "class A<T>(val b: (T, Int) -> Unit)\nfun f(a: A<Long>) { a.b(1L, |2) }",
            "b(Long, Int)",
            1,
        ),
        (
            "class A(val b: (n: Int) -> Unit)\nfun f(a: A?) { a?.b(|1) }",
            "b(n: Int)",
            0,
        ),
        (
            "fun f(b: (n: Int) -> Unit) { b.invoke(|1) }",
            "invoke(n: Int)",
            0,
        ),
        (
            "fun f(b: ((n: Int) -> Unit)?) { b?.invoke(|1) }",
            "invoke(n: Int)",
            0,
        ),
        (
            "open class P<T> { val b: (T?) -> Unit = {} }\nclass A : P<Long>()\n\
          fun f(a: A) { a.b(|1L) }",
            "b(Long?)",
            0,
        ),
        (
            "fun f() { val o = object { val b: (n: Int) -> Unit = {} }\n o.b(|1) }",
            "b(n: Int)",
            0,
        ),
        (
            "fun m(): (Int) -> Unit = {}\nfun f() { m()(|1) }",
            "invoke(Int)",
            0,
        ),
        (
            "fun f(b: Long.(n: Int) -> Unit) { b(1L, |2) }",
            "b(Long, n: Int)",
            1,
        ),
        (
            "fun f(b: Long.(n: Int) -> Unit) { 1L.b(|2) }",
            "b(n: Int)",
            0,
        ),
    ] {
        let expected = Some((vec![label.to_owned()], 0, parameter));
        assert_eq!(kotlin_help(text), expected, "{text}");
    }
}

/// REQ-1369: a call of a value of a class with `operator fun invoke` lists
/// the overloads of that function, an extension's too.
#[test]
fn a_call_of_a_value_lists_the_overloads_of_its_invoke_operator() {
    let declared = "class A { operator fun invoke(n: Int) {}\n operator fun invoke(s: String) {} }\n\
                    operator fun A.invoke(n: Int, m: Int) {}\n\
                    object O { operator fun invoke(n: Int) {} }\n";
    let all = &[
        "invoke(n: Int)",
        "invoke(s: String)",
        "invoke(n: Int, m: Int)",
    ][..];
    for (body, labels, active) in [
        ("fun f(a: A) { a(|1) }", all, 0),
        ("fun f(a: A) { a(|) }", all, 0),
        ("fun f(a: A) { a(1, |2) }", all, 2),
        ("class B(val a: A)\nfun f(b: B) { b.a(|1) }", all, 0),
        ("fun f() { O(|1) }", &["invoke(n: Int)"], 0),
        (
            "class C(s: String) { companion object { operator fun invoke(n: Int) {} } }\n\
             fun f() { C(|1) }",
            &["C(s: String)", "invoke(n: Int)"],
            1,
        ),
    ] {
        let found = kotlin_help(&format!("{declared}{body}"));
        let found = found.map(|(labels, active, _)| (labels, active));
        let expected = Some((labels.iter().map(ToString::to_string).collect(), active));
        assert_eq!(found, expected, "{body}");
    }
}

/// REQ-1369: a class reaches the private functions of its companion object.
#[test]
fn a_private_function_of_the_companion_is_listed_in_its_class() {
    let text = "class A { companion object { private fun g(a: Int) {} }\n fun f() { g(|1) } }";
    assert_eq!(
        kotlin_help(text),
        Some((vec!["g(a: Int)".to_owned()], 0, 0))
    );
}

/// REQ-8777: the receiver of an extension is no parameter, so a parameter that
/// takes any number of arguments keeps its place.
#[test]
fn an_extension_keeps_the_place_of_its_vararg() {
    let text = "fun Int.v(a: Int, vararg b: Int) {}\nfun f() { 1.v(1, 2, |3) }";
    let found = kotlin_help(text);
    assert_eq!(
        found,
        Some((vec!["v(a: Int, vararg b: Int)".to_owned()], 0, 1))
    );
}

/// REQ-1369: a parameter of a function type whose own type doesn't resolve is
/// shown with the type the source writes, whatever holds the value and through
/// a typealias too.
#[test]
fn an_unresolved_parameter_of_a_function_type_is_shown_as_written() {
    let cases = [
        (
            "fun f(b: (n: Missing) -> Unit) { b(|1) }",
            "b(n: Missing)",
            0,
        ),
        (
            "fun f(b: (List<Missing>?, s: String) -> Unit) { b(|1) }",
            "b(List<Missing>?, s: String)",
            0,
        ),
        (
            "fun f(b: Missing.(n: Int) -> Unit) { b(1, |2) }",
            "b(Missing, n: Int)",
            1,
        ),
        (
            "fun f(b: ((n: Missing) -> Unit)?) { b?.invoke(|1) }",
            "invoke(n: Missing)",
            0,
        ),
        (
            "fun f() { val b = { n: Missing -> n }\n b(|1) }",
            "b(Missing)",
            0,
        ),
        (
            "typealias F = (Missing) -> Unit\nfun f(b: F) { b(|1) }",
            "b(Missing)",
            0,
        ),
        (
            "val b: (n: Missing) -> Unit = {}\nfun f() { b(|1) }",
            "b(n: Missing)",
            0,
        ),
        (
            "class A(val b: (n: Missing) -> Unit) { fun f() { b(|1) } }",
            "b(n: Missing)",
            0,
        ),
        (
            "class A<T>(val b: (T, Missing) -> Unit)\nfun f(a: A<Long>) { a.b(1L, |2) }",
            "b(Long, Missing)",
            1,
        ),
        (
            "fun f() { val o = object { val b: (n: Missing) -> Unit = {} }\n o.b(|1) }",
            "b(n: Missing)",
            0,
        ),
        (
            "fun m(): (Missing) -> Unit = {}\nfun f() { m()(|1) }",
            "invoke(Missing)",
            0,
        ),
        (
            "typealias F<T> = (T, Missing) -> Unit\nclass A(val b: F<Long>) { fun f() { b(1L, |2) } }",
            "b(Long, Missing)",
            1,
        ),
        (
            "typealias F = (n: Int) -> Unit\ntypealias G = F?\nfun f(b: G) { b?.invoke(|1) }",
            "invoke(n: Int)",
            0,
        ),
        (
            "fun f(): (n: Missing) -> Unit { val b = { s: Int -> s }\n b(|1) }",
            "b(Int)",
            0,
        ),
    ];
    let found = cases.map(|(text, ..)| kotlin_help(text));
    let expected = cases.map(|(_, label, active)| Some((vec![label.to_owned()], 0, active)));
    assert_eq!(found, expected);
}

/// REQ-8778: a call of a generic local function shows the type arguments it
/// writes, and the type parameters where it writes none.
#[test]
fn a_generic_local_function_shows_the_type_arguments_of_the_call() {
    let declared = "fun <T, R> g(a: T, b: List<T>, c: (T) -> R) {}";
    for (call, label) in [
        (
            "g<Long, String?>(|)",
            "g(a: Long, b: List<Long>, c: (Long) -> String?)",
        ),
        (
            "g<Long, String?>(1L, |)",
            "g(a: Long, b: List<Long>, c: (Long) -> String?)",
        ),
        ("g<Long>(|)", "g(a: T, b: List<T>, c: (T) -> R)"),
        ("g(1L, |)", "g(a: T, b: List<T>, c: (T) -> R)"),
    ] {
        let text = format!("fun f() {{ {declared}\n {call} }}");
        let found = kotlin_help(&text).map(|(labels, ..)| labels);
        assert_eq!(found, Some(vec![label.to_owned()]), "{call}");
    }
}

/// REQ-1369: the name of a Kotlin class without a companion object reaches no
/// function of its instances, and the name of a Java class its static methods.
#[test]
fn a_call_through_a_class_name_lists_no_function_of_its_instances() {
    let text = "class A { fun g(a: Int) {} }\nfun f() { A.g(|1) }";
    assert_eq!(kotlin_help(text), None);

    let caller = "fun f() { J.g(1) }";
    let mut db = TestDb::new();
    db.add_java("class J { void g(int a) {} static void g(String a) {} }");
    let file = db.add_kotlin(caller).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(caller, "J.g(")).unwrap();
    let found: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(found, ["fun g(a: String!): Unit"]);
}

/// REQ-1369: a function whose name takes backticks is shown with them, a
/// member, a top-level or a local one and a value of a function type.
#[test]
fn a_function_name_that_needs_backticks_is_shown_in_them() {
    for (text, label) in [
        (
            "fun `my fun`(a: Int) {}\nfun f() { `my fun`(|1) }",
            "`my fun`(a: Int)",
        ),
        (
            "class A { fun `is`(`in`: Int) {} }\nfun f(a: A) { a.`is`(|1) }",
            "`is`(`in`: Int)",
        ),
        (
            "fun f() { fun `my fun`(a: Int) {}\n `my fun`(|1) }",
            "`my fun`(a: Int)",
        ),
        (
            "fun f(`my fun`: (Int) -> Unit) { `my fun`(|1) }",
            "`my fun`(Int)",
        ),
        (
            "fun `plain`(a: Int) {}\nfun f() { `plain`(|1) }",
            "plain(a: Int)",
        ),
    ] {
        assert_eq!(
            kotlin_help(text),
            Some((vec![label.to_owned()], 0, 0)),
            "{text}"
        );
    }
}

/// REQ-1369: a private function of a class a Kotlin body declares is listed
/// inside that class alone.
#[test]
fn a_private_function_of_a_local_class_is_listed_in_that_class_alone() {
    let class = "class A { private fun g(a: Int) {}\n fun g(a: String) {}\n fun h() {";
    let labels = |text: &str| kotlin_help(text).map(|(labels, ..)| labels);
    for call in ["g(|1)", "this.g(|1)", "A().g(|1)"] {
        let text = format!("fun f() {{ {class} {call} }} }} }}");
        let both = vec!["g(a: Int)".to_owned(), "g(a: String)".to_owned()];
        assert_eq!(labels(&text), Some(both), "{call}");
    }
    let text = format!("fun f() {{ {class} }} }}\n A().g(|\"\") }}");
    assert_eq!(labels(&text), Some(vec!["g(a: String)".to_owned()]));
}
