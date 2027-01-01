// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the entries of a Kotlin destructuring pattern take `val` and `var`
//! (`REQ-8114`, `REQ-8158`). The verdicts are `kotlinc` 2.5.0's.

use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin, parse_kotlin_script};
use vlie_syntax_kind::SyntaxKind;

/// The entries of the pattern in `statement`, and the text each error covers.
fn entries_and_faults(statement: &str) -> (usize, Vec<String>) {
    let source = format!("fun f() {{\n{statement}\n}}\nval after = 1\n");
    let parse = parse_kotlin(&source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    assert_eq!(root.text().to_string(), source);
    let entries = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .count();
    let faults = parse
        .errors()
        .iter()
        .map(|e| {
            assert_eq!(
                e.kind,
                DiagnosticKind::KUnexpectedInDestructuringPattern,
                "`{statement}`"
            );
            source[e.range].to_owned()
        })
        .collect();
    (entries, faults)
}

/// The keyword stands before the pattern of a `val` or `var`, and on each
/// entry where nothing stands before the pattern. A loop and a lambda take
/// none at all, or `val` on each.
#[test]
fn each_destructuring_form_takes_its_own_keywords() {
    for accepted in [
        "val (a, b) = p",
        "var (@A a, private b) = p",
        "(val a, var b) = p",
        "[var a, val b] = p",
        "for ((a, b) in ps) g()",
        "for ((val a, val b) in ps) g()",
        "h { (a, b) -> a }",
        "h { (val a, val b) -> a }",
        "h { (value, data) -> value }",
    ] {
        assert_eq!(entries_and_faults(accepted), (2, vec![]), "`{accepted}`");
    }
    for (rejected, faults) in [
        ("val (val a, b) = p", ["val"]),
        ("val (a, var b) = p", ["var"]),
        ("val (@A val a, b) = p", ["val"]),
        ("(val a, b) = p", ["b"]),
        ("(val a, @A val b) = p", ["@"]),
        ("(@A val a, val b) = p", ["@"]),
        ("(val a, private val b) = p", ["private"]),
        ("[@A val a, val b] = p", ["@"]),
        ("for ((var a, b) in ps) g()", ["var"]),
        ("for ((val a, var b) in ps) g()", ["var"]),
        ("h { (val a, var b) -> a }", ["var"]),
        ("h { (a, val b) -> a }", ["val"]),
        ("(val var a, val b) = p", ["var"]),
        ("(val a, var var var b) = p", ["var"]),
        ("[val val a, val b] = p", ["val"]),
        ("(val @A a, val b) = p", ["@"]),
        ("for ((val val a, val b) in ps) g()", ["val"]),
        ("for ((val a, val var b) in ps) g()", ["var"]),
        ("h { (val var a, val b) -> a }", ["var"]),
        ("h { [val a, val val b] -> a }", ["val"]),
    ] {
        let faults = faults.map(str::to_owned).to_vec();
        assert_eq!(entries_and_faults(rejected), (2, faults), "`{rejected}`");
    }
    // After the keyword `private` is the name, so a comma is missing.
    let missing_comma = entries_and_faults("(val private a, val b) = p");
    assert_eq!(missing_comma, (3, vec![String::new()]));
}

/// Only a local variable can be destructured. In a file or a class a pattern
/// is one fault at its bracket, and the declarations after it are kept.
#[test]
fn a_pattern_outside_a_body_is_one_fault() {
    for (source, kind) in [
        (
            "(val a, val b) = p\nfun after() {}\n",
            DiagnosticKind::KUnexpectedInDeclaration,
        ),
        (
            "class C {\n@A (val a, val b) = p\nfun after() {}\n}\n",
            DiagnosticKind::KUnexpectedInClassBody,
        ),
        (
            "private val (a, b) = p\nfun after() {}\n",
            DiagnosticKind::KUnexpectedInDeclaration,
        ),
        (
            "class C {\nval (a, b) = p\nfun after() {}\n}\n",
            DiagnosticKind::KUnexpectedInClassBody,
        ),
        (
            "object O {\nvar (a, b)\nfun after() {}\n}\n",
            DiagnosticKind::KUnexpectedInClassBody,
        ),
    ] {
        let parse = parse_kotlin(source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        let faults: Vec<_> = parse
            .errors()
            .iter()
            .map(|e| (e.kind, &source[e.range]))
            .collect();
        assert_eq!(faults, [(kind, "(")], "`{source}`");
        let functions = root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::KT_FUN_DECL);
        assert_eq!(functions.count(), 1, "`{source}`");
    }
}

/// A parenthesized receiver is no pattern, a script's own statements are a
/// body, and so are an initializer and an accessor in a class.
#[test]
fn a_receiver_or_a_body_outside_a_function_takes_no_fault() {
    let source = "val (Int).twice get() = this * 2\nval <T> (T & Any).self get() = this\n\
        class C {\nval (Int?).none get() = this == null\ninit { val (a, b) = p }\n\
        val sum: Int get() { (val a, val b) = p\nreturn a + b }\n\
        val last = run { val (a, b) = p\nb }\n}\n";
    assert_eq!(parse_kotlin(source, ParseMode::Full).errors().len(), 0);
    let script = "val (a, b) = p\n@A (val c, val d) = p\nprintln(a)\n";
    assert_eq!(
        parse_kotlin_script(script, ParseMode::Full).errors().len(),
        0
    );
}
