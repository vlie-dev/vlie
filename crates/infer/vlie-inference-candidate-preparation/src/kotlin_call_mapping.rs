// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call-argument-to-parameter mapping for expected-type propagation,
//! applicability, and check-phase typing.

use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::{ArgumentMappingError, LastArgument, MappedParam};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, KotlinArgumentMapping, Receiver, Site};

use vlie_inference_receiver_lookup::kotlin_member_signatures::classpath_parameters;

/// How a call's arguments mapped onto a `vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate`'s
/// parameters.
#[derive(Clone, Debug)]
pub enum CandidateMapping {
    /// Arguments mapped cleanly; `effective_params` holds the formal type for
    /// each argument in call-site order.
    Mapped,
    /// Parameter mapping was not run (no call expression, e.g.
    /// `KotlinSelection::among`, or a declaration whose parameter metadata
    /// length did not match its signature).
    Unmapped,
    /// Named arguments were passed to a Java callee (source or bytecode) (`K11006`).
    NamedArgumentsNotAllowed { arg_index: usize },
    /// Named arguments were passed to a non-Java callee whose parameter names are unavailable.
    UnmappedNamedArguments,
    /// Kotlin argument-to-parameter mapping rejected the call shape
    /// (`K11002`, `K11004`, `K11005`, `K11007`).
    ShapeError(ArgumentMappingError),
    /// A `*spread` argument targeted a non-`vararg` parameter (`K11008`).
    NonVarargSpread { arg_index: usize },
    /// A `*spread` argument targeting a `vararg` parameter has a nullable array type (`K11009`).
    SpreadOfNullableArray { arg_index: usize },
    /// A `*spread` argument targeting a `vararg` parameter does not have an array type (`K11003`).
    SpreadOfNonArray,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum MappingMode {
    /// Pre-typing expected types: argument expression types are not read yet.
    Expected,
    /// Post-typing applicability and check phase: validates spread operands.
    Check,
}

/// Effective Kotlin value parameters for `name`, including default flags
/// inherited from overridden source or bytecode methods and the parameter names
/// that a Java method takes from the Kotlin function it overrides, plus whether the
/// candidate's `vararg` formal type stores the element type (`true`) or an
/// array type (`false`).
pub fn effective_kotlin_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(Vec<KotlinValueParam>, bool)> {
    let (mut params, vararg_is_element) = if let Some(params) = kt_candidate_params(ctx, name) {
        (params, true)
    } else if let Some(params) = classpath_parameters(ctx, name) {
        (params, false)
    } else if let ResolvedName::Member {
        owner,
        member_index,
    } = *name
    {
        // Even when a bytecode override's own Kotlin metadata was unavailable,
        // it still inherits default-value flags from an overridden Kotlin
        // supertype method (e.g. `JsonObject.toJsonString` inheriting defaults
        // from `JsonBase.toJsonString`).
        let candidate = Candidate::of(ctx, name, Site::Declared)?;
        let mut params: Vec<KotlinValueParam> = (0..candidate.params.len())
            .map(|i| KotlinValueParam {
                name: SmolStr::default(),
                has_default: false,
                is_vararg: candidate.varargs && i + 1 == candidate.params.len(),
            })
            .collect();
        merge_inherited_parameters(ctx, owner, member_index, &mut params, Some(candidate));
        return params
            .iter()
            .any(|p| p.has_default || !p.name.is_empty())
            .then_some((params, false));
    } else {
        return None;
    };
    if let ResolvedName::Member {
        owner,
        member_index,
    } = *name
        && params.iter().any(|p| !p.has_default)
    {
        merge_inherited_parameters(ctx, owner, member_index, &mut params, None);
    }
    Some((params, vararg_is_element))
}

/// Merge default-value flags from overridden supertype methods. A Java method
/// that overrides a Kotlin function also takes that function's parameter
/// names, as `ArrayList.add` takes `index` and `element` from
/// `MutableList.add`. It has none where two functions it overrides, neither of
/// which overrides the other, give different ones. Other Java methods have no
/// Kotlin parameter names.
fn merge_inherited_parameters<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    params: &mut [KotlinValueParam],
    own_candidate: Option<Candidate<'db>>,
) {
    let method_name = if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        let Some(method) =
            vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index)
        else {
            return;
        };
        SmolStr::new(method.name.as_str())
    } else {
        let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
            return;
        };
        if !matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Method { .. }
        ) {
            return;
        }
        SmolStr::new(member.name.as_str())
    };
    if method_name.as_str() == vlie_item_tree::CONSTRUCTOR_NAME {
        return;
    }

    let own_name = ResolvedName::Member {
        owner,
        member_index,
    };
    let Some(own_candidate) =
        own_candidate.or_else(|| Candidate::of(ctx, &own_name, Site::Declared))
    else {
        return;
    };
    let own_erased: Vec<Type<'db>> = own_candidate
        .params
        .iter()
        .map(|p| vlie_inference_type_attribution::application_diagnostics::erasure(ctx, *p))
        .collect();
    let site =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, owner);
    let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, site);
    let java = vlie_inference_context::utils::owner_is_java(ctx, owner);
    // Most-specific (maximal) Kotlin ancestors that supply parameter names for
    // a Java overriding method. Keeping the maximal set instead of a single
    // winner ensures unrelated conflicting interfaces clear parameter names
    // regardless of supertype traversal order.
    let mut maximal: Vec<(TypeId<'db>, Vec<KotlinValueParam>)> = Vec::new();

    for &super_ty in supers.iter() {
        ctx.db.unwind_if_revision_cancelled();
        let TypeKind::Applied { base, .. } = super_ty.kind(ctx.db) else {
            continue;
        };
        for anc_index in
            crate::candidate_preparation::declared_methods_named(ctx, *base, method_name.as_str())
        {
            let anc_name = ResolvedName::Member {
                owner: *base,
                member_index: anc_index,
            };
            let Some(anc_params) = kt_candidate_params(ctx, &anc_name)
                .or_else(|| classpath_parameters(ctx, &anc_name))
            else {
                continue;
            };
            if anc_params.len() != params.len()
                || (!java && !anc_params.iter().any(|p| p.has_default))
            {
                continue;
            }
            let receiver = Receiver {
                ty: super_ty,
                whole: site,
                written: None,
            };
            let Some(anc_candidate) = Candidate::of(ctx, &anc_name, Site::Receiver(receiver))
            else {
                continue;
            };
            if anc_candidate.params.len() != own_erased.len()
                || anc_candidate.varargs != own_candidate.varargs
            {
                continue;
            }
            let same_override = own_erased
                .iter()
                .zip(&anc_candidate.params)
                .enumerate()
                .all(|(index, (&own_ty, &anc_ty))| {
                    let anc_erased =
                        vlie_inference_type_attribution::application_diagnostics::erasure(
                            ctx, anc_ty,
                        );
                    vlie_inference_type_attribution::kotlin_parameter_comparison::is_same_parameter(
                        ctx,
                        index,
                        (&own_name, own_ty),
                        (&anc_name, anc_erased),
                    )
                });
            if same_override {
                for (param, anc_param) in params.iter_mut().zip(&anc_params) {
                    param.has_default |= anc_param.has_default;
                }
                if !java {
                    if params.iter().all(|p| p.has_default) {
                        return;
                    }
                    continue;
                }
                if maximal
                    .iter()
                    .any(|(class, _)| *class == *base || is_subclass(ctx, *class, *base))
                {
                    continue;
                }
                maximal.retain(|(class, _)| !is_subclass(ctx, *base, *class));
                maximal.push((*base, anc_params));
            }
        }
    }
    if let Some((_, first)) = maximal.first() {
        for (i, param) in params.iter_mut().enumerate() {
            let candidate_name = &first[i].name;
            if maximal
                .iter()
                .all(|(_, anc)| anc[i].name == *candidate_name)
            {
                param.name = candidate_name.clone();
            } else {
                param.name = SmolStr::default();
            }
        }
    }
}

