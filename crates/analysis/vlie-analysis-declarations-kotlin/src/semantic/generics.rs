// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin generics & type-argument diagnostics (theme 09).
//!
//! Semantic analysis over the CST plus the declaration model: it resolves the
//! head of each written type and compares the number of type arguments supplied
//! against the base declaration's arity. It needs a resolved declaration but no
//! expression type, so it lives in the semantic tier (not inference).

use smol_str::{SmolStr, format_smolstr};
use vlie_core::KotlincChange;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::{SubtypeChecker, TypePrinter, type_parameter_upper_bounds};
use vlie_item_tree::{TypeRef, Variance};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_hierarchy::type_resolve::substitute_enclosing;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_views::{substitute_owner_type_params, type_keys::collect_type_variable_owners};

use vlie_analysis_semantic_context::semantic::common::source_text;
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at,
};

use super::resolution::is_type_node;

mod bounds;
mod parameter_uses;

pub use bounds::KotlinTypeParamBoundErrorsCheck;
pub(super) use parameter_uses::companion_receiver_type_parameter;
pub use parameter_uses::{
    KotlinCompanionExtensionReceiverCheck, KotlinTypeParameterInCatchClauseCheck,
};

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

    /// A type with several wrong lists is reported once, at the last of them,
    /// and one that doesn't resolve is not judged, as kotlinc does.
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut member: Option<TypeRef> = None;
        for (type_ref, list) in type_prefixes(node).zip(segment_arguments(node).into_iter().rev()) {
            let list = list.filter(|list| type_arguments(list).next().is_some());
            let forbidden = match &member {
                // A type parameter takes no arguments at all.
                None if kotlin_type_parameter_at(node, &type_ref) => true,
                None if !resolves(node, &type_ref, cx) => return,
                None => false,
                Some(member) => {
                    resolves(node, &type_ref, cx) && !has_outer_arguments(node, member, cx)
                }
            };
            let report = list.and_then(|list| {
                if forbidden {
                    let kind = DiagnosticKind::KTypeArgumentsNotAllowed;
                    Some(Diagnostic::new(kind, list.text_range()))
                } else {
                    wrong_number(node, &type_ref, &list, cx)
                }
            });
            if report.is_some() {
                out.extend(report);
                return;
            }
            member = Some(type_ref);
        }
    }
}

/// Whether `type_ref`, a name in the type at `node`, is that of a class or a
/// typealias.
fn resolves(node: &SyntaxNode, type_ref: &TypeRef, cx: &SemanticContext<'_>) -> bool {
    cx.type_alias_loc_at(node, type_ref).is_some()
        || cx.resolve_type_ref_at(node, type_ref).is_some()
}

/// Whether `member`, a qualified name in the type at `node`, has the type
/// arguments of the class it is in. A class that isn't `inner` has none of
/// them, as `Nested` in `Outer<Int>.Nested`, and neither has a typealias.
fn has_outer_arguments(node: &SyntaxNode, member: &TypeRef, cx: &SemanticContext<'_>) -> bool {
    cx.type_alias_loc_at(node, member).is_none()
        && cx
            .resolve_type_ref_at(node, member)
            .is_some_and(|class| cx.type_decl(class).is_inner_class(cx.db()))
}

/// The possibly qualified type `user_type` and each type that qualifies it,
/// the innermost first: `Outer.Inner`, then `Outer`.
fn type_prefixes(user_type: &SyntaxNode) -> impl Iterator<Item = TypeRef> {
    std::iter::successors(Some(vlie_item_tree::kotlin_type_ref(user_type)), |ty| {
        ty.qualifier_type_ref()
    })
}

