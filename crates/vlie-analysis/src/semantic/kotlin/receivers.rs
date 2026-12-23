// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin context & receiver checks (theme `EK07`).
//!
//! Four analyses over the resolved model that re-check the
//! implicit-receiver stack and the supertype list, binding an error receiver on
//! failure. Every rule follows the repo's soundness contract: it only ever
//! *flags* when the failure is certain; any uncertainty under-reports (SKIP).
//!
//! - **K07001 `KNoThis`** — a `this` with no dispatch/extension receiver in scope.
//! - **K07002 `KSuperNotAvailable`** — a `super.member` with no enclosing class.
//! - **K07003 `KAmbiguousSuper`** — `super.m()` where two+ direct supertypes
//!   declare `m`.
//! - **K07004 `KInaccessibleOuterClassReceiver`** — a bare name inside a
//!   non-`inner` nested class that binds to an outer-class instance member.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{MemberDeclKind, Modifiers, Name, TypeRef, type_decl};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

fn is_class_like(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_OBJECT_LITERAL
    )
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

/// The simple name of a declaration node (`KT_NAME`'s identifier).
pub(super) fn decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}

/// True when a declaration's modifier list carries the soft-keyword `modifier`
/// (e.g. `inner`).
fn has_modifier(node: &SyntaxNode, modifier: &str) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .is_some_and(|mods| {
            mods.children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == modifier)
        })
}

/// Does a function/property declaration carry an extension receiver type?
fn has_receiver_type(node: &SyntaxNode) -> bool {
    node.children()
        .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
}

/// The `TypeId` of a class/object declaration node, resolved by its simple name
/// through the file import map. Restricted to source types.
fn class_node_tid<'db>(cx: &SemanticContext<'db>, class: &SyntaxNode) -> Option<TypeId<'db>> {
    let name = decl_name(class)?;
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new(name.as_str()),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_types::Nullability::NotNull,
    };
    let tid = cx.resolve_type_ref_at(class, &type_ref)?;
    matches!(tid.origin(cx.db()), DeclOrigin::Source(_)).then_some(tid)
}

/// True when `start` or a bounded slice of its supertype closure declares a
/// member named `name`.
fn type_has_member(db: &dyn Db, start: TypeId<'_>, name: &Name) -> bool {
    let mut frontier = vec![start];
    let mut visited: rustc_hash::FxHashSet<TypeId<'_>> = rustc_hash::FxHashSet::default();
    visited.insert(start);
    let mut depth = 0;
    while !frontier.is_empty() && depth < 16 {
        let mut next = Vec::new();
        for &t in &frontier {
            let decl = type_decl(db, t);
            if !decl.members_by_name(db, name).is_empty() {
                return true;
            }
            // An interface's class file names `Object` for its superclass,
            // whose members it doesn't have.
            if !matches!(
                decl.kind(db),
                vlie_def::DeclKind::Interface | vlie_def::DeclKind::FunInterface
            ) && let Some(sc) = decl.superclass(db)
                && visited.insert(sc)
            {
                next.push(sc);
            }
            for iface in decl.interfaces(db).iter() {
                if visited.insert(*iface) {
                    next.push(*iface);
                }
            }
        }
        frontier = next;
        depth += 1;
    }
    false
}

// ─────────────────────────────────────────────────────────────────────────────
// K07001 `KNoThis`
// ─────────────────────────────────────────────────────────────────────────────

/// K07001 — a `this` expression where no receiver is in scope.
pub struct KotlinNoThisCheck;

impl SemanticCheck for KotlinNoThisCheck {
    fn name(&self) -> &'static str {
        "KotlinNoThisCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNoThis]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinNoThisVisitor)
    }
}

struct KotlinNoThisVisitor;

impl SemanticVisitor for KotlinNoThisVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_THIS_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // A labeled `this@Foo` carries a `KT_NAME_REF` child — label resolution
        // is a separate concern, so skip it.
        if node.children().any(|c| c.kind() == SyntaxKind::KT_NAME_REF) {
            return;
        }
        for anc in node.ancestors() {
            match anc.kind() {
                // Any enclosing class/object/anonymous-object provides a dispatch
                // receiver → `this` is defined.
                k if is_class_like(k) => return,
                // An extension function, named or anonymous, and an extension
                // property provide an extension receiver.
                SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                | SyntaxKind::KT_PROPERTY_DECL
                    if has_receiver_type(&anc) =>
                {
                    return;
                }
                // A lambda may receive a receiver from its callee (`with(x) { this }`)
                // — cannot be certain, so under-report.
                SyntaxKind::KT_LAMBDA_EXPR => return,
                _ => {}
            }
        }
        let range = this_or_super_kw(node, SyntaxKind::KT_THIS_KW)
            .map(|t| t.text_range())
            .unwrap_or_else(|| node.text_range());
        out.push(Diagnostic::new(DiagnosticKind::KNoThis, range));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// K07002 `KSuperNotAvailable` and K07003 `KAmbiguousSuper`
