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
use vlie_common::{Diagnostic, DiagnosticKind, KotlincChange, SyntaxKind};
use vlie_def::{TypeRef, Variance};
use vlie_infer::SubtypeChecker;
use vlie_parser::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at};

mod bounds;
mod parameter_uses;

pub(super) use bounds::KotlinTypeParamBoundErrorsCheck;
pub(super) use parameter_uses::{
    KotlinCompanionExtensionReceiverCheck, KotlinTypeParameterInCatchClauseCheck,
    companion_receiver_type_parameter,
};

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
        let forbidden = forbidden_outer_arguments(node, cx);
        for (type_ref, arg_list) in applied_segments(node) {
            if forbidden.contains(&arg_list.text_range()) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KTypeArgumentsNotAllowed,
                    arg_list.text_range(),
                ));
            } else {
                check_arity(node, &type_ref, &arg_list, cx, out);
            }
        }
    }
}

/// The forbidden argument lists written on a class whose member the type goes on to
/// name when that member isn't `inner`: `Outer<Int>.Nested`, whose `Nested`
/// has none of `Outer`'s type parameters. Their arity is immaterial, so only
/// K09003 can report an arity error on one of these lists.
fn forbidden_outer_arguments(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> FxHashSet<rowan::TextRange> {
    let mut forbidden = FxHashSet::default();
    let mut member = vlie_def::kotlin_type_ref(node);
    let mut lists = segment_arguments(node);
    lists.pop();
    for list in lists.into_iter().rev() {
        let Some(owner) = member.qualifier_type_ref() else {
            break;
        };
        if let Some(list) = list
            && supplied_type_arguments(&list) != 0
            && let Some(class) = cx.resolve_type_ref_at(node, &member)
            && cx.type_alias_loc_at(node, &member).is_none()
            && !cx.type_decl(class).is_inner_class(cx.db())
            && let Some(outer) = cx.resolve_type_ref_at(node, &owner)
            && !vlie_hir::class_type_params(cx.db(), cx.view(), outer).is_empty()
        {
            forbidden.insert(list.text_range());
        }
        member = owner;
    }
    forbidden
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

/// Whether the type `node` is part of the type that a declaration states for
/// itself or its value, or of a supertype. The type of a receiver, a bound or
/// a getter and a type that an expression names are none.
fn is_in_declared_type(node: &SyntaxNode) -> bool {
    let in_function_type = |part: &SyntaxNode| {
        matches!(
            part.kind(),
            SyntaxKind::KT_PARAM | SyntaxKind::KT_PARAM_LIST
        ) && part
            .ancestors()
            .skip(1)
            .take(2)
            .any(|parent| parent.kind() == SyntaxKind::KT_FUNCTION_TYPE)
    };
    let owner = node.ancestors().skip(1).find(|part| {
        !(super::resolution::is_type_node(part.kind())
            || matches!(
                part.kind(),
                SyntaxKind::KT_TYPE_ARG_LIST | SyntaxKind::KT_TYPE_PROJECTION
            )
            || in_function_type(part))
    });
    owner.is_some_and(|owner| {
        !matches!(
            owner.kind(),
            SyntaxKind::KT_AS_EXPR
                | SyntaxKind::KT_IS_EXPR
                | SyntaxKind::KT_WHEN_CONDITION
                | SyntaxKind::KT_CALL_EXPR
                | SyntaxKind::KT_CALLABLE_REF
                | SyntaxKind::KT_RECEIVER_TYPE
                | SyntaxKind::KT_TYPE_PARAM
                | SyntaxKind::KT_TYPE_CONSTRAINT
                | SyntaxKind::KT_GETTER
        )
    })
}

/// Number of complete argument entries in a written list.
fn supplied_type_arguments(arg_list: &SyntaxNode) -> usize {
    arg_list
        .children()
        .filter(|c| is_type_argument_entry(c.kind()))
        .count()
}

fn is_type_argument_entry(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_TYPE_PROJECTION
            | SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
    )
}

/// Count the argument slots established by commas. A recovered argument
/// following another without a comma may belong to the same slot. Empty
/// comma-separated projections still count as arguments.
fn minimum_supplied_type_arguments(arg_list: &SyntaxNode) -> usize {
    let mut count = 0;
    let mut new_slot = true;
    for element in arg_list.children_with_tokens() {
        if element.kind() == SyntaxKind::COMMA {
            new_slot = true;
        } else if new_slot && is_type_argument_entry(element.kind()) {
            count += 1;
            new_slot = false;
        }
    }
    count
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
    let supplied = supplied_type_arguments(arg_list);
    if supplied == 0 {
        return;
    }

    let TypeRef::Named { name, .. } = type_ref.unannotated() else {
        return;
    };
    // A type parameter takes no arguments at all, whatever their number.
    if kotlin_type_parameter_at(node, type_ref) {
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
    if supplied == declared
        || (declared < supplied && declared >= minimum_supplied_type_arguments(arg_list))
    {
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
        let type_params = vlie_hir::class_type_params(cx.db(), cx.view(), tid);
        // A count mismatch is K09002/K09003's concern; only bound-check aligned
        // arguments.
        if type_params.len() != arg_nodes.len() {
            return;
        }

        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        for (i, tp) in type_params.iter().enumerate() {
            // The declaration reader resolves nominal bounds in their own
            // context, including class-file signatures and intersections.
            let bounds = cx.type_decl(tid).type_param_bounds(cx.db(), i);
            if bounds.is_empty() {
                continue;
            }
            let Some(arg_node) = type_arg_inner(&arg_nodes[i]) else {
                continue;
            };
            let arg_ref = vlie_def::kotlin_type_ref(&arg_node);
            let TypeRef::Named { name: arg_name, .. } = arg_ref.unannotated() else {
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
/// modifier list. A bare argument carries no variance, and neither does a star
/// projection, which takes no modifier (`K02011`).
fn projection_variance(node: &SyntaxNode) -> Option<Variance> {
    if node.kind() != SyntaxKind::KT_TYPE_PROJECTION
        || node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::STAR)
    {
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
            redundant_in_any_type: None,
        })
    }
}

struct KotlinProjectionConflictVisitor {
    /// Whether configuration leaves `KRedundantProjection` on, asked once per
    /// file at the first projection that needs the answer (REQ-3915).
    redundant_enabled: Option<bool>,
    /// Whether the compiler checks every written type for a redundant
    /// projection, asked where the answer is needed too.
    redundant_in_any_type: Option<bool>,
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
        let type_params = vlie_hir::class_type_params(cx.db(), cx.view(), tid);
        // Only judge aligned arguments; a count mismatch is K09002/K09003's concern.
        if type_params.len() != arg_nodes.len() {
            return;
        }

        for (i, tp) in type_params.iter().enumerate() {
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
                let in_any_type = *self.redundant_in_any_type.get_or_insert_with(|| {
                    vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
                        .kotlinc_has(KotlincChange::RedundantProjectionInAnyType)
                });
                if !enabled || (!in_any_type && !is_in_declared_type(node)) {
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

pub(super) fn is_kotlin_bound_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_FUNCTION_TYPE
    )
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
    } = bound.unannotated()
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
        if !matches!(type_ref.unannotated(), TypeRef::Named { .. }) {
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
                if let TypeRef::Named { name, .. } = vlie_def::kotlin_type_ref(&inner).unannotated()
                {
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
