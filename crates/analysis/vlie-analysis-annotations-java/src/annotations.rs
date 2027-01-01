// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation semantic checks (theme `EJ15`).
//!
//! Rules over the resolved annotation type. Ranges come from the CST
//! (`cx.cst_root()`), which the diet item tree does not carry.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::ast::java::{AnnotatedDeclarations, Annotation, modifier_annotations};
use vlie_parse_queries::positioning::declaration_header;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::{DeclOrigin, TypeId, WellKnownAnnotation, WellKnownType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::declaration_place;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The element methods (`METHOD_DECL`) declared directly in an `@interface`
/// body node.
fn annotation_elements(annotation_decl: &SyntaxNode) -> Vec<SyntaxNode> {
    annotation_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .collect()
}

/// The `NAME` identifier of a member declaration node.
fn member_name(method: &SyntaxNode) -> Option<SmolStr> {
    let name = method.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The dotted segments of an annotation use's *type* name, in source order:
/// `@a.b.Foo` → `["a", "b", "Foo"]`.
///
/// `parse_annotation` emits one `NAME_REF` per segment as a direct child of the
/// `ANNOTATION` node, with `DOT` tokens between them — a flat sequence, not one
/// `NAME_REF` holding every `IDENT`. Reading only the first of those children
/// therefore yields the *qualifier's* first segment rather than the annotation
/// type: `@Advice.OnMethodEnter` read as `Advice`, which is the class holding
/// the annotation and not an annotation at all.
///
/// Collection stops at `L_PAREN` so an argument name can never be mistaken for
/// a segment. `parse_annotation_elements` already wraps arguments in
/// `ANNOTATION_ELEM`, so they are not direct children today; stopping at the
/// paren keeps that independent of how arguments are shaped later.
///
/// An annotation on an unnamed pattern, as in `R(@A _)`, names nothing: javac
/// discards it unresolved, so no check in this module sees a type there.
fn annotation_type_segments(node: &SyntaxNode) -> Vec<SmolStr> {
    let mut segments = Vec::new();
    let on_unnamed_pattern = node
        .parent()
        .filter(|list| list.kind() == SyntaxKind::MODIFIER_LIST)
        .and_then(|list| list.parent())
        .is_some_and(|owner| owner.kind() == SyntaxKind::UNNAMED_PATTERN);
    if on_unnamed_pattern {
        return segments;
    }
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = n
                    .descendants_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                {
                    segments.push(SmolStr::new(ident.text()));
                }
            }
            _ => {}
        }
    }
    segments
}

/// The simple name of an annotation use `@a.b.Foo` → `Foo`, for messages and
/// for the by-name comparisons (`Target`, `Repeatable`) below.
fn annotation_type_name(node: &SyntaxNode) -> Option<SmolStr> {
    annotation_type_segments(node).pop()
}

/// The annotation's whole type reference, qualifier included — `@Outer.Marker`
/// → qualifier `[Outer]`, name `Marker`.
///
/// JLS §9.7: an annotation's name is a *TypeName*, which may be qualified, and
/// it is the whole name that has to resolve. Resolving only the simple name
/// would not do: a nested annotation is not in scope unqualified, so
/// `@Outer.Marker` would find nothing (silent, and no longer able to report a
/// real wrong-kind use) or, worse, some unrelated type of the same name.
///
/// Resolve the result with [`SemanticContext::resolve_type_ref_at`], never the
/// raw file import map: an annotation use is a name written inside a class
/// body, so JLS §6.5.5.1 puts the enclosing classes' member types ahead of the
/// package and the imports. Going through the file scope alone made a nested
/// `@interface` invisible where it is in scope unqualified, and — when some
/// unrelated top-level type shared its simple name — bound the use to that type
/// instead and reported a phantom J15005.
pub fn annotation_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    let mut segments = annotation_type_segments(node);
    let name = segments.pop()?;
    Some(TypeRef::named(
        segments
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}

/// The range an error about an annotation use covers: the whole annotation
/// from its `@` through its arguments, where javac reports it at the `@`
/// (ADR-0531). The diagnostic layer trims the trivia the tree attaches ahead
/// of the `@`.
fn annotation_range(node: &SyntaxNode) -> rowan::TextRange {
    node.text_range()
}

// ── J15009 / J15010 / J15014 / J15015 annotation interface declarations ──

/// The rules on an annotation interface's own declaration (JLS 9.6): it is
/// declared as a member or top-level type (J15009), takes no type
/// parameters (J15010), gives each element a permitted type (J15014) and
/// names no element like a public method of `Object` or `Annotation`
/// (J15015). An element type that doesn't resolve is skipped.
pub struct AnnotationDeclarationCheck;

impl SemanticCheck for AnnotationDeclarationCheck {
    fn name(&self) -> &'static str {
        "AnnotationDeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::LocalAnnotationInterface,
            DiagnosticKind::AnnotationInterfaceTypeParameters,
            DiagnosticKind::InvalidAnnotationMemberType,
            DiagnosticKind::AnnotationMemberClash,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationDeclarationVisitor)
    }
}

struct AnnotationDeclarationVisitor;

impl SemanticVisitor for AnnotationDeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.parent().is_some_and(|p| p.kind() == SyntaxKind::BLOCK) {
            out.push(Diagnostic::new(
                DiagnosticKind::LocalAnnotationInterface,
                declaration_header(node),
            ));
        }
        if let Some(params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::AnnotationInterfaceTypeParameters,
                params.text_range(),
            ));
        }
        for element in annotation_elements(node) {
            let Some(name) = member_name(&element) else {
                continue;
            };
            let at = element
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .map_or_else(|| element.text_range(), |n| n.text_range());
            let has_params = element
                .children()
                .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                .is_some_and(|pl| pl.children().any(|c| c.kind() == SyntaxKind::PARAM));
            if !has_params && matches!(name.as_str(), "hashCode" | "toString" | "annotationType") {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnnotationMemberClash,
                    at,
                    [name, SmolStr::new_inline("Annotation")],
                ));
                continue;
            }
            // The element's type is the construct at fault, where javac
            // reports it.
            if let Some(ty) = element_return_type(&element)
                && element_type_invalid(cx, &ty)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidAnnotationMemberType,
                    ty.text_range(),
                    [name],
                ));
            }
        }
    }
}

/// The type an annotation element declares.
fn element_return_type(element: &SyntaxNode) -> Option<SyntaxNode> {
    element.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })
}

