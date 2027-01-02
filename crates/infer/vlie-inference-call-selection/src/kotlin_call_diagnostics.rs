// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call shape and applicability diagnostics.

use smol_str::{SmolStr, format_smolstr};
use vlie_hir_queries::{ExprId, HirNode, each_child};
use vlie_item_tree::ArgumentMappingError;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::kotlin_call_selection::KotlinSelection;
use vlie_inference_candidate_preparation::kotlin_call_mapping::{
    CandidateMapping, candidate_is_java,
};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Candidate;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;

/// What a Kotlin call selects among its candidates.
pub enum KotlinChoice<'a, 'db> {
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
pub fn kotlin_choice<'a, 'db>(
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
            ty.has_error(ctx.db)
                || vlie_inference_receiver_lookup::receiver_bounds::has_incomplete_members(ctx, ty)
        })
        || arg_tys.iter().any(|ty| {
            let ty = arg_type(ctx, ty);
            ty.has_error(ctx.db)
                || vlie_inference_context::utils::type_contains_any_postponed(ctx, ty)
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
pub fn kotlin_overload_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    arg_tys: &[InferTy<'db>],
    receiver: Option<Type<'db>>,
) {
    let choice = kotlin_choice(ctx, selection, arg_tys, receiver);
    let (is_several, is_undecided) = (
        matches!(choice, KotlinChoice::Several),
        matches!(choice, KotlinChoice::Undecided),
    );
    if is_undecided && ctx.changed_signatures.is_some() {
        ctx.undecided_calls.insert(expr_id);
    } else {
        ctx.undecided_calls.remove(&expr_id);
    }
    if is_several && !ctx.expr_range(expr_id).is_empty() {
        let range = ctx.expr_diagnostic_range(expr_id);
        report_kotlin_overload(
            ctx,
            vlie_diagnostics::DiagnosticKind::KOverloadResolutionAmbiguity,
            range,
            method_name,
        );
    }
}

/// Report `kind`, which names the function a Kotlin call selects or misses,
/// at `range`.
pub fn report_kotlin_overload(
    ctx: &mut InferenceContext<'_>,
    kind: vlie_diagnostics::DiagnosticKind,
    range: rowan::TextRange,
    function: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(function)],
        ));
}

/// K11002–K11009: report Kotlin call-application diagnostics directly from
/// [`KotlinSelection`]'s argument-mapping and applicability outcomes.
///
/// When at least one candidate accepted the call's argument mapping (arity,
/// names, ordering, spreads) and failed only on argument types, reports
/// `K11003` (deferring to generic inference when a single mapped generic
/// candidate still needs inference). Otherwise reports the mapping diagnostic
/// (`K11007`, `K11006`, `K11004`, `K11005`, `K11008`, `K11009`, `K11002`, or
/// `K11003` when overloaded candidates disagree on mapping failures). A call
/// with such a report is in `reported_calls`.
pub fn diagnose_kt_call_application<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    let reported =
        report_kt_call_application::<Walk>(ctx, expr_id, method_name, selection, args, arg_tys);
    if reported {
        ctx.in_progress.reported_calls.insert(expr_id);
    }
    reported
}

