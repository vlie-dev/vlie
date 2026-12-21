// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegated-property declaration-shape checks (theme `EK16`, delegation).
//!
//! Pure CST/modifier facets of the delegated-property contract — no operator or
//! member resolution needed, so these are sound and zero-false-positive for
//! both class-level and local delegated properties alike. The
//! `getValue`/`setValue`/`provideDelegate` operator-contract facets
//! (`K16006`) are a separate, inference-model-by-product check in
//! `vlie-infer`, covering only local (function-body) delegated properties.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The declared name — the `IDENT` inside a `KT_NAME` child.
fn decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })
}

/// Whether the declaration carries a modifier with the given soft-keyword text
/// (`abstract`, `const`, `expect`, …), tokenized in the `KT_MODIFIER_LIST`.
fn has_modifier(node: &SyntaxNode, modifier: &str) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .is_some_and(|ml| {
            ml.descendants_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == modifier)
        })
}

/// The property's own `KT_PROPERTY_DELEGATE` child, if it has one.
fn property_delegate(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE)
}

/// The simple annotation name — the last `IDENT` in the `KT_ANNOTATION`'s
/// `KT_ANNOTATION_ENTRY` name-ref chain.
fn annotation_name(annotation: &SyntaxNode) -> Option<SmolStr> {
    annotation
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        .and_then(|entry| {
            entry
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF || c.kind() == SyntaxKind::KT_NAME_REF)
                .last()
                .and_then(|nr| {
                    nr.children_with_tokens()
                        .filter_map(|c| c.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT)
                        .map(|t| SmolStr::new(t.text()))
                })
        })
}

/// The use-site target (`file`, `get`, `set`, `delegate`, …) of a `KT_ANNOTATION`
/// — the `IDENT` token right after the `@`, when immediately followed by
/// `COLON`, ignoring trivia (whitespace, comments).
fn annotation_use_site_target(annotation: &SyntaxNode) -> Option<SmolStr> {
    let mut tokens = annotation
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| !t.kind().is_trivia())
        .skip_while(|t| t.kind() == SyntaxKind::AT);
    let first = tokens.next()?;
    if first.kind() != SyntaxKind::IDENT {
        return None;
    }
    let second = tokens.next()?;
    (second.kind() == SyntaxKind::COLON).then(|| SmolStr::new(first.text()))
}

/// Every `KT_ANNOTATION` attached to `node`, including bare type-position
/// annotations and children of its `KT_MODIFIER_LIST`.
fn annotations_of(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + '_ {
    let in_modifiers = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .into_iter()
        .flat_map(|ml| ml.children())
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION);
    let bare = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION);
    in_modifiers.chain(bare)
}

/// Whether the property declares a custom `get`/`set` accessor that carries an
/// implementation (a block body `{ … }` or an expression body `= …`) — a bare
/// `get`/`set` with no body (legal only to attach visibility/annotations) does
/// not count, mirroring kotlinc's own accessor-vs-delegate conflict rule.
fn has_accessor_with_body(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| matches!(c.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
        .any(|acc| {
            acc.children_with_tokens().any(|c| {
                c.as_token().is_some_and(|t| t.kind() == SyntaxKind::EQ)
                    || c.as_node()
                        .is_some_and(|n| n.kind() == SyntaxKind::KT_BLOCK)
            })
        })
}

/// Whether `node`'s nearest enclosing class-shaped ancestor (stopping at a
/// function/lambda body, which makes it local, not a member) is an interface —
/// a plain `interface` or a `fun interface`. `by` is a soft keyword, tokenized
/// as an `IDENT` in the modifier list; `interface` is a hard keyword token.
fn enclosing_class_is_interface(node: &SyntaxNode) -> bool {
    for anc in node.ancestors().skip(1) {
        match anc.kind() {
            SyntaxKind::KT_CLASS_BODY => {
                return anc.parent().is_some_and(|p| {
                    p.kind() == SyntaxKind::KT_CLASS_DECL
                        && p.children_with_tokens()
                            .any(|c| c.kind() == SyntaxKind::KT_INTERFACE_KW)
                });
            }
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR => return false,
            _ => {}
        }
    }
    false
}

/// Whether `node`'s nearest enclosing class-shaped ancestor carries the
/// `expect` soft-keyword modifier.
fn enclosing_class_is_expect(node: &SyntaxNode) -> bool {
    for anc in node.ancestors().skip(1) {
        match anc.kind() {
            SyntaxKind::KT_CLASS_BODY => {
                return anc.parent().is_some_and(|p| {
                    p.kind() == SyntaxKind::KT_CLASS_DECL && has_modifier(&p, "expect")
                });
            }
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR => return false,
            _ => {}
        }
    }
    false
}

// ── K16003 KDelegatedPropertyDeclarationError ────────────────────────────────

/// K16003 — a delegated property's own declaration shape violates the delegate
/// contract: declared in an interface, `abstract`, `expect` (directly or via an
/// enclosing `expect class`), carrying a custom accessor with a body,
/// `@Volatile`, `const`, or unnamed (`_`). Each facet is purely CST/modifier
/// decidable — no resolution needed — so the check is sound and
/// zero-false-positive; it fires the same way for class-level and local
/// delegated properties alike.
pub struct KotlinDelegatedPropertyDeclarationCheck;

impl SemanticCheck for KotlinDelegatedPropertyDeclarationCheck {
    fn name(&self) -> &'static str {
        "KotlinDelegatedPropertyDeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDelegatedPropertyDeclarationError]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinDelegatedPropertyDeclarationVisitor)
    }
}

