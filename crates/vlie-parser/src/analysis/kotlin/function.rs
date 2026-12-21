// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K02020 — KAbstractFunctionWithBody
//! K02021 — KExternalFunctionWithBody
//! K02022 — KAbstractFunctionInNonAbstractClass
//! K02023 — KMultipleVarargParameters
//! K09001 — KReifiedWithoutInline

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::ast::kotlin::{HasBlock, KtFunDecl};
use crate::parser::{AstNode, SyntaxNode};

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

/// Returns true if `node` (a `KT_CLASS_DECL`) is abstract or an interface.
#[cfg(test)]
fn class_is_abstract_or_interface(node: &SyntaxNode) -> bool {
    let is_interface = node.children_with_tokens().any(|e| {
        e.into_token()
            .map(|t| t.kind() == SyntaxKind::KT_INTERFACE_KW)
            .unwrap_or(false)
    });
    if is_interface {
        return true;
    }
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "abstract")
                    .unwrap_or(false)
            })
        })
}

#[cfg(test)]
fn enclosing_class_is_abstract_or_interface(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    for ancestor in parent_map.ancestors(node) {
        match ancestor.kind() {
            SyntaxKind::KT_CLASS_DECL => {
                return class_is_abstract_or_interface(&ancestor);
            }
            SyntaxKind::KT_OBJECT_DECL => return false,
            SyntaxKind::KT_SOURCE_FILE => return false,
            _ => {}
        }
    }
    false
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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

#[cfg(test)]
pub(super) struct AbstractFunctionWithBody;

#[cfg(test)]
impl SyntaxCheck for AbstractFunctionWithBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAbstractFunctionWithBody]
    }

    fn name(&self) -> &'static str {
        "KAbstractFunctionWithBody"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_FUN_DECL {
            return;
        }
        if !has_modifier(node, "abstract") {
            return;
        }
        if has_body(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractFunctionWithBody,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ExternalFunctionWithBody;

#[cfg(test)]
impl SyntaxCheck for ExternalFunctionWithBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KExternalFunctionWithBody]
    }

    fn name(&self) -> &'static str {
        "KExternalFunctionWithBody"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_FUN_DECL {
            return;
        }
        if !has_modifier(node, "external") {
            return;
        }
        if has_body(node) && !body_is_defined_externally(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KExternalFunctionWithBody,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct AbstractFunctionInNonAbstractClass;

#[cfg(test)]
impl SyntaxCheck for AbstractFunctionInNonAbstractClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAbstractFunctionInNonAbstractClass]
    }

    fn name(&self) -> &'static str {
        "KAbstractFunctionInNonAbstractClass"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_FUN_DECL {
            return;
        }
        if !has_modifier(node, "abstract") {
            return;
        }
        if !enclosing_class_is_abstract_or_interface(node, parent_map) {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractFunctionInNonAbstractClass,
                node.text_range(),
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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

/// K13011 — an `override` function that specifies a default value for a
/// parameter.
///
/// An overriding function inherits the overridden declaration's parameter
/// defaults and may never restate them — Kotlin forbids it unconditionally, so
/// no resolution of the super member is needed. Pure CST, dispatched on
/// `KT_FUN_DECL`: for a function carrying the `override` modifier, each `KT_PARAM`
/// with a direct-child `EQ` (a default value) is flagged.
pub(super) struct DefaultValueInOverride;

impl SyntaxCheck for DefaultValueInOverride {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDefaultValueInOverride]
    }

    fn name(&self) -> &'static str {
        "KDefaultValueInOverride"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_FUN_DECL || !has_modifier(node, "override") {
            return;
        }
        for param in node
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
                    DiagnosticKind::KDefaultValueInOverride,
                    param.text_range(),
                ));
            }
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
        &[Language::Kotlin]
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

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &parent_map,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn abstract_function_with_body_detected() {
        let diags = check_kotlin(
            "abstract class C { abstract fun f() {} }",
            AbstractFunctionWithBody,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KAbstractFunctionWithBody);
    }

    #[test]
    fn val_on_function_parameter_detected() {
        let diags = check_kotlin("fun f(val x: Int) {}", ValOrVarOnParameter);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KValOrVarOnParameter);
    }

    #[test]
    fn var_on_secondary_constructor_parameter_detected() {
        let diags = check_kotlin(
            "class C { constructor(var z: Int) {} }",
            ValOrVarOnParameter,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KValOrVarOnParameter);
    }

    #[test]
    fn primary_constructor_val_parameter_ok() {
        // `val`/`var` is valid on a primary-constructor parameter (KT_CLASS_PARAM).
        let diags = check_kotlin("class C(val x: Int)", ValOrVarOnParameter);
        assert!(diags.is_empty());
    }

    #[test]
    fn plain_function_parameter_ok() {
        let diags = check_kotlin("fun f(x: Int) {}", ValOrVarOnParameter);
        assert!(diags.is_empty());
    }

    #[test]
    fn for_loop_and_catch_not_double_flagged() {
        // These positions are handled by parser diagnostics, not this analysis
        // check — it must stay silent so they are not double-reported.
        assert!(check_kotlin("fun f() { for (x in xs) {} }", ValOrVarOnParameter).is_empty());
        assert!(
            check_kotlin(
                "fun f() { try {} catch (e: Exception) {} }",
                ValOrVarOnParameter
            )
            .is_empty()
        );
    }

    #[test]
    fn noinline_param_without_inline_detected() {
        let diags = check_kotlin(
            "fun runIt(noinline block: () -> Unit) { block() }",
            InlineParameterModifierWithoutInline,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KInlineParameterModifierWithoutInline
        );
    }

    #[test]
    fn crossinline_param_without_inline_detected() {
        let diags = check_kotlin(
            "fun schedule(crossinline task: () -> Unit) { task() }",
            InlineParameterModifierWithoutInline,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KInlineParameterModifierWithoutInline
        );
    }

    #[test]
    fn inline_function_param_ok() {
        let diags = check_kotlin(
            "inline fun runIt(noinline block: () -> Unit, crossinline after: () -> Unit) { block(); after() }",
            InlineParameterModifierWithoutInline,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn plain_param_no_inline_modifier_ok() {
        let diags = check_kotlin("fun f(x: Int) {}", InlineParameterModifierWithoutInline);
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_function_without_body_ok() {
        let diags = check_kotlin(
            "abstract class C { abstract fun f() }",
            AbstractFunctionWithBody,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn external_function_with_body_detected() {
        let diags = check_kotlin("external fun f() {}", ExternalFunctionWithBody);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KExternalFunctionWithBody);
    }

    #[test]
    fn external_function_without_body_ok() {
        let diags = check_kotlin("external fun f()", ExternalFunctionWithBody);
        assert!(diags.is_empty());
    }

    #[test]
    fn external_function_defined_externally_ok() {
        // Regression: K02021 false positive — `= definedExternally` is valid on all platforms
        let diags = check_kotlin(
            "external fun f(): Int = definedExternally",
            ExternalFunctionWithBody,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_function_in_non_abstract_class_detected() {
        let diags = check_kotlin(
            "class C { abstract fun f() }",
            AbstractFunctionInNonAbstractClass,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KAbstractFunctionInNonAbstractClass
        );
    }

    #[test]
    fn abstract_function_in_abstract_class_ok() {
        let diags = check_kotlin(
            "abstract class C { abstract fun f() }",
            AbstractFunctionInNonAbstractClass,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_function_in_enum_class_ok() {
        // Regression: K02022 false positive — enum classes allow abstract members
        let diags = check_kotlin(
            "enum class A { ENTRY { override fun t() = \"OK\" }; abstract fun t(): String }",
            FunDeclCheck,
        );
        let abs_in_non_abs: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KAbstractFunctionInNonAbstractClass)
            .collect();
        assert!(abs_in_non_abs.is_empty());
    }

    #[test]
    fn multiple_vararg_parameters_detected() {
        let diags = check_kotlin(
            "fun f(vararg xs: Int, vararg ys: String) {}",
            MultipleVarargParameters,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
    }

    #[test]
    fn single_vararg_ok() {
        let diags = check_kotlin("fun f(vararg xs: Int) {}", MultipleVarargParameters);
        assert!(diags.is_empty());
    }

    #[test]
    fn multiple_vararg_primary_constructor_detected() {
        let diags = check_kotlin(
            "class C(vararg val xs: Int, vararg val ys: String)",
            MultipleVarargParameters,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
    }

    #[test]
    fn single_vararg_primary_constructor_ok() {
        let diags = check_kotlin("class C(vararg val xs: Int)", MultipleVarargParameters);
        assert!(diags.is_empty());
    }

    #[test]
    fn multiple_vararg_secondary_constructor_detected() {
        let diags = check_kotlin(
            "class C { constructor(vararg xs: Int, vararg ys: String) }",
            MultipleVarargParameters,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
    }

    #[test]
    fn reified_without_inline_detected() {
        let diags = check_kotlin("fun <reified T> f() {}", ReifiedWithoutInline);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KReifiedWithoutInline);
    }

    #[test]
    fn reified_with_inline_ok() {
        let diags = check_kotlin("inline fun <reified T> f() {}", ReifiedWithoutInline);
        assert!(diags.is_empty());
    }

    #[test]
    fn out_variance_on_function_type_parameter_detected() {
        let diags = check_kotlin("fun <out T> f() {}", VarianceOnTypeParameter);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KVarianceOnTypeParameterNotAllowed
        );
    }

    #[test]
    fn in_variance_on_function_type_parameter_detected() {
        let diags = check_kotlin("fun <in T> f(x: T) {}", VarianceOnTypeParameter);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KVarianceOnTypeParameterNotAllowed
        );
    }

    #[test]
    fn variance_on_extension_property_type_parameter_detected() {
        let diags = check_kotlin(
            "val <out T> List<T>.first: T get() = this[0]",
            VarianceOnTypeParameter,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KVarianceOnTypeParameterNotAllowed
        );
    }

    #[test]
    fn variance_on_class_type_parameter_ok() {
        assert!(check_kotlin("class Box<out T>", VarianceOnTypeParameter).is_empty());
        assert!(check_kotlin("interface Src<out T>", VarianceOnTypeParameter).is_empty());
        assert!(check_kotlin("class Fn<in A, out B>", VarianceOnTypeParameter).is_empty());
    }

    #[test]
    fn invariant_function_type_parameter_ok() {
        assert!(check_kotlin("fun <T> f() {}", VarianceOnTypeParameter).is_empty());
    }

    #[test]
    fn variance_on_local_class_not_attributed_to_function() {
        // The type parameter belongs to the local class (legal), not `f`.
        let diags = check_kotlin("fun f() { class Local<out T> }", VarianceOnTypeParameter);
        assert!(diags.is_empty());
    }
}