fn report_kt_call_application<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    let entries = selection.recovery_entries();
    if entries.is_empty() {
        return false;
    }

    let mut mapped = entries.iter().filter(|c| {
        matches!(
            c.mapping,
            CandidateMapping::Mapped | CandidateMapping::Unmapped
        )
    });
    if let Some(first) = mapped.next() {
        let single_mapped = mapped.next().is_none();
        // When a sole mapped Java candidate fails strictly due to a null
        // literal or nullable argument passed to a non-null formal parameter
        // (such as `@NullMarked` or `@NonNull`), report `K12002` / `K12001`
        // directly instead of a generic `K11003`. Kotlin scope-resolved
        // functions keep reporting `K11003` at call sites.
        if single_mapped
            && candidate_is_java(ctx, &first.signature.name)
            && diagnose_kt_nullability_arg_errors(ctx, selection, args, arg_tys)
        {
            return true;
        }
        // Generic inference owns the failure for a single generic candidate
        // with complete inference inputs. With resolved explicit witnesses,
        // applicability has already checked the instantiated parameter types;
        // invocation inference checks only the witnesses' declared bounds.
        // A class-file callback remains provisional in invocation inference,
        // so a cleanly resolved
        // inapplicable callable reference reports K11003 here.
        if first.signature.is_generic() && single_mapped {
            let witnesses =
                vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
                    ctx, expr_id,
                );
            let instantiated = first.signature.type_args_fit()
                && !witnesses.is_empty()
                && witnesses.iter().all(|witness| !witness.has_error(ctx.db));
            let classpath_ref_mismatch = first.signature.declared_in_class_file(ctx)
                && args.iter().any(|a| {
                    matches!(
                        ctx.bwsm.body.exprs[*a],
                        vlie_hir_queries::Expr::MethodRef { .. }
                    )
                });
            if !instantiated && !classpath_ref_mismatch {
                return false;
            }
        }
        // A candidate whose arguments fit and whose only rejection is calling a
        // non-null extension on a nullable receiver is already owned by K12004
        // (`KUnsafeCall`); avoid emitting a duplicate K11003 alongside it.
        if entries
            .iter()
            .any(|c| c.nullable_extension_receiver_mismatch)
        {
            return false;
        }
        // The literal's written input count can establish inapplicability
        // independently of an erroneous or provisional body type.
        let mapped_params: Vec<_> = entries
            .iter()
            .filter_map(|entry| entry.effective_params.as_ref())
            .collect();
        let shape_rejected = !mapped_params.is_empty()
            && mapped_params.iter().all(|params| {
                !vlie_inference_type_attribution::functional_targets::literal_input_counts_fit(
                    ctx, args, params,
                )
            });
        if !shape_rejected && !kt_arguments_are_judged::<Walk>(ctx, args, arg_tys) {
            return false;
        }
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    diagnose_kt_mapping_errors::<Walk>(ctx, expr_id, method_name, selection, args, arg_tys)
}