// ─────────────────────────────────────────────────────────────────────────────

/// K07002 — a `super.member` access where no enclosing class scope exists.
pub struct KotlinSuperNotAvailableCheck;

impl SemanticCheck for KotlinSuperNotAvailableCheck {
    fn name(&self) -> &'static str {
        "KotlinSuperNotAvailableCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSuperNotAvailable]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSuperNotAvailableVisitor)
    }
}

struct KotlinSuperNotAvailableVisitor;

impl SemanticVisitor for KotlinSuperNotAvailableVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SUPER_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only `super.member` is our concern; a bare `super` value is reported by
        // K01064 (`SuperIsNotAnExpression`) and must not be double-flagged.
        if !is_super_dot_receiver(node) {
            return;
        }
        // Inside any class/object `super` is available (implicit `Any`). Only the
        // no-enclosing-class case is soundly flaggable.
        if node.ancestors().any(|a| is_class_like(a.kind())) {
            return;
        }
        let range = this_or_super_kw(node, SyntaxKind::KT_SUPER_KW)
            .map(|t| t.text_range())
            .unwrap_or_else(|| node.text_range());
        out.push(Diagnostic::new(DiagnosticKind::KSuperNotAvailable, range));
    }
}

/// K07003 — `super.m(...)` where two or more direct supertypes declare `m`.
pub struct KotlinAmbiguousSuperCheck;

impl SemanticCheck for KotlinAmbiguousSuperCheck {
    fn name(&self) -> &'static str {
        "KotlinAmbiguousSuperCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAmbiguousSuper]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinAmbiguousSuperVisitor)
    }
}

struct KotlinAmbiguousSuperVisitor;

impl SemanticVisitor for KotlinAmbiguousSuperVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SUPER_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !is_super_dot_receiver(node) {
            return;
        }
        // A `super<Type>.m()` qualified access is already disambiguated.
        if node.children().any(|c| is_type_node(c.kind())) {
            return;
        }
        let Some(dot) = node.parent() else {
            return;
        };
        let Some(member_tok) = dot_selector_token(&dot) else {
            return;
        };
        let member = Name::new(vlie_parser::identifier_name(member_tok.text()));

        // The enclosing class whose supertype list is consulted.
        let Some(class) = node.ancestors().find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        }) else {
            return;
        };

        // Count direct supertypes that declare `m`. Unresolved supertypes are
        // skipped (under-report).
        let mut count = 0usize;
        for super_type in direct_supertype_nodes(&class) {
            let type_ref = vlie_def::kotlin_type_ref(&super_type);
            let TypeRef::Named { name, .. } = &type_ref else {
                continue;
            };
            if name.as_str().is_empty() {
                continue;
            }
            let Some(tid) = cx.resolve_type_ref_at(&super_type, &type_ref) else {
                continue;
            };
            if type_has_member(cx.db(), tid, &member) {
                count += 1;
            }
        }

        if count >= 2 {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KAmbiguousSuper,
                member_tok.text_range(),
                [SmolStr::new(vlie_parser::identifier_name(
                    member_tok.text(),
                ))],
            ));
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// K07004 `KInaccessibleOuterClassReceiver`
// ─────────────────────────────────────────────────────────────────────────────

/// K07004 — a bare name inside a non-`inner` nested class that resolves to an
/// instance member of the enclosing outer class.
pub struct KotlinInaccessibleOuterClassReceiverCheck;

impl SemanticCheck for KotlinInaccessibleOuterClassReceiverCheck {
    fn name(&self) -> &'static str {
        "KotlinInaccessibleOuterClassReceiverCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInaccessibleOuterClassReceiver]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInaccessibleOuterClassReceiverVisitor)
    }
}

struct KotlinInaccessibleOuterClassReceiverVisitor;

