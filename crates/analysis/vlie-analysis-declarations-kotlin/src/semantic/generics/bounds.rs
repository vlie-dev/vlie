// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration-site checks for Kotlin type parameter constraints and bounds.

use std::collections::BTreeSet;

use rowan::Direction;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::{SyntaxNode, identifier_name};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::ident_text;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::super::resolution::is_type_node;
use super::super::type_parameters::own_type_params;
use super::bare_type_name;

/// A single declared type parameter as read off the CST: its name, the range to
/// report at, and every bound written for it — the inline `<T : Bound>` form
/// plus any `where T : Bound` constraints, merged in declaration order.
struct DeclaredTypeParam {
    name: SmolStr,
    range: rowan::TextRange,
    bounds: Vec<TypeRef>,
}

/// A declaration's own type parameters, read straight off the CST: function
/// and property type parameters are not indexed as `TypeId`s the way class
/// type parameters are.
struct DeclaredTypeParams {
    params: Vec<DeclaredTypeParam>,
    /// The index of each name, or `None` for a name that two parameters
    /// declare: kotlinc finds it ambiguous, so it binds neither of them.
    indices: FxHashMap<SmolStr, Option<usize>>,
}

impl DeclaredTypeParams {
    fn of(decl: &SyntaxNode) -> Self {
        let params: Vec<_> = own_type_params(decl)
            .map(|(name, name_node)| DeclaredTypeParam {
                name,
                range: name_node.text_range(),
                bounds: name_node
                    .siblings(Direction::Next)
                    .filter(|c| is_type_node(c.kind()))
                    .map(|c| vlie_item_tree::kotlin_type_ref(&c))
                    .collect(),
            })
            .collect();
        let mut indices = FxHashMap::default();
        for (index, param) in params.iter().enumerate() {
            indices
                .entry(param.name.clone())
                .and_modify(|index| *index = None)
                .or_insert(Some(index));
        }
        Self { params, indices }
    }

    /// Give each parameter the bounds of `decl`'s `where` clause too. A
    /// constraint that names no parameter goes to `unmatched`.
    fn read_constraints(
        &mut self,
        decl: &SyntaxNode,
        mut unmatched: impl FnMut(SmolStr, rowan::TextRange),
    ) {
        for constraint in decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_TYPE_CONSTRAINT_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_TYPE_CONSTRAINT)
        {
            let Some((name, range, bound)) = written_constraint(&constraint) else {
                continue;
            };
            match self.indices.get(&name) {
                Some(&Some(index)) => self.params[index].bounds.push(bound),
                Some(None) => {}
                None => unmatched(name, range),
            }
        }
    }

    /// The parameter that `bound`, a bare name, refers to.
    fn target(&self, bound: &TypeRef) -> Option<usize> {
        self.indices.get(bare_type_name(bound)?).copied().flatten()
    }
}

/// The edges of a graph of type parameters: the siblings each is bounded by,
/// in the order its bounds are written.
type SiblingBounds = Vec<Vec<usize>>;

/// The parameter that follows each one on the cycle it is reported for. This
/// is kotlinc's walk: it enters each parameter once, along its bounds in order,
/// and finds a cycle where a bound leads back to the path it is on. A parameter
/// that only returns to itself through one the walk has left isn't reported.
fn successors_on_cycles(bounds: &SiblingBounds) -> Vec<Option<usize>> {
    let mut successors = vec![None; bounds.len()];
    let mut entered = vec![false; bounds.len()];
    // Where a parameter stands on the path, and how many of its bounds the
    // walk has followed.
    let mut places = vec![None; bounds.len()];
    let mut path: Vec<(usize, usize)> = Vec::new();
    // Once a parameter has a reported successor, later back edges need
    // not walk it again. Keep the unreported positions of the active path.
    let mut unreported = BTreeSet::new();
    for start in 0..bounds.len() {
        let mut next = Some(start);
        loop {
            if let Some(param) = next.take()
                && !std::mem::replace(&mut entered[param], true)
            {
                places[param] = Some(path.len());
                unreported.insert(path.len());
                path.push((param, 0));
            }
            let Some((param, followed)) = path.last_mut() else {
                break;
            };
            let Some(&target) = bounds[*param].get(*followed) else {
                places[*param] = None;
                unreported.remove(&(path.len() - 1));
                path.pop();
                continue;
            };
            *followed += 1;
            if let Some(place) = places[target] {
                while let Some(&position) = unreported.range(place..).next() {
                    let follower = path.get(position + 1).map_or(target, |&(param, _)| param);
                    successors[path[position].0] = Some(follower);
                    unreported.remove(&position);
                }
            } else {
                next = Some(target);
            }
        }
    }
    successors
}