/// Report call-argument nullability diagnostics (`K12002` for a `null` literal,
/// `K12001` for a nullable value whose non-null form fits) when no candidate
/// is applicable and a single mapped candidate rejects one or more arguments
/// solely on nullability against its effective formal parameter types (which
/// already carry any explicit type arguments and resolved Java nullability
/// scope defaults).
///
/// Respects per-diagnostic configuration (`ctx.check_enabled`) and skips
/// unresolved/unsubstituted type parameters so warning/ignore-mode flexible
/// parameters and generic inference failures are unaffected.
pub fn diagnose_kt_nullability_arg_errors<'db>(
    ctx: &mut InferenceContext<'db>,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    let entries = selection.recovery_entries();
    let mapped: Vec<_> = entries
        .into_iter()
        .filter(|c| {
            matches!(
                c.mapping,
                CandidateMapping::Mapped | CandidateMapping::Unmapped
            )
        })
        .collect();
    let [sole] = mapped.as_slice() else {
        return false;
    };
    let Some(params) = &sole.effective_params else {
        return false;
    };
    let own_owner = sole.signature.type_params.as_ref().map(|tp| tp.owner);
    let mut reported = false;
    for (idx, (&arg, &param)) in args.iter().zip(params.iter()).enumerate() {
        if param.nullability(ctx.db) != Nullability::NotNull
            || param.has_error(ctx.db)
            || param.has_infer_var(ctx.db)
        {
            continue;
        }
        // Skip formal parameters that still mention the candidate's own
        // unsubstituted type parameters (e.g. an unwitnessed generic call).
        if let Some(owner) = own_owner
            && param.mentions_type_param_where(ctx.db, &|o, _| o == owner)
        {
            continue;
        }
        // 1. `null` literal passed to a non-null formal parameter -> K12002.
        if matches!(
            ctx.bwsm.body.exprs[arg],
            vlie_hir_queries::Expr::Literal(vlie_hir_queries::Literal {
                kind: vlie_hir_queries::LiteralKind::Null
            })
        ) {
            if ctx.check_enabled(vlie_diagnostics::DiagnosticKind::KNullForNonNullType)
                && vlie_inference_receiver_lookup::operand_types::report_null_for_non_null(
                    ctx, arg, param,
                )
            {
                reported = true;
            }
            continue;
        }
        // 2. Nullable expression passed to a non-null formal parameter whose
        //    non-null forms are assignable -> K12001.
        let Some(arg_ty) = arg_tys.get(idx) else {
            continue;
        };
        let actual = arg_type(ctx, arg_ty);
        if actual.nullability(ctx.db) != Nullability::Nullable || actual.has_error(ctx.db) {
            continue;
        }
        let actual_nn = vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, actual);
        let param_nn = Type::new(ctx.db, param.kind(ctx.db).clone(), Nullability::NotNull);
        let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
            .with_sam_rule(ctx.sam_rule());
        if !checker.is_assignable(actual_nn, param_nn) {
            continue;
        }
        if !ctx.check_enabled(vlie_diagnostics::DiagnosticKind::KNullabilityMismatch) {
            continue;
        }
        let range = ctx.expr_diagnostic_range(arg);
        if range.is_empty() {
            continue;
        }
        let printer = ctx.type_printer();
        let (found, want) = (printer.display_type(actual), printer.display_type(param));
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KNullabilityMismatch,
                range,
                [SmolStr::new(&found), SmolStr::new(&want)],
            ));
        reported = true;
    }
    reported
}

/// Report `K11006` when receiver member lookup refused Java member(s) due to
/// named arguments and the subsequent extension lookup found no applicable or
/// mapping-compatible Kotlin candidate.
pub fn diagnose_refused_java_named_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    if selection.recovery_entries().iter().any(|c| {
        matches!(
            c.mapping,
            CandidateMapping::Mapped | CandidateMapping::Unmapped
        )
    }) {
        return false;
    }
    let Some(refused) = ctx.in_progress.refused_call_candidates.get(&expr_id) else {
        return false;
    };
    if !refused.iter().any(|name| candidate_is_java(ctx, name)) {
        return false;
    }
    let arg_names = vlie_inference_receiver_lookup::call_site::call_arg_names(ctx, expr_id);
    let Some(arg_index) = arg_names.iter().position(Option::is_some) else {
        return false;
    };
    let Some(&arg) = args.get(arg_index) else {
        return false;
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KNamedArgumentsNotAllowed,
            ctx.expr_diagnostic_range(arg),
            [SmolStr::new(method_name)],
        ));
    true
}

