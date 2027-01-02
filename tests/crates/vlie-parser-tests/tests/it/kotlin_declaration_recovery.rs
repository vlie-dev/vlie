// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_syntax::parser::ParseMode;
use vlie_syntax_kind::SyntaxKind;

use vlie_parser_kotlin::parse_kotlin_raw;

#[test]
fn full_and_diet_preserve_declarations_after_unclosed_control_headers() {
    for (body, next) in [
        ("while (flag", "class Next"),
        ("while (flag", "fun next() { }"),
        ("for (x in list", "fun next() { }"),
        ("for (x", "private fun next() = 1"),
        ("do { } while (flag", "fun next() { }"),
        ("when (flag", "fun next() { }"),
    ] {
        let src = format!("fun broken() = {body}\n{next}\nfun last() {{ }}\n");
        let full = member_declarations(&src, ParseMode::Full);
        assert!(full.len() >= 3, "{src}: {full:?}");
        assert_eq!(member_declarations(&src, ParseMode::Diet), full, "{src}");
    }
}

#[test]
fn full_and_diet_preserve_declarations_after_missing_operands() {
    for src in [
        "val a =\nfun b() {}\nval c =\nobject D {}\nval e = 1 +\nobject F {}\n",
        "val a = if (b)\nfun c() {}\nval d = if (e) 1 else\n@F fun g() {}\nval h = 1\n",
    ] {
        let full = member_declarations(src, ParseMode::Full);
        assert!(!full.is_empty(), "{src}");
        assert_eq!(member_declarations(src, ParseMode::Diet), full, "{src}");
    }
}

/// A stub ends where the full parser ends the body, whatever syntax error is in
/// it, and the next declaration starts after it.
#[test]
fn a_stub_ends_where_recovery_ends_the_body() {
    for body in [
        "fun f() = (a b)",
        "val p = (a, b)",
        "val p = 1 e",
        "val p = ,",
        "val p = g(\"\" else 1)",
        "val p by (a: b)",
        "val p get() = [(a & b)::class]",
        "fun f() { g(> { }) }",
        "fun f() { g(a:\n val b) }",
        "fun f() = \"${typealias\"",
    ] {
        let src = format!("{body}\nfun next() {{ }}\nval last = 1\n");
        let full = member_declarations(&src, ParseMode::Full);
        assert!(full.len() >= 3, "{src}: {full:?}");
        assert_eq!(member_declarations(&src, ParseMode::Diet), full, "{src}");
    }
}

/// An error in a body in an annotation's arguments decides whether the
/// parentheses before a type are the annotation's, in both modes.
#[test]
fn diet_parse_reads_bodies_in_annotation_arguments_before_a_type() {
    let src = "typealias T = @A ({ val a = if }) -> Unit\nval b = 1\n";
    let aliased = |mode| {
        let root = parse_kotlin_raw(src, mode).cst();
        root.descendants()
            .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION)
            .map(|n| n.text_range())
            .collect::<Vec<_>>()
    };
    assert_eq!(aliased(ParseMode::Diet), aliased(ParseMode::Full));
}

/// Kind and range of every declaration node the diet tree keeps: those reachable from
/// the root through declarations and class bodies only, never through a body.
fn member_declarations(src: &str, mode: ParseMode) -> Vec<(String, rowan::TextRange)> {
    let root = parse_kotlin_raw(src, mode).cst();
    assert_eq!(root.text().to_string(), src);
    root.descendants()
        .filter(|n| format!("{:?}", n.kind()).ends_with("_DECL"))
        .filter(|n| {
            n.ancestors().skip(1).all(|a| {
                matches!(
                    a.kind(),
                    SyntaxKind::KT_SOURCE_FILE
                        | SyntaxKind::KT_CLASS_DECL
                        | SyntaxKind::KT_CLASS_BODY
                        | SyntaxKind::KT_OBJECT_DECL
                )
            })
        })
        .map(|n| (format!("{:?}", n.kind()), n.text_range()))
        .collect()
}
