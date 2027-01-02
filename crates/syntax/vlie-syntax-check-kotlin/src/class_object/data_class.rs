// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural checks for `data class` primary constructors and generated members.

use rowan::NodeOrToken;
use smol_str::SmolStr;
use vlie_ast_kotlin::{HasPrimaryConstructor, KtClassDecl};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{decl_name, is_data_class, name_range, param_is_vararg};

/// Returns true if `param` (a `KT_CLASS_PARAM`) declares a property (`val`/`var`).
fn param_is_property(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|e| matches!(e.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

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
                if param_is_vararg(&param) || !param_is_property(&param) {
                    let name = decl_name(&param).map(|(n, _)| n).unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KDataClassInvalidParameter,
                        name_range(&param),
                        [name],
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
                [SmolStr::default()],
            ));
        }
        parameter_expected = true;
    }
}

/// Returns the `componentN` index (`1..`) encoded in `name`, if `name` is
/// exactly `component` followed by a positive base-10 integer without leading
/// zeros (`component1`, `component2`, ... — excluding `component0`,
/// `component01`, and non-numeric names).
fn component_index(name: &str) -> Option<usize> {
    let digits = name.strip_prefix("component")?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Normalized non-trivia token text of a parameter's type child (the node
/// after `:`), used to detect identical written parameter types in CST checks.
fn param_type_key(param: &SyntaxNode) -> Option<String> {
    let mut after_colon = false;
    for elem in param.children_with_tokens() {
        match elem {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => after_colon = true,
            NodeOrToken::Node(n) if after_colon => {
                let text: String = n
                    .descendants_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .filter(|t| !t.kind().is_trivia())
                    .map(|t| t.text().to_string())
                    .collect();
                // A Kotlin vararg parameter has an array type. Its written
                // element type alone cannot match a generated copy parameter.
                return (!text.is_empty()).then(|| {
                    if param_is_vararg(param) {
                        format!("vararg {text}")
                    } else {
                        text
                    }
                });
            }
            _ => {}
        }
    }
    None
}

/// Returns true if `fun_decl` declares a receiver type (`fun Receiver.name(...)`).
fn fun_has_extension_receiver(fun_decl: &SyntaxNode) -> bool {
    for elem in fun_decl.children_with_tokens() {
        match elem {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_NAME => return false,
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT => return true,
            _ => {}
        }
    }
    false
}

/// K14021 — a `data class` declares a `copy` or `componentN` member in its own
/// body with the same signature as the compiler-synthesized member. Pure CST,
/// own class body only. Dispatched on `KT_CLASS_DECL`; one diagnostic per
/// offending member.
pub(in super::super) struct DataClassOwnMemberConflict;

impl SyntaxCheck for DataClassOwnMemberConflict {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDataClassOwnMemberConflict]
    }

    fn name(&self) -> &'static str {
        "KDataClassOwnMemberConflict"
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
        let ctor_params: Vec<SyntaxNode> = primary
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
            .flat_map(|pl| pl.children())
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
            .collect();
        let n = ctor_params.len();
        if n == 0 {
            return;
        }
        let ctor_types: Vec<Option<String>> = ctor_params.iter().map(param_type_key).collect();

        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL)
        {
            if fun_has_extension_receiver(&fun_decl)
                || fun_decl
                    .children()
                    .any(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
            {
                continue;
            }
            let Some((member_name, range)) = decl_name(&fun_decl) else {
                continue;
            };
            let params: Vec<SyntaxNode> = fun_decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .flat_map(|pl| pl.children())
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
                .collect();
            let conflict = if member_name == "copy" {
                params.len() == n
                    && params.iter().zip(&ctor_types).all(|(param, ctor_ty)| {
                        ctor_ty.as_ref().is_some_and(|expected| {
                            param_type_key(param).as_ref() == Some(expected)
                        })
                    })
            } else if let Some(idx) = component_index(&member_name) {
                idx <= n && params.is_empty()
            } else {
                false
            };
            if conflict {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassOwnMemberConflict,
                    range,
                    [member_name],
                ));
            }
        }
    }
}