/// Report Kotlin argument-mapping diagnostics (`K11002`, `K11004`–`K11009`,
/// and `K11003` for non-array spreads or mixed overload mapping failures)
/// from [`KotlinSelection`] when no candidate accepted the call's argument
/// shape. Used by scope-resolved, direct-receiver, and constructor calls.
pub fn diagnose_kt_mapping_errors<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &KotlinSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    let entries = selection.recovery_entries();
    if entries.is_empty()
        || entries.iter().any(|c| {
            matches!(
                c.mapping,
                CandidateMapping::Mapped | CandidateMapping::Unmapped
            )
        })
    {
        return false;
    }

    // 1. K11007: positional argument after a reordered named argument.
    let mixing_indices: Vec<usize> = entries
        .iter()
        .filter_map(|c| match c.mapping {
            CandidateMapping::ShapeError(ArgumentMappingError::MixingNamedAndPositional {
                arg_index,
            }) => Some(arg_index),
            _ => None,
        })
        .collect();
    if !mixing_indices.is_empty()
        && entries.iter().all(|c| {
            matches!(
                c.mapping,
                CandidateMapping::ShapeError(
                    ArgumentMappingError::MixingNamedAndPositional { .. }
                        | ArgumentMappingError::UnknownNamedArgument { .. }
                )
            )
        })
        && let Some(&idx) = mixing_indices.iter().min()
        && let Some(&arg) = args.get(idx)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KMixingNamedAndPositionalArguments,
                ctx.expr_diagnostic_range(arg),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    // 2. K11006: named arguments passed to a Java (source or bytecode) callee
    // when no candidate in the selection accepted the call's argument mapping.
    if let Some(arg_index) = entries.iter().find_map(|c| match c.mapping {
        CandidateMapping::NamedArgumentsNotAllowed { arg_index } => Some(arg_index),
        _ => None,
    }) && let Some(&arg) = args.get(arg_index)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KNamedArgumentsNotAllowed,
                ctx.expr_diagnostic_range(arg),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    // 3. K11004 / K11005: unknown named argument or parameter passed twice.
    if let [only] = entries.as_slice() {
        match &only.mapping {
            CandidateMapping::ShapeError(ArgumentMappingError::UnknownNamedArgument {
                arg_index,
                name,
            }) if args.get(*arg_index).is_some() => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KUnknownNamedArgument,
                        ctx.expr_diagnostic_range(args[*arg_index]),
                        [name.clone(), SmolStr::new(method_name)],
                    ));
                return true;
            }
            CandidateMapping::ShapeError(
                ArgumentMappingError::ArgumentPassedTwice { arg_index, name }
                | ArgumentMappingError::TrailingLambdaAlreadyBound { arg_index, name },
            ) if args.get(*arg_index).is_some() => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KArgumentPassedTwice,
                        ctx.expr_diagnostic_range(args[*arg_index]),
                        [name.clone(), SmolStr::new(method_name)],
                    ));
                return true;
            }
            _ => {}
        }
    } else {
        if let Some((arg_index, name)) = entries.first().and_then(|c| match &c.mapping {
            CandidateMapping::ShapeError(ArgumentMappingError::UnknownNamedArgument {
                arg_index,
                name,
            }) => Some((*arg_index, name.clone())),
            _ => None,
        }) && entries.iter().all(|c| {
            matches!(
                &c.mapping,
                CandidateMapping::ShapeError(ArgumentMappingError::UnknownNamedArgument {
                    arg_index: i,
                    name: n,
                }) if *i == arg_index && *n == name
            )
        }) && let Some(&arg) = args.get(arg_index)
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KUnknownNamedArgument,
                    ctx.expr_diagnostic_range(arg),
                    [name, SmolStr::new(method_name)],
                ));
            return true;
        }
        if let Some((arg_index, name)) = entries.first().and_then(|c| match &c.mapping {
            CandidateMapping::ShapeError(
                ArgumentMappingError::ArgumentPassedTwice { arg_index, name }
                | ArgumentMappingError::TrailingLambdaAlreadyBound { arg_index, name },
            ) => Some((*arg_index, name.clone())),
            _ => None,
        }) && entries.iter().all(|c| {
            matches!(
                &c.mapping,
                CandidateMapping::ShapeError(
                    ArgumentMappingError::ArgumentPassedTwice {
                        arg_index: i,
                        name: n,
                    }
                    | ArgumentMappingError::TrailingLambdaAlreadyBound {
                        arg_index: i,
                        name: n,
                    }
                ) if *i == arg_index && *n == name
            )
        }) && let Some(&arg) = args.get(arg_index)
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KArgumentPassedTwice,
                    ctx.expr_diagnostic_range(arg),
                    [name, SmolStr::new(method_name)],
                ));
            return true;
        }
    }

    // 4. K11008 / K11009: non-vararg spread or spread of a nullable array.
    let no_vararg_candidate = entries.iter().all(|c| c.vararg_index.is_none());
    if let Some(arg_index) = entries.iter().find_map(|c| match c.mapping {
        CandidateMapping::NonVarargSpread { arg_index } => Some(arg_index),
        _ => None,
    }) && (entries.len() == 1
        || no_vararg_candidate
        || entries
            .iter()
            .all(|c| matches!(c.mapping, CandidateMapping::NonVarargSpread { .. })))
        && let Some(&arg) = args.get(arg_index)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::KNonVarargSpread,
                ctx.expr_diagnostic_range(arg),
            ));
        return true;
    }

    if let Some(arg_index) = entries.iter().find_map(|c| match c.mapping {
        CandidateMapping::SpreadOfNullableArray { arg_index } => Some(arg_index),
        _ => None,
    }) && (entries.len() == 1
        || entries
            .iter()
            .all(|c| matches!(c.mapping, CandidateMapping::SpreadOfNullableArray { .. })))
        && let Some(&arg) = args.get(arg_index)
        && let vlie_hir_queries::Expr::Spread(inner) = ctx.bwsm.body.exprs[arg]
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::KSpreadOfNullableArray,
                ctx.expr_diagnostic_range(inner),
            ));
        return true;
    }

    // 5. K11011: trailing lambda outside parentheses targeting a `vararg`
    // parameter (`VARARG_OUTSIDE_PARENTHESES`).
    if let Some((arg_index, name)) = entries.first().and_then(|c| match &c.mapping {
        CandidateMapping::ShapeError(ArgumentMappingError::VarargOutsideParentheses {
            arg_index,
            name,
        }) => Some((*arg_index, name.clone())),
        _ => None,
    }) && entries.iter().all(|c| {
        matches!(
            &c.mapping,
            CandidateMapping::ShapeError(ArgumentMappingError::VarargOutsideParentheses {
                arg_index: i,
                ..
            }) if *i == arg_index
        )
    }) && let Some(&arg) = args.get(arg_index)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KVarargOutsideParentheses,
                ctx.expr_diagnostic_range(arg),
                [name, SmolStr::new(method_name)],
            ));
        return true;
    }

    // 6. K11002: argument count violation (missing required parameter or too
    // many arguments, including defaulted and vararg callees). Emit only when
    // 6. K11002: every candidate failed with wrong argument count.
    if entries.iter().all(|c| {
        matches!(
            c.mapping,
            CandidateMapping::ShapeError(
                ArgumentMappingError::TooManyArguments { .. }
                    | ArgumentMappingError::NoValueForParameter { .. }
            )
        )
    }) {
        let (expected, supplied) = format_argument_count_parts(entries[0], args.len());
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KInvalidArgumentCount,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(method_name), expected, supplied],
            ));
        return true;
    }

    // 7. K11003: spread of a non-array operand or mixed mapping failures
    // across multiple overloads where every candidate failed for a known reason.
    let all_decided = entries
        .iter()
        .all(|c| !matches!(c.mapping, CandidateMapping::UnmappedNamedArguments));
    if all_decided && kt_arguments_are_judged::<Walk>(ctx, args, arg_tys) {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    false
}

