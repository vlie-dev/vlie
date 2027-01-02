// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn unicode_escape_ranges_map_back_to_source_token() {
    let raw = "/** \\u0040param x \\u007b@code hi} */";
    let doc = parse(raw).expect("parse");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );
    assert_eq!(doc.block_tags.len(), 1);
    assert_eq!(doc.block_tags[0].name, "param");
    assert_eq!(slice(raw, doc.block_tags[0].name_range), "\\u0040param");
    assert!(matches!(
        doc.block_tags[0].content.as_slice(),
        [DocNode::InlineTag(t)] if t.name == "code" && slice(raw, t.range) == "\\u007b@code hi}"
    ));
}

#[test]
fn discarded_constructs_yield_erroneous_nodes_with_ranges_and_no_inner_problems() {
    // Rejected block tag: inner `&bad;` and `<unclosed` must be discarded.
    let block_raw = "/** @param <T with &bad; and <unclosed */";
    let block_err = parse(block_raw).expect("parse");
    assert_eq!(block_err.problems.len(), 1);
    assert_eq!(block_err.problems[0].kind, DiagnosticKind::DocGtExpected);
    assert_eq!(block_err.block_tags.len(), 1);
    assert_eq!(block_err.block_tags[0].kind, BlockTagKind::Erroneous);
    assert!(block_err.block_tags[0].content.is_empty());
    assert_eq!(
        slice(block_raw, block_err.block_tags[0].range),
        "@param <T with &bad; and <unclosed"
    );

    // Rejected inline tag: `{@docRoot &bad;}` yields one erroneous node with
    // exact range and only DocUnexpectedContent (no DocBadEntity).
    let inline_raw = "/** See {@docRoot &bad;} here. */";
    let inline_err = parse(inline_raw).expect("parse");
    assert_eq!(inline_err.problems.len(), 1);
    assert_eq!(
        inline_err.problems[0].kind,
        DiagnosticKind::DocUnexpectedContent
    );
    assert!(inline_err.main_description.iter().any(|n| matches!(
        n,
        DocNode::Erroneous { range } if slice(inline_raw, *range) == "{@docRoot &bad;}"
    )));
    assert!(
        !inline_err
            .main_description
            .iter()
            .any(|n| matches!(n, DocNode::InlineTag(_)))
    );

    // Unterminated rich inline tag: recovered InlineTag has `closed == false`,
    // exact range, and its content is a single erroneous node covering the
    // unclosed body with inner `&bad;` discarded.
    let unclosed_raw = "/** {@return text &bad; */";
    let unclosed = parse(unclosed_raw).expect("parse");
    assert_eq!(unclosed.problems.len(), 1);
    assert_eq!(
        unclosed.problems[0].kind,
        DiagnosticKind::DocUnterminatedInlineTag
    );
    let ret_tag = match &unclosed.main_description[0] {
        DocNode::InlineTag(tag) => tag,
        other => panic!("expected InlineTag, got {other:?}"),
    };
    assert!(!ret_tag.closed);
    assert_eq!(slice(unclosed_raw, ret_tag.range), "{@return text &bad; ");
    assert_eq!(ret_tag.content.len(), 1);
    assert!(matches!(
        ret_tag.content[0],
        DocNode::Erroneous { range } if slice(unclosed_raw, range) == "text &bad;"
    ));

    // Unterminated `{@index term text &bad;`: keeps its search-term Text node
    // before the Erroneous node for the unclosed description, with inner
    // `&bad;` discarded.
    let unclosed_index_raw = "/** {@index term text &bad; */";
    let unclosed_index = parse(unclosed_index_raw).expect("parse");
    assert_eq!(unclosed_index.problems.len(), 1);
    assert_eq!(
        unclosed_index.problems[0].kind,
        DiagnosticKind::DocUnterminatedInlineTag
    );
    let idx_tag = match &unclosed_index.main_description[0] {
        DocNode::InlineTag(tag) => tag,
        other => panic!("expected InlineTag, got {other:?}"),
    };
    assert_eq!(idx_tag.name, "index");
    assert!(!idx_tag.closed);
    assert_eq!(
        slice(unclosed_index_raw, idx_tag.range),
        "{@index term text &bad; "
    );
    assert_eq!(idx_tag.content.len(), 2);
    assert!(matches!(
        &idx_tag.content[0],
        DocNode::Text { text, range } if text == "term" && slice(unclosed_index_raw, *range) == "term"
    ));
    assert!(matches!(
        idx_tag.content[1],
        DocNode::Erroneous { range } if slice(unclosed_index_raw, range) == "text &bad;"
    ));

    // Discarded `{@inheritDoc extra}` must NOT set `inherits_doc()`.
    let bad_inherit_raw = "/** {@inheritDoc Object extra} */";
    let bad_inherit = parse(bad_inherit_raw).expect("parse");
    assert_eq!(bad_inherit.problems.len(), 1);
    assert_eq!(
        bad_inherit.problems[0].kind,
        DiagnosticKind::DocUnexpectedContent
    );
    assert!(!bad_inherit.inherits_doc());
    assert!(matches!(
        bad_inherit.main_description.as_slice(),
        [DocNode::Erroneous { range }] if slice(bad_inherit_raw, *range) == "{@inheritDoc Object extra}"
    ));
}

