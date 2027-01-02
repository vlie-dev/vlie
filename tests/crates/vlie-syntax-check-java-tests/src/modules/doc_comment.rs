// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::TargetVersions;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use crate::modules::{end_of, offset_of, run_check_all, slice};

const CHECK: &str = "JavaDocCommentSyntax";

fn doc_syntax(source: &str) -> Vec<Diagnostic> {
    run_check_all(
        source,
        CHECK,
        DiagnosticKind::DocBadEntity,
        TargetVersions::default(),
    )
}

#[test]
fn all_eighteen_doc_syntax_codes_fire_on_minimal_inputs() {
    use DiagnosticKind::*;
    let cases = [
        ("/** &! */ class A {}", DocBadEntity),
        ("/** @code foo */ class A {}", DocBadInlineTag),
        ("/** @param <T desc */ class A<T> {}", DocGtExpected),
        ("/** @param 123 */ class A {}", DocIdentifierExpected),
        ("/** <!bad> */ class A {}", DocInvalidHtml),
        ("/** <a */ class A {}", DocMalformedHtml),
        ("/** &amp */ class A {}", DocMissingSemicolon),
        ("/** @see */ class A {}", DocNoContent),
        ("/** {@} */ class A {}", DocNoTagName),
        ("/** @spec https://example.com */ class A {}", DocNoTitle),
        ("/** @spec */ class A {}", DocNoUrl),
        (
            "/** @see A#m(@Deprecated int) */ class A {}",
            DocRefAnnotationsNotAllowed,
        ),
        ("/** @see A#m()extra */ class A {}", DocRefBadParens),
        ("/** @see A# */ class A {}", DocRefSyntaxError),
        ("/** @throws A#m */ class A {}", DocRefUnexpectedInput),
        ("/** {@docRoot extra} */ class A {}", DocUnexpectedContent),
        (
            "/** {@code unclosed */ class A {}",
            DocUnterminatedInlineTag,
        ),
        ("/** @see A#m(int */ class A {}", DocUnterminatedSignature),
    ];

    assert_eq!(cases.len(), 18);
    for (source, expected) in cases {
        let diagnostics = doc_syntax(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].kind, expected, "{source}");
        assert_eq!(
            diagnostics[0].reported_at(),
            diagnostics[0].range.start(),
            "{source}"
        );
        assert_eq!(diagnostics[0].checked_at(), None, "{source}");
        assert_eq!(diagnostics[0].javac_stage(), None, "{source}");
    }
}

#[test]
fn secondary_variants_of_entities_html_tags_and_references() {
    use DiagnosticKind::*;
    for (source, expected) in [
        ("/** &#x; */ class A {}", DocBadEntity),
        ("/** &#65 */ class A {}", DocMissingSemicolon),
        ("/** <![CDATA[unclosed */ class A {}", DocInvalidHtml),
        ("/** <1> */ class A {}", DocMalformedHtml),
        ("/** {@index} */ class A {}", DocNoContent),
        ("/** {@systemProperty} */ class A {}", DocNoContent),
        ("/** @ 123 */ class A {}", DocNoTagName),
        ("/** @see A# */ class A {}", DocRefSyntaxError),
        ("/** @see A#m! */ class A {}", DocRefUnexpectedInput),
        ("/** @see 123 */ class A {}", DocUnexpectedContent),
        (
            "/** {@summary unclosed */ class A {}",
            DocUnterminatedInlineTag,
        ),
        (
            "/** {@link List<String} */ class A {}",
            DocUnterminatedSignature,
        ),
    ] {
        let diagnostics = doc_syntax(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].kind, expected, "{source}");
    }
}

