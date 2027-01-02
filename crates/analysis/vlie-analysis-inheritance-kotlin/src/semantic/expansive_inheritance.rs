// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K09017 — Kotlin expansive (non-terminating) generic inheritance (theme 09).
//!
//! A class's own type parameter is *expansive* if the class refers to itself,
//! nested, inside one of its own declared supertype's type arguments, with
//! that parameter wrapped in an additional type application at the
//! self-reference — `class Inv<T> : Base<Inv<Inv<T>>>()`. Each unfold of the
//! self-reference adds another layer of wrapping (`Inv<T>`, `Inv<Inv<T>>`,
//! `Inv<Inv<Inv<T>>>`, …), so no finite instantiation covers the type.
//!
//! This is *not* the same as a plain self-referential ("curiously recurring")
//! generic pattern, which is common and legal — `abstract class Base<T> :
//! Comparable<Base<T>>` self-references `Base` but passes `T` straight
//! through unwrapped at that occurrence, a fixed point rather than a growing
//! one. Only a self-reference whose own type argument at the corresponding
//! position wraps the parameter further is expansive.
//!
//! Reads the written supertype clauses as nested `TypeRef` trees and
//! resolves nested classifiers in the class's scope. A self-reference must
//! resolve to this declaration, including when it is qualified. This check
//! handles self-references written directly in the supertype clause.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use vlie_analysis_declarations_kotlin::semantic::type_parameters::own_type_param_names;

/// `decl`'s own declared supertype `TypeRef`s (superclass and interfaces),
/// read directly off `KT_SUPER_TYPE_LIST` — no decl-model lookup needed.
fn own_supertypes(decl: &SyntaxNode) -> Vec<TypeRef> {
    let Some(list) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
    else {
        return Vec::new();
    };
    list.children()
        .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        .filter_map(|spec| {
            spec.children().find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_PAREN_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
                )
            })
        })
        .map(|user_type| vlie_item_tree::kotlin_type_ref(&user_type))
        .collect()
}

/// Push the written children of a type application onto a worklist.
fn push_children<'a>(ty: &'a TypeRef, pending: &mut Vec<&'a TypeRef>) {
    match ty {
        TypeRef::Named {
            type_args,
            qualifier_args,
            ..
        } => {
            pending.extend(type_args.iter());
            pending.extend(qualifier_args.iter().flat_map(|args| args.iter()));
        }
        TypeRef::Annotated { inner: element, .. }
        | TypeRef::DefinitelyNonNull(element)
        | TypeRef::Array { element, .. } => pending.push(element),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            ..
        } => {
            pending.extend(receiver.as_deref());
            pending.extend(context.iter().chain(params.iter()));
            pending.push(ret);
        }
        TypeRef::Intersection(parts) => pending.extend(parts.iter()),
        TypeRef::Wildcard {
            bound: Some((_, bound)),
        } => pending.push(bound),
        TypeRef::Wildcard { bound: None }
        | TypeRef::TypeVariable { .. }
        | TypeRef::Primitive(_)
        | TypeRef::ClassIdentity { .. }
        | TypeRef::Error => {}
    }
}

/// Whether a type is a reference to the class's own type parameter.
fn is_param(ty: &TypeRef, name: &str) -> bool {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier,
            name: n,
            type_args,
            ..
        } => qualifier.is_empty() && type_args.is_empty() && n.as_str() == name,
        TypeRef::TypeVariable { name: n, .. } => n.as_str() == name,
        _ => false,
    }
}

/// Whether `arg` wraps the parameter in an additional type application.
fn wraps_param(arg: &TypeRef, name: &str) -> bool {
    let mut pending = Vec::new();
    // Projections, annotations and definitely-non-null wrappers do not
    // introduce another type application around a parameter.
    let mut application = arg;
    loop {
        match application {
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                application = inner;
            }
            TypeRef::Wildcard {
                bound: Some((_, inner)),
            } => application = inner,
            _ => break,
        }
    }
    push_children(application, &mut pending);
    while let Some(ty) = pending.pop() {
        if is_param(ty, name) {
            return true;
        }
        push_children(ty, &mut pending);
    }
    false
}

/// K09017 — a class's own type parameter recurs, wrapped in an ever-deeper
/// type application, through a self-reference nested in its own supertype
/// clause.
pub struct KotlinExpansiveInheritanceCheck;

impl SemanticCheck for KotlinExpansiveInheritanceCheck {
    fn name(&self) -> &'static str {
        "KotlinExpansiveInheritanceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KExpansiveInheritance]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinExpansiveInheritanceVisitor)
    }
}

struct KotlinExpansiveInheritanceVisitor;

impl SemanticVisitor for KotlinExpansiveInheritanceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let names: Vec<_> = own_type_param_names(node).collect();
        if names.is_empty() {
            return;
        }
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(declaration) = declared_class(cx, node) else {
            return;
        };

        let mut expansive = vec![false; names.len()];
        for supertype in own_supertypes(node) {
            let mut pending = Vec::new();
            // A direct self-supertype is a plain cyclic-inheritance error.
            push_children(supertype.unannotated(), &mut pending);
            while let Some(ty) = pending.pop() {
                let ty = ty.unannotated();
                push_children(ty, &mut pending);
                // Qualifier arguments of an inner class application are
                // attached to the inner classifier's captured parameter
                // slots. They are not a self application of the outer class.
                let TypeRef::Named { type_args, .. } = ty else {
                    continue;
                };
                if type_args.is_empty()
                    || cx.resolve_type_ref_at(node, ty) != Some(declaration)
                    || cx.type_alias_loc_at(node, ty).is_some()
                {
                    continue;
                }
                for ((flag, name), arg) in expansive.iter_mut().zip(&names).zip(type_args.iter()) {
                    if !*flag && wraps_param(arg, name.as_str()) {
                        *flag = true;
                    }
                }
            }
        }

        for (i, name) in names.iter().enumerate() {
            if expansive[i] {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KExpansiveInheritance,
                    name_node.text_range(),
                    [name.clone()],
                ));
            }
        }
    }
}