struct KotlinDelegatedPropertyDeclarationVisitor;

impl SemanticVisitor for KotlinDelegatedPropertyDeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(delegate) = property_delegate(node) else {
            return;
        };
        // A destructuring declaration (`val (a, b) by …`) has no `KT_NAME` at
        // all — it is not a single named delegated property, and `by`
        // delegation on one is already flagged in full by
        // `KInitializerRequiredForDestructuringDeclaration` (K02025). Stay
        // silent here rather than misreading "no name node" as an unnamed
        // (`_`) property.
        let Some(name) = decl_name(node) else {
            return;
        };
        let range = delegate.text_range();

        // Each facet is independent (a property could in principle trip more
        // than one), but firing every applicable one keeps the report complete
        // rather than masking later facets behind an early `return`.
        if enclosing_class_is_interface(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static("delegated properties are not allowed in an interface"),
                ],
            ));
        }
        if has_modifier(node, "abstract") {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static("an abstract property cannot be delegated"),
                ],
            ));
        }
        if has_modifier(node, "expect") || enclosing_class_is_expect(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static("an expected property cannot be delegated"),
                ],
            ));
        }
        if has_accessor_with_body(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static(
                        "a delegated property cannot declare a get/set accessor with a body",
                    ),
                ],
            ));
        }
        if has_modifier(node, "const") {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static("a 'const' property cannot be delegated"),
                ],
            ));
        }
        if annotations_of(node).any(|a| annotation_name(&a).as_deref() == Some("Volatile")) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name.clone(),
                    SmolStr::new_static("a delegated property cannot be marked '@Volatile'"),
                ],
            ));
        }
        if name.as_str() == "_" {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KDelegatedPropertyDeclarationError,
                range,
                [
                    name,
                    SmolStr::new_static("a delegated property must have a name other than '_'"),
                ],
            ));
        }
    }
}

// ── K16004 KDelegateAnnotationTargetHasNoDelegate ────────────────────────────

/// K16004 — a property annotation carries the `@delegate:` use-site target, but
/// the property has no `by` clause for it to attach to. Pure CST: the presence
/// of the `delegate:` target token plus the absence of a `KT_PROPERTY_DELEGATE`
/// sibling.
pub struct KotlinDelegateAnnotationTargetCheck;

impl SemanticCheck for KotlinDelegateAnnotationTargetCheck {
    fn name(&self) -> &'static str {
        "KotlinDelegateAnnotationTargetCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDelegateAnnotationTargetHasNoDelegate]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinDelegateAnnotationTargetVisitor)
    }
}

struct KotlinDelegateAnnotationTargetVisitor;

impl SemanticVisitor for KotlinDelegateAnnotationTargetVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if property_delegate(node).is_some() {
            return;
        }
        let Some(name) = decl_name(node) else {
            return;
        };
        for annotation in annotations_of(node) {
            if annotation_use_site_target(&annotation).as_deref() == Some("delegate") {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegateAnnotationTargetHasNoDelegate,
                    annotation.text_range(),
                    [name.clone()],
                ));
            }
        }
    }
}
