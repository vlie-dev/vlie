// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01072 — VoidNotAllowedHere
//! J01075 — StatementNotExpected

use rowan::{TextRange, TextSize};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax::positioning::{declaration_keyword, first_significant};

/// J01075 — a local type declaration used as the unbraced body of a
/// control-flow statement (`if (c) class X {}`, `while (c) interface I {}`).
///
/// The body of an `if`/`while`/`for`/`do`/labeled statement must be a
/// *Statement* (JLS §14.5); a local class/interface/enum/record declaration is a
/// *BlockStatement*, legal only inside a block. The parser attaches the stray
/// declaration directly under the control-flow node, so a type declaration whose
/// parent is such a node is a syntax error.
pub(super) struct TypeDeclInStatementPosition;

impl SyntaxCheck for TypeDeclInStatementPosition {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JStatementNotExpected,
            DiagnosticKind::JVariableNotAllowed,
        ]
    }

    fn name(&self) -> &'static str {
        "TypeDeclInStatementPosition"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // J01077: a local variable declaration is a BlockStatement too, so
        // `if (c) int x = 1;` is no statement (JLS 14.4). A `for` holds one
        // in its header, so there only the body, its last child, counts.
        if node.kind() == SyntaxKind::LOCAL_VAR_DECL
            && let Some(parent) = node.parent()
        {
            let is_body = match parent.kind() {
                SyntaxKind::IF_STMT
                | SyntaxKind::WHILE_STMT
                | SyntaxKind::DO_WHILE_STMT
                | SyntaxKind::LABELED_STMT => true,
                SyntaxKind::FOR_STMT | SyntaxKind::FOR_EACH_STMT => parent
                    .children_with_tokens()
                    .skip_while(|e| e.kind() != SyntaxKind::R_PAREN)
                    .any(|e| e.as_node() == Some(node)),
                _ => false,
            };
            // Annotations alone parse as a declaration with its type missing,
            // which javac reports there instead.
            let without_type = node.children().any(|c| c.kind() == SyntaxKind::ERROR);
            if is_body && !without_type {
                out.push(
                    Diagnostic::new(DiagnosticKind::JVariableNotAllowed, node.text_range())
                        .with_reported_at(first_variable_position(node)),
                );
            }
            return;
        }
        if !matches!(
            node.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
        ) {
            return;
        }
        let feature = match node.kind() {
            SyntaxKind::ENUM_DECL => Some(vlie_core::JavaFeature::LocalTypeDeclarations),
            SyntaxKind::RECORD_DECL => Some(vlie_core::JavaFeature::Records),
            _ => None,
        };
        if feature.is_some_and(|feature| !super::version_gates::feature_available(feature, context))
        {
            return;
        }
        let parent_kind = node.parent().map(|p| p.kind());
        if matches!(
            parent_kind,
            Some(SyntaxKind::IF_STMT)
                | Some(SyntaxKind::WHILE_STMT)
                | Some(SyntaxKind::DO_WHILE_STMT)
                | Some(SyntaxKind::FOR_STMT)
                | Some(SyntaxKind::FOR_EACH_STMT)
                | Some(SyntaxKind::LABELED_STMT)
        ) {
            let keyword = declaration_keyword(node)
                .map_or(node.text_range().start(), |t| t.text_range().start());
            out.push(
                Diagnostic::new(DiagnosticKind::JStatementNotExpected, node.text_range())
                    .with_reported_at(keyword),
            );
        }
    }
}

/// The offset of javac's tree for the first variable `decl` declares: its
/// name, or the token found where the name is missing, at which an error
/// about the missing name leaves this one out.
fn first_variable_position(decl: &SyntaxNode) -> TextSize {
    let declarator = decl.children().find(|c| c.kind() == SyntaxKind::DECLARATOR);
    let start = declarator.as_ref().map_or_else(
        || decl.text_range().end(),
        |d| {
            d.children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .map_or(d.text_range().start(), |name| name.text_range().start())
        },
    );
    let mut root = decl.clone();
    while let Some(parent) = root.parent() {
        root = parent;
    }
    let end = root.text_range().end();
    first_significant(&root, TextRange::new(start, end)).map_or(end, |t| t.text_range().start())
}

pub(super) struct VoidNotAllowedHere;

impl SyntaxCheck for VoidNotAllowedHere {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JVoidNotAllowedHere]
    }

    fn name(&self) -> &'static str {
        "VoidNotAllowedHere"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::PRIMITIVE_TYPE {
            return;
        }
        let has_void = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::VOID_KW);
        if !has_void {
            return;
        }
        let parent_kind = node.parent().map(|p| p.kind());
        if matches!(
            parent_kind,
            Some(SyntaxKind::LOCAL_VAR_DECL)
                | Some(SyntaxKind::FIELD_DECL)
                | Some(SyntaxKind::CAST_EXPR)
                | Some(SyntaxKind::PARAM)
                | Some(SyntaxKind::RECORD_COMPONENT)
                | Some(SyntaxKind::TYPE_PATTERN)
                | Some(SyntaxKind::ARRAY_TYPE)
        ) {
            // javac's parser rejects `void[]` as a syntax error at its `[`,
            // and javac reports `void` in the other positions while it
            // attributes.
            let bracket = node
                .parent()
                .filter(|p| p.kind() == SyntaxKind::ARRAY_TYPE)
                .and_then(|p| {
                    p.children_with_tokens()
                        .find(|e| e.kind() == SyntaxKind::L_BRACKET)
                        .or_else(|| {
                            p.children()
                                .filter(|c| c.kind() == SyntaxKind::DIMENSIONS)
                                .flat_map(|d| d.children_with_tokens())
                                .find(|e| e.kind() == SyntaxKind::L_BRACKET)
                        })
                });
            let (range, stage) = match bracket {
                Some(bracket) => (bracket.text_range(), JavacStage::Syntax),
                None => (node.text_range(), JavacStage::Attribution),
            };
            out.push(
                Diagnostic::new(DiagnosticKind::JVoidNotAllowedHere, range).with_javac_stage(stage),
            );
        }
    }
}
