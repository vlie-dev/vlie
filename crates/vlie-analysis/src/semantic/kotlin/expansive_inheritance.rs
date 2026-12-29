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
//! Detected purely structurally from the class's own declared supertype
//! clauses (`TypeRef`, which preserves the real written nesting — e.g.
//! `Inv<Inv<T>>` as a genuine nested `TypeRef::Named` tree — unlike
//! `vlie-infer`'s `parameterized_supertypes`, which resolves each supertype to
//! a flat `TypeId` and loses that nesting). No resolution is needed: a
//! self-reference is recognized by a bare name match against the class's own
//! simple name, exactly as `generics_kotlin`'s sibling-type-parameter matching
//! recognizes a bound as referring to a declaration's own type parameter.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The names of the type parameters declared by `decl`'s own
/// `KT_TYPE_PARAM_LIST`, in declaration order.
fn own_type_param_names(decl: &SyntaxNode) -> Vec<SmolStr> {
    let Some(list) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    else {
        return Vec::new();
    };
    list.children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        .filter_map(|tp| {
            tp.children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|name_node| {
                    name_node
                        .children_with_tokens()
                        .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
                })
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        })
        .collect()
}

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
            spec.children()
                .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
        })
        .map(|user_type| vlie_def::kotlin_type_ref(&user_type))
        .collect()
}

/// Whether `name` occurs anywhere within `ty`. `Some(false)` if `ty` **is**
/// the bare reference to `name` (no qualifier, no type arguments of its own —
/// a trivial, non-growing occurrence); `Some(true)` if `name` occurs but `ty`
/// is not exactly that bare reference (so the occurrence is wrapped in
/// another type application — a growing one); `None` if `name` does not
/// occur at all. Type-use annotations preserve the growth classification of
/// the type they annotate.
fn contains_param(ty: &TypeRef, name: &str) -> Option<bool> {
    match ty {
        TypeRef::Named {
            qualifier,
            name: n,
            type_args,
            ..
        } => {
            if qualifier.is_empty() && type_args.is_empty() && n.as_str() == name {
                return Some(false);
            }
            if n.as_str() == name {
                return Some(true);
            }
            if type_args.iter().any(|a| contains_param(a, name).is_some()) {
                return Some(true);
            }
            None
        }
        TypeRef::Annotated { inner, .. } => contains_param(inner, name),
        TypeRef::DefinitelyNonNull(element) | TypeRef::Array { element, .. } => {
            contains_param(element, name).map(|_| true)
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            ..
        } => {
            let found = receiver
                .as_deref()
                .is_some_and(|r| contains_param(r, name).is_some())
                || context
                    .iter()
                    .chain(params.iter())
                    .any(|p| contains_param(p, name).is_some())
                || contains_param(ret, name).is_some();
            found.then_some(true)
        }
        TypeRef::Intersection(parts) => parts
            .iter()
            .any(|p| contains_param(p, name).is_some())
            .then_some(true),
        TypeRef::Wildcard { bound } => bound
            .as_ref()
            .and_then(|(_, b)| contains_param(b, name))
            .map(|_| true),
        TypeRef::TypeVariable { name: n, .. } => (n.as_str() == name).then_some(false),
        TypeRef::Primitive(_) | TypeRef::Error => None,
    }
}

/// Recursively collects every nested occurrence of a bare reference to
/// `self_name` within `ty` — a self-reference to the enclosing class — along
/// with that occurrence's own type-argument list. `ty` itself is not matched
/// (the caller passes only the supertype's type arguments, never the
/// supertype application itself, since a class cannot legally be its own
/// direct supertype — that is [`inheritance::KotlinCyclicInheritanceCheck`]'s
/// concern, a plain class-graph cycle unrelated to type-argument growth).
fn find_self_references<'a>(ty: &'a TypeRef, self_name: &str, out: &mut Vec<&'a [TypeRef]>) {
    match ty {
        TypeRef::Named {
            name, type_args, ..
        } => {
            if name.as_str() == self_name {
                out.push(type_args);
            }
            for arg in type_args.iter() {
                find_self_references(arg, self_name, out);
            }
        }
        TypeRef::Annotated { inner: element, .. }
        | TypeRef::DefinitelyNonNull(element)
        | TypeRef::Array { element, .. } => find_self_references(element, self_name, out),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            ..
        } => {
            if let Some(r) = receiver.as_deref() {
                find_self_references(r, self_name, out);
            }
            for p in context.iter().chain(params.iter()) {
                find_self_references(p, self_name, out);
            }
            find_self_references(ret, self_name, out);
        }
        TypeRef::Intersection(parts) => {
            for p in parts.iter() {
                find_self_references(p, self_name, out);
            }
        }
        TypeRef::Wildcard {
            bound: Some((_, b)),
        } => find_self_references(b, self_name, out),
        TypeRef::Wildcard { bound: None }
        | TypeRef::TypeVariable { .. }
        | TypeRef::Primitive(_)
        | TypeRef::Error => {}
    }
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

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let names = own_type_param_names(node);
        if names.is_empty() {
            return;
        }
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(self_name) = name_node
            .children_with_tokens()
            .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
            .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        else {
            return;
        };

        let mut expansive = vec![false; names.len()];
        for supertype in own_supertypes(node) {
            let TypeRef::Named { type_args, .. } = supertype.unannotated() else {
                continue;
            };
            let mut occurrences = Vec::new();
            for arg in type_args.iter() {
                find_self_references(arg, self_name.as_str(), &mut occurrences);
            }
            for occurrence_args in occurrences {
                for (i, name) in names.iter().enumerate() {
                    let Some(arg) = occurrence_args.get(i) else {
                        continue;
                    };
                    if contains_param(arg, name.as_str()) == Some(true) {
                        expansive[i] = true;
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
