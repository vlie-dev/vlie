// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02001 — VarWithMultipleDeclarators
//! J02002 — VarWithoutInitializer
//! J02003 — VarWithArrayNotation
//! J01001 — ExpectedSemicolon, after a declaration one of the rules rejects
//!
//! Three rules of a local declared with `var` (JLS 14.4). They hold from the
//! release that restricts `var` as a type identifier (JLS 3.9); below it,
//! `var` is an ordinary type name, and the declaration is like any other.

use rowan::{TextRange, TextSize};
use vlie_common::{Diagnostic, DiagnosticKind, FileId, JavacStage, Language, SyntaxKind};

use crate::analysis::{
    ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct, token_after,
};
use crate::ast::java::{HasDeclarators, HasDimensions, LocalVarDecl};
use crate::parser::{AstNode, SyntaxNode, SyntaxToken};
use crate::positioning::significant_token_before;

pub(super) struct VarCheck;

impl SyntaxCheck for VarCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JExpectedSemicolon,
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

        if rejects_last_declarator(node)
            && let Some(at) = missing_semicolon(node)
        {
            out.push(
                Diagnostic::at_point(DiagnosticKind::JExpectedSemicolon, at)
                    .with_javac_stage(JavacStage::Syntax),
            );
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
                out.push(checked_after_construct(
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

/// Whether javac rejects the last declarator of `decl`, a `LOCAL_VAR_DECL`,
/// for its `var`: one after the first, or a first one that is an array.
fn rejects_last_declarator(decl: &SyntaxNode) -> bool {
    let Some(ty) = decl
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::VAR_TYPE | SyntaxKind::ARRAY_TYPE))
    else {
        return false;
    };
    let is_array = ty.kind() == SyntaxKind::ARRAY_TYPE;
    if is_array && !ty.children().any(|c| c.kind() == SyntaxKind::VAR_TYPE) {
        return false;
    }
    let Some(local) = LocalVarDecl::cast(decl.clone()) else {
        return false;
    };
    let mut declarators = local.declarators();
    let first_is_array = declarators
        .next()
        .and_then(|first| first.dimensions())
        .map_or(is_array && !reads_as_annotated_type(&ty), |dims| {
            !first_pair_annotated(dims.syntax())
        });
    first_is_array || declarators.next().is_some()
}

/// Where the `;` after `decl`, a `LOCAL_VAR_DECL`, is missing: at the end of
/// its last token. `None` when it stands there, when the file ends first, and
/// for a variable no `;` follows, of an enhanced `for` or a resource.
///
/// javac's parser drops a missing `;` that a syntax error in the declaration
/// already covers, as `1 + )` does. The error it makes for a rejected `var`
/// moves its mark back to `var`, reported or not, so it reports that `;`.
fn missing_semicolon(decl: &SyntaxNode) -> Option<TextSize> {
    if matches!(
        decl.parent()?.kind(),
        SyntaxKind::FOR_EACH_STMT | SyntaxKind::RESOURCE_LIST
    ) {
        return None;
    }
    let next = token_after(&decl.clone().into())?;
    let last = significant_token_before(decl, decl.text_range().end())?;
    let is_semicolon = |t: &SyntaxToken| t.kind() == SyntaxKind::SEMICOLON;
    (!is_semicolon(&last) && !is_semicolon(&next)).then(|| last.text_range().end())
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
