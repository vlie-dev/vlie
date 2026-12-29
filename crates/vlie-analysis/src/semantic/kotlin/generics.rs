// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin generics & type-argument diagnostics (theme 09).
//!
//! Semantic analysis over the CST plus the declaration model: it resolves the
//! head of each written type and compares the number of type arguments supplied
//! against the base declaration's arity. It needs a resolved declaration but no
//! expression type, so it lives in the semantic tier (not inference).

use rustc_hash::FxHashSet;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{TypeRef, Variance};
use vlie_infer::SubtypeChecker;
use vlie_parser::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::semantic::common::class_item_of;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::modifiers::has_modifier;
use super::resolution::in_scope_type_param_names;

/// A bare `Applied` type for `tid` with no type arguments — enough for a
/// subtype comparison against a class-kind bound.
fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// K09002 / K09003 — a Kotlin type applied with the wrong number of type
/// arguments, none being the number a non-generic type takes, or with type
/// arguments where none are permitted.
pub struct KotlinGenericsArityCheck;

impl SemanticCheck for KotlinGenericsArityCheck {
    fn name(&self) -> &'static str {
        "KotlinGenericsArityCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KTypeArgumentsNotAllowed,
            DiagnosticKind::KWrongNumberOfTypeArguments,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinGenericsArityVisitor)
    }
}

struct KotlinGenericsArityVisitor;

impl SemanticVisitor for KotlinGenericsArityVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for (type_ref, arg_list) in applied_segments(node) {
            check_arity(node, &type_ref, &arg_list, cx, out);
        }
        check_outer_arguments(node, cx, out);
    }
}

/// K09003 for arguments written on a class whose member the type goes on to
/// name when that member isn't `inner`: `Outer<Int>.Nested`, whose `Nested`
/// has none of `Outer`'s type parameters.
fn check_outer_arguments(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let mut member = vlie_def::kotlin_type_ref(node);
    let mut lists = segment_arguments(node);
    lists.pop();
    for list in lists.into_iter().rev() {
        let Some(owner) = member.qualifier_type_ref() else {
            return;
        };
        if let Some(list) = list
            && let Some(class) = cx.resolve_type_ref_at(node, &member)
            && cx.type_alias_at(node, &member).is_none()
            && !cx.type_decl(class).is_inner_class(cx.db())
            && let Some(outer) = cx.resolve_type_ref_at(node, &owner)
            && !vlie_hir::class_type_params(cx.db(), cx.view(), outer).is_empty()
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KTypeArgumentsNotAllowed,
                list.text_range(),
                [],
            ));
        }
        member = owner;
    }
}

/// The type argument list of each name of the possibly qualified type
/// `user_type`, in order.
fn segment_arguments(user_type: &SyntaxNode) -> Vec<Option<SyntaxNode>> {
    let mut lists: Vec<Option<SyntaxNode>> = Vec::new();
    for child in user_type.children_with_tokens() {
        match child.kind() {
            // Extension receivers can carry bare identifier tokens instead of
            // name-reference nodes. Both forms introduce a type segment.
            SyntaxKind::KT_NAME_REF | SyntaxKind::IDENT => lists.push(None),
            SyntaxKind::KT_TYPE_ARG_LIST => {
                if let Some(args) = child.into_node() {
                    match lists.last_mut() {
                        Some(list) => *list = Some(args),
                        None => lists.push(Some(args)),
                    }
                }
            }
            _ => {}
        }
    }
    lists
}

/// The segments of the possibly qualified type `user_type` that have type
/// arguments, each as a type of its own with its argument list:
/// `Outer<Int>` and `Outer<Int>.Inner<String>` for the latter.
fn applied_segments(user_type: &SyntaxNode) -> Vec<(TypeRef, SyntaxNode)> {
    let prefixes = std::iter::successors(Some(vlie_def::kotlin_type_ref(user_type)), |ty| {
        ty.qualifier_type_ref()
    });
    let mut segments: Vec<_> = segment_arguments(user_type)
        .into_iter()
        .rev()
        .zip(prefixes)
        .filter_map(|(list, ty)| Some((ty, list?)))
        .collect();
    segments.reverse();
    segments
}

