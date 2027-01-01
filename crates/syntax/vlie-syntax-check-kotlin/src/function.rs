// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K02020 — KAbstractFunctionWithBody
//! K02021 — KExternalFunctionWithBody
//! K02022 — KAbstractFunctionInNonAbstractClass
//! K02023 — KMultipleVarargParameters
//! K09001 — KReifiedWithoutInline

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_kotlin::{HasBlock, KtFunDecl};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{AstNode, SyntaxNode};

/// Returns true if `node` (`KT_FUN_DECL`) has a body (KT_BLOCK or expression body EQ).
fn has_body(node: &SyntaxNode) -> bool {
    // Block body via the typed accessor; expression body still detected via the raw `EQ`
    // token (a positional slot with no typed accessor).
    KtFunDecl::cast(node.clone())
        .and_then(|function| function.block())
        .is_some()
        || node.children_with_tokens().any(|e| {
            e.into_token()
                .map(|t| t.kind() == SyntaxKind::EQ)
                .unwrap_or(false)
        })
}

/// Returns true if the expression body of `node` is exactly `= definedExternally`.
/// This form is valid for `external` functions on all Kotlin platforms and must
/// not be flagged as K02021.
fn body_is_defined_externally(node: &SyntaxNode) -> bool {
    let mut saw_eq = false;
    for child in node.children_with_tokens() {
        if let Some(tok) = child.as_token()
            && tok.kind() == SyntaxKind::EQ
        {
            saw_eq = true;
            continue;
        }
        if saw_eq && let Some(child_node) = child.into_node() {
            // The IDENT sits inside a KT_NAME_REF wrapper; scan all descendant tokens.
            return child_node.kind() == SyntaxKind::KT_NAME_EXPR
                && child_node.descendants_with_tokens().any(|e| {
                    e.into_token()
                        .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "definedExternally")
                        .unwrap_or(false)
                });
        }
    }
    false
}

/// Returns true if the modifier list of `node` contains the given soft keyword.
fn has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == keyword)
                    .unwrap_or(false)
            })
        })
}

pub(super) struct FunDeclCheck;

impl SyntaxCheck for FunDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KAbstractFunctionWithBody,
            DiagnosticKind::KExternalFunctionWithBody,
            DiagnosticKind::KAbstractFunctionInNonAbstractClass,
        ]
    }

    fn name(&self) -> &'static str {
        "KotlinFunDeclCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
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
        if node.kind() != SyntaxKind::KT_FUN_DECL {
            return;
        }

        let has_abstract = has_modifier(node, "abstract");
        let has_body = has_body(node);
        if has_abstract && has_body {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractFunctionWithBody,
                node.text_range(),
            ));
        }
        if has_modifier(node, "external") && has_body && !body_is_defined_externally(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KExternalFunctionWithBody,
                node.text_range(),
            ));
        }
        if has_abstract && !context.kotlin_abstract_or_interface_scope() {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractFunctionInNonAbstractClass,
                node.text_range(),
            ));
        }
    }
}

/// K02028 — `val`/`var` on a function or secondary-constructor value parameter.
///
/// Dispatched on `KT_PARAM`. Scoped to parameters of a `KT_PARAM_LIST` belonging
/// to a `KT_FUN_DECL` or `KT_SECONDARY_CONSTRUCTOR`, so it does not overlap the
/// parser diagnostics that already flag `val`/`var` in for-loop headers, `catch`
/// clauses, and function types (those parameters are not in such a list). Primary
/// constructor parameters use `KT_CLASS_PARAM`, where `val`/`var` is valid, and
/// are therefore never seen here.
pub(super) struct ValOrVarOnParameter;

impl SyntaxCheck for ValOrVarOnParameter {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValOrVarOnParameter]
    }

    fn name(&self) -> &'static str {
        "KValOrVarOnParameter"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PARAM {
            return;
        }
        let in_fun_or_ctor_list = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| list.parent())
            .map(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                )
            })
            .unwrap_or(false);
        if !in_fun_or_ctor_list {
            return;
        }
        if let Some(kw) = node.children_with_tokens().find_map(|e| {
            let tok = e.into_token()?;
            matches!(tok.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW).then_some(tok)
        }) {
            out.push(Diagnostic::new(
                DiagnosticKind::KValOrVarOnParameter,
                kw.text_range(),
            ));
        }
    }
}

pub(super) struct MultipleVarargParameters;

fn param_has_vararg_modifier(param: &SyntaxNode) -> bool {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "vararg")
                    .unwrap_or(false)
            })
        })
}

impl SyntaxCheck for MultipleVarargParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KMultipleVarargParameters]
    }

    fn name(&self) -> &'static str {
        "KMultipleVarargParameters"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // A function/secondary-constructor parameter list (`KT_PARAM_LIST` with
        // `KT_PARAM` children) or a primary-constructor list (`KT_CLASS_PARAM_LIST`
        // with `KT_CLASS_PARAM` children). Both carry the `vararg` soft keyword in a
        // per-parameter `KT_MODIFIER_LIST`, so the check is identical over their
        // respective parameter nodes.
        if !matches!(
            node.kind(),
            SyntaxKind::KT_PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
        ) {
            return;
        }
        let mut seen_vararg = false;
        for param in node
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM))
        {
            if param_has_vararg_modifier(&param) {
                if seen_vararg {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KMultipleVarargParameters,
                        param.text_range(),
                    ));
                } else {
                    seen_vararg = true;
                }
            }
        }
    }
}

pub(super) struct ReifiedWithoutInline;