/// Whether `ty`, an annotation element's declared type, is one JLS 9.6.1
/// forbids: none of a primitive, `String`, `Class`, an enum, an annotation
/// interface, or a one-dimensional array of one of them. A type that doesn't
/// resolve is left to J06007.
fn element_type_invalid(cx: &SemanticContext<'_>, ty: &SyntaxNode) -> bool {
    let component = if ty.kind() == SyntaxKind::ARRAY_TYPE {
        // `int[][]` is one array type holding two bracket pairs.
        let dimensions = ty
            .descendants_with_tokens()
            .filter(|e| e.kind() == SyntaxKind::L_BRACKET)
            .filter(|e| {
                !e.parent()
                    .into_iter()
                    .flat_map(|p| p.ancestors())
                    .take_while(|a| a != ty)
                    .any(|a| a.kind() == SyntaxKind::TYPE_ARG_LIST)
            })
            .count();
        if dimensions > 1 {
            return true;
        }
        let Some(inner) = ty.children().find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
            )
        }) else {
            return false;
        };
        if inner.kind() == SyntaxKind::ARRAY_TYPE {
            return true;
        }
        inner
    } else {
        ty.clone()
    };
    if component.kind() == SyntaxKind::PRIMITIVE_TYPE {
        return false;
    }
    let type_ref = vlie_item_tree::java_type_ref(&component);
    let Some(tid) = cx.resolve_type_ref_at(&component, &type_ref) else {
        return false;
    };
    let fqn = tid.fqn(cx.db());
    if fqn.is(WellKnownType::JavaLangString) || fqn.is(WellKnownType::JavaLangClass) {
        return false;
    }
    !matches!(
        cx.type_decl(tid).kind(cx.db()),
        DeclKind::Enum | DeclKind::AnnotationDecl | DeclKind::Error
    )
}

// ── J15012 / J15013 annotation uses ──────────────────────────────────────

/// The rules on one annotation use (JLS 9.7.1, 9.6.4.1): no element is
/// given two values (J15012), and `@Target` lists no element kind twice
/// (J15013).
pub struct AnnotationUseCheck;

impl SemanticCheck for AnnotationUseCheck {
    fn name(&self) -> &'static str {
        "AnnotationUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateAnnotationMemberValue,
            DiagnosticKind::RepeatedAnnotationTarget,
            DiagnosticKind::InvalidFunctionalInterfaceAnnotation,
            DiagnosticKind::UnresolvedTypeRef,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationUseVisitor)
    }
}

struct AnnotationUseVisitor;

impl SemanticVisitor for AnnotationUseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if let Some(diagnostic) = unresolved_annotation_type(node, cx) {
            out.push(diagnostic);
        }
        if let Some(diagnostic) = misplaced_functional_interface(node, cx) {
            out.push(diagnostic);
        }
        let supplied = supplied_elements(node);
        let mut names = rustc_hash::FxHashSet::default();
        for (element, name) in &supplied {
            if !names.insert(name) {
                let at = element
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME_REF)
                    .map_or_else(|| element.text_range(), |n| n.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::DuplicateAnnotationMemberValue,
                    at,
                    [name.clone()],
                ));
            }
        }
        if annotation_type_name(node).as_deref() != Some("Target") {
            return;
        }
        let Some((value, _)) = supplied.iter().find(|(_, name)| name == "value") else {
            return;
        };
        let has_eq = value
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::EQ);
        let mut seen = rustc_hash::FxHashSet::default();
        for expr in value
            .children()
            .skip(usize::from(has_eq))
            .filter(|c| c.kind() != SyntaxKind::ANNOTATION)
        {
            let Some(last) = expr
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .last()
            else {
                continue;
            };
            if !seen.insert(SmolStr::new(last.text())) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::RepeatedAnnotationTarget,
                    expr.text_range(),
                    [SmolStr::new(last.text())],
                ));
            }
        }
    }
}

/// Whether javac attributes `annotation`, its type and its element values:
/// an annotation on a declaration, on a type parameter and on any type use
/// (JLS 9.7.4), wherever it stands. One that error recovery wrapped, as the
/// dangling `@Bar }` of a body, isn't attributed.
pub(super) fn attributed_by_javac(annotation: &SyntaxNode) -> bool {
    annotation.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::MODIFIER_LIST
                | SyntaxKind::TYPE_PARAM
                | SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::DIMENSIONS
        )
    }) && !annotation
        .ancestors()
        .any(|a| a.kind() == SyntaxKind::ERROR)
}

/// J06007 for an annotation whose simple type name resolves to no type, which
/// javac reports as `cant.resolve.location` at the name. A qualified name is
/// left to the other checks of this module, which resolve the whole name.
fn unresolved_annotation_type(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<Diagnostic> {
    if !attributed_by_javac(node) {
        return None;
    }
    let reference = annotation_type_ref(node)?;
    let TypeRef::Named {
        qualifier, name, ..
    } = &reference
    else {
        return None;
    };
    if !qualifier.is_empty() || cx.resolve_type_ref_at(node, &reference).is_some() {
        return None;
    }
    let at = node
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME_REF)?
        .descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?
        .text_range();
    Some(Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        at,
        [SmolStr::new(name.as_str())],
    ))
}

/// J15011: `@FunctionalInterface` on a type declaration that is no
/// functional interface (JLS 9.6.4.9), a class, an enum, a record, an
/// annotation interface or an interface without exactly one abstract
/// method. Reported at the annotation, and only where the hierarchy can be
/// read.
fn misplaced_functional_interface(
    annotation: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> Option<Diagnostic> {
    if annotation_type_name(annotation).as_deref() != Some("FunctionalInterface") {
        return None;
    }
    let tid = cx.resolve_type_ref_at(annotation, &annotation_type_ref(annotation)?)?;
    if !tid
        .fqn(cx.db())
        .is_annotation(WellKnownAnnotation::FunctionalInterface)
    {
        return None;
    }
    let decl = annotation
        .ancestors()
        .skip(1)
        .find(|a| a.kind() != SyntaxKind::MODIFIER_LIST)?;
    if !matches!(
        decl.kind(),
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    ) {
        return None;
    }
    let name = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    let declared = vlie_analysis_semantic_context::semantic::common::declared_class(cx, &decl)?;
    if vlie_inference_bodies::is_functional_interface(cx.db(), cx.view(), declared)? {
        return None;
    }
    Some(Diagnostic::with_args(
        DiagnosticKind::InvalidFunctionalInterfaceAnnotation,
        annotation.text_range(),
        [SmolStr::new(name.text())],
    ))
}

// ── J15005 NotAnAnnotationType ───────────────────────────────────────────

/// J15005 — `@X` where `X` resolves to a type that is not an annotation
/// interface (`@interface`). Silent when `X` does not resolve (e.g. a stdlib
/// annotation absent from the gold harness), so only a genuinely wrong-kind
/// local type is flagged.
pub struct NotAnAnnotationTypeCheck;

impl SemanticCheck for NotAnAnnotationTypeCheck {
    fn name(&self) -> &'static str {
        "NotAnAnnotationTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NotAnAnnotationType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NotAnAnnotationTypeVisitor)
    }
}

