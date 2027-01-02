// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural checks for Kotlin functional (`fun interface`) declarations.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::is_interface;

use super::name_range;

/// Returns true if `node` (a `KT_CLASS_DECL`) is a `fun interface` — an
/// interface whose `KT_MODIFIER_LIST` carries the hard `KT_FUN_KW` keyword.
fn is_fun_interface(node: &SyntaxNode) -> bool {
    is_interface(node)
        && node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .any(|ml| {
                ml.children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::KT_FUN_KW)
            })
}

/// Returns true if `fun_decl` (a `KT_FUN_DECL`) is abstract — it has neither a
/// block body (`KT_BLOCK`) nor an expression body (`=` token).
fn is_abstract_fun(fun_decl: &SyntaxNode) -> bool {
    let has_block = fun_decl
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_BLOCK);
    let has_expr_body = fun_decl
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::EQ);
    !has_block && !has_expr_body
}

/// Returns true if `prop` (a `KT_PROPERTY_DECL`) is abstract — it has no
/// direct-child initializer, no delegate, and no accessor with a body.
fn is_abstract_property(prop: &SyntaxNode) -> bool {
    let has_initializer = prop
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::EQ);
    let has_delegate = prop
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE);
    let has_accessor_body = prop
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
        .any(|accessor| {
            accessor
                .children_with_tokens()
                .any(|e| matches!(e.kind(), SyntaxKind::KT_BLOCK | SyntaxKind::EQ))
        });
    !has_initializer && !has_delegate && !has_accessor_body
}

/// K14007 — a `fun interface` that does not have exactly one abstract method.
/// Dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct FunInterfaceInvalidMembers;

impl SyntaxCheck for FunInterfaceInvalidMembers {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceInvalidMembers]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceInvalidMembers"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        let abstract_methods = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
            .count();
        let has_supertypes = node.children().any(|c| {
            c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST
                && c.children()
                    .any(|s| s.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        });
        if abstract_methods > 1 || (abstract_methods == 0 && !has_supertypes) {
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceInvalidMembers,
                name_range(node),
            ));
        }
    }
}

/// K14015 — a `fun interface` that declares an abstract property. One
/// diagnostic is emitted per offending property, at the property name.
pub(in super::super) struct FunInterfaceAbstractProperty;

impl SyntaxCheck for FunInterfaceAbstractProperty {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractProperty]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractProperty"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for prop in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL && is_abstract_property(c))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceAbstractProperty,
                name_range(&prop),
            ));
        }
    }
}

/// K14016 — a `fun interface` whose abstract method declares type parameters.
/// Flags each abstract `KT_FUN_DECL` that carries a `KT_TYPE_PARAM_LIST`, at
/// the method name.
pub(in super::super) struct FunInterfaceAbstractMethodWithTypeParameters;

impl SyntaxCheck for FunInterfaceAbstractMethodWithTypeParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractMethodWithTypeParameters]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractMethodWithTypeParameters"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
        {
            let has_type_params = fun_decl
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST);
            if has_type_params {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFunInterfaceAbstractMethodWithTypeParameters,
                    name_range(&fun_decl),
                ));
            }
        }
    }
}

/// K14017 — a `fun interface` whose abstract method has a parameter with a
/// default value. Flags each offending parameter at its name.
pub(in super::super) struct FunInterfaceAbstractMethodWithDefaultValue;

impl SyntaxCheck for FunInterfaceAbstractMethodWithDefaultValue {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractMethodWithDefaultValue]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractMethodWithDefaultValue"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
        {
            for param in fun_decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .flat_map(|list| list.children())
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
            {
                let has_default = param
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::EQ);
                if has_default {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KFunInterfaceAbstractMethodWithDefaultValue,
                        name_range(&param),
                    ));
                }
            }
        }
    }
}
