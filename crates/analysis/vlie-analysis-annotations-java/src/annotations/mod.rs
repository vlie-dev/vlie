// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation semantic checks (theme `EJ15`).
//!
//! Rules over the resolved annotation type. Ranges come from the CST
//! (`cx.cst_root()`), which the diet item tree does not carry.

use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_salsa::{WellKnownAnnotation, WellKnownType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::resolve_class_including_local;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
pub use vlie_analysis_symbols::annotation_syntax::annotation_type_ref;
use vlie_analysis_symbols::annotation_syntax::{annotation_type_name, is_platform_meta_annotation};

mod cycles_and_missing;
mod repeatable;
mod targets;

use self::cycles_and_missing::supplied_elements;
pub use self::cycles_and_missing::{AnnotationMissingElementCheck, CyclicAnnotationElementCheck};
pub use self::repeatable::{RepeatableAnnotationCheck, RepeatableContainerCheck};
pub use self::targets::{AnnotationTargetCheck, TypeAnnotationCheck};

/// The element methods (`METHOD_DECL`) declared directly in an `@interface`
/// body node.
pub(super) fn annotation_elements(annotation_decl: &SyntaxNode) -> Vec<SyntaxNode> {
    annotation_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .collect()
}

/// The `NAME` identifier of a member declaration node.
pub(super) fn member_name(method: &SyntaxNode) -> Option<SmolStr> {
    let name = method.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The range an error about an annotation use covers: the whole annotation
/// from its `@` through its arguments, where javac reports it at the `@`
/// (ADR-0531). The diagnostic layer trims the trivia the tree attaches ahead
/// of the `@`.
pub(super) fn annotation_range(node: &SyntaxNode) -> rowan::TextRange {
    node.text_range()
}

// ── J15009 / J15010 / J15014 / J15015 annotation interface declarations ──

/// The rules on an annotation interface's own declaration (JLS 9.6): it is
/// declared as a member or top-level type (J15009), takes no type
/// parameters (J15010), gives each element a permitted type (J15014) and
/// names no element like a public or protected method of `Object` or `Annotation`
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
        if node.ancestors().skip(1).any(|ancestor| {
            matches!(
                ancestor.kind(),
                SyntaxKind::BLOCK
                    | SyntaxKind::SWITCH_BODY
                    | SyntaxKind::NEW_EXPR
                    | SyntaxKind::ENUM_CONSTANT
            )
        }) {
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
            // The element's type is the construct at fault, where javac
            // reports it.
            if let Some(at) = invalid_element_type(cx, &element) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidAnnotationMemberType,
                    at,
                    [name.clone()],
                ));
            }
            let at = element
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .map_or_else(|| element.text_range(), |n| n.text_range());
            let has_params = element
                .children()
                .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                .is_some_and(|pl| pl.children().any(|c| c.kind() == SyntaxKind::PARAM));
            let clashes_with = match name.as_str() {
                "hashCode" | "toString" | "annotationType" => Some("Annotation"),
                "clone" | "finalize" => Some("Object"),
                _ => None,
            };
            if !has_params && let Some(owner) = clashes_with {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnnotationMemberClash,
                    at,
                    [name, SmolStr::new_inline(owner)],
                ));
            }
        }
    }
}

/// The type an annotation element declares.
pub(super) fn element_return_type(element: &SyntaxNode) -> Option<SyntaxNode> {
    element.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })
}

