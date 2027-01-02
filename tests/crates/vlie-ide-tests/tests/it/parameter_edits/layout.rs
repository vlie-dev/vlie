// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[track_caller]
fn java(before: &str, at: &str, title: &str, after: &str) {
    let source = |list: &str| format!("class A {{\n    void f({list}) {{}}\n}}");
    check("A.java", &source(before), at, title, &source(after));
}

#[test]
fn a_removed_parameter_takes_its_comments_and_line() {
    java("int a", "a) {", REMOVE, "");
    java("int a, int b", "a, ", REMOVE, "int b");
    java("int a, int b", "b) {", REMOVE, "int a");
    java(
        "/* A */ int a, /* B */ int b",
        "a, ",
        REMOVE,
        "/* B */ int b",
    );
    java(
        "int a /* A */, int b /* B */",
        "b /*",
        REMOVE,
        "int a /* A */",
    );
    java(
        "\n        int a, // first\n        int b // second\n    ",
        "a, ",
        REMOVE,
        "\n        int b // second\n    ",
    );
    java(
        "\n        int a, // first\n        int b // second\n    ",
        "b //",
        REMOVE,
        "\n        int a // first\n    ",
    );
    java(
        "\n        // first\n        int a,\n        // second\n        int b\n    ",
        "b\n",
        REMOVE,
        "\n        // first\n        int a\n    ",
    );
}

#[test]
fn a_trailing_comma_stays() {
    let source = |list: &str| format!("fun f({list}) {{}}");
    for (before, at, after) in [
        ("\n    a: Int,\n    b: Int,\n", "a: ", "\n    b: Int,\n"),
        ("\n    a: Int,\n    b: Int,\n", "b: ", "\n    a: Int,\n"),
        ("\n    a: Int,\n", "a: ", ""),
    ] {
        check("a.kt", &source(before), at, REMOVE, &source(after));
    }
}

#[test]
fn swapped_parameters_trade_their_comments() {
    java("int a, long b", "a, ", RIGHT, "long b, int a");
    java(
        "/* A */ int a, long b /* B */",
        "a, ",
        RIGHT,
        "long b /* B */, /* A */ int a",
    );
    java(
        "\n        int a, // first\n        long b // second\n    ",
        "a, ",
        RIGHT,
        "\n        long b, // second\n        int a // first\n    ",
    );
    java(
        "\n        // first\n        int a,\n        // second\n        long b\n    ",
        "b\n",
        LEFT,
        "\n        // second\n        long b,\n        // first\n        int a\n    ",
    );
}

#[test]
fn an_argument_takes_its_comments() {
    let source = |parameters: &str, arguments: &str| {
        format!(
            "class A {{\n    void f({parameters}) {{}}\n    void g() {{\n        f({arguments});\n    }}\n}}"
        )
    };
    check(
        "A.java",
        &source("int a, long b", "/* a */ 1, /* b */ 2L"),
        "a, ",
        RIGHT,
        &source("long b, int a", "/* b */ 2L, /* a */ 1"),
    );
    check(
        "A.java",
        &source(
            "int a, long b",
            "\n            1, // a\n            2L // b\n        ",
        ),
        "a, ",
        REMOVE,
        &source("long b", "\n            2L // b\n        "),
    );
}

#[test]
fn a_removed_parameter_takes_its_documentation() {
    let source = |tag: &str, list: &str| {
        format!(
            "class A {{\n    /**\n     * Runs.\n     *\n{tag}     * @param b the second\n     */\n    void f({list}) {{}}\n}}"
        )
    };
    check(
        "A.java",
        &source(
            "     * @param a the first,\n     *          of two\n",
            "int a, int b",
        ),
        "a, ",
        REMOVE,
        &source("", "int b"),
    );
    check(
        "a.kt",
        "/**\n * Runs.\n * @param a the first\n */\nfun f(a: Int) {}",
        "a: Int",
        REMOVE,
        "/**\n * Runs.\n */\nfun f() {}",
    );
}

#[test]
fn windows_line_ends_are_kept() {
    let source = |line: &str, argument: &str, list: &str| {
        format!(
            "class A {{\r\n    int n() {{ return 1; }}\r\n    void f({list}) {{}}\r\n    void g() {{\r\n{line}        f({argument});\r\n    }}\r\n}}"
        )
    };
    let text = source("", "n()", "int a");
    let mut db = vlie_test_mocks::TestDb::new();
    let (file, _) = db.add_java(&text);
    db.seal_workspace();
    let at = TextRange::empty((text.find("a) {}").unwrap() as u32).into());
    let (_, data) = &RemoveParameter.offer_range(db.db(), file, at)[0];
    let edit = compute_code_action(db.db(), file, data, &FormatOptions::default()).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(&text, &edit.file_edits[0].edits),
        source("        n();\r\n", "", "")
    );
}
