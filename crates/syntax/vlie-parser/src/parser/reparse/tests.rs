// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNode, TextRange, TextSize};
use vlie_diagnostics::Diagnostic;
use vlie_syntax_kind::SyntaxKind;

use super::*;
use crate::SyntaxNode;
use crate::parser::{ParseMode, parse_java, parse_kotlin};
use crate::token_cache::TokenSnapshot;

/// [`super::incremental_reparse`] with a fresh lex of the edited text.
fn incremental_reparse(
    old_green: &GreenNode,
    old_errors: &[Diagnostic],
    old_text: &str,
    edit: &TextEdit,
    language: Language,
    mode: ParseMode,
) -> Option<(GreenNode, Vec<Diagnostic>)> {
    let new_text = apply_edits(old_text, std::slice::from_ref(edit));
    let tokens = TokenSnapshot::lex(language, new_text.into());
    super::incremental_reparse(old_green, old_errors, old_text, edit, &tokens, mode)
}

/// The `mode` parse of `text` as a green tree and sorted errors.
fn fresh_in(text: &str, language: Language, mode: ParseMode) -> (GreenNode, Vec<Diagnostic>) {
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

/// The full parse of `text` as a green tree and sorted errors.
fn fresh(text: &str, language: Language) -> (GreenNode, Vec<Diagnostic>) {
    fresh_in(text, language, ParseMode::Full)
}

/// Reparse `old` in `mode` with the edit that replaces `needle` with
/// `replacement`, and assert the result equals a fresh parse of the new
/// text (REQ-1039).
fn assert_matches_fresh_in(
    old: &str,
    needle: &str,
    replacement: &str,
    language: Language,
    mode: ParseMode,
) {
    let start = old.find(needle).expect("needle in the old text");
    let edit = TextEdit::new(
        TextRange::new(
            TextSize::from(start as u32),
            TextSize::from((start + needle.len()) as u32),
        ),
        replacement,
    );
    let (old_green, old_errors) = fresh_in(old, language, mode);
    let new_text = apply_edits(old, std::slice::from_ref(&edit));
    let (expected_green, expected_errors) = fresh_in(&new_text, language, mode);
    let (green, errors) =
        incremental_reparse(&old_green, &old_errors, old, &edit, language, mode)
            .expect("an edit inside a body reparses incrementally");
    assert_eq!(green, expected_green, "tree differs from a fresh parse");
    assert_eq!(errors, expected_errors, "errors differ from a fresh parse");
}

fn assert_matches_fresh(old: &str, needle: &str, replacement: &str, language: Language) {
    assert_matches_fresh_in(old, needle, replacement, language, ParseMode::Full);
}

/// A body parsed alone starts with the whole native budget, which the
/// declarations around it have used a part of in a fresh parse. Where that
/// could change the result, the whole file is parsed (REQ-1039, REQ-9889).
#[test]
fn a_body_nested_near_a_recursion_budget_is_not_reparsed_alone() {
    for (language, method) in [
        (Language::Java, "void f() { a(); }"),
        (Language::Kotlin, "fun f() { a() }"),
    ] {
        for (levels, is_reparsed) in [(20, true), (200, false)] {
            let old = format!(
                "{}{method}{}",
                "class A { ".repeat(levels),
                "}".repeat(levels)
            );
            let at = TextSize::from(old.find("a()").expect("the call") as u32);
            let edit = TextEdit::new(TextRange::at(at, TextSize::from(1)), "b");
            let (green, errors) = fresh(&old, language);
            let reparsed =
                incremental_reparse(&green, &errors, &old, &edit, language, ParseMode::Full);
            assert_eq!(reparsed.is_some(), is_reparsed, "{language:?} x {levels}");
        }
    }
}

/// An edit inside a skipped body re-lexes that body's stub in the diet
/// tree, to the tree a fresh diet parse produces (REQ-9912, REQ-1039).
#[test]
fn diet_edit_inside_a_body_stub_matches_a_fresh_diet_parse() {
    assert_matches_fresh_in(
        "class A { void m() { int x = 1; } int f; }",
        "1",
        "foo(2)",
        Language::Java,
        ParseMode::Diet,
    );
    assert_matches_fresh_in(
        "class A {\n  fun f() {\n    val x = 1\n  }\n}\n",
        "1",
        "listOf(2)",
        Language::Kotlin,
        ParseMode::Diet,
    );
}

/// A Kotlin `inline` function keeps its body in the diet tree, and an
/// edit inside it reparses that body to the tree a fresh diet parse
/// produces (REQ-9912, REQ-1039).
#[test]
fn diet_edit_inside_an_inline_body_matches_a_fresh_diet_parse() {
    assert_matches_fresh_in(
        "inline fun f(block: () -> Unit) {\n    val x = 1\n    block()\n}\nfun g() {\n    val y = 2\n}\n",
        "1",
        "listOf(2)",
        Language::Kotlin,
        ParseMode::Diet,
    );
}

/// The local properties of an `inline` body stay in full, so an edit to their
/// initializers and delegates reparses to the tree a fresh diet parse produces.
#[test]
fn diet_edit_inside_an_inline_body_local_property_matches_a_fresh_diet_parse() {
    let old = "inline fun f(block: () -> Unit): Int {\n    val x = compute(1)\n    val d by lazy { 2 }\n    var v = x\n    return v + d\n}\nfun g() {}\n";
    for (needle, replacement) in [
        ("compute(1)", "compute(1, 2)"),
        ("lazy { 2 }", "lazy { 3 }"),
        ("v + d", "d + v"),
    ] {
        assert_matches_fresh_in(old, needle, replacement, Language::Kotlin, ParseMode::Diet);
    }
}

/// An edit that unbalances a stub's braces would end the stub elsewhere in
/// a fresh diet parse, so the reparser declines (REQ-1039).
#[test]
fn diet_edit_that_unbalances_a_stub_declines() {
    let old = "class A { void m() { int x = 1; } int f; }";
    let start = old.find("1").unwrap() as u32;
    let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "{");
    let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
    assert!(
        incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
            .is_none()
    );
}

