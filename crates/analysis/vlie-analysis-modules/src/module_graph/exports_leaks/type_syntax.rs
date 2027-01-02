// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax and stack-safe traversal of the types in exported signatures.
//!
//! Names are collected with their source tokens; each type's arguments are
//! visited before the type name itself, and annotations are checked first.

use rowan::NodeOrToken;
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use super::LeakCheck;

/// Whether a declaration introduces a type visible to the API lint.
pub(super) fn is_type_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}

/// The components a record declaration's header declares.
pub(super) fn record_components(decl: &SyntaxNode) -> Vec<SyntaxNode> {
    vlie_parse_queries::ast::java::RecordDecl::cast(decl.clone())
        .into_iter()
        .flat_map(|record| record.components())
        .collect()
}

/// Whether a member of a type is `public` or `protected`, or an interface
/// member that isn't `private`.
pub(super) fn exposed(member: &SyntaxNode, interface: bool) -> bool {
    let modifiers: Vec<SyntaxKind> = member
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children_with_tokens())
        .map(|t| t.kind())
        .collect();
    if modifiers
        .iter()
        .any(|k| matches!(k, SyntaxKind::PUBLIC_KW | SyntaxKind::PROTECTED_KW))
    {
        return true;
    }
    interface && !modifiers.contains(&SyntaxKind::PRIVATE_KW)
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::WILDCARD_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
    )
}

impl LeakCheck<'_, '_> {
    /// Each type node that is a direct child of `node`, with the annotations
    /// of the array dimensions written after a name `node` declares.
    pub(super) fn types_in(&mut self, node: &SyntaxNode, direct: bool) {
        let types: Vec<SyntaxNode> = node.children().filter(|c| is_type_node(c.kind())).collect();
        for ty in &types {
            self.ty(ty, direct);
        }
        self.dimensions(node);
        for declarator in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        {
            self.dimensions(&declarator);
        }
    }

    /// The annotations of the array dimensions `node` holds (JLS 9.7.4).
    fn dimensions(&mut self, node: &SyntaxNode) {
        for dimensions in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::DIMENSIONS)
        {
            self.annotations(&dimensions);
        }
    }

    /// Walks nested type arguments, array and wildcard bounds using a
    /// worklist. A class name is checked after its annotations and arguments,
    /// preserving the lint's emission order.
    pub fn ty(&mut self, node: &SyntaxNode, direct: bool) {
        enum Step {
            Type(SyntaxNode, bool),
            Name(SyntaxNode, Vec<Segment>, bool),
        }

        let mut steps = vec![Step::Type(node.clone(), direct)];
        while let Some(step) = steps.pop() {
            let (node, direct) = match step {
                Step::Type(node, direct) => (node, direct),
                Step::Name(node, segments, direct) => {
                    self.named(&segments, &node, direct);
                    continue;
                }
            };
            match node.kind() {
                SyntaxKind::CLASS_TYPE => {
                    let mut segments = Vec::new();
                    let mut args = Vec::new();
                    let mut annotations = Vec::new();
                    flatten_class_type(&node, &mut segments, &mut args, &mut annotations);
                    for annotation in &annotations {
                        self.annotation(annotation);
                    }
                    steps.push(Step::Name(node, segments, direct));
                    for list in args.into_iter().rev() {
                        let types: Vec<SyntaxNode> = list
                            .children()
                            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
                            .flat_map(|arg| arg.children())
                            .filter(|c| is_type_node(c.kind()))
                            .collect();
                        steps.extend(types.into_iter().rev().map(|ty| Step::Type(ty, false)));
                    }
                }
                SyntaxKind::ARRAY_TYPE | SyntaxKind::WILDCARD_TYPE => {
                    // A wildcard's annotations stand beside it in its argument.
                    if node.kind() == SyntaxKind::WILDCARD_TYPE
                        && let Some(argument) = node.parent()
                    {
                        self.annotations(&argument);
                    }
                    self.annotations(&node);
                    self.dimensions(&node);
                    let types: Vec<SyntaxNode> =
                        node.children().filter(|c| is_type_node(c.kind())).collect();
                    steps.extend(types.into_iter().rev().map(|ty| Step::Type(ty, false)));
                }
                _ => {}
            }
        }
    }
}

/// One segment of a written name: its identifier and the dot before it.
pub type Segment = (Option<SyntaxToken>, SyntaxToken);

/// The name segments, type-argument lists and type-use annotations of a
/// class type, its qualifier's included.
pub fn flatten_class_type(
    node: &SyntaxNode,
    segments: &mut Vec<Segment>,
    args: &mut Vec<SyntaxNode>,
    annotations: &mut Vec<SyntaxNode>,
) {
    // Each qualifier frame keeps its own pending dot; resuming its parent
    // must not carry a child's dot into the parent's following segment.
    let mut frames = vec![(node.children_with_tokens(), None::<SyntaxToken>)];
    while let Some((children, dot)) = frames.last_mut() {
        let Some(child) = children.next() else {
            frames.pop();
            continue;
        };
        match child {
            NodeOrToken::Node(n) => match n.kind() {
                SyntaxKind::NAME_REF => {
                    if let Some(ident) = ident_of(&n) {
                        segments.push((dot.take(), ident));
                    }
                }
                SyntaxKind::CLASS_TYPE => frames.push((n.children_with_tokens(), None)),
                SyntaxKind::TYPE_ARG_LIST => args.push(n),
                SyntaxKind::ANNOTATION => annotations.push(n),
                _ => {}
            },
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT => segments.push((dot.take(), t)),
                SyntaxKind::DOT => *dot = Some(t),
                _ => {}
            },
        }
    }
}

/// The name segments an annotation's type is written with.
pub(super) fn name_segments_of_annotation(node: &SyntaxNode) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut dot = None;
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = ident_of(&n) {
                    segments.push((dot.take(), ident));
                }
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                segments.push((dot.take(), t));
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT => dot = Some(t),
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::ARG_LIST => break,
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            _ => {}
        }
    }
    segments
}

/// The name segments of an expression naming a type, such as a class
/// literal's operand, in source order.
pub(super) fn name_segments(node: &SyntaxNode) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut dot = None;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        match token.kind() {
            SyntaxKind::IDENT => segments.push((dot.take(), token)),
            SyntaxKind::DOT => dot = Some(token),
            _ => {}
        }
    }
    segments
}

fn ident_of(name_ref: &SyntaxNode) -> Option<SyntaxToken> {
    name_ref
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}