#[test]
fn markdown_doc_comments_translate_problem_offsets_and_treat_html_as_plain() {
    // In Markdown doc comments (JEP 467), `&` and `<` are plain text, not HTML/entities.
    assert!(doc_syntax("/// &!\nclass A {}").is_empty());
    assert!(doc_syntax("/// <unclosed\nclass A {}").is_empty());
    assert!(doc_syntax("/// ok\n/// &! <bad\nclass A {}").is_empty());

    // Single-line Markdown tag error preserves exact `problem.range + start`.
    let single = "package p;\n/// {@docRoot extra}\nclass A {}";
    let diagnostics = doc_syntax(single);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocUnexpectedContent);
    let expected_start = offset_of(single, "extra");
    assert_eq!(
        diagnostics[0].range,
        TextRange::at(expected_start, 1.into())
    );
    assert_eq!(slice(single, diagnostics[0].range), "e");

    // Multi-line Markdown doc comment shifts problem range relative to line 1's start.
    let multi = "package p;\n/// ok\n/// {@docRoot extra}\nclass A {}";
    let diagnostics = doc_syntax(multi);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocUnexpectedContent);
    let expected_start = offset_of(multi, "extra");
    assert_eq!(
        diagnostics[0].range,
        TextRange::at(expected_start, 1.into())
    );
    assert_eq!(slice(multi, diagnostics[0].range), "e");

    // Markdown block tag error on a later line also preserves exact offsets.
    let block_tag = "/// summary\n/// @param 123\nclass A {}";
    let diagnostics = doc_syntax(block_tag);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocIdentifierExpected);
    assert_eq!(slice(block_tag, diagnostics[0].range), "3");
    assert_eq!(
        diagnostics[0].range,
        TextRange::new(offset_of(block_tag, "3"), end_of(block_tag, "3"))
    );
}

#[test]
fn unclosed_empty_and_multi_problem_block_comments() {
    // Unclosed block doc comment cannot parse as a closed comment.
    assert!(doc_syntax("/** &!").is_empty());
    assert!(doc_syntax("/** &!\nclass A {}").is_empty());

    // Empty `/**/` and blank `/** */` produce no problems.
    assert!(doc_syntax("/**/ class A {}").is_empty());
    assert!(doc_syntax("/** */ class A {}").is_empty());
    assert!(doc_syntax("/***/ class A {}").is_empty());

    // Multiple syntax problems in a single comment are all reported in order.
    let source = "/** &! and &amp and <1> */ class A {}";
    let diagnostics = doc_syntax(source);
    assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocBadEntity);
    assert_eq!(slice(source, diagnostics[0].range), "&");
    assert_eq!(diagnostics[1].kind, DiagnosticKind::DocMissingSemicolon);
    assert_eq!(slice(source, diagnostics[1].range), "p");
    assert_eq!(diagnostics[2].kind, DiagnosticKind::DocMalformedHtml);
    assert_eq!(slice(source, diagnostics[2].range), "<");
}

#[test]
fn all_documented_declaration_kinds_are_checked() {
    let cases = [
        "/** &! */ package p;",
        "/** &! */ module m {}",
        "/** &! */ class A {}",
        "/** &! */ interface A {}",
        "/** &! */ enum A {}",
        "/** &! */ record A() {}",
        "/** &! */ @interface A {}",
        "class A { /** &! */ void m() {} }",
        "class A { /** &! */ A() {} }",
        "class A { /** &! */ int x, y; }",
        "enum A { /** &! */ X }",
        "class A { Object o = new Object() { /** &! */ int x; }; }",
        "/** &! */ void main() {}",
    ];
    for source in cases {
        let diagnostics = doc_syntax(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            diagnostics[0].kind,
            DiagnosticKind::DocBadEntity,
            "{source}"
        );
        let expected = TextRange::new(offset_of(source, "&"), end_of(source, "&"));
        assert_eq!(diagnostics[0].range, expected, "{source}");
    }
}

#[test]
fn ignored_scopes_and_detached_or_superseded_comments_are_skipped() {
    let ignored = [
        "class A { void m() { /** &! */ class Local {} } }",
        "class A { void m() { class Local { /** &! */ int x; } } }",
        "class A { A() { /** &! */ class Local {} } }",
        "class A { { /** &! */ class Local {} } }",
        "class A { static { /** &! */ class Local {} } }",
        "class A { Runnable r = () -> { /** &! */ class Local {} }; }",
        "class A { /** &! */ }",
        "@Deprecated /** &! */ class A {}",
        "public /** &! */ class A {}",
        "/** &! */ /** ok */ class A {}",
    ];
    for source in ignored {
        let diagnostics = doc_syntax(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }

    // When a later doc comment supersedes an earlier valid one, the later one is read.
    let active = "/** ok */ /** &! */ class A {}";
    let diagnostics = doc_syntax(active);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocBadEntity);
    assert_eq!(
        diagnostics[0].range,
        TextRange::new(offset_of(active, "&"), end_of(active, "&"))
    );
}