#[test]
fn diet_edit_that_exposes_a_java_member_declines() {
    let old = "class A { void a() { int x; } void c() {} }";
    let start = old.find("int x;").unwrap() as u32;
    // The stub's delimiters still pair, but the access modifier changes its boundary.
    let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
    for prefix in ["", "@Override final "] {
        let edit = TextEdit::new(
            TextRange::empty(start.into()),
            format!("{prefix}public void b() {{}}"),
        );
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
                .is_none(),
            "{prefix}"
        );
    }
}

#[test]
fn diet_edit_that_closes_a_recovered_java_body_declines() {
    let old = "class A { void a() { { call(); } public void b() {} }";
    let start = old.find("{ call()").unwrap() as u32;
    // Deleting the inner opener makes its closer end the method body.
    let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "");
    let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
    assert_eq!(errors.len(), 1);
    assert!(
        incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
            .is_none()
    );
}

#[test]
fn apply_edits_replaces_in_order() {
    let edits = [
        TextEdit::new(TextRange::new(0.into(), 1.into()), "X"),
        TextEdit::new(TextRange::new(5.into(), 6.into()), "Y"),
    ];
    assert_eq!(apply_edits("abcdef", &edits), "XbcdeY");
}

#[test]
fn apply_edits_skips_an_overlapping_edit() {
    let edits = [
        TextEdit::new(TextRange::new(1.into(), 3.into()), "X"),
        TextEdit::new(TextRange::new(2.into(), 4.into()), "Y"),
    ];
    assert_eq!(apply_edits("abcdef", &edits), "aXdef");
}