// ── J15007 InvalidAnnotationElementShape ─────────────────────────────────

/// J15007 — an `@interface` element that declares formal parameters, type
/// parameters, or a `throws` clause. The member-clash facet (an element named
/// like an `Object` method) is not covered here.
pub struct AnnotationElementShapeCheck;

impl SemanticCheck for AnnotationElementShapeCheck {
    fn name(&self) -> &'static str {
        "AnnotationElementShapeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InvalidAnnotationElementShape]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationElementShapeVisitor)
    }
}

struct AnnotationElementShapeVisitor;

impl SemanticVisitor for AnnotationElementShapeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for method in annotation_elements(node) {
            let has_params = method
                .children()
                .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                .is_some_and(|pl| pl.children().any(|c| c.kind() == SyntaxKind::PARAM));
            let has_type_params = method
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST);
            let has_throws = method
                .children()
                .any(|c| c.kind() == SyntaxKind::THROWS_LIST);
            if has_params || has_type_params || has_throws {
                let name = member_name(&method).unwrap_or_else(|| SmolStr::new_inline("value"));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidAnnotationElementShape,
                    method.text_range(),
                    [name],
                ));
            }
        }
    }
}

// ── J15001 CyclicAnnotationElement ───────────────────────────────────────

/// J15001 — an annotation element whose type reaches back to the enclosing
/// annotation type, directly or through a mutually-referencing annotation.
pub struct CyclicAnnotationElementCheck;

impl SemanticCheck for CyclicAnnotationElementCheck {
    fn name(&self) -> &'static str {
        "CyclicAnnotationElementCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::CyclicAnnotationElement]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CyclicAnnotationElementVisitor)
    }
}

struct CyclicAnnotationElementVisitor;

impl CyclicAnnotationElementVisitor {
    /// Whether the annotation `tid`'s element closure reaches `start`, with
    /// the annotation types on the way in `path` when it does. `seen` guards
    /// against cycles that do not involve `start`.
    fn reaches<'db>(
        cx: &SemanticContext<'db>,
        start: TypeId<'db>,
        tid: TypeId<'db>,
        path: &mut Vec<TypeId<'db>>,
    ) -> bool {
        // Keep the path length on each pending edge. Truncating to that
        // depth on entry restores the caller's path without recursion.
        let mut seen = rustc_hash::FxHashSet::default();
        let mut pending = vec![(tid, 0)];
        while let Some((owner, depth)) = pending.pop() {
            path.truncate(depth);
            if owner == start {
                return true;
            }
            if !seen.insert(owner) || cx.type_decl(owner).kind(cx.db()) != DeclKind::AnnotationDecl
            {
                continue;
            }
            let Some(ann) = find_annotation_decl(cx, owner) else {
                continue;
            };
            path.push(owner);
            // Resolve in the annotation's own file. Reverse the pushes so
            // the first declared edge still decides the diagnostic.
            for method in annotation_elements(&ann).into_iter().rev() {
                let Some(ret) = method
                    .children()
                    .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                else {
                    continue;
                };
                if let Some(next) = vlie_name_resolution::resolve_type_ref_in_class_in(
                    cx.db(),
                    cx.view(),
                    owner,
                    &vlie_item_tree::java_type_ref(&ret),
                ) {
                    pending.push((next, path.len()));
                }
            }
        }
        false
    }
}

impl SemanticVisitor for CyclicAnnotationElementVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // The start is the declaration itself. Element types are resolved
        // in the scope where their names are written (JLS 6.5.5.1).
        let Some(start) =
            vlie_analysis_semantic_context::semantic::common::declared_class(cx, node)
        else {
            return;
        };
        for method in annotation_elements(node) {
            let Some(ret) = method
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            else {
                continue;
            };
            let type_ref = vlie_item_tree::java_type_ref(&ret);
            let Some(elem_tid) = cx.resolve_type_ref_at(&ret, &type_ref) else {
                continue;
            };
            let mut cycle = Vec::new();
            if elem_tid == start
                || CyclicAnnotationElementVisitor::reaches(cx, start, elem_tid, &mut cycle)
            {
                // javac reports a cycle once, at the first element of the
                // annotation type it reads first, so a cycle reports at its
                // first type by file and position (REQ-4850).
                let own = declaration_place(cx, start);
                if cycle
                    .iter()
                    .filter_map(|&member| declaration_place(cx, member))
                    .any(|place| Some(place) < own)
                {
                    return;
                }
                let elem_name =
                    member_name(&method).unwrap_or_else(|| SmolStr::new_inline("value"));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::CyclicAnnotationElement,
                    declaration_header(&method),
                    [elem_name],
                ));
                return;
            }
        }
    }
}

// ── J15003 AnnotationMissingElementValue ─────────────────────────────────

/// J15003 — an annotation use `@X(...)` that omits a required element of `X`
/// (an element with no `default`). Silent when `X` does not resolve to a local
/// annotation type, so stdlib annotations absent from the harness are skipped.
pub struct AnnotationMissingElementCheck;

impl SemanticCheck for AnnotationMissingElementCheck {
    fn name(&self) -> &'static str {
        "AnnotationMissingElementCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnnotationMissingElementValue]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationMissingElementVisitor)
    }
}

struct AnnotationMissingElementVisitor;

/// The `IDENT` text of a `NAME_REF` node.
pub(super) fn nameref_ident(nr: &SyntaxNode) -> Option<SmolStr> {
    nr.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The elements an annotation use supplies, each with its name: a named
/// `elem = value` pair supplies `elem`; a bare value supplies the implicit
/// `value` where it stands alone, and nothing beside other elements
/// (JLS 9.7.3).
fn supplied_elements(ann: &SyntaxNode) -> Vec<(SyntaxNode, SmolStr)> {
    let elements = || {
        ann.children()
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
    };
    let alone = elements().nth(1).is_none();
    elements()
        .filter_map(|elem| {
            let has_eq = elem
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::EQ);
            let name = if has_eq {
                elem.children()
                    .find(|c| c.kind() == SyntaxKind::NAME_REF)
                    .and_then(|nr| nameref_ident(&nr))
                    .unwrap_or_else(|| SmolStr::new_inline("value"))
            } else {
                alone.then(|| SmolStr::new_inline("value"))?
            };
            Some((elem, name))
        })
        .collect()
}

