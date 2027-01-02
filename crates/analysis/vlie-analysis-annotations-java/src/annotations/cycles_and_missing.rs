// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cyclic annotation element and missing required element checks (`J15001`, `J15003`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::declaration_place;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
use vlie_analysis_symbols::annotation_syntax::{
    annotation_decl_node, annotation_type_name, annotation_type_ref, nameref_ident,
};

use super::{annotation_elements, annotation_range, element_return_type, member_name};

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

/// The class named by an annotation element's value type, including the
/// component of an array. JLS 9.6.1 forbids cycles through either form.
fn element_class_ref(element: &SyntaxNode) -> Option<(SyntaxNode, TypeRef)> {
    let node = element_return_type(element)?;
    let ty = vlie_item_tree::java_type_ref(&node);
    let mut component = ty.unannotated();
    while let TypeRef::Array { element, .. } = component {
        component = element.unannotated();
    }
    matches!(component, TypeRef::Named { .. }).then(|| (node, component.clone()))
}

impl CyclicAnnotationElementVisitor {
    /// Direct annotation targets referenced by `owner`'s elements, resolved
    /// in `owner`'s own file, in declaration order.
    fn outgoing<'db>(cx: &SemanticContext<'db>, owner: TypeId<'db>) -> Vec<TypeId<'db>> {
        if cx.type_decl(owner).kind(cx.db()) != DeclKind::AnnotationDecl {
            return Vec::new();
        }
        let Some(ann) = find_annotation_decl(cx, owner) else {
            return Vec::new();
        };
        annotation_elements(&ann)
            .into_iter()
            .filter_map(|method| {
                let (_, type_ref) = element_class_ref(&method)?;
                vlie_name_resolution::resolve_type_ref_in_class_in(
                    cx.db(),
                    cx.view(),
                    owner,
                    &type_ref,
                )
            })
            .collect()
    }

    /// Whether `from` reaches `target`, marking every visited intermediate
    /// annotation interface in `visited` so later sibling elements do not
    /// re-report a cycle through an already-checked annotation.
    fn reaches<'db>(
        cx: &SemanticContext<'db>,
        target: TypeId<'db>,
        from: TypeId<'db>,
        visited: &mut FxHashSet<TypeId<'db>>,
    ) -> bool {
        let mut pending = vec![from];
        let mut reached = false;
        while let Some(owner) = pending.pop() {
            if owner == target {
                reached = true;
                continue;
            }
            if cx.type_decl(owner).kind(cx.db()) != DeclKind::AnnotationDecl
                || !visited.insert(owner)
            {
                continue;
            }
            for next in Self::outgoing(cx, owner).into_iter().rev() {
                pending.push(next);
            }
        }
        reached
    }

    /// Whether any annotation in `start`'s strongly connected component is
    /// declared earlier than `start` by file path and position (REQ-4850).
    fn has_earlier_scc_member<'db>(
        cx: &SemanticContext<'db>,
        start: TypeId<'db>,
        initial: &[TypeId<'db>],
    ) -> bool {
        let own = declaration_place(cx, start);
        let mut seen = FxHashSet::default();
        seen.insert(start);
        let mut pending: Vec<TypeId<'db>> = initial.to_vec();
        while let Some(owner) = pending.pop() {
            if !seen.insert(owner) || cx.type_decl(owner).kind(cx.db()) != DeclKind::AnnotationDecl
            {
                continue;
            }
            if declaration_place(cx, owner) < own
                && Self::reaches(cx, start, owner, &mut FxHashSet::default())
            {
                return true;
            }
            pending.extend(Self::outgoing(cx, owner));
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
        let resolved_elements: Vec<(SyntaxNode, TypeId<'_>)> = annotation_elements(node)
            .into_iter()
            .filter_map(|method| {
                let (ret, type_ref) = element_class_ref(&method)?;
                let elem_tid = cx.resolve_type_ref_at(&ret, &type_ref)?;
                Some((method, elem_tid))
            })
            .collect();
        let initial: Vec<TypeId<'_>> = resolved_elements.iter().map(|(_, tid)| *tid).collect();
        if CyclicAnnotationElementVisitor::has_earlier_scc_member(cx, start, &initial) {
            return;
        }
        let mut visited = FxHashSet::default();
        for (method, elem_tid) in resolved_elements {
            let cyclic = elem_tid == start
                || (!visited.contains(&elem_tid)
                    && CyclicAnnotationElementVisitor::reaches(cx, start, elem_tid, &mut visited));
            if cyclic {
                let elem_name =
                    member_name(&method).unwrap_or_else(|| SmolStr::new_inline("value"));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::CyclicAnnotationElement,
                    declaration_header(&method),
                    [elem_name],
                ));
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

/// The elements an annotation use supplies, each with its name: a named
/// `elem = value` pair supplies `elem`; a bare value supplies the implicit
/// `value` where it stands alone, and nothing beside other elements
/// (JLS 9.7.3).
pub(super) fn supplied_elements(ann: &SyntaxNode) -> Vec<(SyntaxNode, SmolStr)> {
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
pub(super) fn find_annotation_decl<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
) -> Option<SyntaxNode> {
    annotation_decl_node(cx.db(), tid)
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