/// The range of `needle`'s one occurrence in `text`.
fn range_of(text: &str, needle: &str) -> TextRange {
    let mut found = text.match_indices(needle);
    let (start, _) = found.next().expect("needle in the text");
    assert!(found.next().is_none(), "{needle} occurs twice");
    TextRange::at(TextSize::of(&text[..start]), TextSize::of(needle))
}

/// Assert that in `mode` an edit of `needle` picks the body whose braces
/// enclose exactly `interior`, and reparses to a fresh parse (REQ-1693,
/// REQ-1039).
fn assert_picks_body(
    old: &str,
    needle: &str,
    replacement: &str,
    interior: &str,
    language: Language,
    mode: ParseMode,
) {
    let (green, _) = fresh_in(old, language, mode);
    let root = SyntaxNode::new_root(green);
    let boundary = find_reparse_boundary(&root, range_of(old, needle), mode)
        .unwrap_or_else(|| panic!("no boundary around {needle} in {old}"));
    assert_eq!(
        brace_interior(&boundary),
        Some(range_of(old, interior)),
        "{mode:?} edit of {needle} in {old}"
    );
    assert_matches_fresh_in(old, needle, replacement, language, mode);
}

/// Of two nested bodies, an edit inside the inner one picks it, and an
/// edit that also covers the outer body's own text picks the outer one
/// (REQ-1693).
fn assert_picks_innermost_body(old: &str, inner: &str, outer: &str, language: Language) {
    let full = ParseMode::Full;
    assert_picks_body(old, "111", "f(2)", inner, language, full);
    let start = usize::from(range_of(old, "111").start());
    let end = usize::from(range_of(old, "222").end());
    // Both numbers change, and the braces between them stay.
    let covering = &old[start..end];
    let changed = covering.replace("111", "333").replace("222", "444");
    assert_picks_body(old, covering, &changed, outer, language, full);
}

#[test]
fn java_edit_in_an_anonymous_class_method_picks_the_inner_body() {
    assert_picks_innermost_body(
        "class A { void m() { Runnable r = new Runnable() { public void run() { int x = 111; } }; int y = 222; } }",
        " int x = 111; ",
        " Runnable r = new Runnable() { public void run() { int x = 111; } }; int y = 222; ",
        Language::Java,
    );
}

#[test]
fn java_edit_in_a_local_class_method_picks_the_inner_body() {
    assert_picks_innermost_body(
        "class A { void m() { class B { void g() { int x = 111; } } int y = 222; } }",
        " int x = 111; ",
        " class B { void g() { int x = 111; } } int y = 222; ",
        Language::Java,
    );
}

#[test]
fn java_edit_in_a_local_class_constructor_picks_the_inner_body() {
    assert_picks_innermost_body(
        "class A { A() { class B { B() { int x = 111; } } int y = 222; } }",
        " int x = 111; ",
        " class B { B() { int x = 111; } } int y = 222; ",
        Language::Java,
    );
}

#[test]
fn kotlin_edit_in_an_object_expression_function_picks_the_inner_body() {
    assert_picks_innermost_body(
        "fun m() {\n  val r = object : Runnable {\n    override fun run() { val x = 111 }\n  }\n  val y = 222\n}\n",
        " val x = 111 ",
        "\n  val r = object : Runnable {\n    override fun run() { val x = 111 }\n  }\n  val y = 222\n",
        Language::Kotlin,
    );
}

#[test]
fn kotlin_edit_in_a_local_function_picks_the_inner_body() {
    assert_picks_innermost_body(
        "fun m() {\n  fun g() { val x = 111 }\n  val y = 222\n}\n",
        " val x = 111 ",
        "\n  fun g() { val x = 111 }\n  val y = 222\n",
        Language::Kotlin,
    );
}

#[test]
fn kotlin_edit_in_a_local_secondary_constructor_picks_the_inner_body() {
    assert_picks_innermost_body(
        "fun m() {\n  class B { constructor() { val x = 111 } }\n  val y = 222\n}\n",
        " val x = 111 ",
        "\n  class B { constructor() { val x = 111 } }\n  val y = 222\n",
        Language::Kotlin,
    );
}

