// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call shape and applicability diagnostics.

use smol_str::SmolStr;
use vlie_def::KotlinValueParam;
use vlie_hir::{ExprId, HirNode, each_child};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::KotlinSelection;
use crate::context::InferenceContext;
use crate::walk::candidate::Candidate;
use crate::walk::overload::{arg_type, candidate_param_lists};

/// What a Kotlin call selects among its candidates.
pub(in crate::walk) enum KotlinChoice<'a, 'db> {
    /// No candidate takes the arguments.
    None,
    /// One candidate takes them, or is more specific than each other that does.
    One(&'a Candidate<'db>),
    /// Several take them and none is the most specific.
    Several,
    /// Several take them as far as inference knows, which can't tell whether
    /// kotlinc finds as many.
    Undecided,
}

/// The candidate of `selection` a Kotlin call with arguments of the types
/// `arg_tys` selects on a receiver of type `receiver`.
///
/// An error type matches every parameter for recovery, which gives no
/// evidence that two candidates accept the actual receiver and arguments. An
/// argument whose type a builder's body still decides fits every overload
/// until it does, as does an unresolved effective parameter.
///
/// A candidate whose type parameter is bounded by another one, `S : T?`, is
/// left undecided. kotlinc rejects it when what `S` is given has no value in
/// common with what `T` is, and the solver doesn't weigh whether an
/// intersection is empty.
pub(in crate::walk) fn kotlin_choice<'a, 'db>(
    ctx: &InferenceContext<'db>,
    selection: &'a KotlinSelection<'db>,
    arg_tys: &[InferTy<'db>],
    receiver: Option<Type<'db>>,
) -> KotlinChoice<'a, 'db> {
    let applicable = selection.applicable();
    let Some(best) = selection.applicable_candidate() else {
        return KotlinChoice::None;
    };
    if applicable.len() < 2 || selection.is_unique(ctx) {
        return KotlinChoice::One(best);
    }
    let bounded_by_sibling = |candidate: &&Candidate<'db>| {
        candidate.type_params.as_ref().is_some_and(|own| {
            own.bounds.iter().flatten().any(|bound| {
                matches!(bound.kind(ctx.db),
                    TypeKind::TypeParam { owner, .. } if *owner == own.owner)
            })
        })
    };
    if selection.applicable_signature_has_error(ctx)
        || receiver.is_some_and(|ty| {
            ty.has_error(ctx.db) || crate::walk::receiver_bounds::has_unresolved_bound(ctx, ty)
        })
        || arg_tys.iter().any(|ty| {
            let ty = arg_type(ctx, ty);
            ty.has_error(ctx.db) || crate::walk::call::type_contains_any_postponed(ctx, ty)
        })
        || applicable.iter().any(bounded_by_sibling)
    {
        return KotlinChoice::Undecided;
    }
    KotlinChoice::Several
}

/// K06008 when the call `expr_id` of `method_name` is ambiguous among the
/// candidates that supplied its type. A call that lowering adds for a
/// convention, as a loop's `iterator()`, has a report of its own (K06015).
pub(in crate::walk) fn kotlin_overload_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    arg_tys: &[InferTy<'db>],
    receiver: Option<Type<'db>>,
) {
    if !ctx.expr_range(expr_id).is_empty()
        && matches!(
            kotlin_choice(ctx, selection, arg_tys, receiver),
            KotlinChoice::Several
        )
    {
        let range = ctx.expr_diagnostic_range(expr_id);
        report_kotlin_overload(
            ctx,
            vlie_common::DiagnosticKind::KOverloadResolutionAmbiguity,
            range,
            method_name,
        );
    }
}

/// Report `kind`, which names the function a Kotlin call selects or misses,
/// at `range`.
pub(in crate::walk) fn report_kotlin_overload(
    ctx: &mut InferenceContext<'_>,
    kind: vlie_common::DiagnosticKind,
    range: rowan::TextRange,
    function: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(function)],
        ));
}