/// K09002/K09003 for the arguments `arg_list` that `type_ref`, a segment of
/// the type at `node`, writes.
fn check_arity(
    node: &SyntaxNode,
    type_ref: &TypeRef,
    arg_list: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let supplied = arg_list
        .children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_TYPE_PROJECTION
                    | SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
            )
        })
        .count();
    if supplied == 0 {
        return;
    }

    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    else {
        return;
    };
    // A type parameter takes no arguments at all, whatever their number.
    if qualifier.is_empty() && in_scope_type_param_names(node).contains(name.as_str()) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KTypeArgumentsNotAllowed,
            arg_list.text_range(),
            [],
        ));
        return;
    }
    // Only judge arity when the base resolves to a real declaration — an
    // unresolved head (a missing stdlib type) is left to resolution
    // diagnostics and under-reported here rather than guessed.
    // A typealias declares its own type parameters, whatever the type it
    // stands for has.
    let declared = if let Some(alias) = cx.type_alias_at(node, type_ref) {
        alias.type_params.len()
    } else if let Some(tid) = cx.resolve_type_ref_at(node, type_ref) {
        vlie_hir::class_type_params(cx.db(), cx.view(), tid).len()
    } else {
        return;
    };
    if supplied == declared {
        return;
    }

    out.push(Diagnostic::with_args(
        DiagnosticKind::KWrongNumberOfTypeArguments,
        arg_list.text_range(),
        vec![
            SmolStr::new(name.as_str()),
            SmolStr::new(declared.to_string()),
        ],
    ));
}

/// K09006 — a Kotlin type applied with a type argument that is not within its
/// type parameter's declared upper bound (`Box<String>` where `T : Number`).
pub struct KotlinTypeArgBoundsCheck;

impl SemanticCheck for KotlinTypeArgBoundsCheck {
    fn name(&self) -> &'static str {
        "KotlinTypeArgBoundsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUpperBoundViolated]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinTypeArgBoundsVisitor)
    }
}

struct KotlinTypeArgBoundsVisitor;

/// The type node inside a type-argument list entry — the entry itself for a bare
/// type, or the projected type inside a `KT_TYPE_PROJECTION` (`out T`).
fn type_arg_inner(node: &SyntaxNode) -> Option<SyntaxNode> {
    if node.kind() == SyntaxKind::KT_TYPE_PROJECTION {
        node.children().find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
            )
        })
    } else {
        Some(node.clone())
    }
}

impl SemanticVisitor for KotlinTypeArgBoundsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for (type_ref, arg_list) in applied_segments(node) {
            self.check(node, &type_ref, &arg_list, cx, out);
        }
    }
}

impl KotlinTypeArgBoundsVisitor {
    fn check(
        &mut self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
        arg_list: &SyntaxNode,
        cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let arg_nodes: Vec<SyntaxNode> = arg_list
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_TYPE_PROJECTION
                        | SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                )
            })
            .collect();
        if arg_nodes.is_empty() {
            return;
        }

        // A typealias's arguments aren't those of the class it stands for.
        if cx.type_alias_at(node, type_ref).is_some() {
            return;
        }
        let Some(tid) = cx.resolve_type_ref_at(node, type_ref) else {
            return;
        };
        let Some(item) = class_item_of(cx, tid) else {
            return;
        };
        // A count mismatch is K09002/K09003's concern; only bound-check aligned
        // arguments.
        if item.type_params.len() != arg_nodes.len() {
            return;
        }

        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        for (i, tp) in item.type_params.iter().enumerate() {
            // The bounds resolve where the declaration writes them, in
            // its header's scope.
            let bounds = cx.type_decl(tid).type_param_bounds(cx.db(), i);
            if bounds.is_empty() {
                continue;
            }
            let Some(arg_node) = type_arg_inner(&arg_nodes[i]) else {
                continue;
            };
            let arg_ref = vlie_def::kotlin_type_ref(&arg_node);
            let TypeRef::Named { name: arg_name, .. } = &arg_ref else {
                continue;
            };
            let Some(arg_tid) = cx.resolve_type_ref_at(&arg_node, &arg_ref) else {
                continue;
            };
            let arg_ty = applied(cx.db(), arg_tid);
            for &bound_tid in bounds.iter() {
                let bound_ty = applied(cx.db(), bound_tid);
                if !checker.is_subtype(arg_ty, bound_ty) {
                    let bound_name = bound_tid
                        .fqn(cx.db())
                        .class_path
                        .last()
                        .map(|s| s.as_str().to_string())
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KUpperBoundViolated,
                        arg_nodes[i].text_range(),
                        [
                            SmolStr::new(arg_name.as_str()),
                            SmolStr::new(tp.name.as_str()),
                            SmolStr::new(&bound_name),
                        ],
                    ));
                    break;
                }
            }
        }
    }
}

