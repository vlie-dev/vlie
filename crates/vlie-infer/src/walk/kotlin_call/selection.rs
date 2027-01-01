// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applicability and specificity for a single level of Kotlin's overload tower.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;
use crate::walk::candidate::Candidate;
use crate::walk::overload::{arg_type, callback_shapes_fit};

use super::candidate::KotlinCandidate;
use super::mapping::CandidateMapping;
use super::{ConvertedParameters, has_low_priority, with_explicit_type_args};

/// Selection and recovery within a single Kotlin scope level. A caller asks
/// the next level only when this one has no applicable candidate.
pub(in crate::walk) struct KotlinSelection<'db> {
    candidates: Vec<KotlinCandidate<'db>>,
    applicable: Vec<usize>,
    best: Option<usize>,
    compare_converted: bool,
    filtered_by_type_args: bool,
}

impl<'db> KotlinSelection<'db> {
    /// Select a call with its mapped arguments and explicit type arguments.
    pub(in crate::walk) fn of_candidates(
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        call: ExprId<'db>,
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        witnesses: &[Type<'db>],
    ) -> Self {
        let types: Vec<_> = arg_tys.iter().map(|ty| arg_type(ctx, ty)).collect();
        let raw_count = candidates.len();
        let prepared = with_explicit_type_args(ctx, candidates, call, witnesses);
        let filtered_by_type_args = !witnesses.is_empty() && prepared.len() < raw_count;
        let mut selection = Self::select(ctx, prepared, Some(call), &types, args, witnesses, true);
        selection.filtered_by_type_args = filtered_by_type_args;
        selection
    }

    /// Select already prepared candidates when the written call is unavailable.
    pub(in crate::walk) fn among(
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self {
        Self::select(ctx, candidates, None, types, args, &[], true)
    }

    fn select(
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        call: Option<ExprId<'db>>,
        types: &[Type<'db>],
        args: &[ExprId<'db>],
        witnesses: &[Type<'db>],
        discriminate_generics: bool,
    ) -> Self {
        debug_assert!(!crate::walk::flow::is_java(ctx));
        let mut candidates: Vec<_> = candidates
            .into_iter()
            .map(|c| KotlinCandidate::new(ctx, c, call, args, types.len(), witnesses))
            .collect();
        let shapes: Vec<_> = candidates
            .iter()
            .map(|c| {
                c.signature.type_args_fit()
                    && c.effective_params
                        .as_ref()
                        .is_some_and(|p| callback_shapes_fit(ctx, &c.signature, p, args))
            })
            .collect();
        let known_shape = shapes.iter().any(|&matches| matches);
        let mut applicable: Vec<_> = candidates
            .iter_mut()
            .enumerate()
            .filter_map(|(i, candidate)| {
                ctx.db.unwind_if_revision_cancelled();
                ((!known_shape || shapes[i]) && candidate.applies(ctx, types, args)).then_some(i)
            })
            .collect();
        if applicable
            .iter()
            .any(|&i| candidates[i].signature.accessible)
        {
            applicable.retain(|&i| candidates[i].signature.accessible);
        }
        // A low-priority declaration is chosen only when no other applies.
        if applicable.len() > 1 {
            let normal: Vec<_> = applicable
                .iter()
                .copied()
                .filter(|&i| !has_low_priority(ctx, &candidates[i].signature.name))
                .collect();
            if !normal.is_empty() {
                applicable = normal;
            }
        }
        // K2 prefers candidates that accept callable references directly over
        // candidates requiring callable-reference adaptation (defaults,
        // `vararg`, `Unit` coercion, or `suspend` conversion).
        if applicable.len() > 1
            && applicable
                .iter()
                .any(|&i| !candidates[i].adapted_callable_refs)
        {
            applicable.retain(|&i| !candidates[i].adapted_callable_refs);
        }
        if applicable.len() > 1 {
            for &i in &applicable {
                candidates[i].converted_params = candidates[i]
                    .effective_params
                    .as_deref()
                    .and_then(|params| ConvertedParameters::for_call(ctx, params, types, args));
            }
            let preferred: Vec<_> = applicable
                .iter()
                .copied()
                .filter(|&i| !candidates[i].has_low_priority_sam_conversion(ctx))
                .collect();
            if !preferred.is_empty() {
                applicable = preferred;
            }
        }
        let compare_converted = applicable
            .iter()
            .any(|&i| candidates[i].uses_sam_conversion());
        let mut selection = Self {
            candidates,
            applicable,
            best: None,
            compare_converted,
            filtered_by_type_args: false,
        };
        selection.best = selection.find_best(ctx);
        if discriminate_generics && !selection.is_unique(ctx) {
            // Without a unique most-specific declaration, as declared or
            // converted, K2 ranks every generic one below the non-generic
            // ones (before pruning dominated candidates so a non-generic
            // overload like `f(Any)` still beats incomparable generic ones).
            // A callable reference takes no part in this.
            let non_generic: Vec<_> = selection
                .applicable
                .iter()
                .copied()
                .filter(|&i| selection.candidates[i].signature.type_params.is_none())
                .collect();
            if !non_generic.is_empty() && non_generic.len() < selection.applicable.len() {
                let prev_best = selection.best;
                let all = std::mem::replace(&mut selection.applicable, non_generic);
                selection.best = selection.find_best(ctx);
                if selection.is_unique(ctx) {
                    return selection;
                }
                selection.applicable = all;
                selection.best = prev_best;
            }
        }
        if selection.compare_converted && !selection.is_unique(ctx) {
            let direct: Vec<_> = selection
                .applicable
                .iter()
                .copied()
                .filter(|&i| !selection.candidates[i].uses_sam_conversion())
                .collect();
            if !direct.is_empty() {
                selection.applicable = direct;
            }
            selection.compare_converted = false;
            selection.best = selection.find_best(ctx);
        }
        selection
    }

    fn find_best(&self, ctx: &InferenceContext<'db>) -> Option<usize> {
        self.applicable.iter().copied().find(|&i| {
            self.applicable.iter().all(|&j| {
                if i == j {
                    return true;
                }
                let (a, b) = (&self.candidates[i], &self.candidates[j]);
                a.at_least_as_specific(ctx, b, self.compare_converted)
                    && (!b.at_least_as_specific(ctx, a, self.compare_converted)
                        || a.rank() <= b.rank())
            })
        })
    }

    /// Every candidate of the level, including those used for recovery.
    pub(in crate::walk) fn candidates(&self) -> impl Iterator<Item = &Candidate<'db>> {
        self.candidates.iter().map(|c| &c.signature)
    }

    /// Applicable candidates of the winning level.
    pub(super) fn applicable(&self) -> Vec<&Candidate<'db>> {
        self.applicable
            .iter()
            .map(|&i| &self.candidates[i].signature)
            .collect()
    }

    /// Whether recovery admitted an unresolved parameter or receiver, which
    /// makes an ambiguity diagnosis inconclusive.
    pub(super) fn applicable_signature_has_error(&self, ctx: &InferenceContext<'db>) -> bool {
        self.applicable.iter().any(|&i| {
            let candidate = &self.candidates[i];
            candidate.extension_receiver_has_error
                || candidate
                    .effective_params
                    .iter()
                    .flatten()
                    .copied()
                    .chain(candidate.extension_receiver)
                    .chain(candidate.dispatch_receiver)
                    .any(|ty| ty.has_error(ctx.db))
        })
    }

    /// Retain the overload pool for navigation when selection has no winner.
    pub(in crate::walk) fn record_navigation_candidates(
        &self,
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl Iterator<Item = ResolvedName<'db>>,
    ) {
        if !self.is_unique(ctx) {
            let names: Vec<_> = names.collect();
            if !names.is_empty() {
                ctx.in_progress.call_candidates.insert(expr, names);
            }
        } else {
            ctx.in_progress.call_candidates.remove(&expr);
        }
    }

    /// The winner, or the first applicable candidate for ambiguous-call recovery.
    pub(in crate::walk) fn applicable_candidate(&self) -> Option<&Candidate<'db>> {
        self.best
            .or_else(|| self.applicable.first().copied())
            .map(|i| &self.candidates[i].signature)
    }

    /// Whether the call invokes the first of the candidates it was made among,
    /// and is not ambiguous.
    pub(in crate::walk) fn settles_on_first(&self, ctx: &InferenceContext<'db>) -> bool {
        self.best == Some(0) && self.is_unique(ctx)
    }

    /// Whether a recovery candidate accepts the argument mapping, even if its
    /// argument types fail applicability.
    pub(in crate::walk) fn has_mapped_candidate(&self) -> bool {
        self.recovery_entries().into_iter().any(|candidate| {
            matches!(
                candidate.mapping,
                CandidateMapping::Mapped | CandidateMapping::Unmapped
            ) && candidate.effective_params.is_some()
        })
    }

    /// The evaluated candidates of the level, preferring those whose
    /// type-parameter count matches the call's explicit type arguments and
    /// which are accessible when any exist, falling back to all matching or
    /// all candidates otherwise.
    pub(super) fn recovery_entries(&self) -> Vec<&KotlinCandidate<'db>> {
        let matching: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| c.signature.type_args_fit())
            .collect();
        let pool = if matching.is_empty() {
            self.candidates.iter().collect()
        } else {
            matching
        };
        if pool.iter().any(|c| c.signature.accessible) {
            pool.into_iter()
                .filter(|c| c.signature.accessible)
                .collect()
        } else {
            pool
        }
    }

