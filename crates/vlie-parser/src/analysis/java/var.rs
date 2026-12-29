// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02001 — VarWithMultipleDeclarators
//! J02002 — VarWithoutInitializer
//! J02003 — VarWithArrayNotation
//!
//! Three rules of a local declared with `var` (JLS 14.4). They hold from the
//! release that restricts `var` as a type identifier (JLS 3.9); below it,
//! `var` is an ordinary type name, and the declaration is like any other.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext, reported_after_construct};
use crate::ast::java::{HasDeclarators, HasDimensions, LocalVarDecl};
use crate::parser::{AstNode, SyntaxNode};

pub(super) struct VarCheck;

impl SyntaxCheck for VarCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JVarWithArrayNotation,
            DiagnosticKind::JVarWithMultipleDeclarators,
            DiagnosticKind::JVarWithoutInitializer,
        ]
    }

    fn name(&self) -> &'static str {
        "Var"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        if !context.java_version().restricts_type_name("var") {
            return;
        }
        if node.kind() == SyntaxKind::VAR_TYPE {
            if let Some(parent) = node
                .parent()
                .filter(|parent| parent.kind() == SyntaxKind::ARRAY_TYPE)
                .filter(|parent| !reads_as_annotated_type(parent))
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarWithArrayNotation,
                    parent.text_range(),
                ));
            } else if let Some(param) = node
                .parent()
                .filter(is_lambda_param_with_brackets_after_name)
            {
                // `(var s[]) -> …`: brackets after a lambda parameter's name
                // make its `var` an array type, which `var` can't be.
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarWithArrayNotation,
                    param.text_range(),
                ));
            }
            return;
        }

        if node.kind() != SyntaxKind::LOCAL_VAR_DECL {
            return;
        }

        // The VAR_TYPE is a direct child of LOCAL_VAR_DECL; the name/dims/initializer live
        // inside the first DECLARATOR.
        // javac reads `var` under annotated bracket pairs as `var` alone.
        let Some(var_type) = node.children().find_map(|c| match c.kind() {
            SyntaxKind::VAR_TYPE => Some(c),
            SyntaxKind::ARRAY_TYPE if reads_as_annotated_type(&c) => {
                c.children().find(|t| t.kind() == SyntaxKind::VAR_TYPE)
            }
            _ => None,
        }) else {
            return;
        };
        let Some(local) = LocalVarDecl::cast(node.clone()) else {
            return;
        };
        let mut declarators = local.declarators();
        let first = declarators.next();
        // One declaration gets one of the three, in javac's order: brackets
        // after the first name, then a second declarator, then a missing
        // initializer. The first two are parser errors in javac, which
        // attributes nothing after them, and `cant.infer.local.var.type` is
        // an attribution error.
        if first
            .as_ref()
            .and_then(|d| d.dimensions())
            .is_some_and(|dims| !first_pair_annotated(dims.syntax()))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::JVarWithArrayNotation,
                node.text_range(),
            ));
        } else if let Some(second) = declarators.next() {
            // javac makes the check once it has read the second declarator.
            out.push(reported_after_construct(
                Diagnostic::new(
                    DiagnosticKind::JVarWithMultipleDeclarators,
                    var_type.text_range(),
                ),
                &second.syntax().clone().into(),
            ));
        } else if !first.as_ref().is_some_and(|d| {
            d.syntax()
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::EQ)
        }) {
            out.push(Diagnostic::new(
                DiagnosticKind::JVarWithoutInitializer,
                node.text_range(),
            ));
        }
    }
}

/// Whether the bracket pairs of `dims`, a `DIMENSIONS` node, begin with a
/// type annotation, so that their first pair, the outermost array type
/// (JLS 10.2), is annotated.
fn first_pair_annotated(dims: &SyntaxNode) -> bool {
    dims.children_with_tokens()
        .find(|e| !e.kind().is_trivia())
        .is_some_and(|e| e.kind() != SyntaxKind::L_BRACKET)
}

/// Whether javac's parser reads the type of a `var` declaration whose
/// `array_type` holds `var`, with any bracket pairs after the declared name,
/// as an annotated type rather than an array type. Its outermost pair is the
/// first after the name, else the first after `var`, and javac makes its
/// `var` array check only on an unannotated one, inferring the variable's
/// type otherwise.
fn reads_as_annotated_type(array_type: &SyntaxNode) -> bool {
    let after_name = array_type.parent().and_then(|owner| {
        let declarator = owner
            .children()
            .find(|c| c.kind() == SyntaxKind::DECLARATOR);
        declarator
            .as_ref()
            .unwrap_or(&owner)
            .children()
            .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
    });
    after_name
        .or_else(|| {
            array_type
                .children()
                .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
        })
        .is_some_and(|dims| first_pair_annotated(&dims))
}

/// Whether `param` is a lambda's parameter with brackets after its name.
fn is_lambda_param_with_brackets_after_name(param: &SyntaxNode) -> bool {
    param.kind() == SyntaxKind::PARAM
        && param
            .parent()
            .and_then(|list| list.parent())
            .is_some_and(|lambda| lambda.kind() == SyntaxKind::LAMBDA_EXPR)
        && param
            .children()
            .skip_while(|c| c.kind() != SyntaxKind::NAME)
            .any(|c| c.kind() == SyntaxKind::DIMENSIONS)
}
