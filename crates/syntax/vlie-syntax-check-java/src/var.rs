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
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::{Declarator, Dimensions, HasDimensions};
use vlie_syntax::analysis::{
    ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct, token_after,
};
use vlie_syntax::parser::{AstNode, SyntaxElement, SyntaxNode, SyntaxToken};
use vlie_syntax::positioning::significant_token_before;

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
            } else if let Some(for_each) = node.parent().filter(is_foreach_with_brackets_after_name)
            {
                // `for (var x[] : xs)`: brackets after an enhanced-for variable's
                // name make its `var` an array type, which `var` can't be.
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarWithArrayNotation,
                    for_each.text_range(),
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
        // The first two rules are parser errors in javac, both at the type, so
        // brackets after the first name hide a second declarator. javac still
        // attributes the declaration then, each declarator on its own, and
        // `cant.infer.local.var.type` is an attribution error. The first name
        // with brackets keeps its array type, so nothing is inferred for it.
        let mut brackets = false;
        for (index, variable) in variables(node).iter().enumerate() {
            if index == 0
                && dimensions(variable).is_some_and(|dims| !first_pair_annotated(dims.syntax()))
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
                    variable,
                ));
            }
            if !has_initializer(variable) {
                let range = name_range(variable);
                out.push(if range.is_empty() {
                    Diagnostic::at_point(DiagnosticKind::JVarWithoutInitializer, range.start())
                } else {
                    Diagnostic::new(DiagnosticKind::JVarWithoutInitializer, range)
                });
            }
        }
    }
}

/// The variables javac declares for `decl`, a `LOCAL_VAR_DECL` of a `var`:
/// one before and one after each comma, named or not. Each is its
/// `DECLARATOR`, or where recovery found no token of one, what stands before
/// it: the comma, or the type for the first.
fn variables(decl: &SyntaxNode) -> Vec<SyntaxElement> {
    let mut variables = Vec::new();
    let mut expected = None;
    for element in decl.children_with_tokens() {
        match element.kind() {
            SyntaxKind::VAR_TYPE | SyntaxKind::ARRAY_TYPE => expected = Some(element),
            SyntaxKind::DECLARATOR => {
                expected = None;
                variables.push(element);
            }
            SyntaxKind::COMMA => variables.extend(expected.replace(element)),
            _ => {}
        }
    }
    variables.extend(expected.filter(|after| after.kind() == SyntaxKind::COMMA));
    variables
}

/// The brackets after the name of `variable`, one of [`variables`].
fn dimensions(variable: &SyntaxElement) -> Option<Dimensions> {
    Declarator::cast(declarator(variable)?.clone())?.dimensions()
}

/// The `DECLARATOR` of `variable`, one of [`variables`], when it has one.
fn declarator(variable: &SyntaxElement) -> Option<&SyntaxNode> {
    variable
        .as_node()
        .filter(|node| node.kind() == SyntaxKind::DECLARATOR)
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
    let variables = variables(decl);
    let first_is_array = variables
        .first()
        .and_then(dimensions)
        .map_or(is_array && !reads_as_annotated_type(&ty), |dims| {
            !first_pair_annotated(dims.syntax())
        });
    first_is_array || variables.len() > 1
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

/// Whether `variable`, one of [`variables`], has an `=`, with or without a
/// value after it.
fn has_initializer(variable: &SyntaxElement) -> bool {
    declarator(variable).is_some_and(|declarator| {
        declarator
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::EQ)
    })
}

/// Where javac reports `variable`, one of [`variables`]: its name, or the
/// token that stands where recovery found none.
fn name_range(variable: &SyntaxElement) -> TextRange {
    declarator(variable)
        .and_then(|declarator| declarator.children().find(|c| c.kind() == SyntaxKind::NAME))
        .map(|name| name.text_range())
        .or_else(|| token_after(variable).map(|t| t.text_range()))
        .unwrap_or_else(|| variable.text_range())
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

/// Whether `node` is an enhanced `for` header with brackets after its
/// variable's name (`for (var x[] : xs)`).
fn is_foreach_with_brackets_after_name(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::FOR_EACH_STMT
        && node
            .children_with_tokens()
            .take_while(|e| e.kind() != SyntaxKind::COLON)
            .skip_while(|e| e.kind() != SyntaxKind::NAME)
            .any(|e| matches!(e.kind(), SyntaxKind::L_BRACKET | SyntaxKind::DIMENSIONS))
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