/// Whether `class` inherits from `base`.
fn is_subclass<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>, base: TypeId<'db>) -> bool {
    let site =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, class);
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, site)
        .iter()
        .any(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base: found, .. } => *found == base,
            _ => false,
        })
}

/// Map a Kotlin candidate's formals into call-site argument order for
/// pre-typing expected-type propagation (before arguments have types).
///
/// Omitted defaults supply no formal at the call site. A `vararg` supplies its
/// element to each positional argument and its Kotlin array type to a named
/// argument or a `*spread` operand (so `foo(*emptyArray())` and
/// `foo(xs = emptyArray())` both receive an array expected type). Returns
/// whether the call's argument shape can bind to the candidate.
pub fn apply_expected_argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &mut Candidate<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
) -> bool {
    // Constructor calls supply class type arguments, which are handled by
    // constructor attribution. Function candidates use their own parameters.
    if candidate.method_name != vlie_item_tree::CONSTRUCTOR_NAME
        && !vlie_inference_receiver_lookup::kotlin_member_signatures::explicit_type_arg_count_fits(
            candidate,
            vlie_inference_receiver_lookup::overload_inputs::written_type_args(ctx, call).len(),
        )
    {
        return false;
    }
    let last_argument = vlie_inference_receiver_lookup::call_site::last_argument_of(ctx, call);
    map_arguments_with_mode(
        ctx,
        candidate,
        call,
        args,
        last_argument,
        MappingMode::Expected,
    )
}