/// Format the `(expected, supplied)` clauses for `K11002` (`'{0}' expects {1},
/// but {2} supplied`) from a `TooManyArguments` or `NoValueForParameter`
/// mapping failure.
fn format_argument_count_parts(
    entry: &vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate<'_>,
    supplied: usize,
) -> (SmolStr, SmolStr) {
    let was_were = if supplied == 1 { "was" } else { "were" };
    let supplied_phrase = format_smolstr!("{supplied} {was_were}");
    let plural = |n: usize| if n == 1 { "argument" } else { "arguments" };

    let CandidateMapping::ShapeError(err) = &entry.mapping else {
        let count = entry.signature.params.len();
        return (
            format_smolstr!("{count} {}", plural(count)),
            supplied_phrase,
        );
    };
    match err {
        ArgumentMappingError::NoValueForParameter { name, .. } if !name.is_empty() => (
            format_smolstr!("a value for parameter '{name}'"),
            SmolStr::new_static("none was"),
        ),
        ArgumentMappingError::NoValueForParameter { .. } => {
            let required = entry.parameters.as_ref().map_or_else(
                || entry.signature.fixed_arity(),
                |params| {
                    params
                        .iter()
                        .filter(|p| !p.has_default && !p.is_vararg)
                        .count()
                },
            );
            let variable_arity = entry.signature.varargs
                || entry
                    .parameters
                    .as_ref()
                    .is_some_and(|params| params.iter().any(|p| p.has_default || p.is_vararg));
            let expected = if variable_arity {
                format_smolstr!("at least {required} {}", plural(required))
            } else {
                format_smolstr!("{required} {}", plural(required))
            };
            (expected, supplied_phrase)
        }
        ArgumentMappingError::TooManyArguments { .. } => {
            let max = entry
                .parameters
                .as_ref()
                .map_or(entry.signature.params.len(), Vec::len);
            let has_default = entry
                .parameters
                .as_ref()
                .is_some_and(|params| params.iter().any(|p| p.has_default));
            let expected = if has_default {
                format_smolstr!("at most {max} {}", plural(max))
            } else {
                format_smolstr!("{max} {}", plural(max))
            };
            (expected, supplied_phrase)
        }
        _ => {
            let count = entry.signature.params.len();
            (
                format_smolstr!("{count} {}", plural(count)),
                supplied_phrase,
            )
        }
    }
}

