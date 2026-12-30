// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin companion extension receiver check (`K09015`).
//!
//! Kotlin Language Specification (Scopes and identifiers / Companion objects):
//! a `companion object` is a singleton declaration whose scope does not bring
//! the enclosing class's type parameters into scope, whereas type parameters
//! declared on the companion member itself and classifiers declared inside the
//! companion body bind normally in lexical scope.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::generics::{is_kotlin_bound_type_node, own_type_param_names};
use super::modifiers::has_modifier;

/// The bare unqualified type name of `ty` without type arguments, if any.
fn bare_type_name(ty: &TypeRef) -> Option<&str> {
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = ty.unannotated()
    else {
        return None;
    };
    (qualifier.is_empty() && type_args.is_empty()).then_some(name.as_str())
}

/// The nearest enclosing declaration (including `node` itself) that declares a
/// type parameter named `name` in lexical scope of `node`.
fn resolve_type_param_owner(node: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    crate::semantic::type_param_owners(node).find_map(|(decl, via)| {
        let in_modifiers = via.is_some_and(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST);
        (!in_modifiers && own_type_param_names(&decl).iter().any(|p| p == name)).then_some(decl)
    })
}

/// Collect the simple names of nested classes, objects, and type aliases
/// directly declared in `class_body`.
fn collect_body_classifiers(class_body: &SyntaxNode) -> FxHashSet<SmolStr> {
    class_body
        .children()
        .filter(|child| {
            matches!(
                child.kind(),
                SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
                    | SyntaxKind::KT_TYPEALIAS_DECL
            )
        })
        .filter_map(|child| super::receivers::decl_name(&child))
        .collect()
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
        Box::new(KotlinCompanionExtensionReceiverVisitor::default())
    }
}

#[derive(Default)]
struct KotlinCompanionExtensionReceiverVisitor {
    /// Cached direct classifier and type-alias names per companion `KT_CLASS_BODY`,
    /// built lazily only when an extension receiver resolves to the outer class's
    /// type parameter.
    companion_classifiers: FxHashMap<rowan::TextRange, FxHashSet<SmolStr>>,
}

impl KotlinCompanionExtensionReceiverVisitor {
    fn companion_declares_classifier(&mut self, class_body: &SyntaxNode, name: &str) -> bool {
        self.companion_classifiers
            .entry(class_body.text_range())
            .or_insert_with(|| collect_body_classifiers(class_body))
            .contains(name)
    }
}

impl SemanticVisitor for KotlinCompanionExtensionReceiverVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL, SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(receiver_node) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
        else {
            return;
        };
        // Only direct members of a `companion object` body are subject to
        // K09015 — members of nested classes, objects, anonymous object
        // expressions (`KT_OBJECT_LITERAL`), and local declarations are not.
        let Some(class_body) = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        let Some(container) = class_body
            .parent()
            .filter(|p| super::receivers::is_class_like(p.kind()))
        else {
            return;
        };
        if container.kind() != SyntaxKind::KT_OBJECT_DECL || !has_modifier(&container, "companion")
        {
            return;
        }
        let Some(outer_class) = container
            .ancestors()
            .skip(1)
            .find(|a| super::receivers::is_class_like(a.kind()))
            .filter(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
        else {
            return;
        };
        let Some(type_node) = receiver_node
            .children()
            .find(|c| is_kotlin_bound_type_node(c.kind()))
        else {
            return;
        };
        let type_ref = vlie_def::kotlin_type_ref(&type_node);
        let Some(target) = bare_type_name(&type_ref) else {
            return;
        };
        // Resolve the type parameter binding in lexical scope first so concrete
        // receivers and companion-member-owned `<T>` receivers never scan the
        // companion body for shadowing classifiers.
        if resolve_type_param_owner(&type_node, target).as_ref() != Some(&outer_class) {
            return;
        }
        // Kotlin Language Specification (Scopes and identifiers / Companion
        // objects): a classifier or typealias declared inside the companion
        // object body is in scope and shadows the unavailable outer type
        // parameter.
        if self.companion_declares_classifier(&class_body, target) {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter,
            receiver_node.text_range(),
            [SmolStr::new(target)],
        ));
    }
}