#[test]
fn block_reference_tag_followed_by_brace_preserves_javac_parser_behavior() {
    let raw = "/**\n * @throws }\n * @serialField f }\n */";
    let doc = parse(raw).expect("parse");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );
    assert_eq!(doc.block_tags.len(), 2);
    assert!(matches!(
        doc.block_tags[0].kind,
        BlockTagKind::Reference(None)
    ));
    assert!(matches!(
        doc.block_tags[1].kind,
        BlockTagKind::SerialField {
            ref field_name,
            field_type: None,
            ..
        } if field_name == "f"
    ));
}

#[test]
fn sibling_constructs_and_accessors() {
    let raw = concat!(
        "/**\n",
        " * {@inheritDoc Object}\n",
        " * {@value \"%x\" #MAX}\n",
        " * {@index \"search term\" description}\n",
        " * {@link Foo##section}\n",
        " * {@link java.base/}\n",
        " * <!DOCTYPE html>\n",
        " */\n",
    );
    let trimmed = raw.trim_end();
    let doc = parse(trimmed).expect("parse");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );
    assert!(doc.inherits_doc());

    let inlines: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::InlineTag(tag) => Some(tag.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(inlines.len(), 5);

    assert_eq!(inlines[0].name, "inheritDoc");
    assert_eq!(
        inlines[0].reference.as_ref().unwrap().type_text.as_deref(),
        Some("Object")
    );

    assert_eq!(inlines[1].name, "value");
    assert_eq!(
        inlines[1].reference.as_ref().unwrap().member.as_deref(),
        Some("MAX")
    );
    assert!(matches!(
        inlines[1].content.as_slice(),
        [DocNode::Text { text, .. }] if text == "\"%x\""
    ));

    assert_eq!(inlines[2].name, "index");
    assert_eq!(inlines[2].content.len(), 2);

    assert_eq!(inlines[3].name, "link");
    let frag_ref = inlines[3].reference.as_ref().unwrap();
    assert_eq!(frag_ref.type_text.as_deref(), Some("Foo"));
    assert_eq!(frag_ref.fragment.as_deref(), Some("section"));
    assert_eq!(slice(trimmed, frag_ref.fragment_range.unwrap()), "section");

    assert_eq!(inlines[4].name, "link");
    let mod_ref = inlines[4].reference.as_ref().unwrap();
    assert_eq!(mod_ref.module.as_deref(), Some("java.base"));
    assert_eq!(mod_ref.type_text, None);
    assert_eq!(mod_ref.member, None);

    assert!(doc.main_description.iter().any(|n| matches!(
        n,
        DocNode::HtmlRaw { text, .. } if text == "<!DOCTYPE html>"
    )));

    // Empty comment has no main description and no tags.
    let empty = parse("/** */").expect("empty");
    assert!(!empty.has_main_description());
    assert!(empty.doc_tags().is_empty());
    assert!(!empty.inherits_doc());
    assert_eq!(
        TextSize::from(0),
        empty
            .problems
            .first()
            .map_or(TextSize::from(0), |p| p.range.start())
    );
}