/// The use-site variance written on a type-argument projection node — `out`
/// (covariant) or `in` (contravariant), read from the `KT_TYPE_PROJECTION`'s
/// modifier list. A bare argument or a star projection carries no variance.
fn projection_variance(node: &SyntaxNode) -> Option<Variance> {
    if node.kind() != SyntaxKind::KT_TYPE_PROJECTION {
        return None;
    }
    let ml = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)?;
    ml.children_with_tokens().find_map(|e| {
        let tok = e.into_token()?;
        // `out` is a soft keyword lexed as `IDENT`; `in` is the hard keyword
        // `KT_IN_KW` (and, in some positions, also accepted as an `IDENT`).
        match tok.kind() {
            SyntaxKind::KT_IN_KW => Some(Variance::Contravariant),
            SyntaxKind::IDENT => match tok.text() {
                "out" => Some(Variance::Covariant),
                "in" => Some(Variance::Contravariant),
                _ => None,
            },
            _ => None,
        }
    })
}

/// The human-readable keyword for a variance, for diagnostic messages.
fn variance_keyword(v: Variance) -> &'static str {
    match v {
        Variance::Covariant => "out",
        Variance::Contravariant => "in",
        Variance::Invariant => "",
    }
}

/// K09007 / K09018 — a use-site variance projection (`in`/`out`) on a type
/// argument, judged against the declaration-site variance of the corresponding
/// type parameter: a direct contradiction (`Producer<in T>` where `Producer` is
/// declared `<out T>`) is the `KProjectionConflict` error, and a repeat of the
/// declared variance (`Producer<out T>`) is the `KRedundantProjection` warning.
pub struct KotlinProjectionConflictCheck;

impl SemanticCheck for KotlinProjectionConflictCheck {
    fn name(&self) -> &'static str {
        "KotlinProjectionConflictCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KProjectionConflict,
            DiagnosticKind::KRedundantProjection,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinProjectionConflictVisitor {
            redundant_enabled: None,
        })
    }
}

struct KotlinProjectionConflictVisitor {
    /// Whether configuration leaves `KRedundantProjection` on, asked once per
    /// file at the first projection that needs the answer (REQ-3915).
    redundant_enabled: Option<bool>,
}

impl SemanticVisitor for KotlinProjectionConflictVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for (type_ref, arg_list) in applied_segments(node) {
            self.check(node, &type_ref, &arg_list, cx, out);
        }
    }
}

impl KotlinProjectionConflictVisitor {
    fn check(
        &mut self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
        arg_list: &SyntaxNode,
        cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let arg_nodes: Vec<SyntaxNode> = arg_list
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_TYPE_PROJECTION
                        | SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                )
            })
            .collect();
        if arg_nodes.is_empty() {
            return;
        }

        // A typealias's arguments aren't those of the class it stands for.
        if cx.type_alias_at(node, type_ref).is_some() {
            return;
        }
        let Some(tid) = cx.resolve_type_ref_at(node, type_ref) else {
            return;
        };
        let Some(item) = class_item_of(cx, tid) else {
            return;
        };
        // Only judge aligned arguments; a count mismatch is K09002/K09003's concern.
        if item.type_params.len() != arg_nodes.len() {
            return;
        }

        for (i, tp) in item.type_params.iter().enumerate() {
            let Some(use_site) = projection_variance(&arg_nodes[i]) else {
                continue;
            };
            // An invariant parameter permits any projection, so it is never
            // flagged. For a variant parameter the projection is either a direct
            // contradiction (a `KProjectionConflict` error — `in` on declared-`out`,
            // or `out` on declared-`in`) or a repeat of the declared variance (a
            // `KRedundantProjection` warning).
            if tp.variance == Variance::Invariant {
                continue;
            }
            // The redundancy check is a warning configuration can turn off,
            // and then it doesn't run; the driver counts the conflict check.
            let (kind, declared) = if use_site == tp.variance {
                let enabled = *self
                    .redundant_enabled
                    .get_or_insert_with(|| cx.check_enabled(DiagnosticKind::KRedundantProjection));
                if !enabled {
                    continue;
                }
                vlie_common::counters::record_check(DiagnosticKind::KRedundantProjection);
                (DiagnosticKind::KRedundantProjection, tp.variance)
            } else {
                (DiagnosticKind::KProjectionConflict, tp.variance)
            };
            let args = if kind == DiagnosticKind::KRedundantProjection {
                // "Projection '{0}' is redundant: type parameter '{1}' is already
                // declared '{0}'." — the projection and declared variance coincide.
                [
                    SmolStr::new(variance_keyword(use_site)),
                    SmolStr::new(tp.name.as_str()),
                    SmolStr::new(""),
                ]
            } else {
                [
                    SmolStr::new(variance_keyword(use_site)),
                    SmolStr::new(variance_keyword(declared)),
                    SmolStr::new(tp.name.as_str()),
                ]
            };
            out.push(Diagnostic::with_args(kind, arg_nodes[i].text_range(), args));
        }
    }
}

