// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01066 — MixedLambdaParameterTypes

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

pub(super) struct MixedLambdaParameterTypes;

#[derive(PartialEq, Eq, Clone, Copy)]
enum ParamStyle {
    Var,
    Explicit,
    Inferred,
}

fn classify_param(param: &SyntaxNode) -> ParamStyle {
    for child in param.children() {
        match child.kind() {
            SyntaxKind::VAR_TYPE => return ParamStyle::Var,
            SyntaxKind::CLASS_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::WILDCARD_TYPE => return ParamStyle::Explicit,
            _ => {}
        }
    }
    ParamStyle::Inferred
}

impl SyntaxCheck for MixedLambdaParameterTypes {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JMixedLambdaParameterTypes]
    }

    fn name(&self) -> &'static str {
        "MixedLambdaParameterTypes"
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
        if node.kind() != SyntaxKind::LAMBDA_EXPR {
            return;
        }
        let Some(param_list) = node.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST) else {
            return;
        };
        let mut params = param_list
            .children()
            .filter(|c| c.kind() == SyntaxKind::PARAM);
        let Some(first_param) = params.next() else {
            return;
        };
        let first_style = classify_param(&first_param);
        for param in params {
            if classify_param(&param) != first_style {
                out.push(Diagnostic::new(
                    DiagnosticKind::JMixedLambdaParameterTypes,
                    param_list.text_range(),
                ));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn mixed_var_and_inferred_detected() {
        let diags = check_java(
            "class T { void f() { java.util.function.BiFunction<Integer,Integer,Integer> g = (var x, y) -> x + y; } }",
            MixedLambdaParameterTypes,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JMixedLambdaParameterTypes);
    }

    #[test]
    fn all_inferred_no_diagnostic() {
        let diags = check_java(
            "class T { void f() { java.util.function.BiFunction<Integer,Integer,Integer> g = (x, y) -> x + y; } }",
            MixedLambdaParameterTypes,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn single_param_no_diagnostic() {
        let diags = check_java(
            "class T { void f() { java.util.function.Function<Integer,Integer> g = x -> x; } }",
            MixedLambdaParameterTypes,
        );
        assert!(diags.is_empty());
    }
}
