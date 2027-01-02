// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegated-property declaration-shape checks (theme `EK16`, delegation).
//!
//! The declaration facets (`K16003`, `K16008`–`K16013`) read the syntax and
//! modifiers of member, top-level and local properties. The annotation facets
//! (`K16004`, `K16012`) also resolve the annotation written. The
//! `getValue`/`setValue`/`provideDelegate` operator contract (`K16006`,
//! `K16007`, `K16014`–`K16017`) is a by-product of inference in `vlie-inference-bodies`.

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::modifiers::{has_modifier, is_expect};
use super::receivers::decl_name;
use super::redeclaration::is_unnamed_property;

/// The property's own `KT_PROPERTY_DELEGATE` child, if it has one.
fn property_delegate(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE)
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
    (second.kind() == SyntaxKind::COLON)
        .then(|| SmolStr::new(vlie_parse_queries::identifier_name(first.text())))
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
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_WHEN_SUBJECT => {
                return false;
            }
            _ => {}
        }
    }
    false
}

/// The type an annotation entry resolves to in its own lexical scope.
fn annotation_type<'db>(cx: &SemanticContext<'db>, entry: &SyntaxNode) -> Option<TypeId<'db>> {
    let annotation = vlie_item_tree::kotlin_annotation_entry(entry)?;
    let type_ref = TypeRef::Named {
        qualifier: annotation.qualifier.unwrap_or_default(),
        name: annotation.name,
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    cx.resolve_type_ref_at(entry, &type_ref)
}

/// The `KT_ANNOTATION_ENTRY` children of `annotation`, one per annotation of a
/// `@[A B]` group.
fn annotation_entries(annotation: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + '_ {
    annotation
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
}

/// Whether `entry` names the `Volatile` annotation of the standard library,
/// under either of its names.
fn is_volatile(cx: &SemanticContext<'_>, entry: &SyntaxNode) -> bool {
    annotation_type(cx, entry).is_some_and(|annotation| {
        let fqn = annotation.fqn(cx.db());
        matches!(fqn.package.as_str(), "kotlin.jvm" | "kotlin.concurrent")
            && fqn.class_path.len() == 1
            && fqn.class_path[0].as_str() == "Volatile"
    })
}

/// Whether `node` is a property of a function or lambda body or a `when`
/// subject. A class's own property, a constructor's included, isn't,
/// wherever the class is.
fn is_local(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .map(|ancestor| ancestor.kind())
        .take_while(|&kind| {
            !matches!(
                kind,
                SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        })
        .any(|kind| {
            matches!(
                kind,
                SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_WHEN_SUBJECT
            )
        })
}

/// Where kotlinc reports on an annotation: the whole `@A`, or one entry of a
/// `@[A B]` group.
fn entry_range(annotation: &SyntaxNode, entry: &SyntaxNode) -> rowan::TextRange {
    let grouped = annotation
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::L_BRACKET);
    if grouped {
        entry.text_range()
    } else {
        annotation.text_range()
    }
}

// ── K16003, K16008–K16013 delegated property declaration shape ──────────────

/// K16003, K16008–K16013 — a delegated property's own declaration shape
/// violates the delegate contract, each condition under its own code: declared
/// in an interface, `abstract`, `expect` (directly or through a declaration
/// around it), carrying a custom accessor with a body, `@Volatile`, `const`, or
/// a local named `_`. Only `@Volatile` needs resolution.
pub struct KotlinDelegatedPropertyDeclarationCheck;

impl SemanticCheck for KotlinDelegatedPropertyDeclarationCheck {
    fn name(&self) -> &'static str {
        "KotlinDelegatedPropertyDeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KDelegatedPropertyInInterface,
            DiagnosticKind::KAbstractDelegatedProperty,
            DiagnosticKind::KExpectedDelegatedProperty,
            DiagnosticKind::KAccessorForDelegatedProperty,
            DiagnosticKind::KConstDelegatedProperty,
            DiagnosticKind::KVolatileDelegatedProperty,
            DiagnosticKind::KUnnamedDelegatedProperty,
        ]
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

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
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
        let mut report = |kind: DiagnosticKind| {
            out.push(Diagnostic::with_args(kind, range, [name.clone()]));
        };
        if enclosing_class_is_interface(node) {
            report(DiagnosticKind::KDelegatedPropertyInInterface);
        }
        if has_modifier(node, "abstract") {
            report(DiagnosticKind::KAbstractDelegatedProperty);
        }
        if is_expect(node) {
            report(DiagnosticKind::KExpectedDelegatedProperty);
        }
        if has_accessor_with_body(node) {
            report(DiagnosticKind::KAccessorForDelegatedProperty);
        }
        if has_modifier(node, "const") {
            report(DiagnosticKind::KConstDelegatedProperty);
        }
        // A member, and a top-level property outside a script, keeps `_` as
        // its name, which kotlinc rejects as a reserved one. A `when`
        // subject can't be delegated at all.
        let is_subject = node
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::KT_WHEN_SUBJECT);
        if !is_subject
            && (is_local(node) || cx.language() == Language::KotlinScript)
            && is_unnamed_property(node)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KUnnamedDelegatedProperty,
                range,
            ));
        }
        // kotlinc reports this one on the annotation itself. An accessor or
        // the property alone holds no state that `@Volatile` could mark.
        for annotation in annotations_of(node) {
            let target = annotation_use_site_target(&annotation);
            if !matches!(target.as_deref(), None | Some("field" | "delegate")) {
                continue;
            }
            for entry in annotation_entries(&annotation) {
                if is_volatile(cx, &entry) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KVolatileDelegatedProperty,
                        entry_range(&annotation, &entry),
                        [name.clone()],
                    ));
                }
            }
        }
    }
}

// ── K16004 KDelegateAnnotationTargetHasNoDelegate ────────────────────────────

/// K16004 — a member or top-level property, a constructor's `val` or `var`
/// included, has an annotation with the `@delegate:` use-site target but no
/// `by` clause for it to attach to. An annotation that doesn't resolve is
/// silent.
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
        &[SyntaxKind::KT_PROPERTY_DECL, SyntaxKind::KT_CLASS_PARAM]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let is_property = node.kind() == SyntaxKind::KT_PROPERTY_DECL
            || node
                .children_with_tokens()
                .any(|c| matches!(c.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW));
        if !is_property || is_local(node) || property_delegate(node).is_some() {
            return;
        }
        let Some(name) = decl_name(node) else {
            return;
        };
        for annotation in annotations_of(node) {
            if annotation_use_site_target(&annotation).as_deref() != Some("delegate") {
                continue;
            }
            for entry in annotation_entries(&annotation) {
                if annotation_type(cx, &entry).is_some() {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KDelegateAnnotationTargetHasNoDelegate,
                        entry_range(&annotation, &entry),
                        [name.clone()],
                    ));
                }
            }
        }
    }
}