/// A diet tree keeps an `inline` function's body in full, local functions
/// included, so those nest there too (REQ-1693, REQ-9912).
#[test]
fn diet_edit_in_a_local_function_of_an_inline_body_picks_the_inner_body() {
    assert_picks_body(
        "inline fun m() {\n  fun g() { val x = 111 }\n  val y = 222\n}\n",
        "111",
        "f(2)",
        " val x = 111 ",
        Language::Kotlin,
        ParseMode::Diet,
    );
}

/// A one-character edit inside a Java method body reparses to the tree a
/// fresh parse produces (REQ-9883, REQ-1039).
#[test]
fn java_edit_inside_a_method_body_matches_a_fresh_parse() {
    assert_matches_fresh(
        "class A { void m() { int x = 1; } int f; }",
        "1",
        "2",
        Language::Java,
    );
}

/// An edit that introduces a syntax error inside a body reports exactly the
/// errors a fresh parse reports, at the same places (REQ-9883, REQ-1039).
#[test]
fn java_edit_that_breaks_a_body_reports_fresh_errors() {
    assert_matches_fresh(
        "class A { void m() { int x = 1; } void n() { foo(; } }",
        "int x = 1;",
        "int x = ;",
        Language::Java,
    );
}

/// A Kotlin function body reparses the same way (REQ-9883, REQ-1039).
#[test]
fn kotlin_edit_inside_a_function_body_matches_a_fresh_parse() {
    assert_matches_fresh(
        "fun f() {\n    val x = 1\n}\nfun g() = 2\n",
        "1",
        "x + 2",
        Language::Kotlin,
    );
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
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let (old_green, old_errors) = fresh_in(old, language, mode);
            for (offset, _) in old.char_indices() {
                for replacement in ["", "x", "(", "}", "{", ";"] {
                    let len = old[offset..].chars().next().map_or(0, char::len_utf8);
                    let edit = TextEdit::new(
                        TextRange::new(
                            TextSize::from(offset as u32),
                            TextSize::from((offset + len) as u32),
                        ),
                        replacement,
                    );
                    let Some((green, errors)) = incremental_reparse(
                        &old_green,
                        &old_errors,
                        old,
                        &edit,
                        language,
                        mode,
                    ) else {
                        continue;
                    };
                    let new_text = apply_edits(old, std::slice::from_ref(&edit));
                    let (expected_green, expected_errors) = fresh_in(&new_text, language, mode);
                    assert_eq!(
                        green, expected_green,
                        "{mode:?} tree differs for {new_text:?}"
                    );
                    assert_eq!(
                        errors, expected_errors,
                        "{mode:?} errors differ for {new_text:?}"
                    );
                }
            }
        }
    }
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
        "class A { void e( { }\n  void f() { char c = 'x'; }\n  void g() { \"u\n } }\n",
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
        assert_every_edit_matches_or_declines(
            old,
            language,
            &[
                "", "\"", "\"\"\"", "'", "\\", "/*", "*/", "$", "`", "\n", "{}", "é", ")", "@",
            ],
        );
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
            let modes =
                [ParseMode::Full, ParseMode::Diet].map(|m| (m, fresh_in(&old, language, m)));
            for name in ["x", "y"] {
                let at = old.find(&format!(" {name} =")).unwrap() + 1;
                let edit = edit_of(at..at + 1, "");
                assert_edit_matches_or_declines(&old, &modes, &edit, language);
            }
        }
    }
}

/// Insert each replacement before every character of `old`, and replace the
/// character with it.
fn assert_every_edit_matches_or_declines(old: &str, language: Language, replacements: &[&str]) {
    let modes = [ParseMode::Full, ParseMode::Diet].map(|m| (m, fresh_in(old, language, m)));
    for (offset, c) in old.char_indices() {
        for replacement in replacements {
            for end in [offset, offset + c.len_utf8()] {
                let edit = edit_of(offset..end, replacement);
                assert_edit_matches_or_declines(old, &modes, &edit, language);
            }
        }
    }
}