    /// The candidate for typing, including recovery when none applies.
    /// Prefers candidates whose type-parameter count matches any explicit type
    /// arguments before falling back to wrong-count candidates.
    ///
    /// Within those recovery candidates, prefers a mapped candidate whose
    /// argument types all matched and that failed solely on a declared
    /// type-parameter bound (accessible first) over an arbitrary mapped
    /// candidate whose own argument constraints failed.
    pub(in crate::walk) fn typed_candidate(&self, count: usize) -> Option<&Candidate<'db>> {
        if let Some(applicable) = self.applicable_candidate() {
            return Some(applicable);
        }
        let entries = self.recovery_entries();
        let mapped = |c: &&KotlinCandidate<'db>| {
            matches!(
                c.mapping,
                CandidateMapping::Mapped | CandidateMapping::Unmapped
            )
        };
        entries
            .iter()
            .copied()
            .filter(mapped)
            .find(|c| c.violates_declared_bound && c.signature.accessible)
            .or_else(|| {
                entries
                    .iter()
                    .copied()
                    .filter(mapped)
                    .find(|c| c.violates_declared_bound)
            })
            .or_else(|| entries.iter().copied().find(mapped))
            .or_else(|| {
                entries
                    .iter()
                    .copied()
                    .find(|c| c.signature.takes_arity(count))
            })
            .or_else(|| {
                (self.filtered_by_type_args || entries.len() < self.candidates.len())
                    .then(|| entries.first().copied())
                    .flatten()
            })
            .map(|c| &c.signature)
    }

    /// Context parameters of the declaration selected for typing.
    pub(in crate::walk) fn context_parameters(&self, name: &ResolvedName<'db>) -> &[Type<'db>] {
        self.candidates
            .iter()
            .find(|candidate| candidate.signature.name == *name)
            .map_or(&[], |candidate| candidate.context_parameters.as_slice())
    }

    /// Whether specificity identifies a unique declaration. Identical library
    /// projections and overridden signatures are equivalent for this comparison.
    pub(in crate::walk) fn is_unique(&self, ctx: &InferenceContext<'db>) -> bool {
        let Some(best) = self.best else {
            return false;
        };
        let winner = &self.candidates[best];
        self.applicable.iter().copied().all(|i| {
            let other = &self.candidates[i];
            let same_params = winner.effective_params == other.effective_params
                || matches!(
                    (&winner.effective_params, &other.effective_params),
                    (Some(a), Some(b)) if winner.equivalent_generic_parameters(ctx, other, a, b)
                );
            i == best
                || winner.signature.name == other.signature.name
                || !other.at_least_as_specific(ctx, winner, self.compare_converted)
                || winner.rank() < other.rank()
                || (same_params
                    && winner.rank() == other.rank()
                    && duplicate_library_projection(ctx, winner, other))
        })
    }
}