/// Arity information for a Kotlin call candidate: its declared parameter count,
/// whether any parameter is `vararg`, which Kotlin allows in every position, and
/// whether any parameter has a default value. `None` as for [`kt_parameters`].
fn kt_candidate_arity_info<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<(usize, bool, bool)> {
    let params = kt_parameters(ctx, candidate)?;
    let is_vararg = params
        .iter()
        .any(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
    let has_default = params.iter().any(|p| p.has_default());
    Some((params.len(), is_vararg, has_default))
}

/// The parameters a source file declares for a call candidate, a class member
/// or a top-level function; `None` for any other declaration.
fn kt_parameters<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<&'a [vlie_def::ParamItem]> {
    use vlie_def::{Item, MemberItem};

    let (owner, member_index) = match candidate {
        // A top-level function is identified directly by (file, item index).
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
    let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
    match class.members.get(member_index as usize)? {
        MemberItem::Method(m) => Some(&m.params),
        MemberItem::Constructor(c) => Some(&c.params),
        _ => None,
    }
}

/// The value-parameter `TypeRef`s of a fixed-arity (non-`vararg`) method or
/// constructor on `owner` at `member_index`, covering both Kotlin source
/// declarations (including top-level file facades) and binary class files.
/// Extension receiver parameters are excluded so positions align with call
/// arguments.
pub(in crate::walk) fn fixed_value_param_refs<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Box<[vlie_def::TypeRef]>> {
    if let Some(params) = kt_parameters(
        ctx,
        &ResolvedName::Member {
            owner,
            member_index,
        },
    ) {
        if params
            .iter()
            .any(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG))
        {
            return None;
        }
        return Some(params.iter().map(|p| p.type_ref.clone()).collect());
    }
    let decl = ctx.type_decl(owner);
    let fixed = decl.member(ctx.db, member_index).is_some_and(|member| {
        matches!(
            member.kind,
            vlie_def::MemberDeclKind::Method { .. } | vlie_def::MemberDeclKind::Constructor { .. }
        ) && !member.modifiers.contains(vlie_def::Modifiers::VARARG)
    });
    if !fixed {
        return None;
    }
    let params = decl.member_param_type_refs(ctx.db, member_index);
    let receiver = usize::from(decl.kotlin_receiver_type(member_index).is_some());
    Some(params.iter().skip(receiver).cloned().collect())
}

/// How many arguments a call must give the function `name` of a source file,
/// those its parameters with default values and its `vararg` leave out.
/// `None` for a declaration whose parameters no source file writes.
pub(in crate::walk) fn required_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<usize> {
    let params = kt_parameters(ctx, name)?;
    Some(
        params
            .iter()
            .filter(|p| !p.has_default() && !p.modifiers.contains(vlie_def::Modifiers::VARARG))
            .count(),
    )
}

/// K11002: a Kotlin call whose fixed-arity, positional shape does not match its
/// callee's parameter count. Deliberately conservative — the check is **skipped**
/// whenever any candidate has a `vararg` or a defaulted parameter (both make
/// `arg_count != param_count` legal), and when no candidate exposes a parameter list
/// (e.g. a top-level function). Named arguments and trailing lambdas do not affect
/// the count, so they stay silent. Type mismatches are not diagnosed here. Kotlin-only.
pub(in crate::walk) fn diagnose_kt_arity<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    arg_len: usize,
) -> bool {
    if crate::walk::flow::is_java(ctx) {
        return false;
    }
    let infos: Vec<(usize, bool, bool)> = candidates
        .iter()
        .filter_map(|c| kt_candidate_arity_info(ctx, c))
        .collect();
    // No parameter list resolved (e.g. a top-level function) → do not guess.
    if infos.is_empty() {
        return false;
    }
    // A default or vararg parameter makes a differing argument count legal — skip the
    // whole call rather than risk a false positive.
    if infos
        .iter()
        .any(|(_, is_vararg, has_default)| *is_vararg || *has_default)
    {
        return false;
    }
    // Every candidate is fixed-arity; flag only when none matches the argument count.
    if infos.iter().any(|(params, _, _)| *params == arg_len) {
        return false;
    }
    let expected = infos[0].0;
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInvalidArgumentCount,
            ctx.expr_diagnostic_range(expr_id),
            [
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(expected.to_string()),
                smol_str::SmolStr::new(arg_len.to_string()),
            ],
        ));
    true
}