/// Whether the types `arg_tys` of the Kotlin arguments `args` are known well
/// enough to say that a candidate doesn't take them.
pub fn kt_arguments_are_judged<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    // A callable-reference argument (`::f`, `x::f`, `T::f`) is judgeable only
    // when its qualifier and candidate set resolved cleanly; unresolved
    // references or incomplete qualifiers skip K11003.
    if args.iter().any(|a| {
        matches!(
            &ctx.bwsm.body.exprs[*a],
            vlie_hir_queries::Expr::MethodRef { .. }
        ) && !vlie_inference_expression_disambiguation::callable_ref_mod::is_judgeable::<Walk>(
            ctx, *a,
        )
    }) {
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
    // can't be decided. Exceptions:
    // - A partially completed nested call held in `ctx.nested_calls` is NOT
    //   erroneous (its constraints are joined directly during overload
    //   applicability); its own child arguments are still checked below by
    //   `arg_subtree_has_error_expr`.
    // - A direct `Expr::MethodRef` that already passed `callable_ref::is_judgeable`
    //   above may carry a provisional `Error` type when its overload set saw
    //   disagreeing call targets; its own qualifier/receiver is still checked
    //   below.
    if arg_types.iter().enumerate().any(|(i, t)| {
        matches!(t.kind(ctx.db), TypeKind::Error)
            && !args.get(i).is_some_and(|a| {
                ctx.nested_calls.contains_key(a)
                    || crate::postponed_argument_facts::has_nested_branch_call::<Walk>(ctx, *a)
                    || matches!(
                        ctx.bwsm.body.exprs[*a],
                        vlie_hir_queries::Expr::MethodRef { .. }
                    )
            })
    }) {
        return false;
    }
    // A lambda or anonymous function argument, or a compound value with a
    // function type inside (such as a `Pair` of a callable reference), stays
    // skipped for K11003; a direct callable-reference argument already passed
    // `callable_ref::is_judgeable` above.
    if arg_types.iter().enumerate().any(|(i, t)| {
        let is_method_ref = args.get(i).is_some_and(|a| {
            matches!(
                ctx.bwsm.body.exprs[*a],
                vlie_hir_queries::Expr::MethodRef { .. }
            )
        });
        !is_method_ref && mentions_function_type::<Walk>(ctx.db, *t)
    }) {
        return false;
    }
    // An argument whose *subtree* contains an already-`Error`-typed
    // subexpression (e.g. `net.tool` where `net` alone fails to resolve to a
    // value) carries a poisoned display type (often a generic `Object`
    // fallback) that is not a sound basis for applicability either. Skip to
    // avoid a redundant cascade on top of whatever diagnosed the failure —
    // possibly in a later pipeline stage this pass can't see directly.
    !args
        .iter()
        .any(|a| arg_subtree_has_error_expr::<Walk>(ctx, *a))
}