/// Whether `winner` and `other` are duplicate bytecode projections of the same
/// Kotlin library declaration in the same package (such as KMP common metadata
/// and JVM archives exporting the same `kotlin.test` or `kotlinx.coroutines`
/// callable). Requires distinct owner classes and full original unmapped
/// parameter/receiver/type-parameter equivalence so genuinely ambiguous
/// overloads with different omitted-default parameter types stay ambiguous.
fn duplicate_library_projection<'db>(
    ctx: &InferenceContext<'db>,
    winner: &KotlinCandidate<'db>,
    other: &KotlinCandidate<'db>,
) -> bool {
    let extract = |name: &ResolvedName<'db>| match *name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, member_index)),
        _ => None,
    };
    let (Some((owner_a, member_a)), Some((owner_b, member_b))) = (
        extract(&winner.signature.name),
        extract(&other.signature.name),
    ) else {
        return false;
    };
    if owner_a == owner_b
        || winner.dispatch_receiver.is_some()
        || other.dispatch_receiver.is_some()
        || !matches!(owner_a.origin_ref(ctx.db), vlie_salsa::DeclOrigin::Bytecode)
        || !matches!(owner_b.origin_ref(ctx.db), vlie_salsa::DeclOrigin::Bytecode)
        || owner_a.fqn_ref(ctx.db).package != owner_b.fqn_ref(ctx.db).package
    {
        return false;
    }
    let decl_owner_a = ctx.type_decl(owner_a);
    let decl_owner_b = ctx.type_decl(owner_b);
    if !decl_owner_a.is_kotlin_file_facade(ctx.db) || !decl_owner_b.is_kotlin_file_facade(ctx.db) {
        return false;
    }
    let (Some((has_recv_a, _)), Some((has_recv_b, _))) = (
        decl_owner_a.member_kotlin_param_shape(ctx.db, member_a),
        decl_owner_b.member_kotlin_param_shape(ctx.db, member_b),
    ) else {
        return false;
    };
    if has_recv_a != has_recv_b {
        return false;
    }
    let (Some(meta_a), Some(meta_b)) = (
        decl_owner_a.member_kotlin_value_params(ctx.db, member_a),
        decl_owner_b.member_kotlin_value_params(ctx.db, member_b),
    ) else {
        return false;
    };
    if meta_a.len() != meta_b.len()
        || !meta_a.iter().zip(meta_b.iter()).all(|(pa, pb)| {
            pa.name == pb.name && pa.has_default == pb.has_default && pa.is_vararg == pb.is_vararg
        })
    {
        return false;
    }
    let (Some(decl_a), Some(decl_b)) = (
        Candidate::of(
            ctx,
            &winner.signature.name,
            crate::walk::candidate::Site::Declared,
        ),
        Candidate::of(
            ctx,
            &other.signature.name,
            crate::walk::candidate::Site::Declared,
        ),
    ) else {
        return false;
    };
    if decl_a.varargs != decl_b.varargs || decl_a.params.len() != decl_b.params.len() {
        return false;
    }
    match (&winner.signature.type_params, &other.signature.type_params) {
        (Some(_), Some(_)) => {
            winner.equivalent_generic_parameters(ctx, other, &decl_a.params, &decl_b.params)
        }
        (None, None) => {
            decl_a.params == decl_b.params && winner.extension_receiver == other.extension_receiver
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn ambiguous_overloads_with_differing_omitted_default_types_report_ambiguity() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "fun f(a: Int, b: String = \"\"): Int = 1
             fun f(a: Int, b: Long = 0L): Int = 2
             fun caller() {
                 f(1)
             }",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
            "expected overload resolution ambiguity for overloads differing in omitted-default types: {diags:?}"
        );
    }
}
