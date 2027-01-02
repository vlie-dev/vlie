// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A diagnostic's message as CommonMark, which the rules cited here are of.

use gen_lsp_types::{MarkupContent, MarkupKind, Message};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_lsp_protocol::diagnostics::convert;
use vlie_lsp_protocol::position::{Encoding, PositionCodec};
use vlie_parse_queries::LineIndex;

/// The message of a `kind` diagnostic with `args`, in the two forms a client
/// can take.
fn messages(kind: DiagnosticKind, args: &[&str]) -> (String, String) {
    let range = rowan::TextRange::new(0.into(), 1.into());
    let args = args.iter().copied().map(smol_str::SmolStr::from);
    let diagnostic = Diagnostic::with_args(kind, range, args);
    let lines = LineIndex::new("x");
    let codec = PositionCodec::new(Encoding::Utf16, "x", &lines);
    let shown = |markup| convert(&diagnostic, Severity::Error, &codec, markup).message;
    let Message::String(plain) = shown(false) else {
        panic!("a client without markup gets a string");
    };
    let Message::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    }) = shown(true)
    else {
        panic!("a client with markup gets Markdown");
    };
    (plain, value)
}

/// What a redundant cast to `argument` says in Markdown, without the text
/// around the argument.
fn quoted(argument: &str) -> String {
    let (_, markdown) = messages(DiagnosticKind::RedundantCast, &[argument]);
    let quoted = markdown
        .strip_prefix("This cast to ")
        .and_then(|rest| {
            rest.strip_suffix(" is redundant: the expression already has that type. Remove it.")
        })
        .unwrap();
    quoted.to_owned()
}

/// Quoted code becomes a code span in place of its quotes, in the order the
/// template names the arguments, and code the template doesn't quote too.
#[test]
fn a_markdown_message_quotes_its_arguments_as_code() {
    for (kind, args, plain, markdown) in [
        (
            DiagnosticKind::TypeMismatch,
            ["Map<K, V>", "int"],
            "Incompatible types: 'Map<K, V>' cannot be converted to 'int'. \
             Convert the value, or change the declared type.",
            "Incompatible types: `Map<K, V>` cannot be converted to `int`. \
             Convert the value, or change the declared type.",
        ),
        (
            DiagnosticKind::KTypeMismatch,
            ["Int", "String"],
            "Initializer type mismatch: expected 'String', actual 'Int'. \
             Convert the value, or change the declared type.",
            "Initializer type mismatch: expected `String`, actual `Int`. \
             Convert the value, or change the declared type.",
        ),
        (
            DiagnosticKind::JInternalError,
            ["inference", "a {1} b"],
            "Vlie couldn't finish analyzing this file: inference failed with 'a {1} b'. \
             Other files are unaffected; please report this file.",
            "Vlie couldn't finish analyzing this file: `inference` failed with `a {1} b`. \
             Other files are unaffected; please report this file.",
        ),
    ] {
        let expected = (plain.to_owned(), markdown.to_owned());
        assert_eq!(messages(kind, &args), expected, "{kind:?}");
    }
}

/// A brace that holds no number is the template's own text and keeps its
/// quotes.
#[test]
fn a_brace_in_the_template_is_text() {
    let text = "An opening brace '{' is required here to start a block or body. Add '{'.";
    assert_eq!(
        messages(DiagnosticKind::JExpectedLBrace, &[]),
        (text.to_owned(), text.to_owned())
    );
}

/// The template's text reads as it is written: what Markdown takes for markup
/// in it is escaped.
#[test]
fn template_text_is_escaped() {
    let special = ['\\', '`', '*', '_', '[', ']', '<', '>', '#'];
    let mut checked = 0;
    for kind in DiagnosticKind::ALL.iter().copied() {
        let template = kind.message();
        if template.contains('{') || !template.contains(special) {
            continue;
        }
        checked += 1;
        let (plain, markdown) = messages(kind, &[]);
        assert_eq!(plain, template);
        let mut text = String::new();
        let mut chars = markdown.chars();
        while let Some(c) = chars.next() {
            assert!(!special[1..].contains(&c), "{kind:?}: {markdown}");
            text.push(if c == '\\' { chars.next().unwrap() } else { c });
        }
        assert_eq!(text, template, "{kind:?}");
    }
    assert!(checked > 0, "some template has a special character");
}

/// A placeholder with no argument stays as written, its quotes with it, as in
/// the plain form.
#[test]
fn a_placeholder_without_an_argument_keeps_its_quotes() {
    let (plain, markdown) = messages(DiagnosticKind::TypeMismatch, &["A"]);
    assert!(
        plain.starts_with("Incompatible types: 'A' cannot be converted to '{1}'."),
        "{plain}"
    );
    assert_eq!(markdown, plain.replace("'A'", "`A`"));
}

/// Section 6.1: a span opens and closes with backtick strings of one length,
/// which its content has no string of, and one space at each end is there to
/// part a backtick of the content from the fence.
#[test]
fn a_code_span_survives_backticks_inside() {
    for (argument, span) in [
        ("List<T>", "`List<T>`"),
        ("a`b", "``a`b``"),
        ("a``b`c", "```a``b`c```"),
        ("`x", "`` `x ``"),
        ("x`", "`` x` ``"),
        ("`", "`` ` ``"),
        ("*_[x](y)\\", "`*_[x](y)\\`"),
    ] {
        assert_eq!(quoted(argument), span, "{argument:?}");
    }
}

/// Section 6.1: a renderer strips one space from each end of a span that
/// begins and ends with one, unless it is all spaces.
#[test]
fn a_code_span_keeps_the_spaces_of_its_ends() {
    for (argument, span) in [
        (" x ", "`  x  `"),
        (" x", "` x`"),
        ("x ", "`x `"),
        ("  ", "`  `"),
        (" ", "` `"),
    ] {
        assert_eq!(quoted(argument), span, "{argument:?}");
    }
}

/// Section 6.1 shows a line break in a span as a space. A blank line ends the
/// paragraph and the span with it, so the lines are joined.
#[test]
fn a_code_span_joins_the_lines_of_its_argument() {
    for (argument, span) in [
        ("a\nb", "`a b`"),
        ("a\r\nb", "`a b`"),
        ("f {\n\n    x\n}\n", "`f { x }`"),
        ("\n`x`\n", "`` `x` ``"),
    ] {
        assert_eq!(quoted(argument), span, "{argument:?}");
    }
}

/// A span has to hold something: two backticks alone open one. Empty code
/// keeps the template's quotes.
#[test]
fn an_empty_argument_keeps_the_template_quotes() {
    for argument in ["", "\n", "\r\n \n"] {
        assert_eq!(quoted(argument), "''", "{argument:?}");
    }
    let (_, markdown) = messages(DiagnosticKind::TypeMismatch, &["", "B"]);
    assert!(
        markdown.starts_with("Incompatible types: '' cannot be converted to `B`."),
        "{markdown}"
    );
}
