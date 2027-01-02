// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_documentation_comment::{
    AttachedComment, attached_comment, comment_starting_at, documented_declarations,
    is_anonymous_class_body, is_markdown_line, starts_doc_comment,
};
use vlie_parser_java::parse_java_raw;
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

fn root(source: &str) -> SyntaxNode {
    SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone())
}

#[test]
fn markdown_runs_join_only_across_one_line_break() {
    for separator in ["\n", "\r\n", "\r", "\n  \t"] {
        let source = format!("/// first{separator}/// second\nclass C {{}}");
        let root = root(&source);
        let lines: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(is_markdown_line)
            .collect();
        assert_eq!(lines.len(), 2);
        assert!(starts_doc_comment(&lines[0]));
        assert!(!starts_doc_comment(&lines[1]));
        assert!(comment_starting_at(&lines[1]).is_none());
        let comment = comment_starting_at(&lines[0]).unwrap();
        assert_eq!(
            comment,
            AttachedComment::Markdown {
                first: lines[0].clone(),
                rest: lines[1..].to_vec(),
            }
        );
        assert_eq!(comment.first_token(), &lines[0]);
        assert!(comment.parse().unwrap().has_main_description());
    }
    for separator in ["\n\n", "\n// ordinary\n", "\n/** block */\n"] {
        let source = format!("/// first{separator}/// second\nclass C {{}}");
        let root = root(&source);
        let lines: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(is_markdown_line)
            .collect();
        assert_eq!(lines.len(), 2);
        for line in &lines {
            assert!(starts_doc_comment(line));
            assert!(
                matches!(comment_starting_at(line), Some(AttachedComment::Markdown { first, rest }) if &first == line && rest.is_empty())
            );
        }
        let class = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
            .unwrap();
        assert_eq!(attached_comment(&class).unwrap().first_token(), &lines[1]);
    }
}

#[test]
fn only_documentable_declarations_are_visited_in_source_order() {
    let root = root(concat!(
        "/** pkg */ package p; /** cls */ class C { ",
        "/** f */ Object f = new Object() { /** nested */ int n; }; ",
        "/** m */ void m() { class Local {} } /** ctor */ C() {} { class Init {} } }"
    ));
    let declarations = documented_declarations(&root);
    let kinds: Vec<_> = declarations.iter().map(SyntaxNode::kind).collect();
    assert_eq!(
        kinds,
        [
            SyntaxKind::PACKAGE_DECL,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::FIELD_DECL,
            SyntaxKind::CLASS_BODY,
            SyntaxKind::FIELD_DECL,
            SyntaxKind::METHOD_DECL,
            SyntaxKind::CONSTRUCTOR_DECL
        ]
    );
    let anonymous = &declarations[3];
    assert!(is_anonymous_class_body(anonymous));
    assert!(!is_anonymous_class_body(&declarations[1]));
    assert!(attached_comment(anonymous).is_none());
    for (node, expected) in declarations.iter().zip([
        Some("/** pkg */"),
        Some("/** cls */"),
        Some("/** f */"),
        None,
        Some("/** nested */"),
        Some("/** m */"),
        Some("/** ctor */"),
    ]) {
        let attached = attached_comment(node);
        assert_eq!(
            attached
                .as_ref()
                .map(AttachedComment::first_token)
                .map(|token| token.text()),
            expected
        );
        if let Some(comment) = attached {
            assert!(comment.parse().unwrap().has_main_description());
        }
    }
}

