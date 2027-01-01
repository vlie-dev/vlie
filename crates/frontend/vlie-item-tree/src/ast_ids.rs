// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration node each [`FileAstId`] names.
//!
//! The item tree collector numbers declaration nodes in pre-order, skipping
//! bodies, and an id is the position in that order. This walk replays the
//! same order over a syntax tree, so it lives beside the collector: a second
//! walk elsewhere could drift from the numbering and map ids to the wrong
//! nodes without anything failing.

use std::ops::ControlFlow;

use vlie_core::Language;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::FileAstId;

/// Resolves declaration IDs in one CST after a single walk in collector order.
///
/// Build this in the consumer of the CST and keep its syntax handles local to
/// that consumer.
pub struct DeclarationNodeTable {
    nodes: Vec<SyntaxNode>,
}

impl DeclarationNodeTable {
    /// Indexes the declarations of `root` for `language`, skipping bodies.
    pub fn new(root: &SyntaxNode, language: Language) -> Self {
        Self {
            nodes: declaration_nodes(root, language),
        }
    }

    /// Borrows the node named by `id`, if it exists in this table.
    pub fn get(&self, id: FileAstId) -> Option<&SyntaxNode> {
        self.nodes.get(id.0 as usize)
    }
}

/// Every declaration node of `root` in collector order, so the node of id
/// `n` is at index `n`. A Java field declaration with several names, such as
/// `int a, b;`, takes one index per name, as the collector does.
pub fn declaration_nodes(root: &SyntaxNode, language: Language) -> Vec<SyntaxNode> {
    let mut nodes = Vec::new();
    let _ = visit_declarations(root, language, |node| {
        nodes.push(node);
        ControlFlow::Continue::<()>(())
    });
    nodes
}

/// The declaration node id `id` names in `root`.
///
/// Walks the CST in collector order without allocating a table and stops as
/// soon as declaration `id` is reached.
pub fn declaration_node(
    root: &SyntaxNode,
    id: FileAstId,
    language: Language,
) -> Option<SyntaxNode> {
    let target = id.0 as usize;
    let mut count = 0usize;
    match visit_declarations(root, language, |node| {
        if count == target {
            ControlFlow::Break(node)
        } else {
            count += 1;
            ControlFlow::Continue(())
        }
    }) {
        ControlFlow::Break(node) => Some(node),
        ControlFlow::Continue(()) => None,
    }
}

fn visit_declarations<B, F>(root: &SyntaxNode, language: Language, visit: F) -> ControlFlow<B>
where
    F: FnMut(SyntaxNode) -> ControlFlow<B>,
{
    let mut walk = Walk { visit };
    match language {
        Language::Java => walk.java_root(root),
        Language::Kotlin | Language::KotlinScript => walk.kotlin_root(root),
        _ => ControlFlow::Continue(()),
    }
}

struct Walk<F> {
    visit: F,
}

impl<B, F: FnMut(SyntaxNode) -> ControlFlow<B>> Walk<F> {
    fn emit(&mut self, node: SyntaxNode) -> ControlFlow<B> {
        (self.visit)(node)
    }

    fn java_root(&mut self, root: &SyntaxNode) -> ControlFlow<B> {
        for child in root.children() {
            match child.kind() {
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL => self.java_class(&child)?,
                SyntaxKind::MODULE_DECL => self.emit(child)?,
                _ => {}
            }
        }
        ControlFlow::Continue(())
    }

    fn java_class(&mut self, node: &SyntaxNode) -> ControlFlow<B> {
        self.emit(node.clone())?;
        // ENUM_BODY for enums, CLASS_BODY for everything else.
        let body_kind = if node.kind() == SyntaxKind::ENUM_DECL {
            SyntaxKind::ENUM_BODY
        } else {
            SyntaxKind::CLASS_BODY
        };
        if let Some(body) = node.children().find(|c| c.kind() == body_kind) {
            self.java_class_body(&body)?;
        }
        ControlFlow::Continue(())
    }