/// The parameter of `candidate` that each argument of the Kotlin call `call`
/// goes to by its name and position ([`vlie_def::map_kotlin_call_args`]),
/// `Some(None)` when they don't fit its parameters. `None` when those can't
/// be read.
pub(in crate::walk) fn kt_argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &ResolvedName<'db>,
    arg_names: &[Option<SmolStr>],
    arg_len: usize,
) -> Option<Option<Vec<Option<usize>>>> {
    let params = kt_candidate_params(ctx, candidate)?;
    let last_argument = crate::walk::call::last_argument_of(ctx, call);
    Some(vlie_def::map_kotlin_call_args(
        &params,
        arg_len,
        arg_names,
        last_argument,
    ))
}

/// The language of the source file that declares `candidate`; `None` for one
/// no source file does.
fn kt_candidate_language<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<vlie_common::Language> {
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
pub(in crate::walk) fn kt_candidate_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<Vec<KotlinValueParam>> {
    if crate::walk::call::is_local_function_declaration(ctx, candidate)
        && let Some(InferTy::Resolved(ty)) =
            crate::walk::call::declared_value_callee_type(ctx, candidate)
        && let TypeKind::Function { params, .. } = ty.kind(ctx.db)
    {
        return match *candidate {
            ResolvedName::Local(binding) => Some(crate::walk::call::local_function_parameters(
                &ctx.bwsm,
                binding,
                params.len(),
            )),
            ResolvedName::Captured { owner, binding } => {
                Some(crate::walk::call::local_function_parameters(
                    &vlie_hir::function_body(ctx.db, owner),
                    binding,
                    params.len(),
                ))
            }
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
        && vlie_hir::is_local_or_anonymous(ctx.db, owner)
    {
        let members = vlie_hir::local_or_anon_members(ctx.db, owner)?;
        let params = match members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(function) => &function.params,
            vlie_def::MemberItem::Constructor(constructor) => &constructor.params,
            _ => return None,
        };
        return Some(parameter_records(params));
    }
    if !kt_candidate_language(ctx, candidate)?.is_kotlin() {
        return None;
    }
    Some(parameter_records(kt_parameters(ctx, candidate)?))
}

fn parameter_records(params: &[vlie_def::ParamItem]) -> Vec<KotlinValueParam> {
    params
        .iter()
        .map(|param| KotlinValueParam {
            name: SmolStr::new(param.name.as_str()),
            has_default: param.has_default(),
            is_vararg: param.modifiers.contains(vlie_def::Modifiers::VARARG),
        })
        .collect()
}

/// Whether `candidate` is declared in a Java source file — the case Kotlin
/// disallows named arguments against (no reliably-preserved Kotlin parameter
/// names).
fn kt_candidate_is_java_source<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    kt_candidate_language(ctx, candidate) == Some(vlie_common::Language::Java)
}

/// K11004-K11007: Kotlin named-argument misuse — an unknown parameter name
/// (K11004), a parameter bound twice (K11005), named arguments used against a
/// target with no accessible Kotlin parameter names, e.g. a Java declaration
/// (K11006), or a positional argument following a named one that is out of its
/// parameter's position (K11007). Sound subset: the unknown-name/double-bind
/// checks only run when exactly one candidate exposes Kotlin-declared,
/// non-vararg parameter names — an ambiguous or vararg candidate set is left
/// silent rather than risk a false positive — and the ordering check when every
/// candidate whose names are known rejects the order. Kotlin-only. Returns
/// whether a diagnostic fired.
pub(in crate::walk) fn diagnose_kt_named_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    args: &[ExprId<'db>],
    arg_names: &[Option<SmolStr>],
) -> bool {
    if crate::walk::flow::is_java(ctx) {
        return false;
    }
    let Some(first_named) = arg_names.iter().position(Option::is_some) else {
        return false;
    };

    // A lambda after the parentheses goes to the last parameter, whatever
    // the arguments before it are.
    let trailing = ctx.bwsm.source_map.trailing_lambda_calls.contains(&call);
    let in_parentheses = args.len() - usize::from(trailing);

    let named_candidates: Vec<Vec<KotlinValueParam>> = candidates
        .iter()
        .filter_map(|c| {
            kt_candidate_params(ctx, c)
                .or_else(|| crate::walk::extension::library_value_parameters(ctx, c))
        })
        .collect();

    // A positional argument may follow named ones only while each of them
    // stands in its own parameter's position.
    let misplaced = |params: &Vec<KotlinValueParam>| {
        let first_out_of_place =
            arg_names[..in_parentheses]
                .iter()
                .enumerate()
                .position(|(i, name)| {
                    name.as_ref()
                        .is_some_and(|n| params.get(i).map(|p| &p.name) != Some(n))
                })?;
        arg_names[first_out_of_place..in_parentheses]
            .iter()
            .position(Option::is_none)
            .map(|after| first_out_of_place + after)
    };
    let first_misplaced = named_candidates
        .iter()
        .map(misplaced)
        .collect::<Option<Vec<_>>>()
        .and_then(|found| found.into_iter().min());
    if let Some(idx) = first_misplaced {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KMixingNamedAndPositionalArguments,
                ctx.expr_diagnostic_range(args[idx]),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    if named_candidates.is_empty() {
        if candidates
            .iter()
            .any(|c| kt_candidate_is_java_source(ctx, c))
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KNamedArgumentsNotAllowed,
                    ctx.expr_diagnostic_range(args[first_named]),
                    [SmolStr::new(method_name)],
                ));
            return true;
        }
        return false;
    }
    if named_candidates.len() != 1 {
        return false;
    }
    let params = &named_candidates[0];
    if params.iter().any(|param| param.is_vararg) {
        return false;
    }

    let mut bound = vec![false; params.len()];
    for (i, name) in arg_names.iter().enumerate() {
        match name {
            None => {
                let slot = if i < in_parentheses {
                    bound.get_mut(i)
                } else {
                    bound.last_mut()
                };
                if let Some(slot) = slot {
                    *slot = true;
                }
            }
            Some(n) => {
                let Some(param_idx) = params.iter().position(|p| p.name == *n) else {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KUnknownNamedArgument,
                            ctx.expr_diagnostic_range(args[i]),
                            [SmolStr::new(n.as_str()), SmolStr::new(method_name)],
                        ));
                    return true;
                };
                match bound.get_mut(param_idx) {
                    Some(slot) if !*slot => *slot = true,
                    Some(_) => {
                        ctx.in_progress
                            .diagnostics
                            .push(vlie_common::Diagnostic::with_args(
                                vlie_common::DiagnosticKind::KArgumentPassedTwice,
                                ctx.expr_diagnostic_range(args[i]),
                                [SmolStr::new(n.as_str()), SmolStr::new(method_name)],
                            ));
                        return true;
                    }
                    None => {}
                }
            }
        }
    }
    false
}