/// Locate the `ANNOTATION_DECL` node that defines annotation type `tid` in its
/// own source file.
fn find_annotation_decl<'db>(cx: &SemanticContext<'db>, tid: TypeId<'db>) -> Option<SyntaxNode> {
    annotation_decl_node(cx.db(), tid)
}

/// The `@interface` declaration of the source annotation interface `tid`,
/// or `None` for one a class file declares.
fn annotation_decl_node(db: &dyn vlie_salsa::Db, tid: TypeId<'_>) -> Option<SyntaxNode> {
    let DeclOrigin::Source(file_id) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file_id)?;
    let root = vlie_parse_queries::queries::full_cst(db, sf).cst();
    // Match the declaration's whole class path, not one segment of it. Reading
    // `class_path.first()` asked for the *outermost* enclosing type's name, so
    // a nested `@interface` (`Outer.Marker`, class path `[Outer, Marker]`)
    // looked for an `ANNOTATION_DECL` named `Outer` and found nothing — every
    // check that needs the declaration (J15002's `@Target`, J15003, J15004,
    // J15006's `@Repeatable`) then bailed silently on nested annotation types.
    // Comparing only the last segment would find it, but would pick either of
    // `A.Marker`/`B.Marker` in one file; `enclosing_class_path` is the same
    // outermost-first shape as the FQN's class path, so compare them whole.
    let want = tid.fqn(db).class_path;
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION_DECL)
        .find(|n| {
            vlie_analysis_semantic_context::semantic::enclosing_class_path(db, file_id, n)
                .iter()
                .map(|s| s.as_str())
                .eq(want.iter().map(|n| n.as_str()))
        })
}

/// Whether the annotation interface `tid` may annotate a declaration of
/// `ElementType` `element`, by its `@Target` as its `@interface` or its
/// class file states it; no `@Target` admits every declaration context
/// (JLS 9.6.4.1). `None` when its declaration can't be read.
pub fn annotation_applies_to(
    db: &dyn vlie_salsa::Db,
    tid: TypeId<'_>,
    element: &str,
) -> Option<bool> {
    let targets: Option<FxHashSet<String>> = match tid.origin(db) {
        DeclOrigin::Source(_) => target_element_types(&annotation_decl_node(db, tid)?),
        _ => vlie_declaration_index::type_decl(db, tid)
            .class_file_targets(db)
            .map(|targets| targets.iter().map(|t| t.to_string()).collect()),
    };
    Some(targets.is_none_or(|targets| targets.contains(element)))
}

impl SemanticVisitor for AnnotationMissingElementVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        let Some(tid) = annotation_type_ref(node).and_then(|r| cx.resolve_type_ref_at(node, &r))
        else {
            return;
        };
        if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
            return;
        }
        let Some(ann_decl) = find_annotation_decl(cx, tid) else {
            return;
        };
        // Required elements: element methods lacking a `default` clause.
        let required: Vec<SmolStr> = annotation_elements(&ann_decl)
            .iter()
            .filter(|m| {
                !m.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .any(|t| t.kind() == SyntaxKind::DEFAULT_KW)
            })
            .filter_map(member_name)
            .collect();
        if required.is_empty() {
            return;
        }
        let supplied: rustc_hash::FxHashSet<_> = supplied_elements(node)
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        // javac reports every missing element in one diagnostic, under its
        // plural key when there are several.
        let missing: Vec<&str> = required
            .iter()
            .filter(|elem| !supplied.contains(*elem))
            .map(SmolStr::as_str)
            .collect();
        if missing.is_empty() {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::AnnotationMissingElementValue,
            annotation_range(node),
            [name, SmolStr::new(missing.join(", "))],
        ));
    }
}

struct NotAnAnnotationTypeVisitor;

impl SemanticVisitor for NotAnAnnotationTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        let Some(tid) = annotation_type_ref(node).and_then(|r| cx.resolve_type_ref_at(node, &r))
        else {
            return;
        };
        if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
            let range = annotation_range(node);
            out.push(Diagnostic::with_args(
                DiagnosticKind::NotAnAnnotationType,
                range,
                [name],
            ));
        }
    }
}

// ── J15002 AnnotationNotApplicable ───────────────────────────────────────

/// The `java.lang.annotation.ElementType` constant names, matched by simple name
/// wherever they appear in a `@Target({...})` list (qualified, imported, or bare).
const ELEMENT_TYPES: &[&str] = &[
    "TYPE",
    "FIELD",
    "METHOD",
    "PARAMETER",
    "CONSTRUCTOR",
    "LOCAL_VARIABLE",
    "ANNOTATION_TYPE",
    "PACKAGE",
    "TYPE_PARAMETER",
    "TYPE_USE",
    "MODULE",
    "RECORD_COMPONENT",
];

/// The `ElementType` constants listed by an `@interface`'s `@Target`
/// meta-annotation. `None` when the type declares no `@Target` (unrestricted —
/// nothing to check). Extracted by simple name from the `@Target` argument
/// tokens, so it works whether the constants are written `ElementType.METHOD`,
/// imported bare (`METHOD`), or fully qualified.
fn target_element_types(annotation_decl: &SyntaxNode) -> Option<FxHashSet<String>> {
    let modifiers = annotation_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)?;
    let target = modifiers
        .children()
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
        .find(|a| annotation_type_name(a).as_deref() == Some("Target"))?;
    let set: FxHashSet<String> = target
        .descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .filter(|t| ELEMENT_TYPES.contains(&t.text()))
        .map(|t| t.text().to_string())
        .collect();
    if set.is_empty() { None } else { Some(set) }
}

/// The declaration that the node `annotation` annotates.
fn annotated_declaration(
    declarations: &mut AnnotatedDeclarations,
    annotation: &SyntaxNode,
) -> Option<SyntaxNode> {
    declarations.annotated_by(&Annotation::cast(annotation.clone())?)
}

