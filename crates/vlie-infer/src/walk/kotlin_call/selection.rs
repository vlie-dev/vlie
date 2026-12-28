// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applicability and specificity for a single level of Kotlin's overload tower.

use vlie_def::{KotlinValueParam, Modifiers};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;
use crate::walk::candidate::Candidate;
use crate::walk::overload::{arg_type, callback_shapes_fit, candidate_generics, lambda_arity_fits};
use crate::walk::solve::{self, Problem};

use super::mapping::{CandidateMapping, effective_kotlin_parameters, map_candidate_arguments};
use super::{ConvertedParameters, with_explicit_type_args};

/// The declaration and its call-site view in a Kotlin overload set. The
/// signature retains the chosen result's implicit-return dependency and the
/// type parameters needed for the eventual inference problem.
pub(in crate::walk) struct KotlinCandidate<'db> {
    pub(super) signature: Candidate<'db>,
    dispatch_receiver: Option<Type<'db>>,
    extension_receiver: Option<Type<'db>>,
    extension_receiver_has_error: bool,
    context_parameters: Vec<Type<'db>>,
    modifiers: Modifiers,
    pub(super) parameters: Option<Vec<KotlinValueParam>>,
    pub(super) vararg_index: Option<usize>,
    pub(super) mapping: CandidateMapping,
    effective_params: Option<Vec<Type<'db>>>,
    converted_params: Option<ConvertedParameters<'db>>,
    pub(super) postponed: super::PostponedAtoms,
}