/// A single declared type parameter as read off the CST: its name, the range to
/// report at, and every bound written for it — the inline `<T : Bound>` form
/// plus any `where T : Bound` constraints, merged in declaration order.
struct DeclaredTypeParam {
    name: SmolStr,
    range: rowan::TextRange,
    bounds: Vec<TypeRef>,
}

fn is_kotlin_bound_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_FUNCTION_TYPE
    )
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

/// If `bound` is a bare reference to one of the declaration's own type
/// parameters — including the parameter itself, for a degenerate `T : T` bound
/// — (no qualifier, no type arguments), returns that parameter's name. Detected
/// structurally by name — Kotlin's shadowing rules mean a type parameter always
/// binds tighter than an outer class of the same name in its own declaration's
/// bound position, so no resolution is needed or correct here.
fn type_param_bound_target(bound: &TypeRef, declared_names: &[SmolStr]) -> Option<SmolStr> {
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = bound
    else {
        return None;
    };
    if !qualifier.is_empty() || !type_args.is_empty() {
        return None;
    }
    declared_names
        .iter()
        .any(|n| n.as_str() == name.as_str())
        .then(|| SmolStr::new(name.as_str()))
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
                let TypeRef::Named { name, .. } = bound else {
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
                    b,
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

/// K09013 — a `kotlin.reflect.KClass<T>` signature position whose type argument
/// `T` is written nullable (`KClass<Foo?>`), which `KClass` never permits: a
/// `KClass` literal always denotes a non-null runtime class.
pub struct KotlinNullableKClassTypeArgCheck;

impl SemanticCheck for KotlinNullableKClassTypeArgCheck {
    fn name(&self) -> &'static str {
        "KotlinNullableKClassTypeArgCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNullableTypeParameterInKClassSignature]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinNullableKClassTypeArgVisitor)
    }
}

struct KotlinNullableKClassTypeArgVisitor;

impl SemanticVisitor for KotlinNullableKClassTypeArgVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(arg_list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_ARG_LIST)
        else {
            return;
        };
        let arg_nodes: Vec<SyntaxNode> = arg_list
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_TYPE_PROJECTION
                        | SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                )
            })
            .collect();
        // `KClass` takes exactly one type argument; a mismatched count is
        // K09002's concern.
        let [arg_node] = arg_nodes.as_slice() else {
            return;
        };
        // Unwrap a use-site projection (`KClass<out Foo?>`) to the projected type.
        let Some(arg_node) = type_arg_inner(arg_node) else {
            return;
        };
        if arg_node.kind() != SyntaxKind::KT_NULLABLE_TYPE {
            return;
        }

        let type_ref = vlie_def::kotlin_type_ref(node);
        if !matches!(type_ref, TypeRef::Named { .. }) {
            return;
        }
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        if !tid.is(cx.db(), WellKnownType::KotlinKClass) {
            return;
        }

        let arg_name = arg_node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
            .and_then(|inner| {
                if let TypeRef::Named { name, .. } = vlie_def::kotlin_type_ref(&inner) {
                    Some(SmolStr::new(name.as_str()))
                } else {
                    None
                }
            })
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::KNullableTypeParameterInKClassSignature,
            arg_node.text_range(),
            [arg_name],
        ));
    }
}

/// The names of the type parameters declared by `decl`'s own
/// `KT_TYPE_PARAM_LIST`, if any — no bounds, no `where`-clause merge.
fn own_type_param_names(decl: &SyntaxNode) -> Vec<SmolStr> {
    let Some(list) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    else {
        return Vec::new();
    };
    list.children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        .filter_map(|tp| {
            tp.children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|name_node| {
                    name_node
                        .children_with_tokens()
                        .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
                })
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        })
        .collect()
}

/// The names of every type parameter declared by an ancestor class or function
/// of `node`, walking all the way up to the source file — a catch clause deep
/// inside a generic method of a generic class sees both levels' parameters.
fn enclosing_type_param_names(node: &SyntaxNode) -> Vec<SmolStr> {
    node.ancestors()
        .filter(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
            )
        })
        .flat_map(|a| own_type_param_names(&a))
        .collect()
}

