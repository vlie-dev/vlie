// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use text_size::{TextRange, TextSize};
use vlie_core::Language;
use vlie_formatter::{FormatOptions, TextEdit, format_range, format_source};
use vlie_syntax_kind::SyntaxKind;

use crate::support::parse;

fn selection(source: &str, needle: &str) -> TextEdit {
    let root = parse("A.java", source);
    let start = TextSize::try_from(source.find(needle).unwrap()).unwrap();
    let requested = TextRange::at(start, TextSize::of(needle));
    format_range(
        &root,
        source,
        requested,
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .unwrap()
}

/// The selected declaration carries the leading comments, the local carries
/// its own trailing comment, and a comment in an empty body stays inside it.
#[test]
fn comments_attach_to_what_they_describe() {
    let source = concat!(
        "// header\n/* block */\nclass A { void f() {\n// empty\n}\n",
        "void g() { int  x=1; // on x\n} }\n",
    );
    let class = selection(source, "class A");
    assert_eq!(class.range.start(), TextSize::from(0));
    assert!(
        class
            .new_text
            .starts_with("// header\n/* block */\nclass A")
    );
    assert!(
        class
            .new_text
            .contains("void f() {\n        // empty\n    }")
    );
    assert!(class.new_text.contains("int x = 1; // on x\n"));
    let local = selection(source, "int  x");
    assert_eq!(
        &source[std::ops::Range::<usize>::from(local.range)],
        "int  x=1; // on x"
    );
    assert_eq!(local.new_text, "int x = 1; // on x");
    for comment in ["// header", "/* block */", "// empty", "// on x"] {
        assert_eq!(class.new_text.matches(comment).count(), 1);
    }
}

/// A comment before an argument stays with that argument, and a comment on
/// a keyword remains before closing punctuation, even after reflow.
#[test]
fn inline_comments_attach_inside_their_punctuation() {
    let source = "class A { void f() { g(/* name */ x); break /* why */; } }";
    let printed = format_source(source, Language::Java, &FormatOptions::default()).unwrap();
    assert_eq!(
        printed.code,
        "class A {\n    void f() {\n        g(/* name */ x);\n        break /* why */;\n    }\n}\n"
    );
    let narrow = FormatOptions {
        line_width: 24,
        ..FormatOptions::default()
    };
    let printed = format_source(source, Language::Java, &narrow).unwrap();
    assert!(printed.code.contains("/* name */ x"));
    assert!(printed.code.contains("break /* why */;"));
}

/// The recovery region owns its comment and prints as one byte-exact mapped
/// span, while a comment beyond that region receives its own mapping.
#[test]
fn comments_inside_verbatim_regions_stay_unattached() {
    let source = "class A { void f() { g(a, /* inside */ b\n; } } // after\n";
    let root = parse("A.java", source);
    let inside = TextSize::try_from(source.find("/* inside */").unwrap()).unwrap();
    let end = inside + TextSize::of("/* inside */");
    assert!(root.descendants().any(|node| {
        node.kind() == SyntaxKind::ARG_LIST
            && node
                .text_range()
                .contains_range(TextRange::new(inside, end))
            && !node
                .children_with_tokens()
                .any(|child| child.kind() == SyntaxKind::R_PAREN)
    }));
    let printed = format_source(source, Language::Java, &FormatOptions::default()).unwrap();
    let span = printed
        .spans()
        .iter()
        .find(|[start, stop]| start.source_offset <= inside && end <= stop.source_offset)
        .unwrap();
    let [start, stop] = span;
    assert!(start.source_offset < inside && end < stop.source_offset);
    assert_eq!(
        &source[usize::from(start.source_offset)..usize::from(stop.source_offset)],
        &printed.code[usize::from(start.output_offset)..usize::from(stop.output_offset)]
    );
    let after = TextSize::try_from(source.find("// after").unwrap()).unwrap();
    assert!(
        printed
            .spans()
            .iter()
            .any(|[start, stop]| start.source_offset == after
                && stop.source_offset == after + TextSize::of("// after"))
    );
    assert_eq!(printed.code.matches("/* inside */").count(), 1);
}

/// An enclosing field edit excludes trivia before its first significant token.
/// Empty modifier nodes do not emit separate spans.
#[test]
fn trimmed_ranges_hold_no_trivia() {
    let source = "class A {   int  x ; }";
    let edit = selection(source, "int  x");
    assert_eq!(
        &source[std::ops::Range::<usize>::from(edit.range)],
        "int  x ;"
    );
    assert_eq!(edit.new_text, "int x;");
    let root = parse("A.java", source);
    let modifiers = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::MODIFIER_LIST)
        .unwrap();
    assert!(modifiers.text_range().is_empty());
    let printed = format_source(source, Language::Java, &FormatOptions::default()).unwrap();
    assert!(
        printed
            .spans()
            .iter()
            .all(|[start, stop]| start.source_offset < stop.source_offset)
    );
}

#[test]
fn kotlin_comment_only_root_owns_dangling_comments_in_source_order() {
    let source = "// first\n/* second\r\n third */\n";
    let printed = format_source(source, Language::Kotlin, &FormatOptions::default()).unwrap();
    assert_eq!(printed.code, "// first\n/* second\n third */\n");
    assert_eq!(printed.spans().len(), 2);
    for ([start, stop], expected) in printed
        .spans()
        .iter()
        .zip(["// first", "/* second\n third */"])
    {
        assert_eq!(
            &printed.code[usize::from(start.output_offset)..usize::from(stop.output_offset)],
            expected
        );
    }
}

#[test]
fn kotlin_and_java_source_map_keeps_comments_and_significant_tokens() {
    use vlie_core::Language;
    use vlie_formatter::{FormatOptions, format_source};

    for (language, source, expected) in [
        (
            Language::Java,
            "class A{/*c*/int x;}",
            vec!["class", "A", "{", "/*c*/", "int", "x", ";", "}"],
        ),
        (
            Language::Kotlin,
            "class A{/*c*/val x=1}",
            vec!["class", "A", "{", "/*c*/", "val", "x", "=", "1", "}"],
        ),
    ] {
        let printed = format_source(source, language, &FormatOptions::default()).unwrap();
        let mapped: Vec<_> = printed
            .source_map
            .chunks_exact(2)
            .map(|pair| {
                let start = usize::from(pair[0].source_offset);
                let end = usize::from(pair[1].source_offset);
                let output_start = usize::from(pair[0].output_offset);
                let output_end = usize::from(pair[1].output_offset);
                assert_eq!(&source[start..end], &printed.code[output_start..output_end]);
                &source[start..end]
            })
            .collect();
        assert_eq!(mapped, expected);
    }
}
