// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_ide_decorations::inline_values::inline_values;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

/// The lookups of `text`, stopped on the line holding `stop`, as each
/// name and the line it's on.
fn lookups(db: &TestDb, file: SourceFile, text: &str, stop: &str) -> Vec<(String, usize)> {
    let at = text.find(stop).unwrap();
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
    let size = |n: usize| TextSize::from(n as u32);
    let stopped = TextRange::new(size(line_start), size(line_end));
    let all = TextRange::up_to(size(text.len()));
    inline_values(db.db(), file, all, stopped)
        .into_iter()
        .map(|lookup| {
            let line = text[..usize::from(lookup.range.start())]
                .matches('\n')
                .count();
            (lookup.name.to_string(), line)
        })
        .collect()
}

/// REQ-9853: the parameters and the locals declared before the stop
/// are named where they're declared and used, and a local declared
/// after it isn't, in Java.
#[test]
fn java_names_the_variables_in_scope_at_the_stop() {
    let text = "class A {\n  int f(int a) {\n    int b = a + 1;\n    int c = b * 2;\n    int d = c;\n    return d;\n  }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = lookups(&db, file, text, "int d");
    assert_eq!(
        found,
        [
            ("a".to_owned(), 1),
            ("b".to_owned(), 2),
            ("a".to_owned(), 2),
            ("c".to_owned(), 3),
            ("b".to_owned(), 3),
            // A use on the stopped line, which the stop reaches.
            ("c".to_owned(), 4),
        ]
    );
}

/// REQ-9853: an inner variable that shadows an outer one is the one
/// named, and the outer one's uses aren't, in Kotlin.
#[test]
fn kotlin_names_the_inner_of_two_shadowing_variables() {
    let text = "fun f(x: Int): Int {\n    val y = x\n    run {\n        val x = 2\n        val z = x\n        return z\n    }\n}\nfun run(block: () -> Unit) {}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = lookups(&db, file, text, "return z");
    let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"z") && names.contains(&"y"), "{found:?}");
    // The parameter `x` on lines 0 and 1 is shadowed at the stop.
    assert!(
        !found.contains(&("x".to_owned(), 0)) && !found.contains(&("x".to_owned(), 1)),
        "{found:?}"
    );
    assert!(found.contains(&("x".to_owned(), 3)), "{found:?}");
}

/// RES-1078 F7: a parameter declared on the stop line is named, and a
/// stop range that starts in the method above anchors at the line it
/// ends on (REQ-1358).
#[test]
fn the_stop_anchors_at_its_end_line_and_names_bindings_declared_there() {
    let text = "class A {\n  int _height;\n  int g(int a) { return a; }\n  \
                    void setHeight(int h) { _height = h; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let on_line = lookups(&db, file, text, "void setHeight");
    assert_eq!(on_line, [("h".to_owned(), 3), ("h".to_owned(), 3)]);

    let size = |n: usize| TextSize::from(n as u32);
    let from = text.find("int g").unwrap();
    let to = text.find("h; }").unwrap() + 1;
    let all = TextRange::up_to(size(text.len()));
    let names: Vec<SmolStr> =
        inline_values(db.db(), file, all, TextRange::new(size(from), size(to)))
            .into_iter()
            .map(|lookup| lookup.name)
            .collect();
    assert_eq!(names, ["h", "h"]);
}

#[test]
fn statement_and_closing_brace_stops_keep_the_current_scope() {
    let text = "class A { void f(int n) {\n int x = n;\n while(true) {\n int y;\n continue;\n break;\n }\n return;\n }\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for stop in ["int y", "continue;", "break;", "return;", "}\n}"] {
        let names = lookups(&db, file, text, stop);
        assert!(names.contains(&("x".into(), 1)), "{stop}: {names:?}");
        if matches!(stop, "return;" | "}\n}" | "int y") {
            assert!(!names.contains(&("y".into(), 3)), "{stop}: {names:?}");
        }
    }
}

#[test]
fn an_inner_method_names_its_captures() {
    let text = "class A { void f(int x) {\n class B { int g(int y) {\n return x + y;\n } }\n } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let names = lookups(&db, file, text, "return");
    assert_eq!(
        names,
        [
            ("x".into(), 0),
            ("y".into(), 1),
            ("x".into(), 2),
            ("y".into(), 2)
        ]
    );
}

#[test]
fn a_stop_outside_a_body_names_nothing() {
    let text = "class A {\n  int field;\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert!(lookups(&db, file, text, "int field").is_empty());
}