/// The type argument list of each name of the possibly qualified type
/// `user_type`, in order. A list without a name before it belongs to none.
fn segment_arguments(user_type: &SyntaxNode) -> Vec<Option<SyntaxNode>> {
    let mut lists: Vec<Option<SyntaxNode>> = Vec::new();
    for child in user_type.children_with_tokens() {
        match child.kind() {
            // Extension receivers can carry bare identifier tokens instead of
            // name-reference nodes. Both forms introduce a type segment.
            SyntaxKind::KT_NAME_REF | SyntaxKind::IDENT => lists.push(None),
            SyntaxKind::KT_TYPE_ARG_LIST => {
                if let Some(list) = lists.last_mut() {
                    *list = child.into_node();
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
    let mut segments: Vec<_> = segment_arguments(user_type)
        .into_iter()
        .rev()
        .zip(type_prefixes(user_type))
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
        !(is_type_node(part.kind())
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

/// The arguments of a written list, each a projection that holds its type.
fn type_arguments(arg_list: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
    arg_list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PROJECTION)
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
        } else if new_slot && element.kind() == SyntaxKind::KT_TYPE_PROJECTION {
            count += 1;
            new_slot = false;
        }
    }
    count
}

/// K09002 for the arguments `arg_list`, at least one, that `type_ref`, a name
/// in the type at `node`, has.
fn wrong_number(
    node: &SyntaxNode,
    type_ref: &TypeRef,
    arg_list: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> Option<Diagnostic> {
    let supplied = type_arguments(arg_list).count();
    let TypeRef::Named { name, .. } = type_ref.unannotated() else {
        return None;
    };
    // A typealias declares its own type parameters, whatever the type it
    // stands for has.
    let declared = if let Some(alias) = cx.type_alias_at(node, type_ref) {
        alias.type_params.len()
    } else {
        let class = cx.resolve_type_ref_at(node, type_ref)?;
        vlie_hir_queries::class_type_params(cx.db(), cx.view(), class).len()
    };
    let fits = supplied == declared
        || (declared < supplied && declared >= minimum_supplied_type_arguments(arg_list));
    (!fits).then(|| {
        Diagnostic::with_args(
            DiagnosticKind::KWrongNumberOfTypeArguments,
            arg_list.text_range(),
            [
                SmolStr::new(name.as_str()),
                SmolStr::new(declared.to_string()),
            ],
        )
    })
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

/// The type that a type argument projects, or `None` for a star projection.
fn projected_type(argument: &SyntaxNode) -> Option<SyntaxNode> {
    argument.children().find(|c| is_type_node(c.kind()))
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

/// Keep the spelling used by K09006 while comparing the complete resolved type.
fn argument_name(node: &SyntaxNode) -> SmolStr {
    let written = vlie_item_tree::kotlin_type_ref(node);
    match written.unannotated() {
        TypeRef::Named { name, nullable, .. } => {
            let mark = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            format_smolstr!("{name}{mark}")
        }
        _ => SmolStr::new(source_text(node)),
    }
}

fn bound_name<'db>(bound: Type<'db>, cx: &SemanticContext<'db>) -> SmolStr {
    if let TypeKind::Applied { base, .. } = bound.kind(cx.db())
        && let Some(name) = base.fqn(cx.db()).class_path.last()
    {
        return name.as_str().into();
    }
    TypePrinter::new(cx.db()).display_type(bound).into()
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
        let arg_nodes: Vec<SyntaxNode> = type_arguments(arg_list).collect();
        if arg_nodes.is_empty() {
            return;
        }

        // A typealias's arguments aren't those of the class it stands for.
        if cx.type_alias_at(node, type_ref).is_some() {
            return;
        }
        let db = cx.db();
        let applied = cx.resolved_kotlin_type_at(node, type_ref);
        let TypeKind::Applied {
            base: tid,
            args,
            outer,
        } = applied.kind(db)
        else {
            return;
        };
        let type_params = vlie_hir_queries::class_type_params(db, cx.view(), *tid);
        // A count mismatch is K09002/K09003's concern.
        if type_params.len() != arg_nodes.len() || args.len() != arg_nodes.len() {
            return;
        }
        // KClass has only the non-null Any bound, checked by K09013.
        if tid.is(db, WellKnownType::KotlinKClass) {
            return;
        }

        // Substitute the actual types for sibling parameters in F-bounds
        // and dependent bounds. A star supplies no type to compare.
        let solved: Vec<_> = args
            .iter()
            .map(|arg| arg.inner().unwrap_or_else(|| Type::new_error(db)))
            .collect();
        let mut rigid = rustc_hash::FxHashSet::default();
        for argument in &solved {
            collect_type_variable_owners(db, *argument, &mut rigid);
        }
        if let Some(outer) = outer {
            collect_type_variable_owners(db, *outer, &mut rigid);
        }
        let contains_alias_parameter = |owners: &rustc_hash::FxHashSet<vlie_salsa::TypeId<'_>>| {
            owners.iter().any(|owner| {
                matches!(
                    owner.origin_ref(db),
                    vlie_salsa::DeclOrigin::TypeAliasTypeParams { .. }
                )
            })
        };
        let has_alias_arguments = contains_alias_parameter(&rigid);
        let mut checker = SubtypeChecker::with_distinct_rigid(db, cx.view(), rigid);
        for ((index, param), (arg_node, argument)) in (0u16..)
            .zip(type_params.iter())
            .zip(arg_nodes.iter().zip(solved.iter().copied()))
        {
            let Some(written) = projected_type(arg_node) else {
                continue;
            };
            let bounds = type_parameter_upper_bounds(db, cx.view(), *tid, index);
            let broken = bounds.into_iter().find_map(|bound| {
                let bound = substitute_enclosing(db, *outer, bound);
                let bound = substitute_owner_type_params(db, *tid, bound, &solved, None);
                // Kotlin checks a type alias's own parameter constraints
                // when the alias is expanded with actual arguments.
                let alias_parameter = |ty| {
                    if !has_alias_arguments {
                        return false;
                    }
                    let mut owners = rustc_hash::FxHashSet::default();
                    collect_type_variable_owners(db, ty, &mut owners);
                    contains_alias_parameter(&owners)
                };
                (!alias_parameter(argument)
                    && !alias_parameter(bound)
                    && !checker.is_subtype(argument, bound))
                .then(|| bound_name(bound, cx))
            });
            if let Some(bound) = broken {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KUpperBoundViolated,
                    arg_node.text_range(),
                    [
                        argument_name(&written),
                        SmolStr::new(param.name.as_str()),
                        bound,
                    ],
                ));
            }
        }
    }
}

/// The use-site variance written on a type argument: `out` (covariant) or
/// `in` (contravariant), read from its modifier list. A bare argument carries
/// no variance, and neither does a star projection, which takes no modifier
/// (`K02011`).
fn projection_variance(argument: &SyntaxNode) -> Option<Variance> {
    projected_type(argument)?;
    argument
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)?
        .children_with_tokens()
        .find_map(|modifier| match modifier.kind() {
            SyntaxKind::KT_IN_KW => Some(Variance::Contravariant),
            // `out` is a soft keyword, and the only one of a projection.
            SyntaxKind::IDENT => Some(Variance::Covariant),
            _ => None,
        })
}

