// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type parameter uses in catch clauses and companion receivers.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at,
};

use super::super::modifiers::has_modifier;
use super::super::type_parameters::{own_type_param_names, type_param_names_in_scope};
use super::{is_kotlin_bound_type_node, type_param_bound_target};

/// K09014 — a type parameter used as a `catch` clause's exception type
/// (`catch (e: T)`). Only a concrete `Throwable` subtype can be caught; a type
/// parameter — reified or not — is never a valid catch type.
pub struct KotlinTypeParameterInCatchClauseCheck;

impl SemanticCheck for KotlinTypeParameterInCatchClauseCheck {
    fn name(&self) -> &'static str {
        "KotlinTypeParameterInCatchClauseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTypeParameterInCatchClause]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinTypeParameterInCatchClauseVisitor)
    }
}

struct KotlinTypeParameterInCatchClauseVisitor;

impl SemanticVisitor for KotlinTypeParameterInCatchClauseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CATCH_CLAUSE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(param) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| list.children().find(|c| c.kind() == SyntaxKind::KT_PARAM))
        else {
            return;
        };
        let Some(type_node) = param
            .children()
            .find(|c| is_kotlin_bound_type_node(c.kind()))
        else {
            return;
        };
        let type_ref = vlie_item_tree::kotlin_type_ref(&type_node);
        let names: Vec<_> = type_param_names_in_scope(node).collect();
        if let Some(target) = type_param_bound_target(&type_ref, &names) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KTypeParameterInCatchClause,
                type_node.text_range(),
                [target],
            ));
        }
    }
}

/// K09015 — an extension function or property member of a `companion object`
/// whose receiver type is (or bares) the outer class's own type parameter. A
/// companion object has exactly one instance and no type-argument binding for
/// the outer class's type parameters, so they are never in scope as its
/// extension receiver.
pub struct KotlinCompanionExtensionReceiverCheck;

impl SemanticCheck for KotlinCompanionExtensionReceiverCheck {
    fn name(&self) -> &'static str {
        "KotlinCompanionExtensionReceiverCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinCompanionExtensionReceiverVisitor)
    }
}

struct KotlinCompanionExtensionReceiverVisitor;

impl SemanticVisitor for KotlinCompanionExtensionReceiverVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL, SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(receiver_node) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
        else {
            return;
        };
        if let Some(target) = companion_receiver_type_parameter(&receiver_node, cx) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter,
                receiver_node.text_range(),
                [target],
            ));
        }
    }
}

/// The outer class's type parameter named as a companion member's receiver.
/// The more specific K09015 owns this reference when no nearer declaration
/// resolves it, so the unresolved-type check must use the same predicate.
pub(crate) fn companion_receiver_type_parameter(
    receiver_node: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> Option<SmolStr> {
    let node = receiver_node.parent()?;
    if !matches!(
        node.kind(),
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
    ) {
        return None;
    }
    // Only direct members of the companion's class body are subject to
    // this check. Local extensions and nested declarations have their own scope.
    let body = node
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)?;
    let container = body.parent()?;
    if container.kind() != SyntaxKind::KT_OBJECT_DECL || !has_modifier(&container, "companion") {
        return None;
    }
    let outer_class = container
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)?
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_CLASS_DECL)?;
    let names: Vec<_> = own_type_param_names(&outer_class).collect();
    let type_node = receiver_node
        .children()
        .find(|c| is_kotlin_bound_type_node(c.kind()))?;
    let type_ref = vlie_item_tree::kotlin_type_ref(&type_node);
    let target = type_param_bound_target(&type_ref, &names)?;
    (!kotlin_type_parameter_at(&type_node, &type_ref)
        && cx.resolve_type_ref_at(&type_node, &type_ref).is_none()
        && cx.type_alias_loc_at(&type_node, &type_ref).is_none())
    .then_some(target)
}
