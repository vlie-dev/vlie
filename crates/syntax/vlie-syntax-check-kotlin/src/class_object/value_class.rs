// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural checks for `value` and legacy `inline` classes.

use vlie_ast_kotlin::{HasPrimaryConstructor, KtClassDecl};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    decl_name, has_abstract_or_open, has_modifier, is_in_executable_scope, is_value_class,
    modifier_token_range, name_range, param_is_vararg,
};

/// Returns true if `param` (a `KT_CLASS_PARAM`) is a read-only `val` property.
fn param_is_val(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::KT_VAL_KW)
}

/// K14020 — a `value`/inline class declared inside an executable scope, which
/// Kotlin never permits. Dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct LocalValueClass;

impl SyntaxCheck for LocalValueClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLocalValueClass]
    }

    fn name(&self) -> &'static str {
        "KLocalValueClass"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if !is_in_executable_scope(node) {
            return;
        }
        if let Some((name, range)) = decl_name(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KLocalValueClass,
                range,
                [name],
            ));
        }
    }
}

/// K14010 — a `value`/inline class whose primary constructor does not have
/// exactly one final, non-vararg read-only (`val`) parameter. Dispatched on
/// `KT_CLASS_DECL`.
pub(in super::super) struct ValueClassInvalidParameters;

impl SyntaxCheck for ValueClassInvalidParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValueClassInvalidParameters]
    }

    fn name(&self) -> &'static str {
        "KValueClassInvalidParameters"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        let params: Vec<SyntaxNode> = KtClassDecl::cast(node.clone())
            .and_then(|class_decl| class_decl.primary_constructor())
            .map(|pc| {
                pc.syntax()
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                    .flat_map(|pl| pl.children())
                    .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
                    .collect()
            })
            .unwrap_or_default();
        let valid = params.len() == 1
            && param_is_val(&params[0])
            && !param_is_vararg(&params[0])
            && !has_modifier(&params[0], "open");
        if !valid {
            out.push(Diagnostic::new(
                DiagnosticKind::KValueClassInvalidParameters,
                name_range(node),
            ));
        }
    }
}

/// K14022 — a `value`/inline class carrying an `abstract` or `open` modifier,
/// which is never valid: value classes are always implicitly final. Dispatched
/// on `KT_CLASS_DECL`.
pub(in super::super) struct ValueClassNotFinal;

impl SyntaxCheck for ValueClassNotFinal {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValueClassNotFinal]
    }

    fn name(&self) -> &'static str {
        "KValueClassNotFinal"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if let Some(range) = has_abstract_or_open(node) {
            out.push(Diagnostic::new(DiagnosticKind::KValueClassNotFinal, range));
        }
    }
}

/// K14023 — a `value`/inline class carrying the `inner` modifier. Dispatched on
/// `KT_CLASS_DECL`.
pub(in super::super) struct InnerValueClass;

impl SyntaxCheck for InnerValueClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInnerValueClass]
    }

    fn name(&self) -> &'static str {
        "KInnerValueClass"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if let Some(range) = modifier_token_range(node, |text| text == "inner") {
            out.push(Diagnostic::new(DiagnosticKind::KInnerValueClass, range));
        }
    }
}

/// K14024, K14037 — a `value`/inline class declares a property with a
/// direct-child initializer (a backing field, K14024) or a `by` delegate
/// (K14037) in its body. Dispatched on `KT_CLASS_DECL`; one diagnostic per
/// offending property.
pub(in super::super) struct ValueClassInvalidMember;

impl SyntaxCheck for ValueClassInvalidMember {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KValueClassBackingField,
            DiagnosticKind::KValueClassDelegatedProperty,
        ]
    }

    fn name(&self) -> &'static str {
        "KValueClassInvalidMember"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        for member in body.children() {
            if member.kind() == SyntaxKind::KT_PROPERTY_DECL {
                let member_name = decl_name(&member).map(|(n, _)| n).unwrap_or_default();
                let has_initializer = member
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::EQ);
                let is_delegated = member
                    .children()
                    .any(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE);
                let kind = if is_delegated {
                    DiagnosticKind::KValueClassDelegatedProperty
                } else if has_initializer {
                    DiagnosticKind::KValueClassBackingField
                } else {
                    continue;
                };
                out.push(Diagnostic::with_args(
                    kind,
                    name_range(&member),
                    [smol_str::format_smolstr!("'{member_name}'")],
                ));
            }
        }
    }
}