impl SyntaxCheck for ReifiedWithoutInline {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KReifiedWithoutInline]
    }

    fn name(&self) -> &'static str {
        "KReifiedWithoutInline"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_TYPE_PARAM {
            return;
        }
        // Check if this type param has `reified` modifier
        let reified_range = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .find_map(|ml| {
                ml.children_with_tokens().find_map(|e| {
                    let tok = e.into_token()?;
                    if tok.kind() == SyntaxKind::IDENT && tok.text() == "reified" {
                        Some(tok.text_range())
                    } else {
                        None
                    }
                })
            });
        let Some(reified_range) = reified_range else {
            return;
        };
        // Find the enclosing function declaration and check for `inline` modifier
        for ancestor in parent_map.ancestors(node) {
            if ancestor.kind() == SyntaxKind::KT_FUN_DECL {
                let is_inline = has_modifier(&ancestor, "inline");
                if !is_inline {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KReifiedWithoutInline,
                        reified_range,
                    ));
                }
                return;
            }
            // Stop at type boundaries
            if matches!(
                ancestor.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_SOURCE_FILE
            ) {
                return;
            }
        }
    }
}

/// K09004 — a declaration-site variance modifier (`in`/`out`) on the type
/// parameter of a function or property, where it is never allowed.
///
/// Declaration-site variance is legal only on classes and interfaces. On a
/// function or property type parameter it is unconditionally an error, decidable
/// from the declared CST shape alone. Dispatched on `KT_TYPE_PARAM`; the nearest
/// declaration ancestor decides applicability, so a type parameter of a local
/// class (`fun f() { class Local<out T> }`) is correctly attributed to the class
/// and not flagged.
pub(super) struct VarianceOnTypeParameter;

/// Returns the range of a variance token (`in`/`out`) in `node`'s modifier list,
/// if present. `out` is a soft keyword lexed as `IDENT`; `in` may appear either as
/// the hard keyword `KT_IN_KW` or as an `IDENT`, so both spellings are accepted.
fn variance_modifier_range(node: &SyntaxNode) -> Option<rowan::TextRange> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .find_map(|ml| {
            ml.children_with_tokens().find_map(|e| {
                let tok = e.into_token()?;
                let is_variance = tok.kind() == SyntaxKind::KT_IN_KW
                    || (tok.kind() == SyntaxKind::IDENT && matches!(tok.text(), "in" | "out"));
                is_variance.then(|| tok.text_range())
            })
        })
}

impl SyntaxCheck for VarianceOnTypeParameter {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KVarianceOnTypeParameterNotAllowed]
    }

    fn name(&self) -> &'static str {
        "KVarianceOnTypeParameterNotAllowed"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_TYPE_PARAM {
            return;
        }
        let Some(range) = variance_modifier_range(node) else {
            return;
        };
        // Attribute the type parameter to its nearest declaration ancestor.
        // Variance is legal on class/interface declarations, illegal on function
        // and property declarations.
        for ancestor in parent_map.ancestors(node) {
            match ancestor.kind() {
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL => {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KVarianceOnTypeParameterNotAllowed,
                        range,
                    ));
                    return;
                }
                SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_SOURCE_FILE => return,
                _ => {}
            }
        }
    }
}

/// K09005 — a local variable that declares type parameters (`val <T> x`).
///
/// Only extension properties may declare type parameters, and those exist solely
/// at file top level or as class members — never as block statements. A
/// `KT_PROPERTY_DECL` whose parent is a `KT_BLOCK` is therefore always a local
/// variable, for which a `KT_TYPE_PARAM_LIST` is unconditionally illegal. Pure
/// CST, dispatched on `KT_PROPERTY_DECL`; emitted at the type-parameter list.
pub(super) struct LocalVariableWithTypeParameters;

impl SyntaxCheck for LocalVariableWithTypeParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLocalVariableWithTypeParameters]
    }

    fn name(&self) -> &'static str {
        "KLocalVariableWithTypeParameters"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        // A local variable is a property declaration that is a direct statement of
        // a block. Extension properties (the only ones that may carry type
        // parameters) live under KT_SOURCE_FILE or KT_CLASS_BODY, never KT_BLOCK.
        if node.parent().map(|p| p.kind()) != Some(SyntaxKind::KT_BLOCK) {
            return;
        }
        if let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KLocalVariableWithTypeParameters,
                list.text_range(),
            ));
        }
    }
}

/// `noinline`/`crossinline` is only meaningful on a value parameter of an
/// `inline` function. On a value parameter whose enclosing `KT_FUN_DECL` is not
/// `inline`, the modifier is an error.
///
/// Dispatches on `KT_PARAM`. The parameter must sit in the function's value
/// `KT_PARAM_LIST` (a `context(...)` receiver lives in a
/// `KT_CONTEXT_RECEIVER_LIST` and may legally be `noinline`), and its enclosing
/// function must lack the `inline` modifier. The diagnostic is reported at the
/// offending modifier token.
pub(super) struct InlineParameterModifierWithoutInline;

impl SyntaxCheck for InlineParameterModifierWithoutInline {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInlineParameterModifierWithoutInline]
    }

    fn name(&self) -> &'static str {
        "KInlineParameterModifierWithoutInline"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PARAM {
            return;
        }
        // The parameter must sit in a function's value parameter list.
        let fun = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| list.parent())
            .filter(|owner| owner.kind() == SyntaxKind::KT_FUN_DECL);
        let Some(fun) = fun else {
            return;
        };
        // On an `inline` function the modifier is legal.
        if has_modifier(&fun, "inline") {
            return;
        }
        for kw in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|ml| ml.children_with_tokens())
            .filter_map(|e| e.into_token())
            .filter(|t| {
                t.kind() == SyntaxKind::IDENT && matches!(t.text(), "noinline" | "crossinline")
            })
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KInlineParameterModifierWithoutInline,
                kw.text_range(),
            ));
        }
    }
}