    fn java_class_body(&mut self, body: &SyntaxNode) -> ControlFlow<B> {
        for child in body.children() {
            match child.kind() {
                SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::INITIALIZER_BLOCK
                | SyntaxKind::ANNOTATION_ELEM => self.emit(child)?,
                SyntaxKind::FIELD_DECL => {
                    for _ in crate::collector::java::class::field_declarators(&child) {
                        self.emit(child.clone())?;
                    }
                }
                SyntaxKind::ENUM_CONSTANT => {
                    self.emit(child.clone())?;
                    // Enum constants can have an anonymous class body.
                    if let Some(body) = child
                        .children()
                        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                    {
                        self.java_class_body(&body)?;
                    }
                }
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL => self.java_class(&child)?,
                _ => {}
            }
        }
        ControlFlow::Continue(())
    }

    fn kotlin_root(&mut self, root: &SyntaxNode) -> ControlFlow<B> {
        for child in root.children() {
            match child.kind() {
                SyntaxKind::KT_CLASS_DECL => self.kotlin_class(&child)?,
                SyntaxKind::KT_OBJECT_DECL => self.kotlin_object(&child)?,
                SyntaxKind::KT_PROPERTY_DECL => {
                    self.emit(child.clone())?;
                    for accessor in child.children().filter(|n| {
                        matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER)
                    }) {
                        self.emit(accessor)?;
                    }
                }
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_TYPEALIAS_DECL => self.emit(child)?,
                _ => {}
            }
        }
        ControlFlow::Continue(())
    }

    fn kotlin_class(&mut self, node: &SyntaxNode) -> ControlFlow<B> {
        self.emit(node.clone())?;
        // The primary constructor takes the next id, when there is one.
        if let Some(primary) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            self.emit(primary.clone())?;
            for param in primary
                .children()
                .filter(|n| n.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                .flat_map(|list| list.children())
                .filter(|p| {
                    p.kind() == SyntaxKind::KT_CLASS_PARAM
                        && p.children_with_tokens().any(|t| {
                            matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW)
                        })
                })
            {
                self.emit(param)?;
            }
        }
        if let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        {
            self.kotlin_class_body(&body)?;
        }
        ControlFlow::Continue(())
    }

    fn kotlin_object(&mut self, node: &SyntaxNode) -> ControlFlow<B> {
        self.emit(node.clone())?;
        if let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        {
            self.kotlin_class_body(&body)?;
        }
        ControlFlow::Continue(())
    }

    fn kotlin_class_body(&mut self, body: &SyntaxNode) -> ControlFlow<B> {
        for child in body.children() {
            match child.kind() {
                SyntaxKind::KT_PROPERTY_DECL => {
                    self.emit(child.clone())?;
                    for accessor in child.children().filter(|n| {
                        matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER)
                    }) {
                        self.emit(accessor)?;
                    }
                }
                SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_TYPEALIAS_DECL
                | SyntaxKind::KT_INIT_BLOCK
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR => self.emit(child)?,
                SyntaxKind::KT_CLASS_DECL => self.kotlin_class(&child)?,
                SyntaxKind::KT_OBJECT_DECL => self.kotlin_object(&child)?,
                SyntaxKind::KT_ENUM_ENTRY => {
                    self.emit(child.clone())?;
                    // Enum entries can have an anonymous class body.
                    if let Some(body) = child
                        .children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
                    {
                        self.kotlin_class_body(&body)?;
                    }
                }
                _ => {}
            }
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, MemberItem, extract_item_tree};
    use vlie_core::FileId;
    use vlie_parse_queries::{AstNode, ParseMode};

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

    #[test]
    fn java_type_annotations_belong_to_the_nested_type() {
        let source = "class C { List<@NonNull String> items; }";
        let annotations = crate::collector::type_annotations(&root(source, Language::Java));
        let [(range, annotation)] = annotations.as_ref() else {
            panic!("one type annotation: {annotations:?}");
        };
        assert_eq!(annotation.name.as_str(), "NonNull");
        assert!(source[*range].ends_with("String"));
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
}