/// The `ElementType` of `declaration`, which an annotation annotates
/// (JLS 9.6.4.1), or `None` for one that no annotation interface can name.
fn element_type(declaration: &SyntaxNode) -> Option<&'static str> {
    match declaration.kind() {
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL => Some("TYPE"),
        SyntaxKind::ANNOTATION_DECL => Some("ANNOTATION_TYPE"),
        SyntaxKind::METHOD_DECL => Some("METHOD"),
        SyntaxKind::CONSTRUCTOR_DECL => Some("CONSTRUCTOR"),
        // An enum constant declares a field of its enum (JLS 8.9.1).
        SyntaxKind::FIELD_DECL | SyntaxKind::ENUM_CONSTANT => Some("FIELD"),
        // A catch clause declares an exception parameter, which shares the
        // formal parameter's context.
        SyntaxKind::PARAM | SyntaxKind::CATCH_CLAUSE => Some("PARAMETER"),
        // A resource and a basic `for` initializer are local variable
        // declarations, and an enhanced `for` declares a local variable too.
        SyntaxKind::LOCAL_VAR_DECL | SyntaxKind::FOR_EACH_STMT => Some("LOCAL_VARIABLE"),
        // A type pattern declares a local variable (JLS 14.30.1). One that
        // declares nothing, as in `o instanceof final @A String`, has its
        // annotations on the type; javac drops an unnamed pattern's
        // annotations unchecked, and a record pattern's are an error of
        // their own.
        SyntaxKind::TYPE_PATTERN
            if declaration.children().any(|c| c.kind() == SyntaxKind::NAME) =>
        {
            Some("LOCAL_VARIABLE")
        }
        SyntaxKind::TYPE_PARAM => Some("TYPE_PARAMETER"),
        SyntaxKind::RECORD_COMPONENT => Some("RECORD_COMPONENT"),
        SyntaxKind::PACKAGE_DECL => Some("PACKAGE"),
        SyntaxKind::MODULE_DECL => Some("MODULE"),
        _ => None,
    }
}

/// Whether an annotation whose `@Target` allows `targets` may appear on an
/// element of kind `element`.
fn target_applicable(element: &str, targets: &FxHashSet<String>) -> bool {
    match element {
        // A plain type declaration needs `TYPE`.
        "TYPE" => targets.contains("TYPE"),
        // An `@interface` accepts either `TYPE` or the narrower `ANNOTATION_TYPE`.
        "ANNOTATION_TYPE" => targets.contains("TYPE") || targets.contains("ANNOTATION_TYPE"),
        // A record component's annotation also lands on the field, the
        // accessor and the canonical constructor's parameter it implies, so
        // any of those targets admits it (JLS 8.10.3, 9.7.4).
        "RECORD_COMPONENT" => ["RECORD_COMPONENT", "FIELD", "METHOD", "PARAMETER"]
            .iter()
            .any(|t| targets.contains(*t)),
        other => targets.contains(other),
    }
}

/// J15002 — an annotation applied to a declaration kind its `@Target` forbids.
/// Sound and Java-only: it fires only for a **local `@interface`** with an
/// explicit `@Target` (JDK annotations' `@Target` is not in the bytecode stub),
/// skips when the target list includes `TYPE_USE` (those annotations appear in
/// too many positions to classify structurally), and skips any use context it
/// cannot classify.
pub struct AnnotationTargetCheck;

impl SemanticCheck for AnnotationTargetCheck {
    fn name(&self) -> &'static str {
        "AnnotationTargetCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnnotationNotApplicable]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationTargetVisitor::default())
    }
}

#[derive(Default)]
struct AnnotationTargetVisitor {
    declarations: AnnotatedDeclarations,
}

impl SemanticVisitor for AnnotationTargetVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        // Must resolve to a genuine annotation type.
        let Some(tid) = annotation_type_ref(node).and_then(|r| cx.resolve_type_ref_at(node, &r))
        else {
            return;
        };
        if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
            return;
        }
        // Read its `@Target` from the `@interface`'s own declaration.
        let Some(decl) = find_annotation_decl(cx, tid) else {
            return;
        };
        let Some(targets) = target_element_types(&decl) else {
            return; // no @Target → unrestricted
        };
        if targets.contains("TYPE_USE") {
            return; // type-use annotations appear in too many positions to classify
        }
        let declaration = annotated_declaration(&mut self.declarations, node);
        let Some(element) = declaration.as_ref().and_then(element_type) else {
            return;
        };
        if !target_applicable(element, &targets) {
            let range = annotation_range(node);
            out.push(Diagnostic::with_args(
                DiagnosticKind::AnnotationNotApplicable,
                range,
                [name],
            ));
        }
    }
}

// ── J15040 / J15041 type annotations ─────────────────────────────────────

/// The rules on an annotation of a type (JLS 9.7.4): its interface must
/// apply in type contexts (J15040), and one written ahead of a declaration's
/// type `Outer.Inner`, where `Inner` is a static member of the type `Outer`,
/// would annotate `Outer`, which only scopes the name (J15041). Both need
/// the annotation interface declared in source, to read its `@Target`.
pub struct TypeAnnotationCheck;

impl SemanticCheck for TypeAnnotationCheck {
    fn name(&self) -> &'static str {
        "TypeAnnotationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::TypeAnnotationNotApplicable,
            DiagnosticKind::InadmissibleTypeAnnotation,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(TypeAnnotationVisitor::default())
    }
}

#[derive(Default)]
struct TypeAnnotationVisitor {
    declarations: AnnotatedDeclarations,
    /// The declarations whose first type-only annotation was visited.
    decided: FxHashSet<SyntaxNode>,
}

/// The source declaration of the annotation interface `annotation` names.
fn source_annotation_decl(cx: &SemanticContext<'_>, annotation: &SyntaxNode) -> Option<SyntaxNode> {
    let tid =
        annotation_type_ref(annotation).and_then(|r| cx.resolve_type_ref_at(annotation, &r))?;
    if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
        return None;
    }
    find_annotation_decl(cx, tid)
}

/// Whether `annotation`, a modifier of `decl`, is a type annotation only:
/// its interface applies in type contexts and not to `decl`'s kind.
fn only_type_annotation(
    cx: &SemanticContext<'_>,
    annotation: &SyntaxNode,
    decl: &SyntaxNode,
) -> bool {
    let Some(element) = element_type(decl) else {
        return false;
    };
    let Some(interface) = source_annotation_decl(cx, annotation) else {
        return false;
    };
    let targets = applicable_targets(&interface);
    targets.contains("TYPE_USE") && !target_applicable(element, &targets)
}

impl SemanticVisitor for TypeAnnotationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        let Some(parent) = node.parent() else {
            return;
        };
        if node.ancestors().any(|a| a.kind() == SyntaxKind::ERROR) {
            return;
        }
        if let Some(decl) = annotated_declaration(&mut self.declarations, node) {
            self.inadmissible(node, &decl, cx, out);
            return;
        }
        // An element value, an annotation element's default value, which
        // sits in its method's node after `default`, or a modifier of
        // something that declares nothing is no annotation of a type.
        if matches!(
            parent.kind(),
            SyntaxKind::ANNOTATION_ELEM
                | SyntaxKind::ANNOTATION
                | SyntaxKind::MODIFIER_LIST
                | SyntaxKind::METHOD_DECL
        ) {
            return;
        }
        let Some(decl) = source_annotation_decl(cx, node) else {
            return;
        };
        if !applicable_targets(&decl).contains("TYPE_USE") {
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeAnnotationNotApplicable,
                annotation_range(node),
                [name],
            ));
        }
    }
}