impl SemanticVisitor for KotlinInaccessibleOuterClassReceiverVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_NAME_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_tok) = node
            .descendants_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT)
        else {
            return;
        };
        let name_str = name_tok.text();
        let name = Name::new(name_str);

        // The nearest enclosing class-like: must be a genuine nested, non-`inner`
        // `class` that is a direct member of an outer class.
        let Some(nested) = node.ancestors().find(|a| is_class_like(a.kind())) else {
            return;
        };
        if nested.kind() != SyntaxKind::KT_CLASS_DECL || has_modifier(&nested, "inner") {
            return;
        }
        // Genuine member class: parent is a class body whose parent is a class.
        let Some(body) = nested
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        let Some(outer) = body
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_CLASS_DECL)
        else {
            return;
        };

        // Skip if the name could bind to anything nearer than the outer instance.
        if binds_nearer(node, &nested, name_str) {
            return;
        }
        // Skip if a top-level declaration in this file shares the name.
        if file_has_top_level_named(cx, name_str) {
            return;
        }

        // A member of the nested class binds nearer. Nested types are not
        // reliably resolvable by simple name, so read the nested class's own body
        // from the CST; and if the nested class declares any supertype we cannot
        // cheaply inspect, under-report (it may inherit the name).
        if nested_declares_member(&nested, name_str) || nested_has_supertypes(&nested) {
            return;
        }

        let Some(outer_tid) = class_node_tid(cx, &outer) else {
            return;
        };
        // The name must resolve to an *instance* member of the outer class.
        let decl = cx.type_decl(outer_tid);
        let members = decl.members_by_name(cx.db(), &name);
        if members.is_empty() {
            return;
        }
        let is_instance = members.iter().any(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Method { .. } | MemberDeclKind::Property { .. }
            ) && !m.modifiers.contains(Modifiers::STATIC)
                && !m.modifiers.contains(Modifiers::CONST)
                && !m.modifiers.contains(Modifiers::COMPANION)
        });
        if !is_instance {
            return;
        }

        let (Some(outer_name), Some(nested_name)) = (decl_name(&outer), decl_name(&nested)) else {
            return;
        };

        out.push(Diagnostic::with_args(
            DiagnosticKind::KInaccessibleOuterClassReceiver,
            name_tok.text_range(),
            [outer_name, nested_name],
        ));
    }
}

/// Does `name` bind to a parameter, local, or nested-class own declaration
/// lexically between `from` and (inclusive) the `nested` class boundary?
fn binds_nearer(from: &SyntaxNode, nested: &SyntaxNode, name: &str) -> bool {
    for anc in from.ancestors() {
        match anc.kind() {
            SyntaxKind::KT_FUN_DECL => {
                if param_list_has(&anc, name) {
                    return true;
                }
            }
            SyntaxKind::KT_LAMBDA_EXPR => {
                if lambda_param_has(&anc, name) {
                    return true;
                }
            }
            SyntaxKind::KT_BLOCK => {
                for prop in anc
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL)
                {
                    if node_named(&prop, name) {
                        return true;
                    }
                }
            }
            _ => {}
        }
        if anc == *nested {
            break;
        }
    }
    false
}

fn node_named(node: &SyntaxNode, name: &str) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text().to_string())
        })
        .is_some_and(|n| n == name)
}

fn param_list_has(fun: &SyntaxNode, name: &str) -> bool {
    fun.children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        .flat_map(|list| list.children().filter(|c| c.kind() == SyntaxKind::KT_PARAM))
        .any(|p| node_named(&p, name))
}

fn lambda_param_has(lambda: &SyntaxNode, name: &str) -> bool {
    lambda
        .descendants()
        .filter(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM)
        .any(|p| {
            p.descendants_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == name)
        })
}

/// True when the nested class's own body declares a member (property/function/
/// nested type) named `name`.
fn nested_declares_member(nested: &SyntaxNode, name: &str) -> bool {
    nested
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        .flat_map(|b| b.children())
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_PROPERTY_DECL
                    | SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
            )
        })
        .any(|c| node_named(&c, name))
}

/// True when the nested class declares any explicit supertype (so it may inherit
/// a member we cannot cheaply inspect — under-report).
fn nested_has_supertypes(nested: &SyntaxNode) -> bool {
    nested
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        .any(|list| {
            list.children()
                .any(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        })
}

/// True when a top-level function/property/class/object in this file is named
/// `name` (it would bind before an outer-class member).
fn file_has_top_level_named(cx: &SemanticContext<'_>, name: &str) -> bool {
    cx.cst_root().children().any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_TYPEALIAS_DECL
        ) && node_named(&c, name)
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared CST helpers
// ─────────────────────────────────────────────────────────────────────────────

/// True when `super_expr` is the receiver (first child) of a dot-qualified
/// access (`super.member`).
pub(super) fn is_super_dot_receiver(super_expr: &SyntaxNode) -> bool {
    super_expr
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_DOT_EXPR)
        .and_then(|dot| dot.children().next())
        .is_some_and(|first| first == *super_expr)
}

/// The member-name identifier of a dot access: the `KT_NAME_REF` that is a
/// direct child of the dot expression.
pub(super) fn dot_selector_token(dot: &SyntaxNode) -> Option<SyntaxToken> {
    dot.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)?
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// The `this`/`super` keyword token inside a this/super expression, for a tight
/// diagnostic range.
pub(super) fn this_or_super_kw(node: &SyntaxNode, kw: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == kw)
}

/// The direct supertype `TypeRef` nodes of a class/object declaration.
pub(super) fn direct_supertype_nodes(class: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = Vec::new();
    for list in class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
    {
        for spec in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            for c in spec.children().filter(|c| is_type_node(c.kind())) {
                out.push(c);
            }
        }
    }
    out
}
