// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration of a Kotlin overload set as a call sees it: whether it
//! takes the arguments, and whether it is as specific as another one.

use vlie_def::{KotlinValueParam, Modifiers};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;
use crate::walk::candidate::Candidate;
use crate::walk::solve::{self, Problem};

use super::ConvertedParameters;
use super::applicability::is_no_function_for;
use super::mapping::{CandidateMapping, effective_kotlin_parameters, map_candidate_arguments};

/// The declaration and its call-site view in a Kotlin overload set. The
/// signature retains the chosen result's implicit-return dependency and the
/// type parameters needed for the eventual inference problem.
pub(in crate::walk) struct KotlinCandidate<'db> {
    pub(super) signature: Candidate<'db>,
    pub(super) dispatch_receiver: Option<Type<'db>>,
    pub(super) extension_receiver: Option<Type<'db>>,
    pub(super) extension_receiver_has_error: bool,
    pub(super) context_parameters: Vec<Type<'db>>,
    modifiers: Modifiers,
    pub(super) parameters: Option<Vec<KotlinValueParam>>,
    pub(super) vararg_index: Option<usize>,
    pub(super) mapping: CandidateMapping,
    pub(super) effective_params: Option<Vec<Type<'db>>>,
    pub(super) converted_params: Option<ConvertedParameters<'db>>,
    pub(super) adapted_callable_refs: bool,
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
            adapted_callable_refs: false,
            postponed: super::PostponedAtoms::of(ctx, args),
        }
    }

    pub(super) fn rank(&self) -> (bool, bool, usize, bool) {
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

    pub(super) fn uses_sam_conversion(&self) -> bool {
        self.converted_params
            .as_ref()
            .is_some_and(|params| params.sam)
    }

    /// K2's `shouldHaveLowPriorityDueToSAM` rule: Kotlin declarations
    /// requiring a Java SAM conversion have lower priority. Java declarations
    /// and actual Java overrides compete normally.
    pub(super) fn has_low_priority_sam_conversion(&self, ctx: &InferenceContext<'db>) -> bool {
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

    pub(super) fn at_least_as_specific(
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
