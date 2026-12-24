// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use super::*;

fn at(text: &str, needle: &str) -> TextSize {
    TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
}

/// The labels of the signature help at `needle`'s end in `text`, over the
/// nameless jar, beside a source archive when `source` is given.
fn nameless_labels(text: &str, needle: &str, source: Option<&str>) -> Vec<String> {
    let (db, file, _dir) = crate::test_jar::nameless_box(text, source);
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
        ["put(String, int)"]
    );
    assert_eq!(
        nameless_labels(constructor, "new Box(", None),
        ["Box(String, int)"]
    );
    let source = Some(crate::test_jar::BOX_SOURCE);
    assert_eq!(
        nameless_labels(method, "box.put(", source),
        ["put(String key, int count)"]
    );
    assert_eq!(
        nameless_labels(constructor, "new Box(", source),
        ["Box(String label, int size)"]
    );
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
            assert_eq!((found.active_signature, found.active_parameter), (index, 1));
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
            "class S {} class A { void f(int a, int b) {} void f(int a) {} void g() { f(1); } }",
            "f(1",
            vec!["f(int a, int b)", "f(int a)"],
            1,
        ),
        (
            Language::Kotlin,
            "",
            "class S {} class A { fun f(a: Int, b: Int) {}\n fun f(a: Int) {}\n fun g() { f(1) } }",
            "f(1",
            vec!["f(a: Int, b: Int)", "f(a: Int)"],
            1,
        ),
        (
            Language::Java,
            "",
            "class Other { void f(int a) {} }\nclass S {} class A { void g() { f(1); } }",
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

/// BUG-0928: a Kotlin named argument marks the parameter it names
/// (REQ-8777).
#[test]
fn a_named_argument_marks_the_parameter_it_names() {
    let text = "fun greet(greeting: String, name: String, times: Int) {}\n\
                fun f() { greet(\"hi\", times = 2, name = \"x\") }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "times = ")).unwrap();
    assert_eq!(help.active_parameter, 2);
    let help = signature_help(db.db(), file, at(text, "name = ")).unwrap();
    assert_eq!(help.active_parameter, 1);
    let help = signature_help(db.db(), file, at(text, "greet(\"h")).unwrap();
    assert_eq!(help.active_parameter, 0);
}

#[test]
fn the_innermost_call_and_the_argument_at_the_cursor_are_active() {
    let text = "class S {} class A { int pick(int a) { return a; } int pick(int a, int b) { return b; } \
                int wrap(int x) { return x; } int f() { return wrap(pick(1, 2)); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "pick(1, ")).unwrap();
    let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["pick(int a)", "pick(int a, int b)"]);
    assert_eq!((help.active_signature, help.active_parameter), (1, 1));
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
    let text = "class P { P(int x) {} P(int x, int y) {} }\nclass S {} class A { P f() { return new P(1, 2); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at(text, "new P(")).unwrap();
    let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["P(int x)", "P(int x, int y)"]);
    assert_eq!(help.active_signature, 1);
}

/// #757: of two constructors with one parameter each, the active one is
/// the one inference chose for the argument, not the first that takes
/// one argument.
#[test]
fn a_constructor_call_marks_the_constructor_inference_chose() {
    let text = "class P { P(int x) {} P(String s) {} }\nclass S {} class A { P f() { return new P(\"a\"); } }";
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