#[test]
fn markdown_reference_links_distinguish_definitions_and_inline_links() {
    use vlie_documentation_comment::{DocItem, ReferenceTag};
    let source = concat!(
        "/// [Foo] [Bar][] [label][Baz] [Array#method(int\\[\\])]\n",
        "/// [defined] [inline](https://example.test) `[Code]`\n",
        "///\n",
        "/// [DEFINED]: https://example.test\n",
        "class C {}",
    );
    let tree = root(source);
    let declaration = tree
        .descendants()
        .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    let doc = attached_comment(&declaration).unwrap().parse().unwrap();
    assert!(doc.problems.is_empty(), "{:?}", doc.problems);
    assert_eq!(
        doc.markdown_links
            .iter()
            .map(|reference| reference.type_text.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["Foo", "Bar", "Baz", "Array"]
    );
    let array = &doc.markdown_links[3];
    assert_eq!(array.member.as_deref(), Some("method"));
    let items = doc.items();
    assert_eq!(items.len(), 4);
    for (item, reference) in items.iter().zip(&doc.markdown_links) {
        assert!(
            matches!(item, DocItem::Reference { tag: ReferenceTag::Link, tag_at, reference: actual } if *tag_at == reference.range.start() && *actual == reference)
        );
    }
}

#[test]
fn markdown_eof_problems_do_not_extend_past_token() {
    for source in ["/// @", "/// {@", "/// @param <T", "/// @param <é"] {
        let tree = root(source);
        let token = tree
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(is_markdown_line)
            .unwrap();
        let doc = vlie_documentation_comment::parse_markdown(&[token]).unwrap();
        assert!(!doc.problems.is_empty(), "{source}");
        for problem in doc.problems {
            assert!(source.is_char_boundary(usize::from(problem.range.start())));
            assert!(source.is_char_boundary(usize::from(problem.range.end())));
            assert_eq!(usize::from(problem.range.end()), source.len());
        }
    }
}

#[test]
fn markdown_quote_and_tab_list_fences_hide_inline_tags() {
    for (body, expected) in [
        (
            "/// > ```\n/// > {@link Hidden}\n/// > ```\n/// {@link Visible}\n",
            "Visible",
        ),
        (
            "/// -\t~~~\n///     {@link Hidden}\n///     ~~~\n/// {@link Visible}\n",
            "Visible",
        ),
    ] {
        let tree = root(body);
        let lines: Vec<_> = tree
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(is_markdown_line)
            .collect();
        let doc = vlie_documentation_comment::parse_markdown(&lines).unwrap();
        let items = doc.items();
        assert_eq!(items.len(), 1, "{body}: {items:?}");
        assert!(
            matches!(&items[0], vlie_documentation_comment::DocItem::Reference { reference, .. } if reference.type_text.as_deref() == Some(expected))
        );
    }
}

#[test]
fn block_and_mixed_comment_attachment_respects_the_first_declaration_token() {
    let tree = root(
        "/** older @deprecated */\n/** @deprecated use D */\n/// latest\n@A /** post */ class C {}",
    );
    let declaration = tree
        .descendants()
        .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    let tokens: Vec<_> = tree
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .collect();
    for token in &tokens {
        if token.kind() == SyntaxKind::DOC_COMMENT {
            assert!(starts_doc_comment(token));
            assert!(matches!(
                comment_starting_at(token),
                Some(AttachedComment::Block(_))
            ));
        } else if !is_markdown_line(token) {
            assert!(!starts_doc_comment(token));
            assert!(comment_starting_at(token).is_none());
        }
    }
    assert_eq!(
        attached_comment(&declaration).unwrap().first_token().text(),
        "/// latest"
    );
    assert!(vlie_documentation_comment::deprecated_by_doc_comment(
        &declaration
    ));
    let normal_body = declaration
        .children()
        .find(|node| node.kind() == SyntaxKind::CLASS_BODY)
        .unwrap();
    assert!(!is_anonymous_class_body(&normal_body));
    let tree = root("@A /** @deprecated post */ class C {}");
    let decl = tree
        .descendants()
        .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    assert!(attached_comment(&decl).is_none());
    assert!(!vlie_documentation_comment::deprecated_by_doc_comment(
        &decl
    ));
}

#[test]
fn all_documentable_type_kinds_and_module_are_visited() {
    let tree = root(
        "interface I { void m(); } enum E { A } record R(int n) {} @interface A {} class C {}",
    );
    let kinds: Vec<_> = documented_declarations(&tree)
        .iter()
        .map(SyntaxNode::kind)
        .collect();
    assert_eq!(
        kinds,
        [
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::METHOD_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::ENUM_CONSTANT,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::CLASS_DECL
        ]
    );
    let tree = root("module m {} ");
    assert_eq!(
        documented_declarations(&tree)
            .iter()
            .map(SyntaxNode::kind)
            .collect::<Vec<_>>(),
        [SyntaxKind::MODULE_DECL]
    );
}
