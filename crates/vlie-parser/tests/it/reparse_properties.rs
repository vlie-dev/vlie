// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A body reparse equals a fresh parse of the edited text, tree and errors, or
//! it declines (REQ-1039, REQ-8081). Small edits go to every position of
//! chosen files, and random replacements run across several constructs.

use std::cell::Cell;

use proptest::prelude::*;
use rowan::{GreenNode, TextRange, TextSize};
use vlie_parser::token_cache::TokenSnapshot;
use vlie_parser::{
    Diagnostic, Language, ParseMode, TextEdit, apply_edits, incremental_reparse, parse_java,
    parse_kotlin,
};

type Parsed = (GreenNode, Vec<Diagnostic>);

/// Edits that open, close or break a literal, a comment or a list.
const LITERAL_EDITS: &[&str] = &[
    "", "\"", "\"\"\"", "'", "\\", "/*", "*/", "$", "`", "\n", "{}", "é", ")", "@",
];

/// The `mode` parse of `text` as a green tree and sorted errors.
fn fresh_in(text: &str, language: Language, mode: ParseMode) -> Parsed {
    let (green, mut errors) = match language {
        Language::Java => {
            let parse = parse_java(text, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
        _ => {
            let parse = parse_kotlin(text, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
    };
    errors.sort_by_key(|e| (e.range.start(), e.range.end()));
    (green, errors)
}

/// `text` parsed in each mode.
fn both_modes(text: &str, language: Language) -> [(ParseMode, Parsed); 2] {
    [ParseMode::Full, ParseMode::Diet].map(|mode| (mode, fresh_in(text, language, mode)))
}

/// Run `f` on a thread with the stack analysis workers get, which the
/// recursion budget needs.
fn on_worker_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(vlie_common::depth::stack_size())
        .spawn(f)
        .expect("a thread with the worker stack starts")
        .join()
        .expect("the checks on the worker stack pass");
}

/// Every one-character replacement and deletion at every position inside
/// the bodies of a Java and a Kotlin file either declines or equals a
/// fresh parse, so no position yields a tree that differs (REQ-1039).
#[test]
fn every_edit_inside_bodies_matches_a_fresh_parse_or_declines() {
    let cases = [
        (
            "class A {\n  int f(int a) {\n    if (a > 0) { return a * 2; }\n    String s = \"x\" + a;\n    return s.length();\n  }\n  A() { this.g(); }\n  void g() {}\n}\n",
            Language::Java,
        ),
        (
            "class A {\n  fun f(a: Int): Int {\n    if (a > 0) { return a * 2 }\n    val s = \"x$a\"\n    return s.length\n  }\n}\nfun g() {\n  listOf(1, 2).map { it + 1 }\n}\n",
            Language::Kotlin,
        ),
    ];
    for (old, language) in cases {
        assert_every_edit_matches_or_declines(old, language, &["", "x", "(", "}", "{", ";"]);
    }
}

/// A parameter list left open ends the class at the first `}`, so the tree
/// holds no body to reparse. An edit may decline, but a splice that is wrong
/// in this recovery context fails.
#[test]
fn every_edit_of_a_class_without_a_parsed_body_matches_or_declines() {
    let old = "class A { void e( { }\n  void f() { char c = 'x'; }\n  void g() { \"u\n } }\n";
    every_edit(old, Language::Java, LITERAL_EDITS);
}

/// Edits at every position of files whose bodies hold templates, text
/// blocks and comments, and of files with faults before, inside and after
/// a body, either decline or equal a fresh parse, errors and the offsets
/// they carry included (REQ-1039).
#[test]
fn every_edit_of_literals_comments_and_broken_files_matches_or_declines() {
    let java = [
        "class A {\n  void f() {\n    String t = \"\"\"\n      a\\\"b\n      \"\"\"; /* c */ // d\n  }\n  void g() { int y; }\n  String z = \"\"\"\n    z\n    \"\"\";\n}\n",
        "class A {\n  void f() { int a = 1; }\n  void g() { var a = 1, b; foo(; }\n  void h() { var c = 1, d; }\n  int ;\n}\n",
        "class A { void e( { } }\nclass B {\n  void f() { char c = 'x'; }\n  void g() { \"u\n } }\n",
        "class A {\n  void f() { int a = 1; }\n  String s = \"\"\"\n   open\n",
        "class A { int \\u00e9; void f() { int \\u0061 = '\\u12'; } void g() {} }",
    ];
    let kotlin = [
        "class A {\n  fun f(a: Int) {\n    val s = \"x${a + \"y$a\"}z\"\n    val r = \"\"\"q$a \"\" ${ a }\"\"\"\n    /* c /* d */ */ // e\n  }\n  val z = \"${1}\"\n}\n",
        "fun f() { val a = 1 }\nfun g() { foo(1 }\nfun h() { val s = \"\"\"r\"\"\" }\nval ;\n",
        "fun f( { }\nfun g() { val c = 'x' }\nfun h() { \"u\n }\nval `a b` = `c\n",
    ];
    let cases = java
        .iter()
        .map(|text| (*text, Language::Java))
        .chain(kotlin.iter().map(|text| (*text, Language::Kotlin)));
    for (old, language) in cases {
        assert_every_edit_matches_or_declines(old, language, LITERAL_EDITS);
    }
}

/// A file with more faults than the parser reports keeps equal to a fresh
/// parse when an edit adds or removes one (REQ-1039, REQ-1745).
#[test]
fn edits_around_the_error_cap_match_or_decline() {
    for faults in [98, 99, 100, 101] {
        let java = format!(
            "class A {{\n void f() {{ int x = 1; }}\n void g() {{ {} }}\n void h() {{ int y = 1; }}\n}}\n",
            "int = 1; ".repeat(faults)
        );
        let kotlin = format!(
            "fun f() {{ val x = 1 }}\nfun g() {{ {} }}\nfun h() {{ val y = 1 }}\n",
            "val = 1; ".repeat(faults)
        );
        for (old, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
            let modes = both_modes(&old, language);
            for name in ["x", "y"] {
                let at = old.find(&format!(" {name} =")).unwrap() + 1;
                let edit = edit_of(at..at + 1, "");
                assert_edit_matches_or_declines(&old, &modes, &edit, language);
            }
        }
    }
}

/// [`every_edit`], for a sample that a reparse can be spliced into.
fn assert_every_edit_matches_or_declines(old: &str, language: Language, replacements: &[&str]) {
    let reparses = every_edit(old, language, replacements);
    assert!(reparses > 0, "every edit of {old:?} declines");
}

/// Insert each replacement before every character of `old`, and replace the
/// character with it. Each edit matches a fresh parse or declines. Return how
/// many did not decline.
fn every_edit(old: &str, language: Language, replacements: &[&str]) -> usize {
    let modes = both_modes(old, language);
    let mut reparses = 0;
    for (offset, c) in old.char_indices() {
        for replacement in replacements {
            for end in [offset, offset + c.len_utf8()] {
                let edit = edit_of(offset..end, replacement);
                reparses += assert_edit_matches_or_declines(old, &modes, &edit, language);
            }
        }
    }
    reparses
}

fn edit_of(range: std::ops::Range<usize>, replacement: &str) -> TextEdit {
    let at = |offset: usize| TextSize::try_from(offset).expect("a sample is shorter than 4 GiB");
    TextEdit::new(TextRange::new(at(range.start), at(range.end)), replacement)
}

/// Compare each mode's reparse of `edit` with a fresh parse. `modes` holds the
/// parse of `old` in each. Return how many of them did not decline.
fn assert_edit_matches_or_declines(
    old: &str,
    modes: &[(ParseMode, Parsed); 2],
    edit: &TextEdit,
    language: Language,
) -> usize {
    let new_text = apply_edits(old, std::slice::from_ref(edit));
    let tokens = TokenSnapshot::lex(language, new_text.as_str().into());
    let mut reparses = 0;
    for (mode, (green, errors)) in modes {
        let Some(reparsed) = incremental_reparse(green, errors, old, edit, &tokens, *mode) else {
            continue;
        };
        reparses += 1;
        assert_eq!(
            reparsed,
            fresh_in(&new_text, language, *mode),
            "{mode:?} reparse differs for {new_text:?} from {old:?}"
        );
    }
    reparses
}

/// A body parsed alone starts with the whole recursion budget, and a fresh
/// parse has spent some of it on the constructs around the body, so a body
/// that fits only alone declines (REQ-1039, REQ-9889).
#[test]
fn edits_around_the_recursion_budget_match_or_decline() {
    let limit = vlie_common::depth::MAX_DEPTH as usize;
    on_worker_stack(move || {
        for parens in [limit - 60, limit - 20, limit - 3, limit] {
            let nested = format!("{}1{}", "(".repeat(parens), ")".repeat(parens));
            let java = format!(
                "class A {{ {} int x = {nested}; {} }}",
                "void f() { class B { void g() {".repeat(5),
                "} } }".repeat(5)
            );
            let kotlin = format!(
                "{} val x = {nested} {}",
                "fun f() { g { ".repeat(5),
                "} }".repeat(5)
            );
            for (old, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
                let modes = both_modes(&old, language);
                let at = old.find("x =").unwrap();
                let edit = edit_of(at..at + 1, "renamed");
                assert_edit_matches_or_declines(&old, &modes, &edit, language);
            }
        }
    });
}

/// Text that opens, closes or fills the constructs a body holds.
const FRAGMENTS: &[&str] = &[
    "x",
    " ",
    "\n",
    "1",
    ";",
    ",",
    "=",
    "(",
    ")",
    "{",
    "}",
    "{ x }",
    "\"",
    "\"s\"",
    "\"\"\"",
    "\"\"\"\n",
    "'c'",
    "'",
    "\\",
    "/*",
    "*/",
    "/* c */",
    "// d\n",
    "$",
    "${",
    "\"$x\"",
    "`",
    "@",
    "é",
    "class ",
    "val ",
    "int ",
    "fun f() ",
    "void g() ",
    "return ",
    "if (x) ",
    "else ",
    "public ",
];

fn fragments(most: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(FRAGMENTS), 0..most).prop_map(|all| all.concat())
}

/// The character boundary of `text` that lies `share` of the way through it.
fn boundary(text: &str, share: f64) -> usize {
    text.floor_char_boundary((text.len() as f64 * share) as usize)
}

/// A random stretch of a file with three random bodies is replaced by random
/// text, so an edit joins, splits and removes whole constructs.
#[test]
fn a_random_replacement_across_constructs_matches_or_declines() {
    const CASES: u32 = 512;
    let reparses = Cell::new(0);
    proptest!(ProptestConfig::with_cases(CASES), |(
        [a, b, c] in prop::array::uniform3(fragments(8)),
        (from, to) in (0.0..1.0f64, 0.0..1.0f64),
        replacement in fragments(6),
        kotlin in any::<bool>(),
    )| {
        let (language, old) = if kotlin {
            let class = format!("class A {{\n fun a() {{ {a} }}\n fun b() {{ {b} }}\n}}\n");
            (Language::Kotlin, format!("{class}fun c() {{ {c} }}\n"))
        } else {
            let methods = format!(" void a() {{ {a} }}\n void b() {{ {b} }}\n");
            (Language::Java, format!("class A {{\n{methods} A() {{ {c} }}\n}}\n"))
        };
        let modes = both_modes(&old, language);
        let (from, to) = (boundary(&old, from.min(to)), boundary(&old, from.max(to)));
        // The whole of the middle body too, where a reparse is likely.
        let body = old.find("b() { ").unwrap() + "b() { ".len();
        for range in [from..to, body..body + b.len()] {
            let edit = edit_of(range, &replacement);
            let matched = assert_edit_matches_or_declines(&old, &modes, &edit, language);
            reparses.set(reparses.get() + matched);
        }
    });
    assert!(
        reparses.get() > CASES as usize / 4,
        "only {} random edits reparse",
        reparses.get()
    );
}