/// The invalid return type of an annotation element (JLS 9.6.1), at the
/// type or its trailing dimensions. A type that doesn't resolve is left
/// to J06007. The item tree's type representation also accounts for
/// dimensions written after the parameter list (JLS 8.4, 10.2).
pub(super) fn invalid_element_type(
    cx: &SemanticContext<'_>,
    element: &SyntaxNode,
) -> Option<rowan::TextRange> {
    if let Some(void) = element
        .children_with_tokens()
        .find(|token| token.kind() == SyntaxKind::VOID_KW)
    {
        return Some(void.text_range());
    }
    let ty = element_return_type(element)?;
    let declared =
        vlie_item_tree::java_trailing_dimensions(vlie_item_tree::java_type_ref(&ty), element);
    let component = match declared.unannotated() {
        TypeRef::Array { element, .. } => element.unannotated(),
        other => other,
    };
    let invalid = match component {
        TypeRef::Array { .. } => true,
        TypeRef::Primitive(p) => *p == vlie_item_tree::PrimitiveType::Void,
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() && accessible_type_variable(cx, &ty, name.as_str()) => true,
        TypeRef::Named { .. } => {
            let tid = resolve_class_including_local(cx, &ty, component)?;
            if let Some(item) = vlie_hir_queries::local_class_item(cx.db(), tid) {
                !matches!(
                    item.kind,
                    vlie_item_tree::ClassKind::Enum | vlie_item_tree::ClassKind::AnnotationDecl
                )
            } else {
                let fqn = tid.fqn(cx.db());
                !fqn.is(WellKnownType::JavaLangString)
                    && !fqn.is(WellKnownType::JavaLangClass)
                    && !matches!(
                        cx.type_decl(tid).kind(cx.db()),
                        DeclKind::Enum | DeclKind::AnnotationDecl | DeclKind::Error
                    )
            }
        }
        _ => false,
    };
    invalid.then(|| {
        element
            .children()
            .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
            .map_or_else(|| ty.text_range(), |dims| dims.text_range())
    })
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
        if !is_platform_meta_annotation(cx.db(), cx.file().file_id(cx.db()), node, "Target") {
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
/// an annotation on a declaration, on a type parameter, as a nested or
/// default annotation value, and on any type use (JLS 9.7.4), wherever it
/// stands. One that error recovery wrapped, or a dangling modifier list at
/// the end of a file, isn't attributed.
pub(crate) fn attributed_by_javac(annotation: &SyntaxNode) -> bool {
    annotation
        .parent()
        .is_some_and(|parent| match parent.kind() {
            SyntaxKind::MODIFIER_LIST => parent.parent().is_some_and(|owner| {
                !matches!(
                    owner.kind(),
                    SyntaxKind::SOURCE_FILE
                        | SyntaxKind::CLASS_BODY
                        | SyntaxKind::ENUM_BODY
                        | SyntaxKind::BLOCK
                )
            }),
            SyntaxKind::TYPE_PARAM
            | SyntaxKind::RECORD_COMPONENT
            | SyntaxKind::PARAM
            | SyntaxKind::CLASS_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::DIMENSIONS
            | SyntaxKind::TYPE_ARG
            | SyntaxKind::NEW_ARRAY_EXPR
            | SyntaxKind::ANNOTATION_ELEM
            | SyntaxKind::METHOD_DECL => true,
            _ => false,
        })
        && !annotation
            .ancestors()
            .any(|a| a.kind() == SyntaxKind::ERROR)
}

/// Whether `reference` written at `node` names an in-scope type parameter
/// (whether or not static context permits referencing it).
fn names_any_type_variable(
    cx: &SemanticContext<'_>,
    node: &SyntaxNode,
    reference: &TypeRef,
) -> bool {
    matches!(
        reference.unannotated(),
        TypeRef::Named { qualifier, name, .. }
            if qualifier.is_empty()
                && (cx.names_type_variable(node, name.as_str())
                    || vlie_analysis_semantic_context::semantic::is_header_type_parameter(
                        node,
                        name.as_str(),
                    ))
    )
}

/// Whether `name` written at `node` denotes a type parameter that is also
/// accessible without crossing a static boundary inside its declaring owner.
fn accessible_type_variable(cx: &SemanticContext<'_>, node: &SyntaxNode, name: &str) -> bool {
    if vlie_analysis_semantic_context::semantic::is_header_type_parameter(node, name) {
        return true;
    }
    let vlie_analysis_semantic_context::semantic::TypeNameAt::TypeVar(var) =
        vlie_analysis_semantic_context::semantic::type_name_at(
            cx.db(),
            &cx.import_map(),
            node,
            name,
        )
    else {
        return false;
    };
    let Some(owner) = var
        .declaration
        .ancestors()
        .skip(1)
        .find(|a| a.kind() != SyntaxKind::TYPE_PARAM_LIST)
    else {
        return false;
    };
    !node.ancestors().take_while(|a| a != &owner).any(|anc| {
        matches!(
            anc.kind(),
            SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        ) || anc
            .children_with_tokens()
            .any(|t| t.kind() == SyntaxKind::STATIC_KW)
            || anc
                .children()
                .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .is_some_and(|m| {
                    m.children_with_tokens()
                        .any(|t| t.kind() == SyntaxKind::STATIC_KW)
                })
    })
}

/// Whether `reference` written at `node` names a local `@interface` declared
/// in an enclosing block or body-local class body.
pub(crate) fn local_annotation_in_scope(
    cx: &SemanticContext<'_>,
    node: &SyntaxNode,
    reference: &TypeRef,
) -> bool {
    let TypeRef::Named {
        qualifier, name, ..
    } = reference.unannotated()
    else {
        return false;
    };
    if !qualifier.is_empty() {
        return false;
    }
    let mut child = node.clone();
    for scope in node.ancestors().skip(1) {
        if matches!(scope.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE)
            && cx.block_type_through(&scope, name.as_str(), &child)
                == Some(SyntaxKind::ANNOTATION_DECL)
        {
            return true;
        }
        if scope.kind() == SyntaxKind::CLASS_BODY
            && scope.ancestors().skip(1).any(|a| {
                matches!(
                    a.kind(),
                    SyntaxKind::BLOCK
                        | SyntaxKind::SWITCH_BODY
                        | SyntaxKind::NEW_EXPR
                        | SyntaxKind::ENUM_CONSTANT
                )
            })
            && scope.children().any(|member| {
                member.kind() == SyntaxKind::ANNOTATION_DECL
                    && member_name(&member).as_deref() == Some(name.as_str())
            })
        {
            return true;
        }
        child = scope;
    }
    false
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
    if !qualifier.is_empty()
        || names_any_type_variable(cx, node, &reference)
        || resolve_class_including_local(cx, node, &reference).is_some()
        || local_annotation_in_scope(cx, node, &reference)
    {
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

struct NotAnAnnotationTypeVisitor;

impl SemanticVisitor for NotAnAnnotationTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !attributed_by_javac(node) {
            return;
        }
        let Some(name) = annotation_type_name(node) else {
            return;
        };
        let Some(reference) = annotation_type_ref(node) else {
            return;
        };
        let wrong_kind = match reference.unannotated() {
            TypeRef::Named {
                qualifier, name, ..
            } if qualifier.is_empty() && names_any_type_variable(cx, node, &reference) => {
                accessible_type_variable(cx, node, name.as_str())
            }
            _ => {
                let Some(tid) = resolve_class_including_local(cx, node, &reference) else {
                    return;
                };
                if let Some(item) = vlie_hir_queries::local_class_item(cx.db(), tid) {
                    item.kind != vlie_item_tree::ClassKind::AnnotationDecl
                } else {
                    !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl)
                }
            }
        };
        if wrong_kind {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NotAnAnnotationType,
                annotation_range(node),
                [name],
            ));
        }
    }
}