/// Map a Kotlin candidate's formals into call-site argument order for
/// applicability and check-phase typing (after arguments have types).
pub fn map_arguments<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &mut Candidate<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    last_argument: LastArgument,
) -> bool {
    map_arguments_with_mode(
        ctx,
        candidate,
        call,
        args,
        last_argument,
        MappingMode::Check,
    )
}

/// Map a call's arguments onto `signature`'s parameters once during
/// `vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate` construction, recording the exact
/// [`CandidateMapping`] outcome and effective call-site-ordered formal types.
///
/// `parameters` pairs Kotlin value-parameter metadata with whether the
/// signature's `vararg` formal stores the element type directly (`true` for
/// Kotlin source declarations, including local and captured functions) or an
/// array type (`false`). When `parameters` is `None` (Java declarations or
/// function values), `vararg` formals always store an array type.
pub fn map_candidate_arguments<'db>(
    ctx: &InferenceContext<'db>,
    signature: &mut Candidate<'db>,
    parameters: Option<(&[KotlinValueParam], bool)>,
    call: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
    arity: usize,
) -> (CandidateMapping, Option<Vec<Type<'db>>>) {
    let vararg_is_element = parameters.is_some_and(|(_, is_elem)| is_elem);
    let positional_effective = |signature: &Candidate<'db>| -> Option<Vec<Type<'db>>> {
        if signature.varargs {
            let (last, fixed) = signature.params.split_last()?;
            if arity < fixed.len() {
                return None;
            }
            let element = if vararg_is_element {
                *last
            } else {
                vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *last)
                    .unwrap_or(*last)
            };
            let mut params = Vec::with_capacity(arity);
            params.extend_from_slice(fixed);
            for index in fixed.len()..arity {
                let spread = args.get(index).is_some_and(|&arg| {
                    matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::Spread(_))
                });
                params.push(if spread {
                    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, element)
                } else {
                    element
                });
            }
            Some(params)
        } else {
            (arity == signature.params.len()).then(|| signature.params.clone())
        }
    };

    let Some(call) = call else {
        return (CandidateMapping::Unmapped, positional_effective(signature));
    };
    if signature.kotlin_mapping.is_some() {
        let effective = (arity == signature.params.len()).then(|| signature.params.clone());
        return (CandidateMapping::Mapped, effective);
    }

    let arg_names = vlie_inference_receiver_lookup::call_site::call_arg_names(ctx, call);
    let last_argument = vlie_inference_receiver_lookup::call_site::last_argument_of(ctx, call);

    if let Some((params, vararg_is_element)) = parameters
        && params.len() == signature.params.len()
    {
        if candidate_is_java(ctx, &signature.name)
            && params.iter().all(|p| p.name.is_empty())
            && let Some(arg_index) = arg_names.iter().position(Option::is_some)
        {
            return (
                CandidateMapping::NamedArgumentsNotAllowed { arg_index },
                None,
            );
        }
        return expand_kotlin_slots(
            ctx,
            signature,
            params,
            vararg_is_element,
            args,
            arity,
            &arg_names,
            last_argument,
            MappingMode::Check,
        );
    }

    // Defensive fallback when Kotlin parameter metadata length disagrees with
    // the signature's parameter list.
    if parameters.is_some() {
        if let Some(arg_index) = arg_names.iter().position(Option::is_some) {
            return if candidate_is_java(ctx, &signature.name) {
                (
                    CandidateMapping::NamedArgumentsNotAllowed { arg_index },
                    None,
                )
            } else {
                (CandidateMapping::UnmappedNamedArguments, None)
            };
        }
        return (CandidateMapping::Unmapped, positional_effective(signature));
    }

    // Callee without Kotlin parameter names (Java source/bytecode or function value).
    if let Some(arg_index) = arg_names.iter().position(Option::is_some) {
        return if candidate_is_java(ctx, &signature.name) {
            (
                CandidateMapping::NamedArgumentsNotAllowed { arg_index },
                None,
            )
        } else {
            (CandidateMapping::UnmappedNamedArguments, None)
        };
    }

    if signature.varargs {
        let fixed = signature.fixed_arity();
        if arity < fixed {
            return (
                CandidateMapping::ShapeError(ArgumentMappingError::NoValueForParameter {
                    param_index: arity,
                    name: SmolStr::default(),
                }),
                None,
            );
        }
        for (index, &arg) in args.iter().enumerate() {
            if let vlie_hir_queries::Expr::Spread(inner) = ctx.bwsm.body.exprs[arg] {
                if index < fixed {
                    return (CandidateMapping::NonVarargSpread { arg_index: index }, None);
                }
                if let Some(err) = check_vararg_spread(ctx, index, inner) {
                    return (err, None);
                }
            }
        }
        let Some(mapped_params) = positional_effective(signature) else {
            return (CandidateMapping::Unmapped, None);
        };
        let vararg_element = signature.params.last().map(|last| {
            vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *last).unwrap_or(*last)
        });
        let declaration_params = ctx
            .record_lowering_facts
            .then(|| signature.params.clone().into_boxed_slice());
        signature.params = mapped_params.clone();
        signature.varargs = false;
        signature.kotlin_mapping = Some(KotlinArgumentMapping {
            omitted_defaults: 0,
            varargs: true,
            vararg_element,
            declaration_params,
        });
        return (CandidateMapping::Mapped, Some(mapped_params));
    }

    if arity < signature.params.len() {
        return (
            CandidateMapping::ShapeError(ArgumentMappingError::NoValueForParameter {
                param_index: arity,
                name: SmolStr::default(),
            }),
            None,
        );
    }
    if arity > signature.params.len() {
        return (
            CandidateMapping::ShapeError(ArgumentMappingError::TooManyArguments {
                arg_index: signature.params.len(),
            }),
            None,
        );
    }
    for (index, &arg) in args.iter().enumerate() {
        if matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::Spread(_)) {
            return (CandidateMapping::NonVarargSpread { arg_index: index }, None);
        }
    }
    (CandidateMapping::Mapped, Some(signature.params.clone()))
}