/// Whether `ty` is a function type or contains one within its structure.
pub fn mentions_function_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
) -> bool {
    mentions_function_type_bounded::<Walk>(db, ty, 0)
}

fn mentions_function_type_bounded<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    depth: usize,
) -> bool {
    if depth >= 32 {
        return false;
    }
    match ty.kind(db) {
        TypeKind::Function { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            outer.is_some_and(|o| mentions_function_type_bounded::<Walk>(db, o, depth + 1))
                || args
                    .iter()
                    .filter_map(TypeArg::inner)
                    .any(|arg| mentions_function_type_bounded::<Walk>(db, arg, depth + 1))
        }
        TypeKind::Array(elem) => mentions_function_type_bounded::<Walk>(db, *elem, depth + 1),
        TypeKind::Flexible { lower, upper } => {
            mentions_function_type_bounded::<Walk>(db, *lower, depth + 1)
                || mentions_function_type_bounded::<Walk>(db, *upper, depth + 1)
        }
        TypeKind::Intersection(parts) => parts
            .iter()
            .any(|&part| mentions_function_type_bounded::<Walk>(db, part, depth + 1)),
        _ => false,
    }
}

/// Whether `arg`'s type depends on an expression containing `Error`: one
/// typed in the subtree and the source range of `arg`, or in those of the
/// initializer of an inferred immutable local read there, whose recovery type
/// can reach the argument. It visits the argument and each such initializer
/// once, never the body around them.
fn arg_subtree_has_error_expr<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> bool {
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
            ctx.db.unwind_if_revision_cancelled();
            each_child(body, node, |child| pending.push(child));
            let HirNode::Expr(id) = node else {
                continue;
            };
            let Some(Some(ptr)) = ctx.bwsm.source_map.expr_source(id) else {
                continue;
            };
            let Some(ty) = ctx.in_progress.expr_tys.get(id) else {
                continue;
            };
            if !ptr.is_within_range_in_body(range) {
                continue;
            }
            // A partially completed nested call still held in
            // `ctx.nested_calls` carries placeholder `Error` type arguments
            // until the enclosing call completes it; keep inspecting its own
            // subexpressions instead of treating the call itself as erroneous.
            // Likewise, a direct judgeable `Expr::MethodRef` argument may carry
            // a provisional `Error` when its overloaded targets disagreed; its
            // receiver child is still inspected.
            let is_judgeable_root_method_ref = id == arg
                && matches!(body.exprs[id], vlie_hir_queries::Expr::MethodRef { .. })
                && vlie_inference_expression_disambiguation::callable_ref_mod::is_judgeable::<Walk>(
                    ctx, id,
                );
            if !ctx.nested_calls.contains_key(&id)
                && !crate::postponed_argument_facts::has_nested_branch_call::<Walk>(ctx, id)
                && !is_judgeable_root_method_ref
                && matches!(ty, InferTy::Resolved(t) if t.has_error(ctx.db))
            {
                return true;
            }
            if let Some(binding) = ctx.resolve_local(id)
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
    body: &vlie_hir_queries::Body<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let &stmt = body.local_declarations.get(binding)?;
    match body.stmts[stmt] {
        vlie_hir_queries::Stmt::Let {
            type_ref: None,
            initializer,
            is_mutable: false,
            ..
        } => initializer,
        _ => None,
    }
}
