// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax and stack-safe traversal of the types in exported signatures.
//!
//! Names are collected with their source tokens; each type's arguments are
//! visited before the type name itself, and annotations are checked first.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};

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
    vlie_parser::ast::java::RecordDecl::cast(decl.clone())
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
    /// Each type node that is a direct child of `node`.
    pub(super) fn types_in(&mut self, node: &SyntaxNode, direct: bool) {
        let types: Vec<SyntaxNode> = node.children().filter(|c| is_type_node(c.kind())).collect();
        for ty in &types {
            self.ty(ty, direct);
        }
    }

    /// Walks nested type arguments, array and wildcard bounds using a
    /// worklist. A class name is checked after its annotations and arguments,
    /// preserving the lint's emission order.
    fn ty(&mut self, node: &SyntaxNode, direct: bool) {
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
                    self.annotations(&node);
                    let types: Vec<SyntaxNode> =
                        node.children().filter(|c| is_type_node(c.kind())).collect();
                    steps.extend(types.into_iter().rev().map(|ty| Step::Type(ty, false)));
                }
                _ => {}
            }
        }
    }
}

/// Whether `name` is a type parameter in scope at `node`.
pub(super) fn is_type_variable(node: &SyntaxNode, name: &str) -> bool {
    node.ancestors()
        .flat_map(|a| a.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|param| param.children().find(|c| c.kind() == SyntaxKind::NAME))
        .any(|n| {
            n.children_with_tokens()
                .filter_map(|t| t.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == name)
        })
}

/// One segment of a written name: its identifier and the dot before it.
pub(super) type Segment = (Option<SyntaxToken>, SyntaxToken);

/// The name segments, type-argument lists and type-use annotations of a
/// class type, its qualifier's included.
fn flatten_class_type(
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The qualified class-type walk preserves segments and their dots even
    /// on a tree deeper than the parser's nesting budget.
    #[test]
    fn deep_class_type_qualifiers_use_a_worklist() {
        const DEPTH: usize = 10_000;
        let green = std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(|| {
                let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
                let mut builder = rowan::GreenNodeBuilder::new();
                for _ in 0..DEPTH {
                    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
                }
                builder.token(raw(SyntaxKind::IDENT), "a");
                builder.finish_node();
                for _ in 1..DEPTH {
                    builder.token(raw(SyntaxKind::DOT), ".");
                    builder.token(raw(SyntaxKind::IDENT), "b");
                    builder.finish_node();
                }
                builder.finish()
            })
            .unwrap()
            .join()
            .unwrap();
        // Retain the tree outside the small-stack worker, including on unwind.
        let retained = green.clone();
        let observed = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let root = SyntaxNode::new_root(green);
                let mut segments = Vec::new();
                let mut args = Vec::new();
                let mut annotations = Vec::new();
                flatten_class_type(&root, &mut segments, &mut args, &mut annotations);
                assert_eq!(segments.len(), DEPTH);
                assert!(segments[0].0.is_none());
                assert_eq!(segments[0].1.text(), "a");
                assert!(segments[1..].iter().all(|(dot, ident)| {
                    dot.as_ref().is_some_and(|dot| dot.text() == ".") && ident.text() == "b"
                }));
                assert!(args.is_empty() && annotations.is_empty());
                drop(segments);
                drop(root);
            })
            .unwrap()
            .join();
        // Rowan's green-tree destruction still needs the analysis stack.
        std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || drop(retained))
            .unwrap()
            .join()
            .unwrap();
        observed.unwrap();
    }

    /// A recovered signature deeper than the parser's nesting budget
    /// keeps its actual names, including the innermost wildcard array
    /// element, and checks arguments before the enclosing name.
    #[test]
    fn deep_nested_type_arguments_preserve_emission_order() {
        use std::sync::Arc;

        use vlie_common::{DiagnosticKind, Language};
        use vlie_salsa::TestDb;

        use crate::module_graph::{ModulePath, module_graph};
        use crate::semantic::SemanticContext;

        const DEPTH: usize = 10_000;
        let green = std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(|| {
                let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
                let mut builder = rowan::GreenNodeBuilder::new();
                for level in 0..DEPTH {
                    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
                    // Intermediate nodes have missing identifiers, so
                    // resolving names cannot dominate the deep walk.
                    if level == 0 {
                        builder.token(raw(SyntaxKind::IDENT), "I");
                    }
                    builder.start_node(raw(SyntaxKind::TYPE_ARG_LIST));
                    builder.token(raw(SyntaxKind::LT), "<");
                    builder.start_node(raw(SyntaxKind::TYPE_ARG));
                }
                builder.start_node(raw(SyntaxKind::WILDCARD_TYPE));
                builder.start_node(raw(SyntaxKind::ARRAY_TYPE));
                builder.start_node(raw(SyntaxKind::CLASS_TYPE));
                builder.token(raw(SyntaxKind::IDENT), "J");
                builder.finish_node();
                builder.finish_node();
                builder.finish_node();
                for _ in 0..DEPTH {
                    builder.finish_node();
                    builder.token(raw(SyntaxKind::GT), ">");
                    builder.finish_node();
                    builder.finish_node();
                }
                builder.finish()
            })
            .unwrap()
            .join()
            .unwrap();

        // Keep a green-tree reference outside the small-stack worker
        // so its destruction is stack-safe even if the worker panics.
        let retained = green.clone();
        let observed = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let mut db = TestDb::new();
                db.add_file_at(
                    "m/module-info.java",
                    "module m { exports api; }",
                    Language::Java,
                );
                db.add_file_at(
                    "m/internal/I.java",
                    "package internal; public class I {}",
                    Language::Java,
                );
                db.add_file_at(
                    "m/internal/J.java",
                    "package internal; public class J {}",
                    Language::Java,
                );
                let (file, _) = db.add_file_at(
                    "m/api/A.java",
                    "package api; import internal.I; import internal.J; public class A {}",
                    Language::Java,
                );
                db.seal_workspace();
                let db = db.db();
                let graph = module_graph(db);
                let (module, descriptor) = graph.owner(db, file).unwrap();
                let descriptor = &graph.modules[module].descriptors[descriptor];
                let kind = DiagnosticKind::ExportedApiTypeNotExported;
                let mut out = Vec::new();
                let mut check = LeakCheck {
                    db,
                    semantic: SemanticContext::new(db, file),
                    graph: &graph,
                    module,
                    descriptor,
                    import_map: vlie_resolve::import_map::file_import_map(db, file),
                    path_modules: Arc::new(ModulePath::default()),
                    class_path_is_unnamed: false,
                    client_reads: None,
                    enabled: vec![kind],
                    out: &mut out,
                };

                let root = SyntaxNode::new_root(green);
                check.ty(&root, false);
                drop(root);
                out
            })
            .unwrap()
            .join();
        std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || drop(retained))
            .unwrap()
            .join()
            .unwrap();
        let out = observed.unwrap();
        let kind = DiagnosticKind::ExportedApiTypeNotExported;
        assert_eq!(
            out.iter()
                .map(|d| (d.kind, d.args[1].as_str()))
                .collect::<Vec<_>>(),
            vec![(kind, "internal.J"), (kind, "internal.I")],
        );
    }
}