fn map_arguments_with_mode<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &mut Candidate<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    last_argument: LastArgument,
    mode: MappingMode,
) -> bool {
    let arg_names = vlie_inference_receiver_lookup::call_site::call_arg_names(ctx, call);
    let Some((params, vararg_is_element)) = effective_kotlin_parameters(ctx, &candidate.name)
    else {
        if arg_names.iter().any(Option::is_some) {
            return false;
        }
        if !candidate.takes_arity(args.len()) {
            return false;
        }
        let fixed = candidate.fixed_arity();
        for (index, &arg) in args.iter().enumerate() {
            if let vlie_hir_queries::Expr::Spread(inner) = ctx.bwsm.body.exprs[arg] {
                if !candidate.varargs || index < fixed {
                    return false;
                }
                if mode == MappingMode::Check && check_vararg_spread(ctx, index, inner).is_some() {
                    return false;
                }
            }
        }
        if candidate.varargs
            && let Some((last, fixed_params)) = candidate.params.split_last()
        {
            let element = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *last)
                .unwrap_or(*last);
            let mut mapped_params = Vec::with_capacity(args.len());
            mapped_params.extend_from_slice(fixed_params);
            for index in fixed_params.len()..args.len() {
                let spread = args.get(index).is_some_and(|&arg| {
                    matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::Spread(_))
                });
                mapped_params.push(if spread {
                    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, element)
                } else {
                    element
                });
            }
            let declaration_params = ctx
                .record_lowering_facts
                .then(|| candidate.params.clone().into_boxed_slice());
            candidate.params = mapped_params;
            candidate.varargs = false;
            candidate.kotlin_mapping = Some(KotlinArgumentMapping {
                omitted_defaults: 0,
                varargs: true,
                vararg_element: Some(element),
                declaration_params,
            });
        }
        return true;
    };
    if params.len() != candidate.params.len() {
        return false;
    }
    if candidate_is_java(ctx, &candidate.name)
        && params.iter().all(|p| p.name.is_empty())
        && arg_names.iter().any(Option::is_some)
    {
        return false;
    }
    let (outcome, _) = expand_kotlin_slots(
        ctx,
        candidate,
        &params,
        vararg_is_element,
        args,
        args.len(),
        &arg_names,
        last_argument,
        mode,
    );
    matches!(outcome, CandidateMapping::Mapped)
}