impl TypeAnnotationVisitor {
    /// J15041 for the first type-only annotation among `decl`'s modifiers,
    /// when `decl`'s type is `Outer.Inner` with `Inner` a static member of
    /// the type `Outer`.
    fn inadmissible(
        &mut self,
        node: &SyntaxNode,
        decl: &SyntaxNode,
        cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        if !matches!(
            decl.kind(),
            SyntaxKind::FIELD_DECL
                | SyntaxKind::METHOD_DECL
                | SyntaxKind::PARAM
                | SyntaxKind::LOCAL_VAR_DECL
        ) || self.decided.contains(decl)
            || !only_type_annotation(cx, node, decl)
        {
            return;
        }
        // The walk visits the modifiers of a declaration in source order.
        self.decided.insert(decl.clone());
        // An array's annotation applies to its element type (JLS 9.7.4).
        let is_type =
            |c: &SyntaxNode| matches!(c.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE);
        let element = std::iter::successors(decl.children().find(is_type), |ty| {
            (ty.kind() == SyntaxKind::ARRAY_TYPE)
                .then(|| ty.children().find(is_type))
                .flatten()
        })
        .last();
        let Some(ty) = element.filter(|ty| ty.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        // The annotation stands on the first segment. An annotation on a
        // later one leaves it there; type arguments before the last segment
        // name an inner class, whose outer class it may annotate.
        let parts: Vec<SyntaxNode> = ty.children().collect();
        let last_name = parts.iter().rposition(|c| c.kind() == SyntaxKind::NAME_REF);
        let parameterized_outer = parts.iter().enumerate().any(|(i, c)| {
            c.kind() == SyntaxKind::TYPE_ARG_LIST && last_name.is_none_or(|last| i < last)
        });
        if parameterized_outer {
            return;
        }
        let segments: Vec<SmolStr> = ty
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .filter_map(|n| nameref_ident(&n))
            .collect();
        let [qualifier @ .., inner] = segments.as_slice() else {
            return;
        };
        let Some((outer, outer_qualifier)) = qualifier.split_last() else {
            return;
        };
        let to_ref = |qualifier: &[SmolStr], name: &SmolStr| {
            TypeRef::named(
                qualifier
                    .iter()
                    .map(|s| Name::new(s.as_str()))
                    .collect::<Vec<_>>(),
                Name::new(name.as_str()),
            )
        };
        if cx
            .resolve_type_ref_at(decl, &to_ref(outer_qualifier, outer))
            .is_none()
        {
            return;
        }
        let Some(member) = cx.resolve_type_ref_at(decl, &to_ref(qualifier, inner)) else {
            return;
        };
        if cx.type_decl(member).is_inner_class(cx.db()) {
            return;
        }
        // javac reports it at the type the annotation would qualify, the
        // selection of `Inner` from `Outer` at its last `.`, or an annotated
        // `Inner` at its first annotation.
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::InadmissibleTypeAnnotation,
            annotation_range(node),
            [outer.clone(), inner.clone()],
        );
        let mut reported = None;
        for part in ty.children_with_tokens() {
            let after_dot = reported.is_some_and(|(_, kind)| kind == SyntaxKind::DOT);
            if part.kind() == SyntaxKind::DOT
                || (after_dot && part.kind() == SyntaxKind::ANNOTATION)
            {
                reported = Some((part.text_range().start(), part.kind()));
            }
        }
        out.push(match reported {
            Some((at, _)) => diagnostic.with_reported_at(at),
            None => diagnostic,
        });
    }
}

// ── J15006 InvalidRepeatableAnnotation ───────────────────────────────────

/// The annotations of one annotation interface declaration's modifier list.
fn meta_annotations(annotation_decl: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    annotation_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .into_iter()
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
}

/// The `@Repeatable` meta-annotation of an annotation interface declaration.
fn repeatable_annotation(annotation_decl: &SyntaxNode) -> Option<SyntaxNode> {
    meta_annotations(annotation_decl)
        .find(|a| annotation_type_name(a).as_deref() == Some("Repeatable"))
}

/// Whether an annotation interface declaration carries the meta-annotation
/// `simple`, such as `Documented`.
fn has_meta_annotation(annotation_decl: &SyntaxNode, simple: &str) -> bool {
    meta_annotations(annotation_decl).any(|a| annotation_type_name(&a).as_deref() == Some(simple))
}

/// An annotation interface's retention (JLS 9.6.4.2), ranked so a longer
/// retention compares greater: `SOURCE`, then `CLASS`, the default, then
/// `RUNTIME`.
fn retention(annotation_decl: &SyntaxNode) -> (u8, &'static str) {
    let policy = meta_annotations(annotation_decl)
        .find(|a| annotation_type_name(a).as_deref() == Some("Retention"))
        .and_then(|a| {
            a.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .find_map(|t| match t.text() {
                    "SOURCE" => Some((0, "SOURCE")),
                    "CLASS" => Some((1, "CLASS")),
                    "RUNTIME" => Some((2, "RUNTIME")),
                    _ => None,
                })
        });
    policy.unwrap_or((1, "CLASS"))
}

/// The kinds of program element an annotation interface with no `@Target`
/// applies to: every declaration context but a type parameter's, and no type
/// context, as javac 25 reads JLS 9.6.4.1.
const DEFAULT_TARGETS: &[&str] = &[
    "TYPE",
    "FIELD",
    "METHOD",
    "PARAMETER",
    "CONSTRUCTOR",
    "LOCAL_VARIABLE",
    "ANNOTATION_TYPE",
    "PACKAGE",
    "MODULE",
    "RECORD_COMPONENT",
];

/// The `ElementType` constants an annotation interface applies to: its
/// `@Target`'s, or [`DEFAULT_TARGETS`] without one.
fn applicable_targets(annotation_decl: &SyntaxNode) -> FxHashSet<String> {
    let explicit = meta_annotations(annotation_decl)
        .any(|a| annotation_type_name(&a).as_deref() == Some("Target"));
    if explicit {
        return target_element_types(annotation_decl).unwrap_or_default();
    }
    DEFAULT_TARGETS.iter().map(|t| (*t).to_string()).collect()
}

