// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{FileId, Language};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_item_tree::{DeclarationNodeTable, FileAstId, Item, MemberItem, declaration_node, declaration_nodes, extract_item_tree};

fn root(text: &str, language: Language) -> SyntaxNode {
    match language {
        Language::Java => vlie_parse_queries::parse_java(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
        _ => vlie_parse_queries::parse_kotlin(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
    }
}

#[test]
fn declaration_table_resolves_each_id_to_its_walk_node() {
    for (language, source) in [
        (
            Language::Java,
            "class C { int first = 1, second = 2; enum E { A { void f() {} } } }",
        ),
        (
            Language::Kotlin,
            "class C(val x: Int) { val y = x; fun f() = y }\nfun top() = C(1)",
        ),
    ] {
        let root =
            vlie_parse_queries::queries::parse_text("fixture", source, language, ParseMode::Full)
                .cst();
        let nodes = declaration_nodes(&root, language);
        let table = DeclarationNodeTable::new(&root, language);
        assert!(!nodes.is_empty());
        for (index, node) in nodes.iter().enumerate() {
            assert_eq!(
                table.get(FileAstId(index as u32)),
                Some(node),
                "{language:?} declaration {index}"
            );
            assert_eq!(
                declaration_node(&root, FileAstId(index as u32), language).as_ref(),
                Some(node),
                "{language:?} short-circuit declaration_node {index}"
            );
        }
        assert_eq!(table.get(FileAstId(nodes.len() as u32)), None);
        assert_eq!(
            declaration_node(&root, FileAstId(nodes.len() as u32), language),
            None
        );
        if language == Language::Java {
            let first = table.get(FileAstId(1)).expect("first field");
            assert_eq!(first.kind(), SyntaxKind::FIELD_DECL);
            assert_eq!(table.get(FileAstId(2)), Some(first));
        }
    }
}

#[test]
fn constructor_property_id_resolves_to_class_parameter() {
    let root = root(
        "class C(val a: Int, var b: String) { var x = 1 }",
        Language::Kotlin,
    );
    let tree = extract_item_tree(FileId::new(0), &root, Language::Kotlin);
    let Item::Class(c) = &tree.items[0] else {
        panic!("missing C")
    };
    let props: Vec<_> = c
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Property(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(
        declaration_nodes(&root, Language::Kotlin)[props[1].ast_id.0 as usize].kind(),
        SyntaxKind::KT_CLASS_PARAM
    );
}

/// Every id the collector assigns names the node of the declaration it
/// was assigned to, so the two walks can't drift.
#[test]
fn every_collected_id_names_its_own_node() {
    let java = "class A { int a, b; void f() {} enum E { X { void g() {} } } }";
    let tree = extract_item_tree(FileId::new(0), &root(java, Language::Java), Language::Java);
    let nodes = declaration_nodes(&root(java, Language::Java), Language::Java);
    let Item::Class(class) = &tree.items[0] else {
        panic!("expected a class");
    };
    assert_eq!(
        nodes[class.ast_id.0 as usize].kind(),
        SyntaxKind::CLASS_DECL
    );
    for member in class.members.iter() {
        let (id, kind) = match member {
            MemberItem::Field(f) => (f.ast_id, SyntaxKind::FIELD_DECL),
            MemberItem::Method(m) => (m.ast_id, SyntaxKind::METHOD_DECL),
            MemberItem::Nested(n) => (n.ast_id, SyntaxKind::ENUM_DECL),
            _ => continue,
        };
        assert_eq!(nodes[id.0 as usize].kind(), kind, "{member:?}");
    }

    let kotlin = "class K(val x: Int) { fun f() {} object O { val y = 1 } }\nfun top() {}";
    let tree = extract_item_tree(
        FileId::new(0),
        &root(kotlin, Language::Kotlin),
        Language::Kotlin,
    );
    let nodes = declaration_nodes(&root(kotlin, Language::Kotlin), Language::Kotlin);
    let Item::Function(top) = &tree.items[1] else {
        panic!("expected a function");
    };
    assert_eq!(nodes[top.ast_id.0 as usize].kind(), SyntaxKind::KT_FUN_DECL);
}

#[test]
fn malformed_fields_keep_following_declaration_ids_aligned() {
    for field in ["int;", "final value = 10;", "int value, = 10;"] {
        let source = format!("class C {{ {field} void after() {{}} }}");
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let root = vlie_parse_queries::parse_java(&source, mode)
                .tree()
                .syntax()
                .clone();
            let tree = extract_item_tree(FileId::new(0), &root, Language::Java);
            let Item::Class(class) = &tree.items[0] else {
                panic!("expected a class: {source}");
            };
            let method = class
                .members
                .iter()
                .find_map(|member| match member {
                    MemberItem::Method(method) if method.name.as_str() == "after" => {
                        Some(method)
                    }
                    _ => None,
                })
                .expect("recovery should preserve the following method");
            let nodes = DeclarationNodeTable::new(&root, Language::Java);
            assert_eq!(
                nodes.get(method.ast_id).map(SyntaxNode::kind),
                Some(SyntaxKind::METHOD_DECL),
                "field: {field}, mode: {mode:?}"
            );
        }
    }
}