/// K11008/K11009: Kotlin spread-argument shape errors — a `*`-spread targeting a
/// non-vararg parameter slot (K11008), or a `*`-spread of a nullable array
/// (K11009). Sound subset: only diagnosed against a single resolvable candidate —
/// with several candidates, which parameter a spread targets can't be soundly
/// determined. Kotlin-only. Returns whether a diagnostic fired.
pub(in crate::walk) fn diagnose_kt_spread_errors<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidates: &[ResolvedName<'db>],
    args: &[ExprId<'db>],
    is_implicit_self: bool,
) -> bool {
    if crate::walk::flow::is_java(ctx) {
        return false;
    }
    let spread_positions: Vec<usize> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(&ctx.bwsm.body.exprs[**a], vlie_hir::Expr::Spread(_)))
        .map(|(i, _)| i)
        .collect();
    if spread_positions.is_empty() {
        return false;
    }

    let lists = candidate_param_lists(ctx, candidates, is_implicit_self, None);
    if lists.len() != 1 {
        return false;
    }
    let declaration = &lists[0];
    let mapping = kt_candidate_params(ctx, &declaration.name)
        .or_else(|| super::classpath_parameters(ctx, &declaration.name))
        .and_then(|params| {
            vlie_def::map_kotlin_call_args(
                &params,
                args.len(),
                &crate::walk::call::call_arg_names(ctx, expr_id),
                crate::walk::call::last_argument_of(ctx, expr_id),
            )
        });
    let is_vararg_position = |i| {
        mapping.as_ref().map_or_else(
            || declaration.varargs && i >= declaration.fixed_arity(),
            |mapping| mapping.get(i).is_some_and(Option::is_none),
        )
    };

    for i in spread_positions {
        let vlie_hir::Expr::Spread(inner) = &ctx.bwsm.body.exprs[args[i]] else {
            unreachable!("filtered to Expr::Spread above");
        };
        let inner = *inner;
        if !is_vararg_position(i) {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::KNonVarargSpread,
                    ctx.expr_diagnostic_range(args[i]),
                ));
            return true;
        }
        let inner_ty = ctx.expr_ty(inner);
        if let InferTy::Resolved(t) = inner_ty
            && t.nullability(ctx.db) == Nullability::Nullable
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::KSpreadOfNullableArray,
                    ctx.expr_diagnostic_range(inner),
                ));
            return true;
        }
    }
    false
}

