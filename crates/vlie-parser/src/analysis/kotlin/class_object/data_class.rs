// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parameters a `data class` primary constructor may declare.

use rowan::NodeOrToken;

use super::*;

/// K14006 — a `data class` primary-constructor parameter that cannot back a
/// generated member: a `vararg` parameter, or one that is not a `val`/`var`
/// property. Dispatched on `KT_CLASS_DECL`; one diagnostic per offending parameter.
pub(in super::super) struct DataClassInvalidParameter;

impl SyntaxCheck for DataClassInvalidParameter {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDataClassInvalidParameter]
    }

    fn name(&self) -> &'static str {
        "KDataClassInvalidParameter"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_data_class(node) {
            return;
        }
        let Some(primary) =
            KtClassDecl::cast(node.clone()).and_then(|class_decl| class_decl.primary_constructor())
        else {
            return;
        };
        let lists = primary
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST);
        for list in lists {
            report_stray_commas(&list, out);
            for param in list
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
            {
                // A `vararg` parameter (even a property) and a non-property parameter
                // are both invalid; report each offending parameter once.
                if param_is_vararg(&param) || !param_is_property(&param) {
                    let name = param
                        .children()
                        .find(|c| c.kind() == SyntaxKind::KT_NAME)
                        .and_then(|n| {
                            n.children_with_tokens()
                                .filter_map(|e| e.into_token())
                                .find(|t| t.kind() == SyntaxKind::IDENT)
                                .map(|t| t.text().to_string())
                        })
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KDataClassInvalidParameter,
                        name_range(&param),
                        [smol_str::SmolStr::new(name)],
                    ));
                }
            }
        }
    }
}

/// kotlinc also rejects a data class for a comma that stands where a
/// parameter is expected, and reports it on the comma, as a parameter that is
/// neither a `val` nor a `var`.
fn report_stray_commas(list: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut parameter_expected = true;
    for child in list.children_with_tokens() {
        let comma = match &child {
            NodeOrToken::Token(token) => Some(token.clone()),
            NodeOrToken::Node(node) if node.kind() == SyntaxKind::KT_CLASS_PARAM => {
                parameter_expected = false;
                None
            }
            // Recovery wraps the comma it rejects.
            NodeOrToken::Node(node) => node.first_token(),
        };
        let Some(comma) = comma.filter(|t| t.kind() == SyntaxKind::COMMA) else {
            continue;
        };
        if parameter_expected {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDataClassInvalidParameter,
                comma.text_range(),
                [smol_str::SmolStr::default()],
            ));
        }
        parameter_expected = true;
    }
}
