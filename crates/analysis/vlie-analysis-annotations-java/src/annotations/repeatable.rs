// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Repeatable annotation container and repeated-use checks (`J15006`, `J15019`–`J15027`).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::ast::java::{AnnotatedDeclarations, Annotation, modifier_annotations};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
use vlie_analysis_symbols::annotation_syntax::{
    annotation_type_name, annotation_type_ref, source_meta_annotation, target_element_types,
};

use super::cycles_and_missing::find_annotation_decl;
use super::targets::{annotated_declaration, declaration_target_applicable, element_type};
use super::{annotation_elements, annotation_range, member_name};

// ── J15006 InvalidRepeatableAnnotation ───────────────────────────────────

/// An annotation interface's retention (JLS 9.6.4.2), ranked so a longer
/// retention compares greater: `SOURCE`, then `CLASS`, the default, then
/// `RUNTIME`.
fn retention(
    cx: &SemanticContext<'_>,
    owner: TypeId<'_>,
    annotation_decl: &SyntaxNode,
) -> (u8, &'static str) {
    let policy =
        source_meta_annotation(cx.db(), owner, annotation_decl, "Retention").and_then(|a| {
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
pub(super) fn applicable_targets(
    cx: &SemanticContext<'_>,
    owner: TypeId<'_>,
    annotation_decl: &SyntaxNode,
) -> FxHashSet<String> {
    if source_meta_annotation(cx.db(), owner, annotation_decl, "Target").is_some() {
        return target_element_types(cx.db(), owner, annotation_decl).unwrap_or_default();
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
    let repeatable = source_meta_annotation(cx.db(), tid, decl, "Repeatable")?;
    let literal = repeatable
        .descendants()
        .find(|d| d.kind() == SyntaxKind::CLASS_LITERAL_EXPR)?;
    let type_ref = crate::annotation_values::qualifier_type_ref(&literal.children().next()?)?;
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
        let (own_rank, own_policy) = retention(cx, tid, node);
        let (container_rank, container_policy) = retention(cx, container.tid, &container.decl);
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
        if source_meta_annotation(cx.db(), tid, node, "Documented").is_some()
            && source_meta_annotation(cx.db(), container.tid, &container.decl, "Documented")
                .is_none()
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerNotDocumented,
                at,
                [cname.clone(), name.clone()],
            ));
        }
        if source_meta_annotation(cx.db(), tid, node, "Inherited").is_some()
            && source_meta_annotation(cx.db(), container.tid, &container.decl, "Inherited")
                .is_none()
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RepeatableContainerNotInherited,
                at,
                [cname.clone(), name.clone()],
            ));
        }
        let own = applicable_targets(cx, tid, node);
        if !applicable_targets(cx, container.tid, &container.decl)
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
    if let Some(decl) = annotated_declaration(declarations, annotation) {
        let annotations = decl
            .children()
            .take_while(|child| child.kind() == SyntaxKind::ANNOTATION)
            .collect();
        return Some((annotations, Some(decl)));
    }
    let parent = annotation.parent()?;
    if matches!(
        parent.kind(),
        SyntaxKind::ANNOTATION_ELEM | SyntaxKind::ANNOTATION | SyntaxKind::MODIFIER_LIST
    ) {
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
        if source_meta_annotation(cx.db(), tid, &decl, "Repeatable").is_none() {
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
        let container_targets = applicable_targets(cx, container.tid, &container.decl);
        let applies = if let Some(declaration) = &self.declaration {
            let Some(element) = element_type(declaration) else {
                return;
            };
            // javac defers applicability on a record's generated members
            // and does not report it for a synthesized container here.
            if element == "RECORD_COMPONENT" {
                return;
            }
            // Starting with Java 14, javac also admits annotations without
            // a Target on type parameters.
            declaration_target_applicable(cx, declaration, element, &container_targets)
                || (element == "TYPE_PARAMETER"
                    && source_meta_annotation(cx.db(), container.tid, &container.decl, "Target")
                        .is_none()
                    && vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
                        .java
                        .0
                        >= 14)
        } else {
            // An interface that isn't a type use is out of place in a type
            // context itself, which J15040 reports.
            !applicable_targets(cx, tid, &decl).contains("TYPE_USE")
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