#[test]
fn standard_tag_table_covers_all_javac_25_tags() {
    let serial_targets = DeclarationKinds::of(DeclarationKind::Package)
        .union(DeclarationKinds::TYPES)
        .union(DeclarationKinds::of(DeclarationKind::Field));
    let expected: &[(
        &str,
        StandardTag,
        TagForm,
        TagContent,
        bool,
        DeclarationKinds,
    )] = &[
        (
            "author",
            StandardTag::Author,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::MODULE_PACKAGE_TYPES,
        ),
        (
            "code",
            StandardTag::Code,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "deprecated",
            StandardTag::Deprecated,
            TagForm::Block,
            TagContent::Required,
            false,
            DeclarationKinds::ALL,
        ),
        (
            "docRoot",
            StandardTag::DocRoot,
            TagForm::Inline,
            TagContent::None,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "exception",
            StandardTag::Exception,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::EXECUTABLES,
        ),
        (
            "hidden",
            StandardTag::Hidden,
            TagForm::Block,
            TagContent::Optional,
            false,
            DeclarationKinds::ALL,
        ),
        (
            "index",
            StandardTag::Index,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "inheritDoc",
            StandardTag::InheritDoc,
            TagForm::Inline,
            TagContent::Optional,
            true,
            DeclarationKinds::of(DeclarationKind::Method),
        ),
        (
            "link",
            StandardTag::Link,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "linkplain",
            StandardTag::LinkPlain,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "literal",
            StandardTag::Literal,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "param",
            StandardTag::Param,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::PARAM_HOLDERS,
        ),
        (
            "provides",
            StandardTag::Provides,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::of(DeclarationKind::Module),
        ),
        (
            "return",
            StandardTag::Return,
            TagForm::Both,
            TagContent::Required,
            false,
            DeclarationKinds::of(DeclarationKind::Method),
        ),
        (
            "see",
            StandardTag::See,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "serial",
            StandardTag::Serial,
            TagForm::Block,
            TagContent::Required,
            false,
            serial_targets,
        ),
        (
            "serialData",
            StandardTag::SerialData,
            TagForm::Block,
            TagContent::Required,
            false,
            DeclarationKinds::of(DeclarationKind::Method),
        ),
        (
            "serialField",
            StandardTag::SerialField,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::of(DeclarationKind::Field),
        ),
        (
            "since",
            StandardTag::Since,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "snippet",
            StandardTag::Snippet,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "spec",
            StandardTag::Spec,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "summary",
            StandardTag::Summary,
            TagForm::Inline,
            TagContent::Required,
            false,
            DeclarationKinds::ALL,
        ),
        (
            "systemProperty",
            StandardTag::SystemProperty,
            TagForm::Inline,
            TagContent::Required,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "throws",
            StandardTag::Throws,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::EXECUTABLES,
        ),
        (
            "uses",
            StandardTag::Uses,
            TagForm::Block,
            TagContent::Required,
            true,
            DeclarationKinds::of(DeclarationKind::Module),
        ),
        (
            "value",
            StandardTag::Value,
            TagForm::Inline,
            TagContent::Optional,
            true,
            DeclarationKinds::ALL,
        ),
        (
            "version",
            StandardTag::Version,
            TagForm::Block,
            TagContent::Required,
            false,
            DeclarationKinds::MODULE_PACKAGE_TYPES,
        ),
    ];

    assert_eq!(STANDARD_TAGS.len(), expected.len());
    for pair in STANDARD_TAGS.windows(2) {
        assert!(
            pair[0].name < pair[1].name,
            "STANDARD_TAGS not sorted: {} >= {}",
            pair[0].name,
            pair[1].name
        );
    }
    for &(name, tag, form, content, repeats, applies_to) in expected {
        let spec = lookup_tag(name).unwrap_or_else(|| panic!("missing tag {name}"));
        assert_eq!(spec.tag, tag, "{name}");
        assert_eq!(spec.form, form, "{name}");
        assert_eq!(spec.content, content, "{name}");
        assert_eq!(spec.takes_content(), content != TagContent::None, "{name}");
        assert_eq!(spec.repeats, repeats, "{name}");
        assert_eq!(spec.applies_to, applies_to, "{name}");
    }
    assert_eq!(lookup_tag("nonexistent"), None);

    // Explicit per-kind membership checks via `TagSpec::applies_to` and
    // `DeclarationKinds::contains`.
    let param = lookup_tag("param").unwrap();
    assert!(param.applies_to(DeclarationKind::Class));
    assert!(param.applies_to(DeclarationKind::Interface));
    assert!(param.applies_to(DeclarationKind::Record));
    assert!(param.applies_to(DeclarationKind::Method));
    assert!(param.applies_to(DeclarationKind::Constructor));
    assert!(!param.applies_to(DeclarationKind::Enum));
    assert!(!param.applies_to(DeclarationKind::Annotation));
    assert!(!param.applies_to(DeclarationKind::Field));
    assert!(!param.applies_to(DeclarationKind::Module));

    let ret = lookup_tag("return").unwrap();
    assert!(ret.applies_to(DeclarationKind::Method));
    assert!(!ret.applies_to(DeclarationKind::Constructor));
    assert!(!ret.applies_to(DeclarationKind::Class));

    let provides = lookup_tag("provides").unwrap();
    assert!(provides.applies_to(DeclarationKind::Module));
    assert!(!provides.applies_to(DeclarationKind::Package));
    assert!(!provides.applies_to(DeclarationKind::Class));

    let throws = lookup_tag("throws").unwrap();
    assert!(throws.applies_to(DeclarationKind::Method));
    assert!(throws.applies_to(DeclarationKind::Constructor));
    assert!(!throws.applies_to(DeclarationKind::Field));
    assert!(!throws.applies_to(DeclarationKind::Class));

    let serial = lookup_tag("serial").unwrap();
    assert!(serial.applies_to(DeclarationKind::Package));
    assert!(serial.applies_to(DeclarationKind::Class));
    assert!(serial.applies_to(DeclarationKind::Field));
    assert!(!serial.applies_to(DeclarationKind::Method));
    assert!(!serial.applies_to(DeclarationKind::Module));

    let author = lookup_tag("author").unwrap();
    assert!(author.applies_to(DeclarationKind::Module));
    assert!(author.applies_to(DeclarationKind::Package));
    assert!(author.applies_to(DeclarationKind::Enum));
    assert!(author.applies_to(DeclarationKind::Annotation));
    assert!(!author.applies_to(DeclarationKind::Field));
    assert!(!author.applies_to(DeclarationKind::EnumConstant));
    assert!(!author.applies_to(DeclarationKind::Method));
}

#[test]
fn markdown_reader_rejects_invalid_token_runs() {
    let source = "/// first\n/// second\n\n/// third\nclass Demo {}";
    let root = SyntaxNode::new_root(parse_java(source, ParseMode::Full).green().clone());
    let lines: Vec<_> = root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(vlie_documentation_comment::is_markdown_line)
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(parse_markdown(&lines[..2]).is_some());
    assert!(parse_markdown(&lines).is_none());
    assert!(parse_markdown(&[lines[1].clone(), lines[0].clone()]).is_none());
    assert!(parse_markdown(&[lines[0].clone(), lines[0].clone()]).is_none());
    assert!(parse_markdown(&[]).is_none());
    let invalid = vlie_documentation_comment::AttachedComment::Markdown {
        first: lines[0].clone(),
        rest: vec![lines[2].clone()],
    };
    assert_eq!(invalid.first_token(), &lines[0]);
    assert!(invalid.parse().is_none());
}