/// K09014 — a type parameter used as a `catch` clause's exception type
/// (`catch (e: T)`). Only a concrete `Throwable` subtype can be caught; a type
/// parameter — reified or not — is never a valid catch type.
pub struct KotlinTypeParameterInCatchClauseCheck;

impl SemanticCheck for KotlinTypeParameterInCatchClauseCheck {
    fn name(&self) -> &'static str {
        "KotlinTypeParameterInCatchClauseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTypeParameterInCatchClause]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinTypeParameterInCatchClauseVisitor)
    }
}

struct KotlinTypeParameterInCatchClauseVisitor;

impl SemanticVisitor for KotlinTypeParameterInCatchClauseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CATCH_CLAUSE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(param) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| list.children().find(|c| c.kind() == SyntaxKind::KT_PARAM))
        else {
            return;
        };
        let Some(type_node) = param
            .children()
            .find(|c| is_kotlin_bound_type_node(c.kind()))
        else {
            return;
        };
        let type_ref = vlie_def::kotlin_type_ref(&type_node);
        let names = enclosing_type_param_names(node);
        if let Some(target) = type_param_bound_target(&type_ref, &names) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KTypeParameterInCatchClause,
                type_node.text_range(),
                [target],
            ));
        }
    }
}

/// K09015 — an extension function or property member of a `companion object`
/// whose receiver type is (or bares) the outer class's own type parameter. A
/// companion object has exactly one instance and no type-argument binding for
/// the outer class's type parameters, so they are never in scope as its
/// extension receiver.
pub struct KotlinCompanionExtensionReceiverCheck;

impl SemanticCheck for KotlinCompanionExtensionReceiverCheck {
    fn name(&self) -> &'static str {
        "KotlinCompanionExtensionReceiverCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinCompanionExtensionReceiverVisitor)
    }
}

/// The bare unqualified type name of `ty` without type arguments, if any.
fn bare_type_name(ty: &TypeRef) -> Option<&str> {
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = ty.unannotated()
    else {
        return None;
    };
    (qualifier.is_empty() && type_args.is_empty()).then_some(name.as_str())
}

/// The nearest enclosing declaration (including `node` itself) that declares a
/// type parameter named `name` in lexical scope of `node`.
fn resolve_type_param_owner(node: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    crate::semantic::type_param_owners(node).find_map(|(decl, via)| {
        let in_modifiers = via.is_some_and(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST);
        (!in_modifiers && own_type_param_names(&decl).iter().any(|p| p == name)).then_some(decl)
    })
}

/// Whether `class_body` directly declares a nested class, object, or typealias
/// named `name`.
fn body_declares_classifier(class_body: &SyntaxNode, name: &str) -> bool {
    class_body.children().any(|child| {
        matches!(
            child.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_TYPEALIAS_DECL
        ) && super::receivers::decl_name(&child).as_deref() == Some(name)
    })
}

struct KotlinCompanionExtensionReceiverVisitor;

impl SemanticVisitor for KotlinCompanionExtensionReceiverVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL, SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(receiver_node) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
        else {
            return;
        };
        // Only direct members of a `companion object` body are subject to
        // K09015 — members of nested classes, objects, anonymous object
        // expressions (`KT_OBJECT_LITERAL`), and local declarations are not.
        let Some(class_body) = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        let Some(container) = class_body
            .parent()
            .filter(|p| super::receivers::is_class_like(p.kind()))
        else {
            return;
        };
        if container.kind() != SyntaxKind::KT_OBJECT_DECL || !has_modifier(&container, "companion")
        {
            return;
        }
        let Some(outer_class) = container
            .ancestors()
            .skip(1)
            .find(|a| super::receivers::is_class_like(a.kind()))
            .filter(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
        else {
            return;
        };
        let Some(type_node) = receiver_node
            .children()
            .find(|c| is_kotlin_bound_type_node(c.kind()))
        else {
            return;
        };
        let type_ref = vlie_def::kotlin_type_ref(&type_node);
        let Some(target) = bare_type_name(&type_ref) else {
            return;
        };
        // A classifier or typealias declared inside the companion object
        // itself is in scope and shadows the unavailable outer type parameter.
        if body_declares_classifier(&class_body, target) {
            return;
        }
        // Resolve the type parameter binding in lexical scope: if a nearer
        // declaration (such as the extension member's own `<T>`) binds the
        // name, it does not refer to the outer class's type parameter.
        if resolve_type_param_owner(&type_node, target).as_ref() == Some(&outer_class) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter,
                receiver_node.text_range(),
                [SmolStr::new(target)],
            ));
        }
    }
}
