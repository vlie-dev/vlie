// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_documentation_comment::{DocItem, ReferenceTag, parse};

#[test]
fn semantic_items_preserve_tag_kinds_and_source_offsets() {
    let source = concat!(
        "/** {@link Foo} {@inheritDoc Base} {@value \"%s\" #MAX} {@return value}\n",
        " * @param <T> type\n",
        " * @param n number\n",
        " * @see Foo\n",
        " * @throws Exception\n",
        " * @exception Error\n",
        " * @provides Service\n",
        " * @uses Service\n",
        " * @serialField x int value\n",
        " * @return value\n",
        " */",
    );
    let comment = parse(source).unwrap();
    assert!(comment.problems.is_empty(), "{:?}", comment.problems);
    let items = comment.items();
    let mut refs = Vec::new();
    let mut params = Vec::new();
    let mut returns = 0;
    let mut values = 0;
    for item in items {
        match item {
            DocItem::Reference {
                tag,
                tag_at,
                reference,
            } => {
                assert!(source[usize::from(tag_at)..].starts_with(['@', '{']));
                assert!(!reference.range.is_empty());
                refs.push(tag);
            }
            DocItem::Param {
                type_parameter,
                name,
                range,
                tag_at,
            } => {
                assert!(source[usize::from(tag_at)..].starts_with("@param"));
                assert_eq!(
                    &source[usize::from(range.start())..usize::from(range.end())],
                    name.as_str()
                );
                params.push((type_parameter, name.as_str()));
            }
            DocItem::Return { tag_at } => {
                assert!(source[usize::from(tag_at)..].starts_with(['@', '{']));
                returns += 1;
            }
            DocItem::Value {
                tag_at,
                reference,
                format,
            } => {
                assert!(source[usize::from(tag_at)..].starts_with("{@value"));
                assert_eq!(reference.unwrap().member.as_deref(), Some("MAX"));
                assert!(format.unwrap().1);
                values += 1;
            }
        }
    }
    assert_eq!(params, [(true, "T"), (false, "n")]);
    assert_eq!(returns, 2);
    assert_eq!(values, 1);
    for kind in [
        ReferenceTag::Link,
        ReferenceTag::See,
        ReferenceTag::InheritDoc,
        ReferenceTag::SerialField,
        ReferenceTag::Throws,
        ReferenceTag::Provides,
        ReferenceTag::Uses,
    ] {
        assert_eq!(
            refs.iter().filter(|tag| **tag == kind).count(),
            if kind == ReferenceTag::Throws { 2 } else { 1 },
            "{kind:?}"
        );
    }
}

#[test]
fn empty_and_reference_free_tags_have_no_semantic_items() {
    for source in [
        "/** */",
        "/** ordinary text */",
        "/** @deprecated use another */",
        "/** @see \"text\" */",
    ] {
        assert!(parse(source).unwrap().items().is_empty(), "{source}");
    }
    let doc = parse("/** {@value} */").unwrap();
    assert!(matches!(
        doc.items().as_slice(),
        [DocItem::Value {
            reference: None,
            format: None,
            ..
        }]
    ));
}

#[test]
fn nested_inline_and_html_attribute_references_are_read() {
    let comment =
        parse("/** {@summary {@link A}} <a title='{@link B}'>x</a>\n * @return {@link C}\n */")
            .unwrap();
    let mut names: Vec<_> = comment
        .items()
        .into_iter()
        .filter_map(|item| match item {
            DocItem::Reference {
                tag: ReferenceTag::Link,
                reference,
                ..
            } => reference.type_text.as_deref(),
            _ => None,
        })
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["A", "B", "C"]);
    for (source, expected) in [
        ("/** {@value \"%s\" #N} */", true),
        ("/** {@value \"%s%x\" #N} */", false),
        ("/** {@value \"abc\" #N} */", false),
    ] {
        let doc = parse(source).unwrap();
        assert!(
            matches!(doc.items().as_slice(), [DocItem::Value { format: Some((_, valid)), .. }] if *valid == expected),
            "{source}"
        );
    }
}

#[test]
fn escaped_parameter_name_retains_exact_source_span() {
    for (source, spelling) in [
        (r"/** @param <\u0054> doc */", r"\u0054"),
        (r"/** @param <T\u003e doc */", "T"),
        (r"/** @param \u006e doc */", r"\u006e"),
    ] {
        let doc = parse(source).unwrap();
        let items = doc.items();
        let [DocItem::Param { range, .. }] = items.as_slice() else {
            panic!("{items:?}");
        };
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            spelling
        );
    }
}

#[test]
fn edited_value_tag_with_nontext_content_has_no_format() {
    // The structured comment is public, so clients can edit its nodes.
    // A non-text child does not describe a value format.
    let mut comment = parse("/** {@value #MAX} */").unwrap();
    let entity = parse("/** &amp; */").unwrap().main_description.remove(0);
    let [vlie_documentation_comment::DocNode::InlineTag(tag)] =
        comment.main_description.as_mut_slice()
    else {
        panic!("expected value tag");
    };
    tag.content.push(entity);
    assert!(matches!(
        comment.items().as_slice(),
        [DocItem::Value {
            format: None,
            reference: Some(_),
            ..
        }]
    ));
}