/// Whether an annotation interface applicable to `targets` covers the kind
/// `target` of its container (JLS 9.6.3): a type use covers a type, an
/// annotation interface and a type parameter, and a type covers an
/// annotation interface.
fn target_covers(targets: &FxHashSet<String>, target: &str) -> bool {
    targets.contains(target)
        || (target == "ANNOTATION_TYPE" && targets.contains("TYPE"))
        || (matches!(target, "TYPE" | "ANNOTATION_TYPE" | "TYPE_PARAMETER")
            && targets.contains("TYPE_USE"))
}

/// What is wrong with the containing annotation interface of a repeatable
/// annotation interface (JLS 9.6.3).
enum ContainerFault {
    /// It declares no `value()`.
    NoValue,
    /// Its `value()` returns `{0}` instead of an array of the repeatable type.
    ValueType,
    /// Its element `{0}()` other than `value()` has no default.
    ElementWithoutDefault(SmolStr),
}

/// A repeatable annotation interface's container as declared in source.
struct Container<'db> {
    /// The `@Repeatable` annotation on the repeatable interface.
    repeatable: SyntaxNode,
    tid: TypeId<'db>,
    decl: SyntaxNode,
    name: SmolStr,
}

/// The source container `@Repeatable` names on the annotation interface
/// `tid`, declared by `decl`; `None` when there is no `@Repeatable` or its
/// container isn't an annotation interface declared in source.
fn container_of<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
    decl: &SyntaxNode,
) -> Option<Container<'db>> {
    let repeatable = repeatable_annotation(decl)?;
    let literal = repeatable
        .descendants()
        .find(|d| d.kind() == SyntaxKind::CLASS_LITERAL_EXPR)?;
    let type_ref = super::annotation_values::qualifier_type_ref(&literal.children().next()?)?;
    let container =
        vlie_name_resolution::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, &type_ref)?;
    if !matches!(
        cx.type_decl(container).kind(cx.db()),
        DeclKind::AnnotationDecl
    ) {
        return None;
    }
    let container_decl = find_annotation_decl(cx, container)?;
    let name = member_name(&container_decl)?;
    Some(Container {
        repeatable,
        tid: container,
        decl: container_decl,
        name,
    })
}

/// The faults of `container` in its shape: its `value()` and its other
/// elements' defaults. The repeatable interface is `repeated`.
fn container_shape_fault<'db>(
    cx: &SemanticContext<'db>,
    repeated: TypeId<'db>,
    container: &Container<'db>,
) -> Option<ContainerFault> {
    let class = vlie_analysis_semantic_context::semantic::common::class_item_of(cx, container.tid)?;
    let methods: Vec<&vlie_item_tree::FunctionItem> = class
        .members
        .iter()
        .filter_map(|m| match m {
            vlie_item_tree::MemberItem::Method(f) => Some(f),
            _ => None,
        })
        .collect();
    let Some(value) = methods.iter().find(|f| f.name.as_str() == "value") else {
        return Some(ContainerFault::NoValue);
    };
    let returns_array_of_repeated = match value.return_type.as_ref().map(TypeRef::unannotated) {
        Some(TypeRef::Array { element, .. }) => {
            vlie_analysis_semantic_context::semantic::common::resolve_in_owner(
                cx,
                container.tid,
                element,
            ) == Some(repeated)
        }
        _ => false,
    };
    if !returns_array_of_repeated {
        return Some(ContainerFault::ValueType);
    }
    // javac names the last element without a default, which the
    // declaration shows by a `default` of the element's own.
    annotation_elements(&container.decl)
        .iter()
        .rev()
        .filter(|m| {
            !m.children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::DEFAULT_KW)
        })
        .filter_map(member_name)
        .find(|name| name.as_str() != "value")
        .map(ContainerFault::ElementWithoutDefault)
}

/// The rules on a repeatable annotation interface's containing annotation
/// interface (JLS 9.6.3): it declares `value()` returning an array of the
/// repeatable interface (J15019, J15020), gives every other element a
/// default (J15021), is retained at least as long (J15022), applies to no
/// kind the repeatable interface doesn't (J15023), and is `@Documented` and
/// `@Inherited` when it is (J15024, J15025). Each fires at the `@Repeatable`
/// annotation, for a container declared in source.
pub struct RepeatableContainerCheck;

impl SemanticCheck for RepeatableContainerCheck {
    fn name(&self) -> &'static str {
        "RepeatableContainerCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::RepeatableContainerWithoutValue,
            DiagnosticKind::RepeatableContainerValueType,
            DiagnosticKind::RepeatableContainerElementWithoutDefault,
            DiagnosticKind::RepeatableContainerRetention,
            DiagnosticKind::RepeatableContainerTarget,
            DiagnosticKind::RepeatableContainerNotDocumented,
            DiagnosticKind::RepeatableContainerNotInherited,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RepeatableContainerVisitor)
    }
}

struct RepeatableContainerVisitor;

impl SemanticVisitor for RepeatableContainerVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = member_name(node) else {
            return;
        };
        let Some(tid) = vlie_analysis_semantic_context::semantic::common::declared_class(cx, node)
        else {
            return;
        };
        let Some(container) = container_of(cx, tid, node) else {
            return;
        };
        let at = container.repeatable.text_range();
        let cname = container.name.clone();
        match container_shape_fault(cx, tid, &container) {
            Some(ContainerFault::NoValue) => out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerWithoutValue,
                at,
                [cname.clone(), name.clone()],
            )),
            Some(ContainerFault::ValueType) => out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerValueType,
                at,
                [cname.clone(), name.clone()],
            )),
            Some(ContainerFault::ElementWithoutDefault(element)) => {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::RepeatableContainerElementWithoutDefault,
                    at,
                    [cname.clone(), element],
                ));
            }
            None => {}
        }
        let (own_rank, own_policy) = retention(node);
        let (container_rank, container_policy) = retention(&container.decl);
        if container_rank < own_rank {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerRetention,
                at,
                [
                    cname.clone(),
                    SmolStr::new_static(container_policy),
                    name.clone(),
                    SmolStr::new_static(own_policy),
                ],
            ));
        }
        if has_meta_annotation(node, "Documented")
            && !has_meta_annotation(&container.decl, "Documented")
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerNotDocumented,
                at,
                [cname.clone(), name.clone()],
            ));
        }
        if has_meta_annotation(node, "Inherited")
            && !has_meta_annotation(&container.decl, "Inherited")
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerNotInherited,
                at,
                [cname.clone(), name.clone()],
            ));
        }
        let own = applicable_targets(node);
        if !applicable_targets(&container.decl)
            .iter()
            .all(|t| target_covers(&own, t))
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerTarget,
                at,
                [cname, name],
            ));
        }
    }
}

