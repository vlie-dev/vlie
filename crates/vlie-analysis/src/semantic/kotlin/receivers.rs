// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin context & receiver checks (theme `EK07`).
//!
//! Three analyses over the resolved model that re-check the
//! implicit-receiver stack and the supertype list, binding an error receiver on
//! failure. Every rule follows the repo's soundness contract: it only ever
//! *flags* when the failure is certain; any uncertainty under-reports (SKIP).
//!
//! - **K07001 `KNoThis`** — a `this` with no dispatch/extension receiver in scope.
//! - **K07002 `KSuperNotAvailable`** — a `super.member` with no enclosing class.
//! - **K07003 `KAmbiguousSuper`** — `super.m()` where two+ direct supertypes
//!   declare `m`.
//!
//! K07004 `KInaccessibleOuterClassReceiver` reads inference results, so it is
//! a HIR check (`crate::hir`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Name, TypeRef};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeKind};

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

/// Does a function/property declaration carry an extension receiver type?
fn has_receiver_type(node: &SyntaxNode) -> bool {
    node.children()
        .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
}

/// True when `start` or a bounded slice of its supertype closure declares a
/// member named `name`, as the file `cx` checks reads it.
fn type_has_member<'db>(cx: &SemanticContext<'db>, start: TypeId<'db>, name: &Name) -> bool {
    let db = cx.db();
    let mut frontier = vec![start];
    let mut visited: FxHashSet<TypeId<'_>> = FxHashSet::default();
    visited.insert(start);
    let mut depth = 0;
    while !frontier.is_empty() && depth < 16 {
        let mut next = Vec::new();
        for &t in &frontier {
            let decl = cx.type_decl(t);
            if !decl.members_by_name(db, name).is_empty() {
                return true;
            }
            // An interface's class file names `Object` for its superclass,
            // whose members it doesn't have.
            let supertypes = vlie_resolve::direct_supertypes_in(db, cx.view(), t);
            if !decl.kind(db).is_interface_like()
                && let Some(sc) = supertypes.superclass
                && visited.insert(sc)
            {
                next.push(sc);
            }
            for iface in supertypes.interfaces.iter() {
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
        // So is a `super.` with no member after it.
        if !is_super_dot_receiver(node)
            || node
                .parent()
                .and_then(|dot| dot_selector_token(&dot))
                .is_none()
        {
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

        // The direct supertypes that have `m`. Unresolved supertypes are
        // skipped (under-report).
        let mut having = Vec::new();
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
            if type_has_member(cx, tid, &member) {
                having.push(tid);
            }
        }

        // A supertype another listed one extends is no choice of its own:
        // the other's member stands for it.
        let extended: rustc_hash::FxHashSet<TypeId<'_>> = having
            .iter()
            .flat_map(|&tid| {
                let ty = Type::new(
                    cx.db(),
                    TypeKind::Applied {
                        base: tid,
                        args: Box::default(),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                let above = vlie_infer::parameterized_supertypes(cx.db(), cx.view(), ty);
                above
                    .iter()
                    .filter_map(|sup| match sup.kind(cx.db()) {
                        TypeKind::Applied { base, .. } if *base != tid => Some(*base),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        if having.iter().filter(|tid| !extended.contains(tid)).count() >= 2 {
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
