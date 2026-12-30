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
//! - **K07003 `KAmbiguousSuper`** — `super.m` that two+ direct supertypes can
//!   mean.
//!
//! K07004 `KInaccessibleOuterClassReceiver` reads inference results, so it is
//! a HIR check (`crate::hir`).

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Name, TypeRef};
use vlie_infer::SuperAccess;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Whether a Kotlin node introduces a class or anonymous object scope.
pub(super) fn is_class_like(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_OBJECT_LITERAL
    )
}

/// Classifiers whose bodies contain the expression, innermost first.
/// A classifier's own supertype list is evaluated in the enclosing scope.
fn enclosing_classifiers(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    let mut from = node.kind();
    node.ancestors().skip(1).filter_map(move |ancestor| {
        let entered_body = from == SyntaxKind::KT_CLASS_BODY;
        from = ancestor.kind();
        (entered_body && is_class_like(from)).then_some(ancestor)
    })
}

/// The classifier whose dispatch receiver the super expression selects.
/// A label selects a named enclosing classifier, rather than an anonymous
/// object nested inside that classifier.
pub(super) fn enclosing_classifier(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut classifiers = enclosing_classifiers(node);
    let Some(label) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
    else {
        return classifiers.next();
    };
    let label = label
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|token| token.kind() == SyntaxKind::IDENT)?;
    let label = vlie_parser::identifier_name(label.text());
    classifiers.find(|class| decl_name(class).is_some_and(|name| name == label))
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
        if enclosing_classifiers(node).next().is_some() {
            return;
        }
        let range = this_or_super_kw(node, SyntaxKind::KT_SUPER_KW)
            .map(|t| t.text_range())
            .unwrap_or_else(|| node.text_range());
        out.push(Diagnostic::new(DiagnosticKind::KSuperNotAvailable, range));
    }
}

/// K07003 — `super.m` that two or more direct supertypes can mean.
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
        let Some(class) = enclosing_classifier(node) else {
            return;
        };

        if super_candidates(cx, &class, &dot, &member).len() >= 2 {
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

/// The direct supertypes of `class` that the unqualified `super.member` access
/// `dot` can mean. Unresolved supertypes are skipped (under-report).
pub(super) fn super_candidates<'db>(
    cx: &SemanticContext<'db>,
    class: &SyntaxNode,
    dot: &SyntaxNode,
    member: &Name,
) -> Vec<TypeId<'db>> {
    let direct: Vec<TypeId<'db>> = direct_supertype_nodes(class)
        .iter()
        .filter_map(|super_type| {
            let type_ref = vlie_def::kotlin_type_ref(super_type);
            let TypeRef::Named { name, .. } = type_ref.unannotated() else {
                return None;
            };
            if name.as_str().is_empty() {
                return None;
            }
            cx.resolve_type_ref_at(super_type, &type_ref)
        })
        .collect();
    let access = call_suffixes(dot).map_or(SuperAccess::Property, |call| SuperAccess::Call {
        arguments: call.value_args.len() + call.lambdas,
    });
    vlie_infer::kotlin_super_candidates(cx.db(), cx.view(), &direct, member, access)
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared CST helpers
// ─────────────────────────────────────────────────────────────────────────────

/// What the call suffixes of a member access pass.
pub(super) struct CallSuffixes {
    /// The arguments in parentheses.
    pub(super) value_args: Vec<SyntaxNode>,
    /// The number of trailing lambdas.
    pub(super) lambdas: usize,
}

/// The arguments of the call of `dot`, `None` when it isn't called. Type
/// arguments and trailing lambdas each nest one more `KT_CALL_EXPR`.
pub(super) fn call_suffixes(dot: &SyntaxNode) -> Option<CallSuffixes> {
    let mut callee = dot.clone();
    let mut suffixes = None;
    while let Some(call) = callee.parent().filter(|call| {
        call.kind() == SyntaxKind::KT_CALL_EXPR && call.children().next().as_ref() == Some(&callee)
    }) {
        let found = suffixes.get_or_insert_with(|| CallSuffixes {
            value_args: Vec::new(),
            lambdas: 0,
        });
        for child in call.children().skip(1) {
            match child.kind() {
                SyntaxKind::KT_VALUE_ARG_LIST => found.value_args.extend(
                    child
                        .children()
                        .filter(|a| a.kind() == SyntaxKind::KT_VALUE_ARG),
                ),
                SyntaxKind::KT_LAMBDA_EXPR
                | SyntaxKind::KT_ANNOTATED_EXPR
                | SyntaxKind::KT_LABELED_EXPR => found.lambdas += 1,
                _ => {}
            }
        }
        callee = call;
    }
    suffixes
}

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

#[cfg(test)]
mod tests {
    use vlie_common::{DiagnosticKind, Language};
    use vlie_salsa::TestDb;

    #[test]
    fn super_call_ambiguity_follows_an_override_edited_into_another_file() {
        const INHERITS: &str = "abstract class Base : Contract";
        const OVERRIDES: &str =
            "abstract class Base : Contract { override fun value(): String = \"base\" }";
        let mut db = TestDb::new();
        db.add_file_at(
            "Contract.kt",
            "interface Contract { fun value(): String }",
            Language::Kotlin,
        );
        let (base, _) = db.add_file_at("Base.kt", INHERITS, Language::Kotlin);
        let (derived, _) = db.add_file_at(
            "Derived.kt",
            "interface Default : Contract { override fun value(): String = \"value\" }
             class Derived : Base(), Default {
                 override fun value(): String = super.value()
             }",
            Language::Kotlin,
        );
        db.seal_workspace();
        let ambiguous = |db: &TestDb| {
            crate::all_diagnostics(db.db(), derived)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KAmbiguousSuper)
                .count()
        };
        assert_eq!(ambiguous(&db), 0, "`Default` holds the one implementation");
        db.set_file_text(base, OVERRIDES);
        assert_eq!(ambiguous(&db), 1, "`Base` and `Default` both implement");
        db.set_file_text(base, INHERITS);
        assert_eq!(ambiguous(&db), 0, "`Base` inherits the abstract one again");
    }
}