/// K11003: a Kotlin call with arity-compatible candidates but no applicable
/// candidate. A single generic arity match belongs to generic inference.
/// Arity mismatches are diagnosed first by K11002. Returns whether a
/// diagnostic fired.
pub(in crate::walk) fn diagnose_kt_inapplicable_candidate<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if crate::walk::flow::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    let mut arity_matches = selection
        .candidates()
        .filter(|candidate| candidate.takes_arity(arg_tys.len()));
    let Some(first) = arity_matches.next() else {
        return false;
    };
    // Generic inference owns the failure when one generic candidate takes
    // the argument count. Siblings of other arities cannot take part in
    // this check, even when explicit type arguments specialize them all.
    if first.is_generic() && arity_matches.next().is_none() {
        return false;
    }
    if !kt_arguments_are_judged(ctx, args, arg_tys) {
        return false;
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInapplicableCandidate,
            ctx.expr_diagnostic_range(expr_id),
            [SmolStr::new(method_name)],
        ));
    true
}

/// Whether the types `arg_tys` of the Kotlin arguments `args` are known well
/// enough to say that a candidate doesn't take them.
pub(in crate::walk) fn kt_arguments_are_judged<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    // An argument expression that is a callable reference (`::f`) is out of
    // scope: method-reference values are not yet modeled as `TypeKind::Function`
    // during inference, so any applicability check against one would be
    // structurally unsound.
    if args
        .iter()
        .any(|a| matches!(&ctx.bwsm.body.exprs[*a], vlie_hir::Expr::MethodRef { .. }))
    {
        return false;
    }
    // An argument that denotes a static type reference (a bare classifier name
    // used where a value is expected, e.g. `take(Widget)`) has its own diagnostic
    // (`KNoCompanionObject`) when it is proven to have no companion object, and
    // then types as `Error` below. The guard still covers a classifier whose
    // companion is unknown (no metadata), which reports nothing and has no real
    // value type to check applicability against.
    if args.iter().any(|a| ctx.in_progress.is_type_name(*a)) {
        return false;
    }
    let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    // An argument that is already `Error` can never soundly be judged
    // inapplicable — its "true" type is unknowable, so applicability against it
    // can't be decided. Skip rather than pile a second diagnostic onto an
    // already-erroneous argument.
    if arg_types
        .iter()
        .any(|t| matches!(t.kind(ctx.db), TypeKind::Error))
    {
        return false;
    }
    // A function-typed argument (a lambda or anonymous function), or one
    // with a function type inside, such as a `Pair` of a callable reference,
    // is out of scope: structural function-type applicability against a *declared*
    // parameter type still has representation gaps this card cannot soundly
    // resolve on its own (mirrors the theme's documented reservation rationale —
    // see the Kotlin call application theme specification's status note,
    // `project/specs/SPC-1620-kotlin-call-application-diagnostics.md`). Skip
    // rather than risk a false positive on a genuinely applicable lambda
    // argument.
    if arg_types.iter().any(|t| mentions_function_type(ctx.db, *t)) {
        return false;
    }
    // An argument whose *subtree* contains an already-`Error`-typed
    // subexpression (e.g. `net.tool` where `net` alone fails to resolve to a
    // value) carries a poisoned display type (often a generic `Object`
    // fallback) that is not a sound basis for applicability either. Skip to
    // avoid a redundant cascade on top of whatever diagnosed the failure —
    // possibly in a later pipeline stage this pass can't see directly.
    !args.iter().any(|a| arg_subtree_has_error_expr(ctx, *a))
}