/// The keyword that writes a variance other than the invariant one.
fn variance_keyword(variance: Variance) -> SmolStr {
    SmolStr::new_static(if variance == Variance::Contravariant {
        "in"
    } else {
        "out"
    })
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
        let arg_nodes: Vec<SyntaxNode> = type_arguments(arg_list).collect();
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
        let type_params = vlie_hir_queries::class_type_params(cx.db(), cx.view(), tid);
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
            let range = arg_nodes[i].text_range();
            if use_site != tp.variance {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KProjectionConflict,
                    range,
                    [
                        variance_keyword(use_site),
                        variance_keyword(tp.variance),
                        SmolStr::new(tp.name.as_str()),
                    ],
                ));
                continue;
            }
            let enabled = *self
                .redundant_enabled
                .get_or_insert_with(|| cx.check_enabled(DiagnosticKind::KRedundantProjection));
            if !enabled {
                continue;
            }
            let in_any_type = *self.redundant_in_any_type.get_or_insert_with(|| {
                vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
                    .kotlinc_has(KotlincChange::RedundantProjectionInAnyType)
            });
            if !in_any_type && !is_in_declared_type(node) {
                continue;
            }
            vlie_runtime::counters::record_check(DiagnosticKind::KRedundantProjection);
            out.push(Diagnostic::with_args(
                DiagnosticKind::KRedundantProjection,
                range,
                [variance_keyword(use_site), SmolStr::new(tp.name.as_str())],
            ));
        }
    }
}

/// Only an unqualified name without type arguments can bind a sibling
/// type parameter. Such a parameter shadows an outer class of that name.
fn bare_type_name(bound: &TypeRef) -> Option<&str> {
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = bound.unannotated()
    else {
        return None;
    };
    (qualifier.is_empty() && type_args.is_empty()).then(|| name.as_str())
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
        let arg_nodes: Vec<SyntaxNode> = type_arguments(&arg_list).collect();
        // `KClass` takes exactly one type argument; a mismatched count is
        // K09002's concern.
        let [argument] = arg_nodes.as_slice() else {
            return;
        };
        let Some(argument) = projected_type(argument) else {
            return;
        };
        let argument_ref = vlie_item_tree::kotlin_type_ref(&argument);
        let name = match argument_ref.unannotated() {
            TypeRef::Named {
                name,
                nullable: Nullability::Nullable,
                ..
            } => SmolStr::new(name.as_str()),
            TypeRef::Function {
                nullable: Nullability::Nullable,
                ..
            } => SmolStr::new(source_text(&argument)),
            _ => return,
        };

        // A typealias's argument isn't that of the class it stands for.
        let type_ref = vlie_item_tree::kotlin_type_ref(node);
        if cx.type_alias_loc_at(node, &type_ref).is_some()
            || cx
                .resolve_type_ref_at(node, &type_ref)
                .is_none_or(|class| !class.is(cx.db(), WellKnownType::KotlinKClass))
        {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::KNullableTypeParameterInKClassSignature,
            argument.text_range(),
            [name],
        ));
    }
}
