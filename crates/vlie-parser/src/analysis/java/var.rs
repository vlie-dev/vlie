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

#[cfg(test)]
mod tests {
    use vlie_common::{DiagnosticKind, JavaVersion, TargetVersions};

    use super::*;
    use crate::analysis::test_support::{check_java, check_java_with_version};

    fn kinds(source: &str) -> Vec<DiagnosticKind> {
        check_java(source, VarCheck)
            .into_iter()
            .map(|d| d.kind)
            .collect()
    }

    #[test]
    fn var_without_init_detected() {
        assert_eq!(
            kinds("class T { void f() { var x; } }"),
            [DiagnosticKind::JVarWithoutInitializer]
        );
    }

    #[test]
    fn var_with_init_no_diagnostic() {
        assert!(kinds("class T { void f() { var x = 5; } }").is_empty());
    }

    #[test]
    fn explicit_type_without_init_no_diagnostic() {
        assert!(kinds("class T { void f() { int x; } }").is_empty());
    }

    #[test]
    fn var_array_notation_declarator_detected() {
        assert_eq!(
            kinds("class T { void f() { var x[] = new int[5]; } }"),
            [DiagnosticKind::JVarWithArrayNotation]
        );
    }

    #[test]
    fn var_normal_no_diagnostic() {
        assert!(kinds("class T { void f() { var x = new int[5]; } }").is_empty());
    }

    #[test]
    fn var_with_several_declarators_reported_once_at_var() {
        let source = "class T { void f() { var a = 1, b = 2, c = 3; } }";
        let found = check_java(source, VarCheck);
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            [DiagnosticKind::JVarWithMultipleDeclarators]
        );
        // The range carries the leading trivia, which the analysis trims.
        assert_eq!(source[found[0].range].trim(), "var");
    }

    #[test]
    fn several_declarators_hide_a_missing_initializer() {
        assert_eq!(
            kinds("class T { void f() { var j, k; } }"),
            [DiagnosticKind::JVarWithMultipleDeclarators]
        );
    }

    #[test]
    fn brackets_after_the_first_name_hide_several_declarators() {
        assert_eq!(
            kinds("class T { void f() { var h[] = {1}, i = 2; var a[]; } }"),
            [
                DiagnosticKind::JVarWithArrayNotation,
                DiagnosticKind::JVarWithArrayNotation
            ]
        );
    }

    #[test]
    fn brackets_after_a_later_name_leave_several_declarators() {
        assert_eq!(
            kinds("class T { void f() { var h = 1, i[] = {2}; } }"),
            [DiagnosticKind::JVarWithMultipleDeclarators]
        );
    }

    #[test]
    fn an_annotated_outermost_pair_is_no_array_notation() {
        let source = "class T { void f() { var@TA[] a = null; var b@TA[] = null; \
                      var c @TA [] [] = null; var [] d @TA [] = null; } }";
        assert!(kinds(source).is_empty());
    }

    #[test]
    fn an_unannotated_outermost_pair_is_array_notation() {
        assert_eq!(
            kinds("class T { void f() { var @TA [] a [] = null; var b [] @TA [] = null; } }"),
            [
                DiagnosticKind::JVarWithArrayNotation,
                DiagnosticKind::JVarWithArrayNotation
            ]
        );
    }

    #[test]
    fn annotated_brackets_leave_several_declarators() {
        assert_eq!(
            kinds("class T { void f() { var @TA [] a = null, b = null; } }"),
            [DiagnosticKind::JVarWithMultipleDeclarators]
        );
    }

    #[test]
    fn several_declarators_are_reported_at_the_token_after_the_second() {
        let source = "class T { void f() { var a = 1, b = 1 + ) x; } }";
        let found = check_java(source, VarCheck);
        assert_eq!(found.len(), 1);
        assert_eq!(&source[usize::from(found[0].reported_at())..][..1], ")");
    }

    #[test]
    fn explicit_type_with_several_declarators_no_diagnostic() {
        assert!(kinds("class T { void f() { int a = 1, b = 2; } }").is_empty());
    }

    #[test]
    fn var_names_a_type_below_release_10() {
        let source =
            "class T { void f() { var a; var[] b = null; var c[] = b; var d = a, e = d; } }";
        let versions = TargetVersions {
            java: JavaVersion(9),
            ..TargetVersions::default()
        };
        assert!(check_java_with_version(source, VarCheck, versions).is_empty());
    }
}