impl<'db> KotlinCandidate<'db> {
    /// Build the mapped call-site view of a declaration and its pending atoms.
    pub(super) fn new(
        ctx: &InferenceContext<'db>,
        mut signature: Candidate<'db>,
        call: Option<ExprId<'db>>,
        args: &[ExprId<'db>],
        arity: usize,
        witnesses: &[Type<'db>],
    ) -> Self {
        let (parameters, vararg_is_element) = effective_kotlin_parameters(ctx, &signature.name)
            .map_or((None, false), |(params, is_elem)| (Some(params), is_elem));
        let (dispatch_receiver, context_parameters, modifiers) =
            declaration_metadata(ctx, &signature.name);
        let extension_receiver = extension_receiver(ctx, call, &signature).map(|receiver| {
            if let Some(own) = &signature.type_params
                && !witnesses.is_empty()
                && own.names.len() == witnesses.len()
            {
                crate::walk::call::substitute_type_params(ctx, own.owner, receiver, witnesses)
            } else {
                receiver
            }
        });
        let extension_receiver_has_error =
            extension_receiver.is_some_and(|ty| ty.has_error(ctx.db));
        let extension_receiver = extension_receiver.map(|ty| {
            if ty.has_error(ctx.db) {
                crate::walk::extension::receiver_class(ctx, &signature.name).unwrap_or(ty)
            } else {
                ty
            }
        });
        let vararg_index = parameters
            .as_ref()
            .and_then(|p| p.iter().position(|p| p.is_vararg))
            .or_else(|| {
                signature
                    .varargs
                    .then(|| signature.params.len().checked_sub(1))
                    .flatten()
            });
        let (mapping, effective_params) = map_candidate_arguments(
            ctx,
            &mut signature,
            parameters.as_deref(),
            vararg_is_element,
            call,
            args,
            arity,
        );
        Self {
            signature,
            dispatch_receiver,
            extension_receiver,
            extension_receiver_has_error,
            context_parameters,
            modifiers,
            parameters,
            vararg_index,
            mapping,
            effective_params,
            converted_params: None,
            postponed: super::PostponedAtoms::of(ctx, args),
        }
    }

    fn rank(&self) -> (bool, bool, usize, bool) {
        self.signature.kotlin_mapping.map_or_else(
            || {
                (
                    self.signature.type_params.is_some(),
                    self.vararg_index.is_some(),
                    0,
                    self.modifiers.contains(Modifiers::EXPECT),
                )
            },
            |mapping| {
                (
                    self.signature.type_params.is_some(),
                    mapping.varargs,
                    mapping.omitted_defaults,
                    self.modifiers.contains(Modifiers::EXPECT),
                )
            },
        )
    }

    fn applies(
        &self,
        ctx: &InferenceContext<'db>,
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool {
        let Some(params) = &self.effective_params else {
            return false;
        };
        if !self.signature.type_args_fit() {
            return false;
        }
        let generics = candidate_generics(ctx, &self.signature);
        let mut rigid = SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            crate::walk::resolve::rigid_type_param_owners(ctx).clone(),
        );
        let mut lenient = SubtypeChecker::new(ctx.db, ctx.view);
        let mut open = Vec::new();
        let mut joined = Vec::new();
        for (index, (&param, &arg)) in params.iter().zip(args).enumerate() {
            if !lambda_arity_fits(ctx, param, arg) || is_no_function_for(ctx, arg, param) {
                return false;
            }
            let nested = expressions
                .get(index)
                .and_then(|expr| ctx.nested_calls.get(expr));
            if generics
                .as_ref()
                .is_some_and(|(owner, _)| param.mentions_type_param_of(ctx.db, *owner))
            {
                if let Some(&expr) = expressions.get(index)
                    && let Some(kind) = super::joint_argument(ctx, expr, param)
                {
                    joined.push(solve::Joined {
                        pair: open.len(),
                        kind,
                    });
                }
                open.push((param, arg));
                continue;
            }
            if let Some(nested) = nested {
                let fits = !solve::solve_joint(
                    ctx,
                    &Problem {
                        owner: nested.owner,
                        declared_bounds: nested.declared_bounds.clone(),
                        pairs: nested.pairs.clone(),
                        return_target: Some((nested.ret, param)),
                        lower: nested.lower.clone(),
                        exact: nested.exact.clone(),
                        mode: crate::infer::CompletionMode::Kotlin(
                            crate::infer::KotlinCompletionMode::Full,
                        ),
                        exceptions: Default::default(),
                    },
                    &nested.joined,
                    solve::Retry::Never,
                )
                .inconsistent;
                if !fits {
                    return false;
                }
                continue;
            }
            let checker = if matches!(arg.kind(ctx.db), TypeKind::TypeParam { .. }) {
                &mut lenient
            } else {
                &mut rigid
            };
            if !checker.is_assignable(arg, param) {
                return false;
            }
        }
        match generics {
            Some((owner, declared_bounds)) if !open.is_empty() => {
                !solve::solve_for_kotlin_applicability(
                    ctx,
                    &Problem {
                        owner,
                        declared_bounds,
                        pairs: open,
                        return_target: None,
                        lower: Vec::new(),
                        exact: Vec::new(),
                        mode: crate::infer::CompletionMode::Kotlin(
                            crate::infer::KotlinCompletionMode::Partial,
                        ),
                        exceptions: Default::default(),
                    },
                    &joined,
                    self.signature.result.probe(),
                )
                .inconsistent
            }
            _ => true,
        }
    }

    fn uses_sam_conversion(&self) -> bool {
        self.converted_params
            .as_ref()
            .is_some_and(|params| params.sam)
    }

    /// K2's `shouldHaveLowPriorityDueToSAM` rule: Kotlin declarations
    /// requiring a Java SAM conversion have lower priority. Java declarations
    /// and actual Java overrides compete normally.
    fn has_low_priority_sam_conversion(&self, ctx: &InferenceContext<'db>) -> bool {
        if !self
            .converted_params
            .as_ref()
            .is_some_and(|params| params.java_sam)
        {
            return false;
        }
        let Some((owner, _)) = crate::walk::call::called_member(ctx, &self.signature.name) else {
            return true;
        };
        if crate::walk::call::owner_is_java(ctx, owner) {
            return false;
        }
        self.dispatch_receiver.is_none()
            || self.extension_receiver.is_some()
            || self.signature.method_name == vlie_def::CONSTRUCTOR_NAME
            || !super::overrides_java_method(ctx, owner, &self.signature.name)
    }

    fn specificity_params(&self, compare_converted: bool) -> Option<&[Type<'db>]> {
        if compare_converted && let Some(converted) = &self.converted_params {
            return Some(&converted.types);
        }
        self.effective_params.as_deref()
    }

    /// Compare the effective signature and bounds after renaming one declaration's
    /// own type parameters. In particular, two independently owned `T : Comparable<T>`
    /// parameters are equivalent even though solving across their recursive bounds
    /// would try to relate distinct rigid variables.
    fn equivalent_generic_parameters(
        &self,
        ctx: &InferenceContext<'db>,
        other: &Self,
        params: &[Type<'db>],
        other_params: &[Type<'db>],
    ) -> bool {
        let (Some(a), Some(b)) = (&self.signature.type_params, &other.signature.type_params) else {
            return false;
        };
        if a.names.len() != b.names.len() || a.bounds.len() != b.bounds.len() {
            return false;
        }
        let renamed: Vec<_> = (0..a.names.len())
            .map(|index| {
                Type::new(
                    ctx.db,
                    TypeKind::TypeParam {
                        owner: a.owner,
                        index: index as u16,
                    },
                    Nullability::NotNull,
                )
            })
            .collect();
        let rename = |ty| crate::walk::call::substitute_type_params(ctx, b.owner, ty, &renamed);
        let equal = |a: &[Type<'db>], b: &[Type<'db>]| {
            a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| a == rename(b))
        };
        equal(params, other_params)
            && self.extension_receiver == other.extension_receiver.map(rename)
            && a.bounds.iter().zip(&b.bounds).all(|(a, b)| equal(a, b))
    }

    fn at_least_as_specific(
        &self,
        ctx: &InferenceContext<'db>,
        other: &Self,
        compare_converted: bool,
    ) -> bool {
        let db = ctx.db;
        let mut rigid =
            rustc_hash::FxHashSet::clone(crate::walk::resolve::rigid_type_param_owners(ctx));
        if let Some(own) = &self.signature.type_params {
            rigid.insert(own.owner);
        }
        let checker = SubtypeChecker::with_rigid(db, ctx.view, rigid);
        let mut checker = if compare_converted {
            checker.with_flexible_platform()
        } else {
            checker
        };
        if let (Some(a), Some(b)) = (self.dispatch_receiver, other.dispatch_receiver)
            && self.effective_params == other.effective_params
            && !checker.is_subtype(a, b)
        {
            return false;
        }
        let (Some(a), Some(b)) = (
            self.specificity_params(compare_converted),
            other.specificity_params(compare_converted),
        ) else {
            return false;
        };
        if self.equivalent_generic_parameters(ctx, other, a, b) {
            return true;
        }
        let generics = other
            .signature
            .type_params
            .as_ref()
            .map(|own| (own.owner, own.bounds.clone()));
        let mut open = Vec::new();
        let receiver = match (self.extension_receiver, other.extension_receiver) {
            (Some(a), Some(b)) => Some((a, b)),
            (None, Some(_)) => return false,
            _ => None,
        };
        for (a, b) in receiver
            .into_iter()
            .chain(a.iter().copied().zip(b.iter().copied()))
        {
            if is_no_function_for(ctx, a, b) {
                return false;
            }
            if generics
                .as_ref()
                .is_some_and(|(owner, _)| b.mentions_type_param_of(db, *owner))
            {
                open.push((b, a));
            } else if !checker.is_subtype(a, b)
                && !crate::kotlin_view::is_preferred_number(db, a, b)
            {
                return false;
            }
        }
        match generics {
            Some((owner, declared_bounds)) if !open.is_empty() => {
                !solve::solve_as_subtyping(
                    ctx,
                    &Problem {
                        owner,
                        declared_bounds,
                        pairs: open,
                        return_target: None,
                        lower: Vec::new(),
                        exact: Vec::new(),
                        mode: crate::infer::CompletionMode::Kotlin(
                            crate::infer::KotlinCompletionMode::Full,
                        ),
                        exceptions: Default::default(),
                    },
                )
                .inconsistent
            }
            _ => true,
        }
    }
}

/// Resolve an extension receiver in its declaration's scope and generic owner.
fn extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    call: Option<ExprId<'db>>,
    signature: &Candidate<'db>,
) -> Option<Type<'db>> {
    if matches!(
        signature.name,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) && let Some(InferTy::Resolved(ty)) = match call {
        Some(call) => crate::walk::call::value_callee_type(ctx, call, &signature.name),
        None => crate::walk::call::declared_value_callee_type(ctx, &signature.name),
    } && let TypeKind::Function { receiver, .. } = ty.kind(ctx.db)
    {
        return *receiver;
    }
    let (receiver, imports) = crate::walk::call::declared_extension_receiver(ctx, &signature.name)?;
    let imports = imports.as_deref().unwrap_or(ctx.fim());
    let ty = if let Some(own) = &signature.type_params {
        let names: Vec<_> = own
            .names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i as u16))
            .collect();
        crate::context::resolve_type_ref_with_type_params(
            ctx.db, imports, &receiver, &names, own.owner, None,
        )
    } else {
        crate::context::resolve_type_ref_impl(ctx.db, imports, &receiver)
    };
    Some(ty)
}

