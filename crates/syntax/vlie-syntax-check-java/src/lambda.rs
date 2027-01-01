// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01066 — MixedLambdaParameterTypes

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

pub(super) struct MixedLambdaParameterTypes;

#[derive(PartialEq, Eq, Clone, Copy)]
enum ParamStyle {
    Var,
    Explicit,
    Inferred,
}

fn classify_param(param: &SyntaxNode, release: vlie_core::JavaVersion) -> ParamStyle {
    for child in param.children() {
        match child.kind() {
            SyntaxKind::VAR_TYPE if release.restricts_type_name("var") => return ParamStyle::Var,
            SyntaxKind::VAR_TYPE => return ParamStyle::Explicit,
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
        self.visit_with_context(
            node,
            _parent_map,
            &SyntaxContext::new(Default::default()),
            _file,
            _language,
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
        let first_style = classify_param(&first_param, context.java_version());
        for param in params {
            if classify_param(&param, context.java_version()) != first_style {
                out.push(Diagnostic::new(
                    DiagnosticKind::JMixedLambdaParameterTypes,
                    param_list.text_range(),
                ));
                return;
            }
        }
    }
}
