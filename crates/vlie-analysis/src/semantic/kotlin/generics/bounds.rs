// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration-site checks for Kotlin type parameter constraints and bounds.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::{is_kotlin_bound_type_node, type_param_bound_target};

/// A single declared type parameter as read off the CST: its name, the range to
/// report at, and every bound written for it — the inline `<T : Bound>` form
/// plus any `where T : Bound` constraints, merged in declaration order.
struct DeclaredTypeParam {
    name: SmolStr,
    range: rowan::TextRange,
    bounds: Vec<TypeRef>,
}

/// Read a declaration's own type parameters (name + inline bounds) plus its
/// `where`-clause constraints, merged into the same-named parameter's bounds —
/// straight off the CST, no decl-model lookup needed (function and property type
/// parameters are not indexed as `TypeId`s the way class type parameters are).
/// A constraint naming no listed parameter is reported through `unmatched`
/// rather than merged.
fn declared_type_params_with_bounds(
    decl: &SyntaxNode,
    unmatched: &mut Vec<(SmolStr, rowan::TextRange)>,
) -> Vec<DeclaredTypeParam> {
    let Some(list) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    else {
        return Vec::new();
    };
    let mut params: Vec<DeclaredTypeParam> = list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        .filter_map(|tp| {
            let name_node = tp.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
            let name = name_node
                .children_with_tokens()
                .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))?;
            let bounds = tp
                .children()
                .filter(|c| is_kotlin_bound_type_node(c.kind()))
                .map(|c| vlie_def::kotlin_type_ref(&c))
                .collect();
            Some(DeclaredTypeParam {
                name,
                range: name_node.text_range(),
                bounds,
            })
        })
        .collect();

    if let Some(constraints) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_TYPE_CONSTRAINT_LIST)
    {
        for constraint in constraints
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_TYPE_CONSTRAINT)
        {
            let Some(name_ref) = constraint
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            else {
                continue;
            };
            let Some(name) = name_ref
                .children_with_tokens()
                .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
            else {
                continue;
            };
            let Some(bound_node) = constraint
                .children()
                .find(|c| is_kotlin_bound_type_node(c.kind()))
            else {
                continue;
            };
            let bound = vlie_def::kotlin_type_ref(&bound_node);
            if let Some(tp) = params.iter_mut().find(|p| p.name == name) {
                tp.bounds.push(bound);
            } else {
                unmatched.push((name, name_ref.text_range()));
            }
        }
    }

    params
}

/// K09008 / K09009 / K09010 — a type parameter's declared bounds are
/// malformed: more than one bound resolves to a class type
/// (`CONFLICTING_UPPER_BOUNDS`, K09008), the bound chain cycles back to the
/// parameter through sibling type parameters (`CYCLIC_GENERIC_UPPER_BOUND`,
/// K09009), or a `where`-clause constraint names an identifier that is not one
/// of the declaration's own type parameters
/// (`NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER`, K09010). This is the
/// declaration-model subset of the reserved `TypeParameterBoundErrors` card —
/// the extension/context-function-type bound, the
/// bounded-by-a-type-parameter-cannot-have-additional-bounds restriction, the
/// substitution-time inconsistency variant, and `dynamic` bounds (Vlie's Kotlin
/// front end targets the JVM only and has no `dynamic`-type grammar production)
/// stay reserved.
pub struct KotlinTypeParamBoundErrorsCheck;

impl SemanticCheck for KotlinTypeParamBoundErrorsCheck {
    fn name(&self) -> &'static str {
        "KotlinTypeParamBoundErrorsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KNameInConstraintIsNotATypeParameter,
            DiagnosticKind::KCyclicUpperBound,
            DiagnosticKind::KConflictingUpperBounds,
            DiagnosticKind::KBoundedByTypeParameterWithAdditionalBounds,
            DiagnosticKind::KUpperBoundIsExtensionFunctionType,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinTypeParamBoundErrorsVisitor)
    }
}

struct KotlinTypeParamBoundErrorsVisitor;

impl SemanticVisitor for KotlinTypeParamBoundErrorsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::KT_CLASS_DECL,
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_PROPERTY_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut unmatched = Vec::new();
        let params = declared_type_params_with_bounds(node, &mut unmatched);
        for (name, range) in unmatched {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KNameInConstraintIsNotATypeParameter,
                range,
                [name],
            ));
        }
        if params.is_empty() {
            return;
        }
        let names: Vec<SmolStr> = params.iter().map(|p| p.name.clone()).collect();

        // Cyclic upper bound: following each sibling-type-parameter bound edge
        // from `p` eventually returns to `p` itself.
        for p in &params {
            let mut visited: FxHashSet<SmolStr> = FxHashSet::default();
            let mut cur = p.name.clone();
            let mut first_hop: Option<SmolStr> = None;
            let cyclic = loop {
                let Some(cur_param) = params.iter().find(|q| q.name == cur) else {
                    break false;
                };
                let Some(next) = cur_param
                    .bounds
                    .iter()
                    .find_map(|b| type_param_bound_target(b, &names))
                else {
                    break false;
                };
                if first_hop.is_none() {
                    first_hop = Some(next.clone());
                }
                if next == p.name {
                    break true;
                }
                if !visited.insert(next.clone()) {
                    break false;
                }
                cur = next;
            };
            if cyclic && let Some(first) = first_hop {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KCyclicUpperBound,
                    p.range,
                    [p.name.clone(), first],
                ));
            }
        }

        // Conflicting upper bounds: more than one non-type-parameter bound
        // resolves to a class declaration — at most one class bound is allowed,
        // the rest must be interfaces.
        // The bounds are written in the declaration's header.
        let written = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
            .unwrap_or_else(|| node.clone());
        for p in &params {
            let mut class_bound_names: Vec<SmolStr> = Vec::new();
            for bound in &p.bounds {
                if type_param_bound_target(bound, &names).is_some() {
                    continue;
                }
                let TypeRef::Named { name, .. } = bound.unannotated() else {
                    continue;
                };
                let Some(tid) = cx.resolve_type_ref_at(&written, bound) else {
                    continue;
                };
                if cx.type_decl(tid).kind(cx.db()).is_class_like() {
                    class_bound_names.push(SmolStr::new(name.as_str()));
                }
            }
            if class_bound_names.len() > 1 {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KConflictingUpperBounds,
                    p.range,
                    [class_bound_names[0].clone(), class_bound_names[1].clone()],
                ));
            }
        }

        // A type parameter bounded by a sibling type parameter cannot declare
        // any additional bound.
        for p in &params {
            if let Some(target) = p
                .bounds
                .iter()
                .find_map(|b| type_param_bound_target(b, &names))
                && p.bounds.len() > 1
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KBoundedByTypeParameterWithAdditionalBounds,
                    p.range,
                    [p.name.clone(), target],
                ));
            }
        }

        // An extension function type is never a valid upper bound.
        for p in &params {
            if p.bounds.iter().any(|b| {
                matches!(
                    b.unannotated(),
                    TypeRef::Function {
                        receiver: Some(_),
                        ..
                    }
                )
            }) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KUpperBoundIsExtensionFunctionType,
                    p.range,
                    [p.name.clone()],
                ));
            }
        }
    }
}