/// Whether a declaration of `kind` is a class bound, of which a type
/// parameter can have one: no interface and no annotation class.
fn is_class(kind: DeclKind) -> bool {
    kind.is_class_like()
        || matches!(
            kind,
            DeclKind::Enum | DeclKind::Record | DeclKind::Object | DeclKind::CompanionObject
        )
}

/// The name, its range and the bound of a complete constraint `T : Bound`.
fn written_constraint(constraint: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange, TypeRef)> {
    let name_ref = constraint
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)?;
    let name = SmolStr::new(identifier_name(&ident_text(&name_ref)?));
    let bound = constraint.children().find(|c| is_type_node(c.kind()))?;
    Some((
        name,
        name_ref.text_range(),
        vlie_item_tree::kotlin_type_ref(&bound),
    ))
}

/// K09008–K09012 — the bounds a declaration gives its own type parameters are
/// malformed: two of one parameter are different classes (K09008), a chain of
/// sibling parameters returns to the one it starts at (K09009), a `where`
/// constraint names no type parameter of the declaration (K09010), a
/// parameter bounded by a sibling has another bound too (K09011), or a bound
/// is a function type with a receiver (K09012).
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
        let Some(header) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        else {
            return;
        };
        let mut declared = DeclaredTypeParams::of(node);
        declared.read_constraints(node, |name, range| {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KNameInConstraintIsNotATypeParameter,
                range,
                [name],
            ));
        });
        let params = &declared.params;
        let siblings: SiblingBounds = params
            .iter()
            .map(|p| p.bounds.iter().filter_map(|b| declared.target(b)).collect())
            .collect();
        let successors = successors_on_cycles(&siblings);
        for (p, successor) in params.iter().zip(&successors) {
            if let Some(successor) = *successor {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KCyclicUpperBound,
                    p.range,
                    [p.name.clone(), params[successor].name.clone()],
                ));
            }
        }
        // A parameter on a cycle has no bounds left to compare.
        let first: Vec<_> = siblings.iter().map(|b| b.first().copied()).collect();
        let unbounded = if successors.iter().any(Option::is_some) {
            vlie_type_model::graph::break_cycles_in_order(siblings)
        } else {
            vec![false; params.len()]
        };
        let bounded: Vec<_> = (params.iter().zip(first).zip(unbounded))
            .filter_map(|(param, unbounded)| (!unbounded).then_some(param))
            .collect();

        // Conflicting upper bounds: at most one class bound is allowed, the
        // rest must be interfaces. The same class twice is a repeated bound
        // and no conflict.
        for (p, _) in &bounded {
            let mut classes: Vec<(TypeId<'_>, SmolStr)> = Vec::new();
            for bound in &p.bounds {
                if declared.target(bound).is_some() {
                    continue;
                }
                let TypeRef::Named { name, .. } = bound.unannotated() else {
                    continue;
                };
                let Some(tid) = cx.resolve_type_ref_at(&header, bound) else {
                    continue;
                };
                if is_class(cx.type_decl(tid).kind(cx.db()))
                    && classes.iter().all(|(seen, _)| *seen != tid)
                {
                    classes.push((tid, SmolStr::new(name.as_str())));
                }
            }
            if let [(_, first), (_, second), ..] = classes.as_slice() {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KConflictingUpperBounds,
                    p.range,
                    [first.clone(), second.clone()],
                ));
            }
        }

        // A type parameter bounded by a sibling type parameter cannot declare
        // any other bound.
        for &(p, sibling) in &bounded {
            if let Some(sibling) = sibling
                && p.bounds
                    .iter()
                    .any(|bound| declared.target(bound) != Some(sibling))
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KBoundedByTypeParameterWithAdditionalBounds,
                    p.range,
                    [p.name.clone(), params[sibling].name.clone()],
                ));
            }
        }

        // An extension function type is never a valid upper bound.
        for (p, _) in &bounded {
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