/// The rules on one annotation written more than once in one place
/// (JLS 9.7.5): its interface must be repeatable (J15006), with a container
/// whose shape is valid (J15019, J15020, and J15006 for an element without a
/// default), that isn't written there too (J15026) and that applies there
/// (J15027). Only the annotations that modify one declaration, or that
/// annotate one type, are compared; an annotation used as an element value
/// repeats freely. The rules need the interface declared in source, because
/// a class file's `@Repeatable` isn't read.
pub struct RepeatableAnnotationCheck;

impl SemanticCheck for RepeatableAnnotationCheck {
    fn name(&self) -> &'static str {
        "RepeatableAnnotationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::InvalidRepeatableAnnotation,
            DiagnosticKind::RepeatableContainerWithoutValue,
            DiagnosticKind::RepeatableContainerValueType,
            DiagnosticKind::RepeatedAnnotationWithContainer,
            DiagnosticKind::RepeatableContainerNotApplicable,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RepeatableAnnotationVisitor::default())
    }
}

#[derive(Default)]
struct RepeatableAnnotationVisitor {
    declarations: AnnotatedDeclarations,
    /// The annotations whose place was checked with an earlier one of it.
    checked: FxHashSet<SyntaxNode>,
}

/// The annotations written in one place: the modifiers of a declaration, or the
/// annotations written together on one type.
struct AnnotationPlace<'db> {
    declaration: Option<SyntaxNode>,
    annotations: Vec<SyntaxNode>,
    /// Each interface whose annotations stand there, with the index of its
    /// first annotation and their number.
    interfaces: FxHashMap<TypeId<'db>, (usize, usize)>,
}

/// The annotations written in the same place as `annotation`: the modifiers
/// of the declaration it modifies, with that declaration, or the annotations
/// beside it on one type.
fn sibling_annotations(
    declarations: &mut AnnotatedDeclarations,
    annotation: &SyntaxNode,
) -> Option<(Vec<SyntaxNode>, Option<SyntaxNode>)> {
    if let Some(decl) = declarations.modified_by(&Annotation::cast(annotation.clone())?) {
        let annotations = modifier_annotations(&decl)
            .map(|a| a.syntax().clone())
            .collect();
        return Some((annotations, Some(decl)));
    }
    let parent = annotation.parent()?;
    if matches!(
        parent.kind(),
        SyntaxKind::ANNOTATION_ELEM | SyntaxKind::ANNOTATION | SyntaxKind::MODIFIER_LIST
    ) || annotated_declaration(declarations, annotation).is_some()
    {
        return None;
    }
    // Only the annotations written together annotate one type: those on
    // separate array dimensions, `@A [] @A []`, annotate different types.
    let mut run: Vec<SyntaxNode> = Vec::new();
    let mut found = false;
    for element in parent.children_with_tokens() {
        match element {
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION => {
                found |= &n == annotation;
                run.push(n);
            }
            rowan::NodeOrToken::Token(t) if t.kind().is_trivia() => {}
            _ if found => break,
            _ => run.clear(),
        }
    }
    Some((run, None))
}

impl SemanticVisitor for RepeatableAnnotationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if self.checked.contains(node) {
            return;
        }
        let Some((annotations, declaration)) = sibling_annotations(&mut self.declarations, node)
        else {
            return;
        };
        self.checked.extend(annotations.iter().cloned());
        let resolved: Vec<_> = annotations
            .iter()
            .map(|n| annotation_type_ref(n).and_then(|r| cx.resolve_type_ref_at(n, &r)))
            .collect();
        // JLS 9.7.5 constrains repeats of one annotation interface, so
        // sameness is type identity, not the simple name: lombok's own output
        // writes `@javax.annotation.Generated` beside `@lombok.Generated`.
        // Both sides must resolve, so an unresolved sibling never stands in
        // for the same type.
        let mut interfaces = FxHashMap::default();
        for (index, interface) in resolved.iter().enumerate() {
            if let Some(interface) = *interface {
                interfaces.entry(interface).or_insert((index, 0)).1 += 1;
            }
        }
        let place = AnnotationPlace {
            declaration,
            annotations,
            interfaces,
        };
        for (index, interface) in resolved.into_iter().enumerate() {
            if let Some(interface) = interface
                && let Some(&(first, count)) = place.interfaces.get(&interface)
                && count > 1
            {
                place.check_repeated(interface, index, index == first, cx, out);
            }
        }
    }
}

impl<'db> AnnotationPlace<'db> {
    /// The rules on the annotation `index` of the interface `tid`, which has
    /// others in this place; `first` for the first one of them.
    fn check_repeated(
        &self,
        tid: TypeId<'db>,
        index: usize,
        first: bool,
        cx: &SemanticContext<'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let node = &self.annotations[index];
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
            return;
        }
        let Some(decl) = find_annotation_decl(cx, tid) else {
            return;
        };
        if repeatable_annotation(&decl).is_none() {
            if !first {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidRepeatableAnnotation,
                    annotation_range(node),
                    [name],
                ));
            }
            return;
        }
        let Some(container) = container_of(cx, tid, &decl) else {
            return;
        };
        let range = annotation_range(node);
        match container_shape_fault(cx, tid, &container) {
            Some(ContainerFault::NoValue) => {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::RepeatableContainerWithoutValue,
                    range,
                    [container.name.clone(), name],
                ));
                return;
            }
            Some(ContainerFault::ValueType) => {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::RepeatableContainerValueType,
                    range,
                    [container.name.clone(), name],
                ));
                return;
            }
            Some(ContainerFault::ElementWithoutDefault(_)) => {
                if first {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::InvalidRepeatableAnnotation,
                        range,
                        [name],
                    ));
                }
                return;
            }
            None => {}
        }
        if !first {
            return;
        }
        if let Some(&(present, _)) = self.interfaces.get(&container.tid) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatedAnnotationWithContainer,
                annotation_range(&self.annotations[present]),
                [container.name.clone()],
            ));
            return;
        }
        let container_targets = applicable_targets(&container.decl);
        let applies = if let Some(declaration) = &self.declaration {
            let Some(element) = element_type(declaration) else {
                return;
            };
            // A type use annotates the declared type, and a type parameter
            // without a `@Target` on the container is left to the rule above.
            container_targets.contains("TYPE_USE")
                || element == "TYPE_PARAMETER"
                || target_applicable(element, &container_targets)
        } else {
            // An interface that isn't a type use is out of place in a type
            // context itself, which J15040 reports.
            !applicable_targets(&decl).contains("TYPE_USE")
                || container_targets.contains("TYPE_USE")
        };
        if !applies {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerNotApplicable,
                range,
                [name, container.name],
            ));
        }
    }
}