/// Whether `ty` is a function type or a class type with one among its type
/// arguments.
pub(in crate::walk) fn mentions_function_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Function { .. } => true,
        TypeKind::Applied { args, .. } => args
            .iter()
            .filter_map(TypeArg::inner)
            .any(|arg| mentions_function_type(db, arg)),
        _ => false,
    }
}

/// Whether `arg`'s type depends on an expression containing `Error`: one
/// typed in the subtree and the source range of `arg`, or in those of the
/// initializer of an inferred immutable local read there, whose recovery type
/// can reach the argument. It visits the argument and each such initializer
/// once, never the body around them.
fn arg_subtree_has_error_expr<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    let body = &ctx.bwsm.body;
    let mut roots = vec![arg];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(root) = roots.pop() {
        ctx.db.unwind_if_revision_cancelled();
        if !visited.insert(root) {
            continue;
        }
        let range = ctx.expr_diagnostic_range(root);
        let mut pending = vec![HirNode::Expr(root)];
        while let Some(node) = pending.pop() {
            each_child(body, node, |child| pending.push(child));
            let HirNode::Expr(id) = node else {
                continue;
            };
            let Some(Some(ptr)) = ctx.bwsm.source_map.expr_map_back.get(id) else {
                continue;
            };
            let Some(ty) = ctx.in_progress.expr_tys.get(id) else {
                continue;
            };
            if !range.contains_range(ptr.range) {
                continue;
            }
            if matches!(ty, InferTy::Resolved(t) if t.has_error(ctx.db)) {
                return true;
            }
            if let Some(binding) = crate::refinements::resolve_local(id, body, ctx.scopes())
                && let Some(initializer) = inferred_val_initializer(body, binding)
            {
                roots.push(initializer);
            }
        }
    }
    false
}

/// The expression that gives an immutable Kotlin local its inferred type.
fn inferred_val_initializer<'db>(
    body: &vlie_hir::Body<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let &stmt = body.local_declarations.get(binding)?;
    match body.stmts[stmt] {
        vlie_hir::Stmt::Let {
            type_ref: None,
            initializer,
            is_mutable: false,
            ..
        } => initializer,
        _ => None,
    }
}