fn edit_of(range: std::ops::Range<usize>, replacement: &str) -> TextEdit {
    let at = |offset: usize| TextSize::try_from(offset).unwrap();
    TextEdit::new(TextRange::new(at(range.start), at(range.end)), replacement)
}

/// Compare each mode's reparse of `edit` with a fresh parse. `modes` holds
/// the parse of `old` in each.
fn assert_edit_matches_or_declines(
    old: &str,
    modes: &[(ParseMode, (GreenNode, Vec<Diagnostic>)); 2],
    edit: &TextEdit,
    language: Language,
) {
    for (mode, (green, errors)) in modes {
        let Some(reparsed) = incremental_reparse(green, errors, old, edit, language, *mode)
        else {
            continue;
        };
        let new_text = apply_edits(old, std::slice::from_ref(edit));
        assert_eq!(
            reparsed,
            fresh_in(&new_text, language, *mode),
            "{mode:?} reparse differs for {new_text:?} from {old:?}"
        );
    }
}

/// A body parsed alone starts with the whole recursion budget, and a fresh
/// parse has spent some of it on the constructs around the body, so a body
/// that fits only alone declines (REQ-1039, REQ-9889).
#[test]
fn edits_around_the_recursion_budget_match_or_decline() {
    let limit = vlie_runtime::depth::MAX_DEPTH as usize;
    crate::parser::tests::on_default_stack(move || {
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
                let modes = [ParseMode::Full, ParseMode::Diet]
                    .map(|m| (m, fresh_in(&old, language, m)));
                let at = old.find("x =").unwrap();
                let edit = edit_of(at..at + 1, "renamed");
                assert_edit_matches_or_declines(&old, &modes, &edit, language);
            }
        }
    });
}

/// Recovery from an unfinished `record` header skips to the end of the
/// file, the body's own `}` included, so the reparser declines (REQ-9441,
/// REQ-1039).
#[test]
fn edit_whose_recovery_swallows_the_body_brace_declines() {
    let old = "class A {\n  void f() {\n    Object v = 1;\n  }\n}\n";
    let at = old.find("Object").unwrap();
    let edit = edit_of(at..at, "record ");
    let (green, errors) = fresh(old, Language::Java);
    assert!(
        incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
            .is_none()
    );
}

/// The parser around a body reports on its `{`, here the missing `(` of
/// the declaration before it. Parsing the body alone can't find that
/// again, so the reparser declines (REQ-9441, REQ-1039).
#[test]
fn edit_of_a_body_with_an_error_on_its_brace_declines() {
    let old = "class F { void f()class class @A <switch  { int x = 1; } }\n";
    for mode in [ParseMode::Full, ParseMode::Diet] {
        let edit = edit_of(old.find('1').unwrap()..old.find('1').unwrap() + 1, "2");
        let (green, errors) = fresh_in(old, Language::Java, mode);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, mode).is_none(),
            "{mode:?}"
        );
    }
}

/// A function body parses the same whatever surrounds it: an `if` whose
/// recovery code would name its errors, or an interface or class body
/// that decides which declarations need no body (REQ-9883, REQ-1039).
#[test]
fn edit_in_a_body_ignores_the_context_around_it() {
    for (old, language) in [
        (
            "fun f() {if fun init { \n <   val v = 111 }\n}\n",
            Language::Kotlin,
        ),
        (
            "fun f() { if (a) fun g() {\n <   val v = 111 } }\n",
            Language::Kotlin,
        ),
        (
            "interface I {\n  fun f() {\n    fun g()\n    val v = 111\n  }\n}\n",
            Language::Kotlin,
        ),
        (
            "class A {\n  fun f() {\n    constructor(1)\n    val v = 111\n  }\n}\n",
            Language::Kotlin,
        ),
        (
            "interface I {\n  default void f() {\n    class B { void g(); }\n    int v = 111;\n  }\n}\n",
            Language::Java,
        ),
    ] {
        assert_matches_fresh(old, "111", "< 2", language);
    }
}