/// Whether `ty` is known to be no function where the Kotlin parameter type
/// `param` is a function type, which only a function's value meets. A
/// library class counts only when it is a Kotlin builtin, since another one
/// may implement a function type the walk can't read.
fn is_no_function_for<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, param: Type<'db>) -> bool {
    if !matches!(param.kind(ctx.db), TypeKind::Function { .. }) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::Applied { .. }
            if crate::kotlin_view::primitive_of(ctx.db, ty).is_some()
                || crate::kotlin_view::is_unit(ctx.db, ctx.view, ty)
                || crate::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some() =>
        {
            true
        }
        TypeKind::IntegerLiteral(_) => true,
        TypeKind::TypeParam { .. } => crate::walk::receivers::member_classes(ctx, ty)
            .into_iter()
            .all(|bound| is_no_function_for(ctx, bound, param)),
        TypeKind::Applied { .. } => crate::walk::resolve::member_closure_complete(ctx, ty),
        _ => false,
    }
}

/// The dispatch receiver, context parameters and modifiers of a declaration.
fn declaration_metadata<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> (Option<Type<'db>>, Vec<Type<'db>>, Modifiers) {
    let (owner, member_index) = match *name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (Some(owner), Some(member_index)),
        _ => (None, None),
    };
    let local = owner
        .zip(member_index)
        .filter(|(owner, _)| vlie_hir::is_local_or_anonymous(ctx.db, *owner))
        .and_then(|(owner, index)| vlie_hir::local_or_anon_member_method(ctx.db, owner, index));
    let source = crate::walk::extension::source_function(ctx, name)
        .or_else(|| local.as_ref().map(|function| (ctx.file, function)));
    let member = owner
        .zip(member_index)
        .and_then(|(owner, index)| ctx.type_decl(owner).member(ctx.db, index));
    let modifiers = source
        .map(|(_, function)| function.modifiers)
        .or_else(|| member.as_ref().map(|member| member.modifiers))
        .unwrap_or_default();
    let dispatch_receiver = owner
        .filter(|&owner| {
            !ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
                && !modifiers.contains(Modifiers::STATIC)
        })
        .map(|owner| {
            crate::supertypes::erased_class_type(ctx.db, ctx.view, owner, Nullability::NotNull)
        });
    let context_parameters = if let Some((file, function)) = source {
        let imports = ctx
            .db
            .lookup_file(file)
            .map(|file| vlie_resolve::file_import_map(ctx.db, file));
        function
            .context_params
            .iter()
            .map(|param| {
                crate::context::resolve_type_ref_impl(
                    ctx.db,
                    imports.as_deref().unwrap_or(ctx.fim()),
                    &param.type_ref,
                )
            })
            .collect()
    } else if let Some((owner, index)) = owner.zip(member_index) {
        ctx.type_decl(owner)
            .kotlin_context_parameter_types(index)
            .iter()
            .map(|param| crate::context::resolve_type_ref_impl(ctx.db, ctx.fim(), param))
            .collect()
    } else {
        Vec::new()
    };
    (dispatch_receiver, context_parameters, modifiers)
}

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
        let prepared = with_explicit_type_args(ctx, candidates, witnesses);
        let filtered_by_type_args = !witnesses.is_empty() && prepared.len() < raw_count;
        Self::select(
            ctx,
            prepared,
            Some(call),
            &types,
            args,
            witnesses,
            filtered_by_type_args,
        )
    }

    /// Select already prepared candidates when the written call is unavailable.
    pub(in crate::walk) fn among(
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self {
        Self::select(ctx, candidates, None, types, args, &[], false)
    }

    fn select(
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        call: Option<ExprId<'db>>,
        types: &[Type<'db>],
        args: &[ExprId<'db>],
        witnesses: &[Type<'db>],
        filtered_by_type_args: bool,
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
            .iter()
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
            filtered_by_type_args,
        };
        selection.best = selection.find_best(ctx);
        if selection.compare_converted && !selection.is_unique(ctx) {
            // K2 tries non-generic declarations when comparing converted
            // signatures produces no unique most-specific candidate.
            let non_generic: Vec<_> = selection
                .applicable
                .iter()
                .copied()
                .filter(|&i| selection.candidates[i].signature.type_params.is_none())
                .collect();
            if !non_generic.is_empty() && non_generic.len() < selection.applicable.len() {
                let all = std::mem::replace(&mut selection.applicable, non_generic);
                selection.best = selection.find_best(ctx);
                if selection.is_unique(ctx) {
                    return selection;
                }
                selection.applicable = all;
            }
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

    /// The evaluated candidates of the level, preferring those whose
    /// type-parameter count matches the call's explicit type arguments when
    /// any exist and falling back to all candidates otherwise.
    pub(super) fn recovery_entries(&self) -> Vec<&KotlinCandidate<'db>> {
        let matching: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| c.signature.type_args_fit())
            .collect();
        if matching.is_empty() {
            self.candidates.iter().collect()
        } else {
            matching
        }
    }

    /// The candidate for typing, including recovery when none applies.
    /// Prefers candidates whose type-parameter count matches any explicit type
    /// arguments before falling back to wrong-count candidates.
    pub(in crate::walk) fn typed_candidate(&self, count: usize) -> Option<&Candidate<'db>> {
        if let Some(applicable) = self.applicable_candidate() {
            return Some(applicable);
        }
        let entries = self.recovery_entries();
        entries
            .iter()
            .find(|c| {
                matches!(
                    c.mapping,
                    CandidateMapping::Mapped | CandidateMapping::Unmapped
                )
            })
            .or_else(|| entries.iter().find(|c| c.signature.takes_arity(count)))
            .or_else(|| {
                (self.filtered_by_type_args || entries.len() < self.candidates.len())
                    .then(|| entries.first())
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
            i == best
                || winner.signature.name == other.signature.name
                || !other.at_least_as_specific(ctx, winner, self.compare_converted)
                || winner.rank() < other.rank()
                || (winner.effective_params == other.effective_params
                    && winner.rank() == other.rank()
                    && ((winner.signature.method_name != vlie_def::CONSTRUCTOR_NAME
                        && winner.signature.kotlin_mapping.is_none()
                        && other.signature.kotlin_mapping.is_none()
                        && winner.parameters == other.parameters
                        && winner.signature.params == other.signature.params)
                        || (crate::walk::extension::library_value_parameters(
                            ctx,
                            &winner.signature.name,
                        )
                        .is_some()
                            && crate::walk::extension::library_value_parameters(
                                ctx,
                                &other.signature.name,
                            )
                            .is_some())))
        })
    }
}

/// Select a receiver member used by a Kotlin callable-reference lookup.
pub(in crate::walk) fn select_reference<'db>(
    ctx: &InferenceContext<'db>,
    names: &[ResolvedName<'db>],
    args: &[Type<'db>],
    receiver: Option<Type<'db>>,
) -> Option<ResolvedName<'db>> {
    let candidates = crate::walk::overload::candidate_param_lists(ctx, names, false, receiver);
    KotlinSelection::among(ctx, candidates, args, &[])
        .applicable_candidate()
        .map(|c| c.name.clone())
}
