// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether an invocation receiver satisfies a candidate's constraints.

use crate::candidate_constraints::CandidateOps as _;
use std::sync::Arc;
use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use crate::receiver_reachability::Reached;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_receiver_constraints::receiver_call_constraints::builder_receiver_fits;
use vlie_inference_receiver_constraints::receiver_call_constraints::extension_receiver;
use vlie_inference_type_attribution::invocation_types::ExtensionReceiver;

/// Whether a Kotlin call through a receiver of type `actual`, or a call
/// without one, can invoke `candidate`: an extension takes a receiver of its
/// own receiver type and nothing else takes any. An extension on its own type
/// parameter takes what meets the parameter's bounds. Per the Kotlin Language
/// Specification ("Type system -> Type parameters / Upper bounds" and
/// "Overload resolution -> Call with an explicit receiver"), a type-parameter
/// or intersection receiver is checked against its resolved upper-bound
/// classes and receiver type arguments; function types expose their
/// parameterized function classes. Unknown, bottom, or unresolved-bound
/// receivers fit every extension for recovery.
///
/// A call without a receiver can invoke every source candidate, as an
/// implicit receiver may supply an extension's.
pub fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Reached<'db>,
    actual: Option<Type<'db>>,
) -> bool {
    let formal = match extension_receiver(ctx, candidate) {
        ExtensionReceiver::NotAFunction => return true,
        ExtensionReceiver::Library(formal) => match (formal, actual) {
            (None, _) => return actual.is_none(),
            (Some(_), None) => return false,
            (Some(formal), Some(_)) => formal,
        },
        ExtensionReceiver::Source(formal) => match (formal, actual) {
            (_, None) => return true,
            (None, Some(_)) => return false,
            (Some(formal), Some(_)) => formal,
        },
    };
    let Some(actual) = actual else {
        return true;
    };
    if formal.is_empty() {
        return takes_receiver_arguments(ctx, candidate, actual);
    }
    let vlie_inference_receiver_lookup::receiver_bounds::ReceiverBounds::Classes(classes) =
        vlie_inference_receiver_lookup::receiver_bounds::receiver_bound_classes(ctx, actual)
    else {
        return true;
    };
    let all_top = formal.iter().all(|&formal| {
        formal.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
            || formal.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
    });
    if !all_top {
        let platform = ctx.view.target_platform(ctx.db);
        type ClassBoundEntry<'db> = (Type<'db>, TypeId<'db>, Option<Arc<[Type<'db>]>>);
        let mut class_entries: smallvec::SmallVec<[ClassBoundEntry<'db>; 1]> = classes
            .iter()
            .filter_map(|&class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some((class, *base, None)),
                _ => None,
            })
            .collect();
        let class_matches = formal.iter().all(|&formal| {
            let same =
                |other| vlie_declaration_types::same_mapped_type(ctx.db, platform, formal, other);
            formal.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
                || formal.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
                || class_entries.iter().any(|(_, base, _)| same(*base))
                || class_entries.iter_mut().any(|(class, _, supertypes)| {
                    let supers = supertypes.get_or_insert_with(|| {
                        vlie_type_hierarchy::supertypes::parameterized_supertypes(
                            ctx.db, ctx.view, *class,
                        )
                    });
                    supers.iter().any(|ty| {
                        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if same(*base))
                    })
                })
        });
        if !class_matches {
            return false;
        }
    }
    classes.is_empty()
        || classes
            .iter()
            .any(|&class| takes_receiver_arguments(ctx, candidate, class))
}

/// Whether the extension `candidate`, whose receiver has the class of the
/// type `actual`, takes its type arguments too: `Iterable<Int>.sum()` has no
/// receiver in a `List<Double>`. An inner class also takes the arguments of
/// its enclosing instance. A type argument that isn't known yet fits.
pub fn takes_receiver_arguments<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Reached<'db>,
    actual: Type<'db>,
) -> bool {
    let in_builder = actual.has_infer_var(ctx.db) && !vlie_inference_context::utils::is_java(ctx);
    if actual.has_error(ctx.db) || (actual.has_solver_state(ctx.db) && !in_builder) {
        return true;
    }
    let Some(extension) = vlie_inference_context::state::Candidate::extension_function(
        ctx,
        candidate,
        candidate.site(ctx),
    ) else {
        return true;
    };
    let Some(formal) = extension.params.first() else {
        return true;
    };
    let needs_arguments = match formal.kind(ctx.db) {
        TypeKind::Applied { args, outer, .. } => !args.is_empty() || outer.is_some(),
        TypeKind::Function { .. } => true,
        _ => false,
    };
    if !needs_arguments || formal.has_error(ctx.db) {
        return true;
    }
    if in_builder {
        return builder_receiver_fits(ctx, &extension, *formal, actual);
    }
    // The call itself reports a receiver that can be null.
    let actual = Type::new(ctx.db, actual.kind(ctx.db).clone(), Nullability::NotNull);
    crate::delegate_receiver_solving::receiver_solution(ctx, &extension, actual).is_some()
}