/// A diet tree stubs what is inside a named function expression outside
/// every `inline` body, the signature of an `inline` function included, so
/// its block is no boundary (REQ-9912, REQ-1039).
#[test]
fn diet_edit_in_a_named_function_expression_declines() {
    for old in [
        "const val p = fun f() { val v = 1; g(111) }\n",
        "inline fun f(a: Any = fun g() { val v = 1; h(111) }) {}\n",
        "inline fun f(@A(fun g() { val v = 1; h(111) }) a: Int) {}\n",
    ] {
        let at = old.find("111").unwrap();
        let (green, errors) = fresh_in(old, Language::Kotlin, ParseMode::Diet);
        let edit = edit_of(at..at + 3, "2");
        let reparsed = incremental_reparse(
            &green,
            &errors,
            old,
            &edit,
            Language::Kotlin,
            ParseMode::Diet,
        );
        assert!(reparsed.is_none(), "{old}");
    }
}

/// An `inline` function's expression body is kept in full as a block body
/// is, so a function expression's block in it is a boundary (REQ-1693).
#[test]
fn diet_edit_in_an_inline_expression_body_picks_the_inner_body() {
    assert_picks_body(
        "inline fun f() = run(fun g() { val x = 111 })\n",
        "111",
        "f(2)",
        " val x = 111 ",
        Language::Kotlin,
        ParseMode::Diet,
    );
}

/// Recovery skipped the `{` after `x`, so the tree closes the class one
/// brace before a count does. Removing it makes `skip` a top-level method
/// and the file a compact compilation unit (REQ-9441, REQ-1039).
#[test]
fn edit_of_a_body_with_a_skipped_brace_declines() {
    let old = "class T { void f() { switch (o) { x{ } } } void skip() {} }\n";
    let at = old.find("x{").unwrap() + 1;
    let (green, errors) = fresh(old, Language::Java);
    assert!(
        incremental_reparse(
            &green,
            &errors,
            old,
            &edit_of(at..at + 1, ""),
            Language::Java,
            ParseMode::Full
        )
        .is_none()
    );
}

/// Typing `}//` closes a body early and comments out its old `}`, so the
/// body ends before the comment (REQ-9441, REQ-1039).
#[test]
fn edit_that_comments_out_the_body_brace_declines() {
    for (old, language) in [
        ("class A { A(int x) {} }\n", Language::Java),
        ("fun f() {}\n", Language::Kotlin),
    ] {
        let at = old.find("{}").unwrap() + 1;
        let edit = edit_of(at..at, "}//");
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let (green, errors) = fresh_in(old, language, mode);
            assert!(
                incremental_reparse(&green, &errors, old, &edit, language, mode).is_none(),
                "{language:?} {mode:?}"
            );
        }
    }
}

/// An edit that touches a body's brace changes the structure outside the
/// body, so the reparser declines (REQ-1039).
#[test]
fn edit_on_a_body_brace_declines() {
    let old = "class A { void m() { int x = 1; } }";
    let start = old.find("{ int").unwrap() as u32;
    let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "");
    let (green, errors) = fresh(old, Language::Java);
    assert!(
        incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
            .is_none()
    );
}

/// An edit outside every body, such as in a signature, declines, because
/// only bodies are reparse boundaries (REQ-1039).
#[test]
fn edit_in_a_signature_declines() {
    let old = "class A { void m(int a) { } }";
    let start = old.find("int a").unwrap() as u32;
    let edit = TextEdit::new(TextRange::new(start.into(), (start + 3).into()), "long");
    let (green, errors) = fresh(old, Language::Java);
    assert!(
        incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
            .is_none()
    );
}
