// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02001 — VarWithMultipleDeclarators
//! J02002 — VarWithoutInitializer
//! J02003 — VarWithArrayNotation
//!
//! Three rules of a local declared with `var` (JLS 14.4). They hold from the
//! release that restricts `var` as a type identifier (JLS 3.9); below it,
//! `var` is an ordinary type name, and the declaration is like any other.

use rowan::TextRange;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{
    ParentMap, SyntaxCheck, SyntaxContext, reported_after_construct, token_after,
};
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
        // The first two rules are parser errors in javac, both at the type, so
        // brackets after the first name hide a second declarator. javac still
        // attributes the declaration then, each declarator on its own, and
        // `cant.infer.local.var.type` is an attribution error. The first name
        // with brackets keeps its array type, so nothing is inferred for it.
        let mut brackets = false;
        for (index, declarator) in local.declarators().enumerate() {
            if index == 0
                && declarator
                    .dimensions()
                    .is_some_and(|dims| !first_pair_annotated(dims.syntax()))
            {
                brackets = true;
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarWithArrayNotation,
                    node.text_range(),
                ));
                continue;
            }
            if index == 1 && !brackets {
                // javac makes the check once it has read the second declarator.
                out.push(reported_after_construct(
                    Diagnostic::new(
                        DiagnosticKind::JVarWithMultipleDeclarators,
                        var_type.text_range(),
                    ),
                    &declarator.syntax().clone().into(),
                ));
            }
            if !has_initializer(declarator.syntax()) {
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarWithoutInitializer,
                    name_range(declarator.syntax()),
                ));
            }
        }
    }
}

/// Whether `declarator` has an `=`, with or without a value after it.
fn has_initializer(declarator: &SyntaxNode) -> bool {
    declarator
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::EQ)
}

/// Where javac reports `declarator`: its name, or the token that stands where
/// recovery found none.
fn name_range(declarator: &SyntaxNode) -> TextRange {
    declarator
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map(|name| name.text_range())
        .or_else(|| token_after(&declarator.clone().into()).map(|t| t.text_range()))
        .unwrap_or_else(|| declarator.text_range())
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
