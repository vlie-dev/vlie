// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration target and type-use annotation checks (`J15002`, `J15040`, `J15041`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::ast::java::{AnnotatedDeclarations, Annotation, MethodDecl};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
use vlie_analysis_symbols::annotation_syntax::{
    annotation_type_name, annotation_type_ref, nameref_ident, target_element_types,
};

use super::annotation_range;
use super::cycles_and_missing::find_annotation_decl;
use super::repeatable::applicable_targets;

// ── J15002 AnnotationNotApplicable ───────────────────────────────────────

/// The declaration that the node `annotation` annotates.
pub(super) fn annotated_declaration(
    declarations: &mut AnnotatedDeclarations,
    annotation: &SyntaxNode,
) -> Option<SyntaxNode> {
    declarations.annotated_by(&Annotation::cast(annotation.clone())?)
}

/// The `ElementType` of `declaration`, which an annotation annotates
/// (JLS 9.6.4.1), or `None` for one that no annotation interface can name.
pub(super) fn element_type(declaration: &SyntaxNode) -> Option<&'static str> {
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
pub(super) fn target_applicable(element: &str, targets: &FxHashSet<String>) -> bool {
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

/// Whether a declaration has a type that a TYPE_USE annotation can annotate.
pub(super) fn type_use_applicable(cx: &SemanticContext<'_>, declaration: &SyntaxNode) -> bool {
    match declaration.kind() {
        SyntaxKind::PACKAGE_DECL | SyntaxKind::MODULE_DECL => false,
        SyntaxKind::METHOD_DECL => {
            MethodDecl::cast(declaration.clone()).is_some_and(|method| !method.returns_void())
        }
        _ if declaration
            .children()
            .any(|child| child.kind() == SyntaxKind::VAR_TYPE) =>
        {
            // Until Java 19, javac permitted type annotations on var lambda
            // parameters, even though their types are inferred.
            declaration.kind() == SyntaxKind::PARAM
                && declaration
                    .parent()
                    .and_then(|list| list.parent())
                    .is_some_and(|owner| owner.kind() == SyntaxKind::LAMBDA_EXPR)
                && vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
                    .java
                    .0
                    <= 19
        }
        _ => true,
    }
}

pub(super) fn declaration_target_applicable(
    cx: &SemanticContext<'_>,
    declaration: &SyntaxNode,
    element: &str,
    targets: &FxHashSet<String>,
) -> bool {
    target_applicable(element, targets)
        || (targets.contains("TYPE_USE") && type_use_applicable(cx, declaration))
}

/// J15002 — an annotation applied to a declaration kind its `@Target` forbids.
/// Fires for a source `@interface` with an explicit `@Target`, including
/// TYPE_USE when the declaration has no applicable type, and skips use
/// contexts it cannot classify.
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
        let Some(targets) = target_element_types(cx.db(), tid, &decl) else {
            return; // no @Target → unrestricted
        };
        let declaration = annotated_declaration(&mut self.declarations, node);
        let Some(declaration) = declaration else {
            return;
        };
        let Some(element) = element_type(&declaration) else {
            return;
        };
        if !declaration_target_applicable(cx, &declaration, element, &targets) {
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
pub(super) fn source_annotation_decl<'db>(
    cx: &SemanticContext<'db>,
    annotation: &SyntaxNode,
) -> Option<(TypeId<'db>, SyntaxNode)> {
    let tid =
        annotation_type_ref(annotation).and_then(|r| cx.resolve_type_ref_at(annotation, &r))?;
    if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
        return None;
    }
    Some((tid, find_annotation_decl(cx, tid)?))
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
    let Some((tid, interface)) = source_annotation_decl(cx, annotation) else {
        return false;
    };
    let targets = applicable_targets(cx, tid, &interface);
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
        let Some((tid, decl)) = source_annotation_decl(cx, node) else {
            return;
        };
        if !applicable_targets(cx, tid, &decl).contains("TYPE_USE") {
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
