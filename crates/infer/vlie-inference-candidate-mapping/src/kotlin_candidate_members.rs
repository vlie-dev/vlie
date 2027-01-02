// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Converts member candidates for Kotlin calls and checks override relationships.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, Receiver, Site, TypeArgFit};

use vlie_inference_candidate_preparation::kotlin_call_mapping::candidate_is_java;
/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
use vlie_inference_candidate_preparation::kotlin_receiver_members::inherited_members;
use vlie_inference_candidate_preparation::kotlin_receiver_members::same_override_parameters;
use vlie_inference_receiver_lookup::kotlin_member_signatures::MemberRoot;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ReceiverMember;
use vlie_inference_receiver_lookup::kotlin_member_signatures::explicit_type_arg_count_fits;

/// [`receiver_members`](vlie_inference_candidate_preparation::kotlin_receiver_members::receiver_members)
/// of a receiver whose members come from several classes, a type
/// parameter's bounds or an intersection's parts, with
/// inheritance applied across all of them: a method two of them inherit is
/// met once, and one that a class of either overrides is no member. Each
/// method comes with the class in `classes` that reaches it first.
pub fn members_of_classes<'db>(
    ctx: &InferenceContext<'db>,
    classes: &[Type<'db>],
    method_name: &str,
    super_access: bool,
) -> Vec<(Type<'db>, ReceiverMember<'db>)> {
    let roots: Vec<MemberRoot<'_, 'db>> = classes
        .iter()
        .filter_map(|&class| match class.kind(ctx.db) {
            TypeKind::Applied { base, args, .. } => Some(MemberRoot {
                tid: *base,
                args,
                written: Some(class),
                supers: vlie_type_hierarchy::supertypes::parameterized_supertypes(
                    ctx.db, ctx.view, class,
                )
                .iter()
                .copied()
                .collect(),
            }),
            _ => None,
        })
        .collect();
    inherited_members(ctx, &roots, method_name, super_access)
        .into_iter()
        .filter_map(|(root, member)| Some((roots[root].written?, member)))
        .collect()
}

/// Whether a Kotlin member overrides an inherited Java method. Re-read the
/// declaration before call-site argument mapping and compare each inherited
/// signature through the declaring class's own type arguments.
pub(crate) fn overrides_java_method<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    let Some(own) = Candidate::of(ctx, name, Site::Declared) else {
        return false;
    };
    let erased = |candidate: &Candidate<'db>| {
        candidate
            .params
            .iter()
            .map(|&ty| vlie_inference_type_attribution::application_diagnostics::erasure(ctx, ty))
            .collect::<Vec<_>>()
    };
    let own_params = erased(&own);
    if own_params.iter().any(|ty| ty.has_error(ctx.db)) {
        return false;
    }
    let root =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, owner);
    let inherited =
        vlie_type_overrides::abstract_members::inherited_method_closure(ctx.db, ctx.view, owner);
    let mut java_methods_by_owner: FxHashMap<TypeId<'db>, smallvec::SmallVec<[u32; 2]>> =
        FxHashMap::default();
    for method in &inherited.methods {
        if !method.is_static && method.name.as_str() == own.method_name.as_str() {
            java_methods_by_owner
                .entry(method.owner)
                .or_default()
                .push(method.index);
        }
    }
    if java_methods_by_owner.is_empty() {
        return false;
    }
    let mut non_java_owners: FxHashSet<TypeId<'db>> = FxHashSet::default();
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, root)
        .iter()
        .copied()
        .any(|ty| {
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return false;
            };
            let Some(indices) = java_methods_by_owner.get(base) else {
                return false;
            };
            if non_java_owners.contains(base) {
                return false;
            }
            if !vlie_inference_context::utils::owner_is_java(ctx, *base) {
                non_java_owners.insert(*base);
                return false;
            }
            let site = Site::Receiver(Receiver {
                ty,
                whole: root,
                written: None,
            });
            indices.iter().any(|&member_index| {
                let name = ResolvedName::Member {
                    owner: *base,
                    member_index,
                };
                Candidate::of(ctx, &name, site).is_some_and(|parent| {
                    let params = erased(&parent);
                    !params.iter().any(|ty| ty.has_error(ctx.db))
                        && same_override_parameters(ctx, (&own, &own_params), (&parent, &params))
                })
            })
        })
}

/// The candidates of a Kotlin call with explicit type arguments `witnesses`.
/// Kotlin's `MapTypeArguments` resolution stage requires the count to match,
/// including non-generic declarations. Substitute the witnesses before
/// testing applicability and specificity; if no count matches, retain the
/// declarations for recovery but mark them inapplicable.
pub fn with_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    lists: Vec<Candidate<'db>>,
    call: vlie_hir_queries::ExprId<'db>,
    witnesses: &[Type<'db>],
) -> Vec<Candidate<'db>> {
    if witnesses.is_empty() {
        return lists;
    }
    let applied: Vec<Candidate<'db>> = lists
        .iter()
        .filter_map(|sig| {
            if !explicit_type_arg_count_fits(sig, witnesses.len()) {
                return None;
            }
            let own = sig.type_params.as_ref()?;
            let callee_is_java = candidate_is_java(ctx, &sig.name);
            let adapted = vlie_type_nullability_java::adapt_explicit_java_type_args(
                ctx.nullability_scope(),
                callee_is_java,
                witnesses,
            );
            let adapted =
                vlie_inference_type_attribution::application_diagnostics::kotlin_witness_substitution(ctx, call, own, &adapted);
            Some(vlie_inference_receiver_lookup::overload_inputs::with_type_args_applied(
                ctx, sig, own, &adapted,
            ))
        })
        .collect();
    if applied.is_empty() {
        lists
            .into_iter()
            .map(|mut candidate| {
                candidate.type_arg_fit = TypeArgFit::WrongCount;
                candidate
            })
            .collect()
    } else {
        applied
    }
}
