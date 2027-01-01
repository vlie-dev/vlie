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
    fn java_type_annotations_belong_to_the_nested_type() {
        let source = "class C { List<@NonNull String> items; }";
        let annotations = crate::collector::type_annotations(&root(source, Language::Java));
        let [(range, annotation)] = annotations.as_ref() else {
            panic!("one type annotation: {annotations:?}");
        };
        assert_eq!(annotation.name.as_str(), "NonNull");
        assert!(source[*range].ends_with("String"));
    }


}
