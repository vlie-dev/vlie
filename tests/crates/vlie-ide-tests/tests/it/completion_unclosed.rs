// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion with nothing typed at the end of a file whose braces aren't
//! closed.

use vlie_core::Language::{self, Java, Kotlin};
use vlie_salsa::TestDb;

use super::completion_public::labels;
use vlie_ide_completion::completion::completion;

/// The names offered at the end of `text`, followed by `rest`.
fn offered(text: &str, rest: &str) -> Vec<String> {
    let mut db = TestDb::new();
    let file = db.add_file_lang(&format!("{text}{rest}"), Kotlin).0;
    db.seal_workspace();
    let found = completion(db.db(), file, rowan::TextSize::of(text));
    let mut names: Vec<String> = labels(&found).into_iter().map(str::to_owned).collect();
    names.sort();
    names
}

/// REQ-8758: the closing braces after the cursor change nothing about what is
/// offered.
#[test]
fn an_unclosed_file_offers_what_a_closed_one_does() {
    for (text, rest) in [
        (
            "class A { private val count = 1\n fun f(param: Int) { ",
            "} }",
        ),
        (
            "class A { private val count = 1\n fun f(param: Int) { run { ",
            "} } }",
        ),
        (
            "class A { private val count = 1\n fun f(param: Int) { val g = { x: Int -> ",
            "} } }",
        ),
        (
            "class A { val count = 1\n fun f() { when (count) { 1 -> { val y = 1\n ",
            "} } } }",
        ),
        (
            "class A { val count = 1\n fun f() { try { val y = 1\n ",
            "} finally { } } }",
        ),
        (
            "class A { inner class B { val own = 1\n fun f() { ",
            "} } }",
        ),
        (
            "class A { val own = 1\n fun f() { val o = object : Any() { fun g() { ",
            "} } } }",
        ),
        (
            "fun f() { class Local { val own = 1\n fun g() {\n // a\n ",
            "} } }",
        ),
        ("object O { val own = 1\n init { ", "} }"),
    ] {
        assert_eq!(offered(text, ""), offered(text, rest), "{text}");
    }
    check(
        Kotlin,
        "fun f() { class Local { val own = 1\n fun g() {\n // a\n ",
        &["own", "g"],
        true,
    );
}

/// Checks that each of `names` is offered at the end of `text`, or that none
/// is where `offered` is false.
#[track_caller]
fn check(language: Language, text: &str, names: &[&str], offered: bool) {
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let found = completion(db.db(), file, rowan::TextSize::of(text));
    let labels = labels(&found);
    for name in names {
        assert_eq!(
            labels.contains(name),
            offered,
            "{name} in {text:?}: {labels:?}"
        );
    }
}

/// REQ-9328: a body whose closing brace is missing goes on to the end of the
/// file, so the names in force in it are offered there.
#[test]
fn an_unclosed_body_goes_on_to_the_end_of_the_file() {
    for blank in [" ", "\n    ", " /* a */", "\n    // a\n    "] {
        for body in [
            "fun f(param: Int) {",
            "fun f(param: Int) { val done = 1\n",
            "fun f(param: Int) { if (param > 0) { }",
            "fun f(param: Int) { if (param > 0) {",
            "fun f(param: Int) { run {",
            "fun f(param: Int) { while (true) { val inner = 1\n",
            "fun f(param: Int) { class Local { }",
        ] {
            let text = format!("class A {{ private val count = 1\n {body}{blank}");
            check(Kotlin, &text, &["count", "param", "f"], true);
        }
        let text = format!("class A {{ int count; void f(int param) {{ int local = 1;{blank}");
        check(Java, &text, &["count", "param", "local"], true);
    }
    check(
        Kotlin,
        "fun f(param: Int) {\n val local = 1\n ",
        &["param", "local"],
        true,
    );
    check(
        Kotlin,
        "fun f(param: Int) {\n if (true) { val local = 1\n ",
        &["param", "local"],
        true,
    );
    check(
        Kotlin,
        "class A { val count = 1\n init { val local = 1\n ",
        &["count", "local"],
        true,
    );
    check(
        Kotlin,
        "class A { private val count = 1\n val b: Int get() { ",
        &["count", "b"],
        true,
    );
}

/// REQ-9328: a body or a block that is closed ends there, also where the one
/// around it isn't.
#[test]
fn a_closed_body_ends_before_the_end_of_the_file() {
    check(Kotlin, "fun f(param: Int) { }\n ", &["param"], false);
    check(
        Kotlin,
        "class A { val count = 1\n fun f(param: Int) { }\n ",
        &["param"],
        false,
    );
    check(
        Kotlin,
        "fun f() { if (true) { val local = 1 }\n ",
        &["local"],
        false,
    );
    check(
        Kotlin,
        "class A { private val count = 1 }\nfun f(param: Int) { ",
        &["count"],
        false,
    );
    check(
        Kotlin,
        "class A { private val count = 1 }\nfun f(param: Int) { ",
        &["param"],
        true,
    );
    check(
        Java,
        "class A { int count; void f(int param) { }\n ",
        &["param"],
        false,
    );
}
