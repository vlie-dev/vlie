// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type parameter uses in catch clauses and companion receivers.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at};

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
        let type_ref = vlie_def::kotlin_type_ref(&type_node);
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
        // The nearest enclosing class-like container must be the companion
        // object itself — not some further-nested class inside it.
        let Some(container) = node.ancestors().find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
                    | SyntaxKind::KT_OBJECT_LITERAL
            )
        }) else {
            return;
        };
        if container.kind() != SyntaxKind::KT_OBJECT_DECL || !has_modifier(&container, "companion")
        {
            return;
        }
        let Some(outer_class) = container
            .ancestors()
            .find(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
        else {
            return;
        };
        let names: Vec<_> = own_type_param_names(&outer_class).collect();
        if names.is_empty() {
            return;
        }
        let Some(type_node) = receiver_node
            .children()
            .find(|c| is_kotlin_bound_type_node(c.kind()))
        else {
            return;
        };
        let type_ref = vlie_def::kotlin_type_ref(&type_node);
        if let Some(target) = type_param_bound_target(&type_ref, &names)
            && !kotlin_type_parameter_at(&type_node, &type_ref)
            && cx.resolve_type_ref_at(&type_node, &type_ref).is_none()
            && cx.type_alias_loc_at(&type_node, &type_ref).is_none()
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter,
                receiver_node.text_range(),
                [target],
            ));
        }
    }
}