/// Shared Kotlin argument-slot expansion for both pre-typing expected types
/// and post-typing applicability/check phase.
#[expect(
    clippy::too_many_arguments,
    reason = "shares precomputed candidate parameters, call-site arguments, and mapping mode"
)]
fn expand_kotlin_slots<'db>(
    ctx: &InferenceContext<'db>,
    signature: &mut Candidate<'db>,
    params: &[KotlinValueParam],
    vararg_is_element: bool,
    args: &[ExprId<'db>],
    arity: usize,
    arg_names: &[Option<SmolStr>],
    last_argument: LastArgument,
    mode: MappingMode,
) -> (CandidateMapping, Option<Vec<Type<'db>>>) {
    let slots = match vlie_item_tree::map_kotlin_arguments(params, arity, arg_names, last_argument)
    {
        Ok(slots) => slots,
        Err(err) => return (CandidateMapping::ShapeError(err), None),
    };
    for (index, (&slot, &arg)) in slots.iter().zip(args).enumerate() {
        if let vlie_hir_queries::Expr::Spread(inner) = ctx.bwsm.body.exprs[arg] {
            if !slot.is_vararg() {
                return (CandidateMapping::NonVarargSpread { arg_index: index }, None);
            }
            if mode == MappingMode::Check
                && let Some(err) = check_vararg_spread(ctx, index, inner)
            {
                return (err, None);
            }
        }
    }
    let has_vararg = params.iter().any(|p| p.is_vararg);
    let mut provided: smallvec::SmallVec<[bool; 16]> = smallvec::smallvec![false; params.len()];
    for slot in &slots {
        if let Some(entry) = provided.get_mut(slot.index()) {
            *entry = true;
        }
    }
    let omitted_defaults = params
        .iter()
        .enumerate()
        .filter(|&(p_idx, p)| p.has_default && !provided[p_idx])
        .count();
    let ordered_plain = !has_vararg
        && omitted_defaults == 0
        && signature.params.len() == arity
        && slots
            .iter()
            .enumerate()
            .all(|(i, slot)| *slot == MappedParam::Regular(i));

    let mut mapped_params = Vec::with_capacity(arity);
    for (index, slot) in slots.into_iter().enumerate() {
        let ty = match slot {
            MappedParam::Regular(p_idx) => signature.params[p_idx],
            MappedParam::Vararg(p_idx) => {
                let formal = signature.params[p_idx];
                let element = if vararg_is_element {
                    formal
                } else {
                    vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, formal)
                        .unwrap_or(formal)
                };
                let named = arg_names.get(index).is_some_and(Option::is_some);
                let spread = args.get(index).is_some_and(|&arg| {
                    matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::Spread(_))
                });
                if named || spread {
                    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, element)
                } else {
                    element
                }
            }
        };
        mapped_params.push(ty);
    }
    let vararg_element = params.iter().position(|p| p.is_vararg).and_then(|p_idx| {
        let formal = *signature.params.get(p_idx)?;
        Some(if vararg_is_element {
            formal
        } else {
            vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, formal).unwrap_or(formal)
        })
    });
    if !ordered_plain {
        let declaration_params = ctx.record_lowering_facts.then(|| {
            let mut types = signature.params.clone();
            if vararg_is_element && let Some(index) = params.iter().position(|p| p.is_vararg) {
                types[index] =
                    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, types[index]);
            }
            types.into_boxed_slice()
        });
        signature.params = mapped_params.clone();
        signature.varargs = false;
        signature.kotlin_mapping = Some(KotlinArgumentMapping {
            omitted_defaults,
            varargs: has_vararg,
            vararg_element,
            declaration_params,
        });
    }
    (CandidateMapping::Mapped, Some(mapped_params))
}

