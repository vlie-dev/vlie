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
    let java = match language {
        Language::Java => true,
        Language::Kotlin | Language::KotlinScript => false,
        _ => return ControlFlow::Continue(()),
    };
    let mut walk = Walk { visit };
    // Keep an iterator over the remaining siblings for each active body.
    // Enter a class body only after its declaration and its header's IDs.
    // The visitor can break without reading any of the remaining siblings.
    let mut pending = vec![root.children()];
    while let Some(children) = pending.last_mut() {
        let Some(node) = children.next() else {
            pending.pop();
            continue;
        };
        let top_level = pending.len() == 1;
        let body = if java {
            walk.java_declaration(node, top_level)?
        } else {
            walk.kotlin_declaration(node, top_level)?
        };
        if let Some(body) = body {
            pending.push(body.children());
        }
    }
    ControlFlow::Continue(())
}

struct Walk<F> {
    visit: F,
}

impl<B, F: FnMut(SyntaxNode) -> ControlFlow<B>> Walk<F> {
    fn emit(&mut self, node: SyntaxNode) -> ControlFlow<B> {
        (self.visit)(node)
    }

    fn java_declaration(
        &mut self,
        node: SyntaxNode,
        top_level: bool,
    ) -> ControlFlow<B, Option<SyntaxNode>> {
        match node.kind() {
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => {
                self.emit(node.clone())?;
                let body_kind = if node.kind() == SyntaxKind::ENUM_DECL {
                    SyntaxKind::ENUM_BODY
                } else {
                    SyntaxKind::CLASS_BODY
                };
                return ControlFlow::Continue(node.children().find(|c| c.kind() == body_kind));
            }
            SyntaxKind::MODULE_DECL if top_level => self.emit(node)?,
            SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::INITIALIZER_BLOCK
            | SyntaxKind::ANNOTATION_ELEM
                if !top_level =>
            {
                self.emit(node)?;
            }
            SyntaxKind::FIELD_DECL if !top_level => {
                for _ in crate::collector::java::class::field_declarators(&node) {
                    self.emit(node.clone())?;
                }
            }
            SyntaxKind::ENUM_CONSTANT if !top_level => {
                self.emit(node.clone())?;
                // Enum constants can declare their own anonymous class body.
                return ControlFlow::Continue(
                    node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY),
                );
            }
            _ => {}
        }
        ControlFlow::Continue(None)
    }

    fn kotlin_declaration(
        &mut self,
        node: SyntaxNode,
        top_level: bool,
    ) -> ControlFlow<B, Option<SyntaxNode>> {
        match node.kind() {
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL => {
                self.emit(node.clone())?;
                // The primary constructor and its properties have IDs
                // before the declarations of the class body.
                if node.kind() == SyntaxKind::KT_CLASS_DECL
                    && let Some(primary) = node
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
                                    matches!(
                                        t.kind(),
                                        SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW
                                    )
                                })
                        })
                    {
                        self.emit(param)?;
                    }
                }
                return ControlFlow::Continue(
                    node.children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY),
                );
            }
            SyntaxKind::KT_PROPERTY_DECL => {
                self.emit(node.clone())?;
                for accessor in node
                    .children()
                    .filter(|n| matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
                {
                    self.emit(accessor)?;
                }
            }
            SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_TYPEALIAS_DECL => self.emit(node)?,
            SyntaxKind::KT_INIT_BLOCK | SyntaxKind::KT_SECONDARY_CONSTRUCTOR if !top_level => {
                self.emit(node)?;
            }
            SyntaxKind::KT_ENUM_ENTRY if !top_level => {
                self.emit(node.clone())?;
                return ControlFlow::Continue(
                    node.children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY),
                );
            }
            _ => {}
        }
        ControlFlow::Continue(None)
    }
}
