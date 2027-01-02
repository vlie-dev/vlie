// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_documentation_comment::{
    BlockTagKind, DocItem, DocNode, DocTag, ReferenceTag, STANDARD_TAGS, TagForm, lookup_tag, parse,
};

fn text_nodes(nodes: &[DocNode]) -> String {
    nodes
        .iter()
        .filter_map(|node| match node {
            DocNode::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn tag_forms_and_unknown_tags_preserve_payloads() {
    for spec in STANDARD_TAGS {
        assert_eq!(spec.is_inline_only(), spec.form == TagForm::Inline);
        assert_eq!(spec.is_block_only(), spec.form == TagForm::Block);
        assert!(!(spec.is_inline_only() && spec.is_block_only()));
    }
    assert!(lookup_tag("unknownTag").is_none());
    let source = "/** {@unknownTag  a {b}} {@param  x} {@literal  <&>}\n * @unknownTag body\n */";
    let comment = parse(source).unwrap();
    assert!(comment.problems.is_empty(), "{:?}", comment.problems);
    let tags: Vec<_> = comment
        .main_description
        .iter()
        .filter_map(|node| match node {
            DocNode::InlineTag(tag) => Some(tag),
            _ => None,
        })
        .collect();
    assert_eq!(tags.len(), 3);
    for (tag, name, payload) in [
        (&tags[0], "unknownTag", "a {b}"),
        (&tags[1], "param", "x"),
        (&tags[2], "literal", " <&>"),
    ] {
        assert_eq!(tag.name.as_str(), name);
        assert_eq!(text_nodes(&tag.content), payload);
        assert!(tag.closed);
    }
    assert_eq!(comment.block_tags[0].name, "unknownTag");
    assert!(matches!(comment.block_tags[0].kind, BlockTagKind::Standard));
    assert_eq!(text_nodes(&comment.block_tags[0].content), "body");
    assert!(matches!(
        comment.doc_tags().as_slice(),
        [(DocTag::Other, _)]
    ));
}

#[test]
fn inline_reference_property_and_format_payloads_are_distinct() {
    let source = concat!(
        "/** {@linkplain C label} {@systemProperty java.home} ",
        "{@value %s #MAX} {@summary {@inheritDoc}} */"
    );
    let doc = parse(source).unwrap();
    assert!(doc.problems.is_empty());
    assert!(doc.inherits_doc());
    let tags: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|node| match node {
            DocNode::InlineTag(tag) => Some(tag),
            _ => None,
        })
        .collect();
    assert_eq!(tags.len(), 4);
    assert_eq!(text_nodes(&tags[0].content), "label");
    assert_eq!(text_nodes(&tags[1].content), "java.home");
    assert_eq!(text_nodes(&tags[2].content), "%s");
    let items = doc.items();
    assert!(items.iter().any(|item| matches!(item, DocItem::Reference { tag: ReferenceTag::Link, reference, .. } if reference.type_text.as_deref() == Some("C"))));
    assert!(items.iter().any(|item| matches!(item, DocItem::Value { reference: Some(reference), format: Some((range, true)), .. } if reference.member.as_deref() == Some("MAX") && &source[usize::from(range.start())..usize::from(range.end())] == "%s")));
}

#[test]
fn snippet_and_see_errors_are_reported_with_precise_positions() {
    use DiagnosticKind::*;
    for (body, kind, expected) in [
        ("{@snippet : bad}", DocUnexpectedContent, ":"),
        ("{@snippet :", DocNoContent, ":"),
        ("{@snippet !}", DocUnexpectedContent, "t"),
        ("@see \"str\" extra", DocUnexpectedContent, "a"),
        ("@see 123", DocUnexpectedContent, "3"),
    ] {
        let source = format!("/** {body} */");
        let doc = parse(&source).unwrap();
        assert_eq!(doc.problems.len(), 1, "{source}: {:?}", doc.problems);
        let problem = &doc.problems[0];
        assert_eq!(problem.kind, kind, "{source}");
        let span = &source[usize::from(problem.range.start())..usize::from(problem.range.end())];
        assert_eq!(span, expected, "{source}");
    }
}

#[test]
fn see_html_and_serial_field_tags_expose_only_actual_references() {
    let source = concat!(
        "/** Text\n * @see <a href='url'>site</a>\n * @serialField count int\n",
        " * @throws }\n * @serialField missing }\n */"
    );
    let doc = parse(source).unwrap();
    assert!(doc.problems.is_empty());
    assert!(matches!(doc.block_tags[0].kind, BlockTagKind::Standard));
    assert!(matches!(
        doc.block_tags[1].kind,
        BlockTagKind::SerialField {
            field_type: Some(_),
            ..
        }
    ));
    assert!(matches!(
        doc.block_tags[2].kind,
        BlockTagKind::Reference(None)
    ));
    assert!(matches!(
        doc.block_tags[3].kind,
        BlockTagKind::SerialField {
            field_type: None,
            ..
        }
    ));
    assert!(matches!(
        doc.items().as_slice(),
        [DocItem::Reference {
            tag: ReferenceTag::SerialField,
            ..
        }]
    ));
}

#[test]
fn escaped_at_signs_and_braces_are_text_with_original_ranges() {
    for (source, spellings) in [
        (
            "/**\n * @@ordinary\n * @*star\n * prefix *@/ suffix\n * {@@inline}\n */",
            &["@@", "@*", "@/", "@@"][..],
        ),
        ("/** {@summary a {b {c}} d} */", &[][..]),
    ] {
        let doc = parse(source).unwrap();
        assert!(doc.problems.is_empty(), "{source}: {:?}", doc.problems);
        assert!(doc.block_tags.is_empty());
        let escapes: Vec<_> = doc
            .main_description
            .iter()
            .filter_map(|node| match node {
                DocNode::Text { text, range } if matches!(text.as_str(), "@" | "*" | "/") => {
                    Some(&source[usize::from(range.start())..usize::from(range.end())])
                }
                _ => None,
            })
            .collect();
        assert_eq!(escapes, spellings, "{source}");
    }
}
