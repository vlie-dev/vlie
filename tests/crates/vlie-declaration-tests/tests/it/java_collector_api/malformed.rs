// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invariants every Java text keeps, whole or broken: a text cut short or
//! with one piece taken out is what an editor holds while someone types.

use proptest::prelude::*;
use vlie_core::Language;
use vlie_item_tree::{
    ClassItem, FileAstId, Item, MemberItem, declaration_nodes, extract_import_spans,
};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{lines, root, top_classes, tree, tree_of};

/// One of each construct the collector reads.
const RICH: &str = r#"@A package p.q;
import a.b.C;
import static a.b.C.*;
import module java.base;
@A(x = {1, "b"}, y = @B(C.class)) public sealed abstract class K<T extends A & B> extends p.@X S<?> implements I, J permits L, M {
  @A private static final int a = 1, b[] = {2};
  { } static { }
  <U> K(U... u) throws E { super(); }
  abstract int m(K this, final int @A [] x, String s[])[] throws E, F;
  enum N implements I { X(1) { void m() {} }, @A Y; N(int i) {} }
  record R<V>(@A int c, V... d) { R { } static int z; public int c() { return 1; } }
  interface I2 extends A, B { int Q = 1; void m(); default void d() {} private void p() {} record S() {} }
  @interface W { int v() default 1; String[] w() default {}; class D {} }
  non-sealed class L extends K { }
}
"#;

fn id_and_kinds(item: &MemberItem) -> (FileAstId, &'static [SyntaxKind], Option<&str>) {
    match item {
        MemberItem::Method(m) => (m.ast_id, &[SyntaxKind::METHOD_DECL], Some(m.name.as_str())),
        MemberItem::Field(f) => (f.ast_id, &[SyntaxKind::FIELD_DECL], Some(f.name.as_str())),
        MemberItem::Constructor(c) => (c.ast_id, &[SyntaxKind::CONSTRUCTOR_DECL], None),
        MemberItem::EnumConstant(c) => (
            c.ast_id,
            &[SyntaxKind::ENUM_CONSTANT],
            Some(c.name.as_str()),
        ),
        MemberItem::Initializer(i) => (i.ast_id, &[SyntaxKind::INITIALIZER_BLOCK], None),
        MemberItem::Nested(c) => (
            c.ast_id,
            &[
                SyntaxKind::CLASS_DECL,
                SyntaxKind::INTERFACE_DECL,
                SyntaxKind::ENUM_DECL,
                SyntaxKind::RECORD_DECL,
                SyntaxKind::ANNOTATION_DECL,
            ],
            c.name.as_ref().map(|n| n.as_str()),
        ),
        other => panic!("no Java member {other:?}"),
    }
}

/// Checks that each member's id leads to the node that writes it, and that
/// each id after `next` is taken once, in order.
fn check_members(
    owner: FileAstId,
    members: &[MemberItem],
    nodes: &[SyntaxNode],
    next: &mut u32,
    text: &str,
) {
    for item in members {
        let (id, kinds, name) = id_and_kinds(item);
        if id == owner {
            continue; // the language adds it, and no node writes it
        }
        assert_eq!(id.0, *next, "{item:?} in {text:?}");
        *next += 1;
        let node = &nodes[id.0 as usize];
        assert!(
            kinds.contains(&node.kind()),
            "{item:?} is {node:?} in {text:?}"
        );
        if let Some(name) = name {
            assert!(node.text().to_string().contains(name), "{name} in {text:?}");
        }
        match item {
            MemberItem::Nested(c) => check_members(c.ast_id, &c.members, nodes, next, text),
            MemberItem::EnumConstant(c) => {
                check_members(c.ast_id, &c.body_members, nodes, next, text);
            }
            _ => {}
        }
    }
}

/// Checks the tree of `text` against its syntax.
fn check(text: &str) {
    let root = root(text);
    let tree = tree_of(&root);
    let spans = extract_import_spans(&root, Language::Java);
    assert_eq!(spans.len(), tree.imports.len(), "{text:?}");

    let nodes = declaration_nodes(&root, Language::Java);
    let mut next = 0;
    for item in &tree.items {
        match item {
            Item::Class(class) => {
                let ClassItem {
                    ast_id, members, ..
                } = &**class;
                assert_eq!(ast_id.0, next, "{class:?} in {text:?}");
                next += 1;
                check_members(*ast_id, members, &nodes, &mut next, text);
            }
            Item::Module(module) => {
                assert_eq!(module.ast_id.0, next, "{text:?}");
                next += 1;
            }
            other => panic!("no Java item {other:?}"),
        }
    }
    assert_eq!(
        next as usize,
        nodes.len(),
        "a node without an item: {text:?}"
    );
}

#[test]
fn the_rich_text_declares_what_it_says() {
    let tree = tree(RICH);
    let [class] = top_classes(&tree)[..] else {
        panic!("one class: {tree:?}");
    };
    assert_eq!(
        lines(&class.members),
        [
            "@A private static final int a =",
            "@A private static final [int] b =",
            "{}",
            "static {}",
            "<U> new(vararg [U] u) throws E",
            "abstract [int] m(final @A [int] x, [String] s) throws E, F",
            "static enum N implements I",
            "static record R<V>(@A int c, vararg [V] d)",
            "static interface I2 implements A, B",
            "static @interface W",
            "non-sealed class L extends K",
        ]
    );
    assert_eq!(tree.imports.len(), 3);
}

#[test]
fn every_prefix_of_a_text_pairs_items_with_nodes() {
    for (end, _) in RICH.char_indices() {
        check(&RICH[..end]);
    }
    check(RICH);
}

/// The words, spaces and marks of `text`.
fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let word = rest
            .find(|c: char| !c.is_alphanumeric())
            .filter(|len| *len > 0);
        let len = match first.is_alphanumeric() {
            true => word.unwrap_or(rest.len()),
            false => first.len_utf8(),
        };
        let (piece, tail) = rest.split_at(len);
        pieces.push(piece);
        rest = tail;
    }
    pieces
}

#[test]
fn a_text_without_one_of_its_pieces_pairs_items_with_nodes() {
    let pieces = pieces(RICH);
    assert_eq!(pieces.concat(), RICH);
    for missing in 0..pieces.len() {
        let mut left = pieces.clone();
        left.remove(missing);
        check(&left.concat());
    }
}

#[test]
fn an_unclosed_body_keeps_the_members_before_the_end() {
    for (text, expected) in [
        ("class C { int a; void m() {", &["int a", "void m() {}"][..]),
        ("class C { int a; void m(", &["int a", "void m()"]),
        ("class C { int a; class D { int b;", &["int a", "class D"]),
        (
            "class C { int a; void m() { int x; } int b",
            &["int a", "void m() {}", "int b"],
        ),
        (
            "interface I { void m(); void n()",
            &["public abstract void m()", "public abstract void n()"],
        ),
    ] {
        let tree = tree(text);
        let found = lines(&top_classes(&tree)[0].members);
        assert_eq!(found, expected, "{text}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn any_sequence_of_java_words_pairs_items_with_nodes(
        words in prop::collection::vec(prop::sample::select(&[
            "class", "interface", "enum", "record", "@", "sealed", "permits", "non", "-",
            "extends", "implements", "throws", "default", "static", "abstract", "import",
            "package", "module", "void", "int", "var", "this", "A", "b", "{", "}", "(", ")",
            "[", "]", "<", ">", ",", ";", ".", "...", "=", "?", "&", "1", "\"s\"",
        ][..]), 0..40)
    ) {
        check(&words.join(" "));
    }
}