/// Whether `name` is declared in Java (source file or bytecode class without
/// `@kotlin.Metadata`), where Kotlin forbids named arguments (`K11006`).
pub fn candidate_is_java<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    match *name {
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => vlie_inference_context::utils::owner_is_java(ctx, owner),
        _ => false,
    }
}

/// Check a `*spread` argument targeting a `vararg` parameter for nullable or
/// non-array operands (`K11009` / `K11003`).
fn check_vararg_spread<'db>(
    ctx: &InferenceContext<'db>,
    arg_index: usize,
    inner: ExprId<'db>,
) -> Option<CandidateMapping> {
    match ctx.expr_ty(inner) {
        InferTy::Resolved(ty) => {
            if ty.nullability(ctx.db) == Nullability::Nullable {
                return Some(CandidateMapping::SpreadOfNullableArray { arg_index });
            }
            if !ty.has_error(ctx.db)
                && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty).is_none()
            {
                return Some(CandidateMapping::SpreadOfNonArray);
            }
            None
        }
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => Some(CandidateMapping::SpreadOfNonArray),
        InferTy::Var(_) => None,
    }
}

/// The parameters a source file declares for a call candidate, a class member
/// or a top-level function; `None` for any other declaration.
fn kt_parameters<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<&'a [vlie_item_tree::ParamItem]> {
    use vlie_item_tree::{Item, MemberItem};

    let (owner, member_index) = match candidate {
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(*file)?);
            let Item::Function(f) = tree.items.get(*item_index as usize)? else {
                return None;
            };
            return Some(&f.params);
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (*owner, *member_index),
        _ => return None,
    };
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return None;
    };
    let tree = ctx.declarations(ctx.db.lookup_file(file)?);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        let Item::Function(function) = tree.items.get(member_index as usize)? else {
            return None;
        };
        return Some(&function.params);
    }
    let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
    match class.members.get(member_index as usize)? {
        MemberItem::Method(m) => Some(&m.params),
        MemberItem::Constructor(c) => Some(&c.params),
        _ => None,
    }
}

/// The language of the source file that declares `candidate`; `None` for one
/// no source file does.
fn kt_candidate_language<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<vlie_core::Language> {
    let file = match candidate {
        ResolvedName::TopLevelFn { file, .. } => *file,
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => match owner.origin(ctx.db) {
            DeclOrigin::Source(file) => file,
            _ => return None,
        },
        _ => return None,
    };
    ctx.db.lookup_file(file).map(|sf| sf.language(ctx.db))
}

/// The value parameters of a Kotlin source function.
pub(crate) fn kt_candidate_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<Vec<KotlinValueParam>> {
    if vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, candidate)
        && let Some(InferTy::Resolved(ty)) =
            crate::candidate_preparation::declared_value_callee_type(ctx, candidate)
        && let TypeKind::Function { params, .. } = ty.kind(ctx.db)
    {
        return match *candidate {
            ResolvedName::Local(binding) => Some(
                vlie_inference_type_attribution::invocation_types::local_function_parameters(
                    &ctx.bwsm,
                    binding,
                    params.len(),
                ),
            ),
            ResolvedName::Captured { owner, binding } => Some(
                vlie_inference_type_attribution::invocation_types::local_function_parameters(
                    &vlie_hir_queries::function_body(ctx.db, owner),
                    binding,
                    params.len(),
                ),
            ),
            _ => None,
        };
    }
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = *candidate
        && vlie_hir_queries::is_local_or_anonymous(ctx.db, owner)
    {
        let members = vlie_hir_queries::local_or_anon_members(ctx.db, owner)?;
        let params = match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(function) => &function.params,
            vlie_item_tree::MemberItem::Constructor(constructor) => &constructor.params,
            _ => return None,
        };
        return Some(parameter_records(params));
    }
    if !kt_candidate_language(ctx, candidate)?.is_kotlin() {
        return None;
    }
    Some(parameter_records(kt_parameters(ctx, candidate)?))
}

fn parameter_records(params: &[vlie_item_tree::ParamItem]) -> Vec<KotlinValueParam> {
    params
        .iter()
        .map(|param| KotlinValueParam {
            name: SmolStr::new(param.name.as_str()),
            has_default: param.has_default(),
            is_vararg: param.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
        })
        .collect()
}
