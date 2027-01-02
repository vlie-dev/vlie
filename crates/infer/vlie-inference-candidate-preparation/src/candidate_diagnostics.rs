// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnoses rejected candidate arguments, bounds and receiver selection failures.

use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_inference_type_attribution::application_diagnostics::CallDiagnosisOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::{Candidate, Receiver, Site, TypeArgFit};
use vlie_inference_overload_applicability::member_type_lookup::member_type_from_index;

// ── Overload resolution (JLS §15.12.2 / G1) ──────────────────────────────

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body ([`ReceiverSelection`]).
/// A call no method applies to is typed through the candidate
/// [`CallSelection::typed_candidate`] takes from the same selection. A
/// diamond creation's is made among its constructors read as generic
/// methods ([`vlie_inference_context::state::DiamondSelection`]), which its inference and its
/// diagnosis read.
use vlie_inference_context::state::CallDiagnosis;
use vlie_inference_context::state::CallSelection;
use vlie_inference_context::state::Phase;
use vlie_inference_functional::functional_applicability::exact_method_ref_meets;
use vlie_inference_functional::functional_applicability::no_applicable_overload;
use vlie_inference_functional::functional_applicability::pertinent_arg_types;
use vlie_inference_functional::functional_applicability::report_anonymous_constructor_echo;
use vlie_inference_functional::functional_applicability::report_constructor_bound_failure;
use vlie_inference_functional::functional_applicability::shown_arguments_with;
use vlie_inference_functional::functional_applicability::witness_meets_bound_only_unchecked;
use vlie_inference_invocation_checks::invocation_checks::check_varargs_element_accessible;
use vlie_inference_invocation_checks::invocation_checks::diagnose_inferred_candidate_argument;
use vlie_inference_invocation_checks::invocation_checks::report_lambda_arity_fault;
use vlie_inference_invocation_checks::invocation_checks::report_rejected_argument;
use vlie_inference_overload_applicability::overload_selection::LambdaShape;
use vlie_inference_overload_applicability::overload_selection::applicable_by_phase;
use vlie_inference_overload_applicability::overload_selection::is_applicable;
use vlie_inference_overload_applicability::overload_selection::lambda_compat_shapes;
use vlie_inference_overload_applicability::overload_selection::lambda_shapes_match;
use vlie_inference_overload_applicability::overload_selection::potentially_applicable;
use vlie_inference_overload_applicability::overload_selection::{
    result_shapes, result_shapes_match,
};
use vlie_inference_receiver_lookup::overload_inputs::AccessVerdict;
use vlie_inference_receiver_lookup::overload_inputs::InaccessibleCreation;
use vlie_inference_receiver_lookup::overload_inputs::PHASES;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;
use vlie_inference_receiver_lookup::overload_inputs::arguments_stay_uncaptured;
use vlie_inference_receiver_lookup::overload_inputs::candidate_generics;
use vlie_inference_receiver_lookup::overload_inputs::captured_argument;
use vlie_inference_receiver_lookup::overload_inputs::compact_method_diags;
use vlie_inference_receiver_lookup::overload_inputs::expanded_params;
use vlie_inference_receiver_lookup::overload_inputs::has_missing_argument;
use vlie_inference_receiver_lookup::overload_inputs::invocation_pairs;
use vlie_inference_receiver_lookup::overload_inputs::report_varargs_mismatch;
use vlie_inference_receiver_lookup::overload_inputs::written_type_args;
use vlie_inference_type_attribution::application_diagnostics::call_has_explicit_type_args;
use vlie_inference_type_attribution::application_diagnostics::erasure;
use vlie_inference_type_attribution::application_diagnostics::functional_result;
use vlie_inference_type_attribution::application_diagnostics::has_erroneous_argument;
use vlie_inference_type_attribution::application_diagnostics::selected_by_form_or_type;
use vlie_inference_type_attribution::application_diagnostics::unchecked_conversion;

/// Operations on [`vlie_inference_context::state::ReceiverSelection`].
pub trait ReceiverSelectionOps<'db>: Sized {
    /// Diagnose the selected overloads before attributing the invocation
    /// through its candidate. As for a bare call, a rejected overload set
    /// is typed only for recovery (JLS 15.12.2).
    fn diagnosed(
        ctx: &mut InferenceContext<'db>,
        call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<
            '_,
            'db,
        >,
        site: Type<'db>,
        candidates: &[ResolvedName<'db>],
        selection: CallSelection<'db>,
    ) -> Self;
}

impl<'db> ReceiverSelectionOps<'db> for vlie_inference_context::state::ReceiverSelection<'db> {
    /// Diagnose the selected overloads before attributing the invocation
    /// through its candidate. As for a bare call, a rejected overload set
    /// is typed only for recovery (JLS 15.12.2).
    fn diagnosed(
        ctx: &mut InferenceContext<'db>,
        call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<
            '_,
            'db,
        >,
        site: Type<'db>,
        candidates: &[ResolvedName<'db>],
        selection: CallSelection<'db>,
    ) -> Self {
        selection.record_navigation_candidates(ctx, call.expr_id, candidates.iter().cloned());
        // A selected but inaccessible method's access error can be folded
        // into an overload error by the applicability diagnosis.
        if let Some(candidate) = selection.typed_candidate(call.args.len())
            && let ResolvedName::Member {
                owner,
                member_index,
            } = candidate.name
        {
            vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
                ctx,
                owner,
                member_index,
                call.expr_id,
            );
        }
        let diagnosis = crate::candidate_diagnostics::diagnose_call_application(
            ctx,
            call.expr_id,
            call.method_name,
            candidates,
            &selection,
            &vlie_inference_context::state::CallArguments {
                exprs: call.args,
                types: call.arg_tys,
            },
            None,
        );
        Self {
            site,
            selection,
            diagnosis,
        }
    }
}

/// The [`AccessVerdict`] on `lists`, or `None` when an argument or parameter
/// type is unknown.
pub fn access_verdict<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> Option<AccessVerdict<'db>> {
    let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    if arg_types
        .iter()
        .chain(lists.iter().flat_map(|sig| sig.params.iter()))
        .any(|t| t.has_error(ctx.db))
    {
        return None;
    }
    let potential = potentially_applicable(ctx, lists, args);
    let arg_types = pertinent_arg_types(ctx, &arg_types, args);
    let applicable = applicable_by_phase(ctx, lists, &arg_types, args, &potential)
        .map(|(_, applicable)| applicable)
        .unwrap_or_default();
    if applicable.is_empty() {
        return Some(AccessVerdict::NoneApplies);
    }
    // The compact form leaves out each candidate that takes another number
    // of arguments, so a lone inaccessible candidate of the call's arity
    // keeps its access error (`cant.apply.symbol` with `report.access`).
    let compared = if compact_method_diags(ctx) {
        lists
            .iter()
            .filter(|sig| sig.takes_arity(args.len()))
            .count()
    } else {
        lists.len()
    };
    Some(if applicable.len() < 2 && applicable.len() == compared {
        AccessVerdict::Lone
    } else {
        AccessVerdict::Folded(arg_types)
    })
}

/// The candidate `sig` of a call's selection as the call invokes it: the
/// candidate itself, or for a diamond creation of the class type `created`,
/// whose selection reads its constructors as generic methods over the
/// class's type parameters (JLS 15.9.3), the constructor it names as a
/// member of the class type the diamond's inference made. `None` for a
/// diamond's default constructor, which no member declares.
pub fn as_created<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    created: Option<Type<'db>>,
) -> Option<Candidate<'db>> {
    match created {
        Some(class_type) => Candidate::of(
            ctx,
            &sig.name,
            Site::Receiver(Receiver::written(class_type)),
        ),
        None => Some(sig.clone()),
    }
}

/// Check callback shapes against one list of effective formal types.
pub fn callback_shapes_fit<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    params: &[Type<'db>],
    args: &[ExprId<'db>],
) -> bool {
    let own = candidate.type_params.as_ref().map(|own| own.owner);
    lambda_shapes_match(ctx, &lambda_compat_shapes(ctx, args), params, own)
        && result_shapes_match(ctx, &result_shapes(ctx, args), params, own)
}

/// Diagnose call application.
pub fn diagnose_call_application<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    selection: &CallSelection<'db>,
    arguments: &vlie_inference_context::state::CallArguments<'_, 'db, InferTy<'db>>,
    created: Option<Type<'db>>,
) -> CallDiagnosis<'db> {
    let vlie_inference_context::state::CallArguments {
        exprs: args,
        types: arg_tys,
    } = *arguments;
    if !vlie_inference_context::utils::is_java(ctx) {
        return CallDiagnosis::applies(None);
    }
    let diamond = created.is_some();
    // A `void` method invocation has no value to pass (JLS 15.12.2.2): javac
    // reports the argument, and no method is then looked for.
    let mut void_argument = false;
    for (arg, ty) in args.iter().zip(arg_tys) {
        void_argument |=
            vlie_inference_receiver_lookup::operand_types::reports_void_value(ctx, *arg, ty);
    }
    if void_argument {
        return CallDiagnosis::none_applies();
    }
    if has_missing_argument(ctx, args) {
        return CallDiagnosis::applies(None);
    }
    let standalone_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    if !diamond
        && report_inaccessible_beside_inapplicable(
            ctx,
            expr_id,
            method_name,
            selection,
            args,
            arg_tys,
        )
    {
        return CallDiagnosis::none_applies();
    }
    // The accessible members are the candidates when one of them applies
    // (JLS 15.12.2.1), as selection chose among them.
    let lists = selection.pool();
    if lists.is_empty() {
        return CallDiagnosis::applies(None);
    }
    if candidates.len() == 1 {
        vlie_inference_functional::java_poly_arguments::record_lone_candidate_lambdas(ctx, args);
    }
    let arg_len = arg_tys.len();
    let erroneous_argument = has_erroneous_argument(ctx, args, arg_tys);
    if !diamond
        && !erroneous_argument
        && report_no_potentially_applicable(
            ctx,
            expr_id,
            method_name,
            lists,
            args,
            &standalone_types,
        )
    {
        return CallDiagnosis::none_applies();
    }

    // Any applicable candidate → the call resolves, but it may resolve
    // *ambiguously*: two or more candidates applicable in the first phase that
    // has any (§15.12.2), none of them uniquely most specific (§15.12.2.5), is
    // J11006. A nested generic invocation is checked against each candidate
    // with its inference open (§18.5.1), so it decides with the rest.
    let arg_types = &selection.pertinent;
    let (phase, applicable) = selection.applicable();
    // What the diagnosis reads of each argument: a nested generic invocation
    // by its standalone type, not by the `Error` its open inference gives it
    // for selection, and a lambda or method reference by `Error`.
    let functional = |arg| functional_result(ctx, arg).is_some();
    let judged: Vec<Type<'db>> = standalone_types
        .iter()
        .zip(arg_types)
        .enumerate()
        .map(|(i, (standalone, pertinent))| match args.get(i) {
            Some(&arg) if !functional(arg) => *standalone,
            _ => *pertinent,
        })
        .collect();
    if !applicable.is_empty() {
        // §15.12.2.5's most-specific comparison is only meaningful once every
        // type it compares is known. `Error` is vacuously applicable in *both*
        // directions — an `Error` argument can't be ruled out against any
        // candidate, and an `Error` parameter can't rule out any argument — so
        // either one makes unrelated candidates read as "N all match equally":
        //
        // - an `assertThat(expr)` call whose `expr` itself failed to resolve,
        //   reported ambiguous against every sibling overload
        //   (`assertThat(Boolean)`, `assertThat(Integer)`, …);
        // - lombok's `isRecord(node)`, where the sibling `isRecord(TypeDeclaration)`
        //   names an `org.eclipse.jdt` type that is off the classpath, so it ties with
        //   the one candidate that really matches.
        //
        // Skip rather than pile a second, unreliable diagnostic onto inputs
        // that already have (or will have) their own root-cause diagnostic.
        // A lambda or method reference argument has no type of its own here
        // but is no unknown input either: its form decided which candidates
        // apply, and 15.12.2.5 compares them for it by subtyping, so it
        // never silences the ambiguity (REQ-5841). A genuinely erroneous
        // argument or parameter still does (REQ-4657).
        let unknown_input = judged
            .iter()
            .enumerate()
            .filter(|&(i, _)| args.get(i).is_none_or(|&arg| !functional(arg)))
            .map(|(_, t)| t)
            .chain(applicable.iter().flat_map(|sig| sig.params.iter()))
            .any(|t| t.has_error(ctx.db));
        if !unknown_input && applicable.len() >= 2 && !selection.has_unique_most_specific() {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation,
                    ctx.invocation_range(expr_id),
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        // javac checks the method it selects (`Check.checkMethod`) once the
        // invocation is typed: the one candidate, or the most specific of
        // several, as mockito's `varargs(null)` selects `varargs(String...)`
        // over `varargs(Object...)`.
        let fixed_arity_varargs = if !unknown_input && phase != Phase::Variable {
            let selected = match applicable.as_slice() {
                [sig] => Some(*sig),
                _ if selection.has_unique_most_specific() => selection.best(),
                _ => None,
            };
            selected
                .filter(|sig| !sig.polymorphic_signature)
                .and_then(|sig| as_created(ctx, sig, created))
                .map(|sig| (sig, judged.clone()))
        } else {
            None
        };
        // A lambda, method reference, or open nested generic invocation (or a
        // poly conditional/switch whose leaves are such or known) is no
        // standalone input selection reads by type alone (JLS 15.12.2.2), so
        // its placeholder `Error` type leaves what selection decided known
        // when one candidate alone applies.
        let not_pertinent = |i: usize| {
            args.get(i)
                .is_some_and(|&arg| selected_by_form_or_type(ctx, arg))
        };
        let unknown_selection = judged
            .iter()
            .enumerate()
            .filter(|&(i, _)| !not_pertinent(i))
            .map(|(_, t)| t)
            .chain(applicable.iter().flat_map(|sig| sig.params.iter()))
            .any(|t| t.has_error(ctx.db));
        let selected = applicable.len() < 2 || selection.has_unique_most_specific();
        let report_selected = !unknown_input || (!unknown_selection && applicable.len() == 1);
        let chosen = selection
            .best()
            .and_then(|sig| as_created(ctx, sig, created));
        if selected
            && report_selected
            && let Some(sig) = &chosen
        {
            if sig.is_generic()
                && report_constructor_bound_failure(ctx, expr_id, sig, args, &judged)
            {
                return CallDiagnosis::none_applies();
            }
            let prior_arg_targets = (created.is_some() && ctx.record_lowering_facts)
                .then(|| ctx.call_arg_targets.get(&expr_id).cloned())
                .flatten();
            record_invocation(
                ctx,
                expr_id,
                sig,
                phase,
                args,
                &judged,
                &selection.type_args,
            );
            if let Some(class_type) = created {
                record_diamond_invocation(
                    ctx,
                    expr_id,
                    sig,
                    class_type,
                    phase,
                    &vlie_inference_context::state::CallArguments {
                        exprs: args,
                        types: &judged,
                    },
                    &selection.type_args,
                );
            }
            if let Some(solved_targets) = prior_arg_targets {
                let entry = ctx.call_arg_targets.entry(expr_id).or_default();
                for (leaf, formal) in solved_targets {
                    if let Some((_, existing)) = entry.iter_mut().find(|(e, _)| *e == leaf) {
                        *existing = formal;
                    } else {
                        entry.push((leaf, formal));
                    }
                }
            }
            if phase == Phase::Variable {
                check_varargs_element_accessible(ctx, expr_id, method_name, sig);
            }
        }
        return CallDiagnosis {
            fixed_arity_varargs,
            ..CallDiagnosis::applies(chosen.filter(|_| selected || applicable.len() == 1))
        };
    }
    let arg_types = judged;

    // javac reports no method that fails to apply to an argument whose type
    // is erroneous, whatever makes the method fail, because the argument has
    // its own error (`Resolve.methodLogResolveHelper`).
    if erroneous_argument {
        return CallDiagnosis::none_applies();
    }

    if diamond {
        diagnose_diamond_selection(ctx, expr_id, method_name, lists, args, &arg_types);
        return CallDiagnosis::none_applies();
    }

    // javac checks a generic candidate's explicit type arguments, their
    // number and then their bounds, before its arguments and their number
    // (`Infer.rawInstantiate`), so a candidate they don't fit fails by that
    // reason alone: it is never set aside for its arity, and the lone one,
    // or the lone one beside candidates of another arity, is reported by it,
    // J11007 for `wrong.number.type.args` and J11011 for
    // `explicit.param.do.not.conform.to.bounds`, both `cant.apply.symbol`.
    // Beside other candidates it is one of J11002's.
    //
    // javac's compact form sets aside only the candidates that fail the
    // plain count check, `arg.length.mismatch`: a generic one whose type
    // arguments the call leaves to inference fails its inference by the
    // count instead, `infer.arg.length.mismatch`, and stays, so beside
    // non-generic candidates of other arities it is reported alone, J11005.
    let explicit_type_args = call_has_explicit_type_args(ctx, expr_id);
    let infers_by_count =
        |sig: &Candidate<'db>| sig.is_generic() && !explicit_type_args && !sig.takes_arity(arg_len);
    let arity_matching: Vec<_> = lists
        .iter()
        .filter(|sig| sig.takes_arity(arg_len) || !sig.type_args_fit() || infers_by_count(sig))
        .collect();
    let single = match (lists.len(), arity_matching.as_slice()) {
        (1, _) => Some(&lists[0]),
        (_, [only]) => Some(*only),
        _ => None,
    };
    match single.map(|sig| (sig.type_arg_fit, sig.own_type_params())) {
        Some((TypeArgFit::OutsideBounds, _)) => {
            vlie_inference_receiver_constraints::receiver_call_constraints::report_inference_failure(
                ctx, expr_id, true,
            );
            return CallDiagnosis::none_applies();
        }
        Some((TypeArgFit::WrongCount, Some((_, declared)))) => {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::WrongNumberOfMethodTypeArguments,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new(method_name),
                        smol_str::SmolStr::new(declared.to_string()),
                        smol_str::SmolStr::new(written_type_args(ctx, expr_id).len().to_string()),
                    ],
                ));
            return CallDiagnosis::none_applies();
        }
        _ => {}
    }

    // No candidate has a compatible arity → count mismatch. javac reports
    // one inapplicable candidate by its reason and several as one
    // `cant.apply.symbols`, whatever each one's reason, so a count mismatch
    // across an overload set falls through to J11002 below. A lone generic
    // candidate whose type arguments the call leaves to inference fails its
    // inference by the count, J11005 as javac's `infer.arg.length.mismatch`;
    // any other, a method that declares no type parameters, one reached
    // through a raw type or one the call gives explicit type arguments,
    // fails the plain count check, J11001 as javac's `arg.length.mismatch`.
    // Constructors, `this(..)` and `super(..)` read the same way.
    if let Some(sig) = single
        && !sig.takes_arity(arg_len)
    {
        if infers_by_count(sig) {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::InferenceArgLengthMismatch,
                    ctx.expr_diagnostic_range(expr_id),
                ));
            return CallDiagnosis::none_applies();
        }
        let expected = sig.fixed_arity();
        let plural = if expected == 1 { "" } else { "s" };
        let expected_phrase = format!("{expected} argument{plural}");
        let was_were = if arg_len == 1 { "was" } else { "were" };
        let actual_phrase = format!("{arg_len} {was_were}");
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::InvalidArgumentCount,
                ctx.expr_diagnostic_range(expr_id),
                [
                    smol_str::SmolStr::new(method_name),
                    smol_str::SmolStr::new(&expected_phrase),
                    smol_str::SmolStr::new(&actual_phrase),
                ],
            ));
        return CallDiagnosis::none_applies();
    }

    // A single generic candidate is diagnosed here only by an argument whose
    // parameter mentions none of its type parameters, because only that
    // argument fails whatever is inferred
    // (`diagnose_generic_candidate_argument`). A parameter that mentions one
    // reads the type parameter's declared bound in the checks below, so an
    // argument that fails it is a bound problem `resolve_generic_method`'s
    // own solve reports (J10002, J10003), and reporting it here too would
    // give one fault two diagnostics.
    // javac sets aside the candidates that fail only by their number of
    // parameters when another one takes this many, and reports a lone
    // survivor by its own reason, as it reports a lone candidate:
    // `Integer.parseInt(1)` has one one-parameter overload, so the argument
    // is the mismatch (J11003), not the overload set (J11002); `single`
    // above is that survivor.
    // A generic method reached through a raw type is erased whole (JLS 4.8):
    // it infers nothing, so its arguments meet the erased parameters here.
    if let Some(single) = single
        && single.is_generic()
    {
        let db = ctx.db;
        let own = candidate_generics(ctx, single).map(|(owner, _)| owner);
        let reported =
            diagnose_inferred_candidate_argument(
                ctx,
                expr_id,
                method_name,
                single,
                args,
                &arg_types,
                |p| own.is_none_or(|owner| !p.mentions_type_param_of(db, owner)),
            ) || report_constructor_bound_failure(ctx, expr_id, single, args, &arg_types);
        // An argument that fails only what is inferred is the inference's
        // failure, which the call's typing reports.
        return if reported {
            CallDiagnosis::none_applies()
        } else {
            CallDiagnosis::applies(None)
        };
    }

    // Arity matches for some candidate but none is applicable → type mismatch.
    // A single non-vararg candidate lets us point at the exact offending
    // argument (J11003); otherwise report the overload set as a whole (J11002).
    if let Some(single) = single
        && !single.varargs
    {
        let params = &single.params;
        if params.len() != arg_len {
            return CallDiagnosis::applies(None);
        }
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
        let uncaptured = arguments_stay_uncaptured(ctx, &single.name);
        for (i, (arg, param)) in arg_types.iter().zip(params.iter()).enumerate() {
            if param.has_error(ctx.db) {
                continue;
            }
            let checked = if uncaptured {
                vlie_inference_type_lookup::body_scope_type_lookup::upward_projection(
                    ctx.db, ctx.view, *arg,
                )
            } else {
                captured_argument(ctx, *arg, *param, i)
            };
            if !checker.is_assignable(checked, *param) {
                report_rejected_argument(ctx, expr_id, method_name, args, &arg_types, i, *param);
                return CallDiagnosis::none_applies();
            }
        }
        return CallDiagnosis::applies(None);
    }

    // A single varargs candidate whose fixed parameters all match but whose
    // `T...` tail contains an element that is not convertible to the element
    // type → pinpoint that element (J11004) instead of folding into the
    // whole-overload NoApplicableOverload report. Guarded so it is sound: fixed
    // params must all be applicable (else the fault is a fixed argument, not an
    // element), and a lone trailing argument that is assignable to the array
    // parameter directly is a non-varargs (array) invocation, not an element.
    if lists.len() == 1 && lists[0].varargs {
        let params = &lists[0].params;
        let fixed = params.len().saturating_sub(1);
        if arg_types.len() >= fixed
            && let Some(&array_param) = params.last()
            && let TypeKind::Array(elem) = array_param.kind(ctx.db)
            && !elem.has_error(ctx.db)
        {
            // A signature-polymorphic call never packs an array. A bare
            // callback still needs a functional target, which Object cannot
            // supply (javac's varargs.argument.mismatch, JLS 15.12.3).
            let mismatch = if lists[0].polymorphic_signature {
                args.iter()
                    .zip(&arg_types)
                    .enumerate()
                    .find_map(|(i, (&arg, &ty))| {
                        functional_result(ctx, arg).map(|leaf| {
                            let printer = ctx.type_printer();
                            let want = printer.display_type(*elem);
                            let got = shown_arguments_with(ctx, &printer, &[leaf], &[ty]);
                            (i, want, got)
                        })
                    })
            } else {
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                let fixed_ok = arg_types
                    .iter()
                    .zip(params)
                    .take(fixed)
                    .all(|(&arg, &param)| checker.is_assignable(arg, param));
                let direct_array = arg_types.len() == fixed + 1
                    && arg_types
                        .get(fixed)
                        .is_some_and(|&arg| checker.is_assignable(arg, array_param));
                if fixed_ok && !direct_array {
                    arg_types
                        .iter()
                        .enumerate()
                        .skip(fixed)
                        .find(|&(_, &arg)| !checker.is_assignable(arg, *elem))
                        .map(|(i, &arg)| {
                            let printer = ctx.type_printer();
                            let want = printer.display_type(*elem);
                            let got = match args.get(i) {
                                Some(&expr) => shown_arguments_with(ctx, &printer, &[expr], &[arg]),
                                None => printer.display_type(arg),
                            };
                            (i, want, got)
                        })
                } else {
                    None
                }
            };
            if let Some((i, want, got)) = mismatch {
                report_varargs_mismatch(ctx, expr_id, method_name, i, want, got);
                return CallDiagnosis::none_applies();
            }
        }
    }

    let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, &arg_types);
    ctx.in_progress.diagnostics.push(diagnostic);
    CallDiagnosis::none_applies()
}

/// The constructor selection of a diamond creation, `new Box<>(…)`, that
/// found no applicable constructor.
///
/// A diamond's constructors are generic methods over the class's type
/// parameters (JLS 15.9.3), so javac reports their failure as the diamond's,
/// J10001: `cant.apply.diamond` for several constructors, with no arity
/// filter, and `cant.apply.diamond.1` for the only one. The exception is the
/// only constructor rejecting an argument whose parameter mentions no type
/// parameter at all, which javac's compact form reports as that argument,
/// as it does a generic method's (J11003, J11004).
pub fn diagnose_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    // The constructor as declared: the class's type arguments the creation
    // was typed with are inferred, so a parameter they reach decides nothing.
    let declared = match lists {
        [
            Candidate {
                name: name @ ResolvedName::Member { .. },
                ..
            },
        ] => Candidate::of(ctx, name, Site::Declared),
        _ => None,
    };
    let reported = declared.is_some_and(|sig| {
        sig.takes_arity(arg_types.len())
            && diagnose_inferred_candidate_argument(
                ctx,
                expr_id,
                method_name,
                &sig,
                args,
                arg_types,
                |p| !p.has_type_param(db),
            )
    });
    if !reported {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
                ctx.expr_diagnostic_range(expr_id),
            ));
    }
}

/// The return type of the method `member_index` of the source or classpath
/// class `owner` for a call through a raw type (JLS 4.8): the erasure of the
/// declared return type, `void` staying `void`, so `T get()` of a raw
/// `Box<T extends CharSequence>` returns `CharSequence` and `E get(int)` of a
/// raw `List` returns `Object`. A generic method is erased whole and infers
/// nothing. `None` when the declaration can't be read or doesn't state its
/// return type.
pub fn erased_member_return<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    let declared = Candidate::of(ctx, &name, Site::Declared)?.result.read(ctx);
    (!matches!(declared.kind(ctx.db), TypeKind::Error)).then(|| erasure(ctx, declared))
}

/// The first exact method reference argument whose method doesn't take the
/// parameters of the function type of its parameter in `params`, with its
/// index and that parameter (JLS 15.12.2.2, 18.2.1).
pub fn exact_method_ref_fault<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    shapes: &[Option<LambdaShape<'db>>],
    params: &[Type<'db>],
) -> Option<(usize, Type<'db>)> {
    args.iter()
        .zip(shapes)
        .zip(params)
        .enumerate()
        .find_map(|(index, ((_, shape), param))| {
            let exact = shape.as_ref()?.exact.as_ref()?;
            let (sam_params, _) =
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                    *param, ctx,
                )?;
            (!exact_method_ref_meets(ctx, exact, &sam_params)).then_some((index, *param))
        })
}

/// The first lambda argument whose number of parameters the function type of
/// its parameter in `params` doesn't take, with its index and that
/// parameter, which makes the candidate not potentially applicable (JLS
/// 15.12.2.1). A lambda with a parameter the parser couldn't read is never
/// judged, as javac leaves an erroneous lambda unchecked.
pub fn lambda_arity_fault<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    shapes: &[Option<LambdaShape<'db>>],
    params: &[Type<'db>],
) -> Option<(usize, Type<'db>)> {
    args.iter()
        .zip(shapes)
        .zip(params)
        .enumerate()
        .find_map(|(index, ((&arg, shape), &param))| {
            let vlie_hir_queries::Expr::Lambda { params: lambda, .. } = &ctx.bwsm.body.exprs[arg]
            else {
                return None;
            };
            if lambda
                .iter()
                .any(|&p| matches!(ctx.bwsm.body.pats[p], vlie_hir_queries::Pat::Missing))
            {
                return None;
            }
            let (sam_params, _) =
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                    param, ctx,
                )?;
            (!shape.as_ref()?.arity.admits(ctx, sam_params.len())).then_some((index, param))
        })
}

/// Record diamond invocation.
pub fn record_diamond_invocation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    created: Type<'db>,
    phase: Phase,
    arguments: &vlie_inference_context::state::CallArguments<'_, 'db, Type<'db>>,
    witnesses: &[Type<'db>],
) {
    let vlie_inference_context::state::CallArguments {
        exprs: args,
        types: arg_types,
    } = *arguments;
    let open_type = vlie_inference_receiver_lookup::call_site::with_own_type_params(ctx, created);
    let Some(open) = Candidate::of(ctx, &sig.name, Site::Receiver(Receiver::written(open_type)))
    else {
        return;
    };
    let unchecked = |ctx: &InferenceContext<'db>| {
        ctx.in_progress
            .invocations
            .get(&expr_id)
            .is_some_and(|i| i.is_unchecked())
    };
    let as_inferred_unchecked = unchecked(ctx);
    let as_inferred = ctx.in_progress.invocations.remove(&expr_id);
    let as_inferred_arg_targets = ctx.call_arg_targets.remove(&expr_id);
    record_invocation(ctx, expr_id, &open, phase, args, arg_types, witnesses);
    if !as_inferred_unchecked && !unchecked(ctx) {
        match as_inferred {
            Some(record) => {
                ctx.in_progress.invocations.insert(expr_id, record);
            }
            None => {
                ctx.in_progress.invocations.remove(&expr_id);
            }
        }
    }
    if !created.has_error(ctx.db) {
        match as_inferred_arg_targets {
            Some(targets) => {
                ctx.call_arg_targets.insert(expr_id, targets);
            }
            None => {
                ctx.call_arg_targets.remove(&expr_id);
            }
        }
    }
}

/// Records what selection decided about the member a Java invocation
/// invokes, for the `unchecked` lints of the post-pass: the varargs array's
/// element type when the member applied only by variable arity (JLS
/// 15.12.2.4), and whether an argument, or a type argument against its
/// bound, applied only by an unchecked conversion (JLS 5.1.9, 15.12.2.6).
/// `witnesses` are the call's explicit type arguments, empty for none.
pub fn record_invocation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    phase: Phase,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    witnesses: &[Type<'db>],
) {
    let db = ctx.db;
    let ResolvedName::Member {
        owner,
        member_index,
    } = sig.name
    else {
        return;
    };
    let vararg_element = match (phase, sig.params.last().map(|p| p.kind(db))) {
        (Phase::Variable, Some(TypeKind::Array(elem))) => Some(*elem),
        _ => None,
    };
    let pairs = invocation_pairs(db, &sig.params, sig.varargs, arg_types, phase);
    let mut unchecked_args: Vec<(ExprId<'db>, Type<'db>)> = pairs
        .as_deref()
        .map(|pairs| {
            pairs
                .iter()
                .zip(args)
                .filter(|&(&(param, arg), &expr)| {
                    // A diamond creation takes its arguments from this
                    // parameter (JLS 15.12.2.6 / 15.9.3), so its own type
                    // here says nothing yet.
                    !matches!(
                        ctx.bwsm.body.exprs[expr],
                        vlie_hir_queries::Expr::New { diamond: true, .. }
                    ) && unchecked_conversion(ctx, arg, param)
                })
                .map(|(&(param, _), &expr)| (expr, param))
                .collect()
        })
        .unwrap_or_default();
    if ctx.record_lowering_facts
        && let Some(pairs) = pairs.as_deref()
    {
        let targets: Vec<_> = pairs
            .iter()
            .zip(args)
            .map(|(&(param, _), &arg_expr)| (arg_expr, param))
            .collect();
        ctx.call_arg_targets.insert(expr_id, targets);
    }
    let generics = candidate_generics(ctx, sig);
    let unchecked_bound = generics.as_ref().is_some_and(|(owner, bounds)| {
        pairs.is_some_and(|pairs| {
            crate::candidate_preparation::bound_met_only_unchecked(ctx, *owner, pairs, bounds)
        })
    }) || witness_meets_bound_only_unchecked(ctx, sig, witnesses)
        || ctx.unchecked_reduction_invocations.contains(&expr_id);
    let method_type_params = generics.map(|(owner, _)| owner);
    // A lambda result or poly argument the invocation's check phase found
    // unchecked makes it unchecked as an argument does (JLS 15.12.2.6).
    if let Some(results) = ctx.unchecked_checked_args.get(&expr_id) {
        for &(expr, target) in results {
            if !unchecked_args.iter().any(|(e, _)| *e == expr) {
                unchecked_args.push((expr, target));
            }
        }
    }
    ctx.in_progress.invocations.insert(
        expr_id,
        vlie_inference_context::context::Invocation {
            polymorphic_signature: sig.polymorphic_signature,
            member: (owner, member_index),
            vararg_element,
            method_type_params,
            signature_parameters: ctx
                .record_lowering_facts
                .then(|| sig.params.clone().into_boxed_slice()),
            signature_result: ctx.record_lowering_facts.then(|| sig.result.probe()),
            unchecked_args,
            unchecked_bound,
        },
    );
}

/// Reports an exact method reference argument at `index` whose method
/// doesn't take the parameters of the function type of `param`, as javac
/// does: in the compact form, its `cant.apply.symbol` rewritten to the
/// reference's own `prob.found.req` with `invalid.mref` (J08010) at the
/// reference; in the verbose form, `cant.apply.symbol` (J11003) at the
/// invocation for a lone candidate and `cant.apply.symbols` (J11002) for an
/// overload set (`Resolve.MethodResolutionDiagHelper`, ADR-0586). The
/// argument comes as its index, its parameter and how it fails, from
/// [`exact_method_ref_fault`].
pub fn report_exact_method_ref_fault<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lone: bool,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    (index, param): (usize, Type<'db>),
) {
    let arg = args[index];
    let vlie_hir_queries::Expr::MethodRef {
        method_name: referenced,
        ..
    } = &ctx.bwsm.body.exprs[arg]
    else {
        return;
    };
    let referenced = referenced.clone();
    if compact_method_diags(ctx) {
        let owner = vlie_inference_callback_attribution::method_reference_attribution::method_ref_owner_name(ctx, arg)
            .unwrap_or_default();
        let range = ctx.expr_diagnostic_range(arg);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable,
                range,
                [
                    smol_str::SmolStr::new(&referenced),
                    smol_str::SmolStr::new(owner),
                ],
            ));
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
        return;
    }
    if !lone {
        let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
        ctx.in_progress.diagnostics.push(diagnostic);
        return;
    }
    let range = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir_queries::Expr::New { .. } | vlie_hir_queries::Expr::NewAnonymous { .. } => {
            ctx.creation_head_range(expr_id)
        }
        _ => ctx.invocation_range(expr_id),
    };
    let shown = ctx.type_printer().display_type(param);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(format!("'::{referenced}'")),
            ],
        ));
}

/// J11002 at a method call none of whose applicable candidates is
/// accessible, when the access error is folded ([`AccessVerdict`]). The
/// access error already recorded for the call is withdrawn, as javac's is
/// replaced. Whether this reported.
pub fn report_inaccessible_beside_inapplicable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &CallSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if selection.chose_accessible()
        || !matches!(
            ctx.bwsm.body.exprs[expr_id],
            vlie_hir_queries::Expr::Call { .. }
        )
    {
        return false;
    }
    let lists = selection.candidates();
    if lists.iter().all(|sig| sig.accessible) {
        return false;
    }
    let Some(verdict) = access_verdict(ctx, lists, args, arg_tys) else {
        return false;
    };
    // javac's resolution moves on to the next phase while the best so far is
    // an error, an access error included (`Resolve.lookupMethod`), so an
    // accessible candidate applicable in any phase wins.
    let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    let potential = potentially_applicable(ctx, lists, args);
    let arg_types = pertinent_arg_types(ctx, &arg_types, args);
    let accessible_applies = PHASES.into_iter().any(|phase| {
        lists.iter().enumerate().any(|(i, sig)| {
            sig.accessible
                && potential.get(i).is_none_or(|p| p.in_phase(phase))
                && is_applicable(ctx, sig, &arg_types, args, phase)
        })
    });
    if accessible_applies {
        return false;
    }
    let range = ctx.expr_diagnostic_range(expr_id);
    let withdraw_access_error = |ctx: &mut InferenceContext<'db>| {
        ctx.in_progress.diagnostics.retain(|d| {
            !(d.kind == vlie_diagnostics::DiagnosticKind::InaccessibleMember && d.range == range)
        });
    };
    match verdict {
        AccessVerdict::NoneApplies => {
            withdraw_access_error(ctx);
            false
        }
        AccessVerdict::Lone => false,
        AccessVerdict::Folded(arg_types) => {
            withdraw_access_error(ctx);
            let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, &arg_types);
            ctx.in_progress.diagnostics.push(diagnostic);
            true
        }
    }
}

/// Report `creation`, whose constructors `selection` all holds, when one
/// applies: the lone one's access error, or a folded one as `J11002`, and as
/// `J10001` for a diamond (`Resolve.resolveDiamond`). Such a creation
/// invokes no constructor, so nothing more is diagnosed. `false` when none
/// applies, which the call's diagnosis reports by the arguments.
pub fn report_inaccessible_creation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    creation: &InaccessibleCreation<'db>,
    selection: &CallSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    let folded = match access_verdict(ctx, selection.candidates(), args, arg_tys) {
        Some(AccessVerdict::NoneApplies) => return false,
        Some(AccessVerdict::Lone) => None,
        Some(AccessVerdict::Folded(arg_types)) => Some(arg_types),
        // With an unknown type, only the access is certain.
        None if selection.applicable_candidate().is_some() => None,
        None => return false,
    };
    let Some(arg_types) = folded else {
        vlie_inference_type_lookup::body_scope_type_lookup::report_inaccessible_member(
            ctx,
            expr_id,
            creation.class,
            creation.visibility,
            smol_str::format_smolstr!("{}()", creation.class_name),
        );
        return true;
    };
    let diagnostic = if creation.diamond {
        vlie_diagnostics::Diagnostic::new(
            vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
            ctx.expr_diagnostic_range(expr_id),
        )
    } else {
        no_applicable_overload(ctx, expr_id, &creation.class_name, args, &arg_types)
    };
    ctx.in_progress.diagnostics.push(diagnostic);
    true
}

/// JLS 15.12.2.1 for Java: a method-reference argument that leaves no
/// candidate of the argument count potentially applicable, because none of
/// its methods takes the parameters of the function type it is passed as,
/// makes the call find no method. javac reports several such candidates as
/// `cant.apply.symbols`, J11002, and a lone one by the reference
/// (`Resolve.MethodResolutionDiagHelper`'s compact form): an inexact one as
/// `incompatible.arg.types.in.mref`, J08034, from the arity check
/// `DeferredAttr` runs on it, and an exact one, pertinent to applicability,
/// as `invalid.mref`, J08010. A lambda argument's fault is the congruence
/// check's (ADR-0539), so a lambda alone reports nothing here. Returns
/// whether it reported.
pub fn report_no_potentially_applicable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> bool {
    if !vlie_inference_context::utils::is_java(ctx) {
        return false;
    }
    let shapes = lambda_compat_shapes(ctx, args);
    let results = result_shapes(ctx, args);
    if shapes.iter().all(Option::is_none) && results.iter().all(Vec::is_empty) {
        return false;
    }
    // The arity faults of method-reference arguments against `params`.
    let mref_faults = |params: &[Type<'db>]| -> Vec<(ExprId<'db>, usize)> {
        args.iter()
            .zip(params)
            .filter(|&(&arg, _)| {
                matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::MethodRef { .. })
            })
            .filter_map(|(&arg, &param)| {
                let (sam_params, _) = vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(param, ctx)?;
                (vlie_inference_overload_applicability::callable_reference_signatures::method_ref_admits_arity(ctx, arg, sam_params.len())
                    == Some(false))
                .then_some((arg, sam_params.len()))
            })
            .collect()
    };
    let fitting: Vec<&Candidate<'db>> = lists
        .iter()
        .filter(|sig| sig.takes_arity(args.len()))
        .collect();
    fn params_of<'a, 'db>(
        ctx: &InferenceContext<'db>,
        sig: &'a Candidate<'db>,
        arity: usize,
    ) -> std::borrow::Cow<'a, [Type<'db>]> {
        if sig.varargs {
            expanded_params(ctx, &sig.params, arity).map_or(
                std::borrow::Cow::Borrowed(&sig.params),
                std::borrow::Cow::Owned,
            )
        } else {
            std::borrow::Cow::Borrowed(&sig.params)
        }
    }
    // Every candidate of the argument count must fail by a functional
    // argument's own shape; one that doesn't is selection's to judge.
    let none_potentially_applicable = !fitting.is_empty()
        && fitting.iter().all(|sig| {
            let params = params_of(ctx, sig, args.len());
            let own = sig.type_params.as_ref().map(|own| own.owner);
            !(lambda_shapes_match(ctx, &shapes, &params, own)
                && result_shapes_match(ctx, &results, &params, own))
        });
    if !none_potentially_applicable {
        return false;
    }
    // A lambda argument whose body is neither void- nor
    // value-compatible (JLS 15.27.2), with the function types it is checked
    // against, by the candidates' parameter at its position.
    let neither_compatible = |params: &[Type<'db>]| -> Vec<(usize, ExprId<'db>, Type<'db>)> {
        shapes
            .iter()
            .enumerate()
            .flat_map(|(i, shape)| {
                shape
                    .iter()
                    .chain(&results[i])
                    .filter_map(move |s| (!s.value_ok && !s.void_ok).then_some((i, s.literal?)))
            })
            .filter_map(|(i, leaf)| params.get(i).map(|p| (i, leaf, *p)))
            .filter(|(_, _, p)| {
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(*p, ctx)
                    .is_some()
            })
            .collect()
    };
    let structurally_checked = |index: usize, leaf: ExprId<'db>| {
        if args[index] == leaf {
            return vlie_inference_receiver_lookup::callback_signatures::lambda_is_implicitly_typed(
                ctx, leaf,
            );
        }
        results[index].iter().any(|shape| {
            shape.literal.is_some_and(|literal| {
                !vlie_inference_overload_applicability::overload_selection::pertinent_functional_arg(ctx, literal)
            })
        })
    };
    let diagnostic = match fitting.as_slice() {
        [only] => {
            let only_params = params_of(ctx, only, args.len());
            let only_mref_faults = mref_faults(&only_params);
            // javac reports the first argument that fails, a lambda or a
            // method reference.
            let first_mref = only_mref_faults
                .first()
                .and_then(|&(arg, _)| args.iter().position(|&a| a == arg));
            if let Some((index, param)) = lambda_arity_fault(ctx, args, &shapes, &only_params)
                && first_mref.is_none_or(|m| index < m)
            {
                report_lambda_arity_fault(
                    ctx,
                    expr_id,
                    method_name,
                    lists.len() == 1,
                    args,
                    arg_types,
                    (index, param),
                );
                return true;
            }
            // An exact method reference whose method doesn't take the
            // function type's parameters makes the lone candidate
            // inapplicable, which javac reports at the call as
            // `cant.apply.symbol` with the reference's `invalid.mref`
            // (`Resolve`, JLS 15.12.2.2).
            if first_mref.is_none()
                && let Some((index, param)) =
                    exact_method_ref_fault(ctx, args, &shapes, &only_params)
            {
                report_exact_method_ref_fault(
                    ctx,
                    expr_id,
                    method_name,
                    lists.len() == 1,
                    args,
                    arg_types,
                    (index, param),
                );
                return true;
            }
            let Some(&(arg, arity)) = only_mref_faults.first() else {
                // javac checks a lone candidate's neither-compatible lambda
                // against its function type (J10007 and, at the lambda,
                // J08009, from the congruence check); when the function
                // type's result names one of a generic candidate's own type
                // variables, the failure names an inference variable, so its
                // compact form keeps `cant.apply.symbol` at the call
                // (`Resolve`'s `inferArgMismatchTemplate` rewrites only
                // `no.conforming.assignment.exists`), and the lambda's fault
                // is that report, not one at the lambda.
                let names_variable = |param: Type<'db>| {
                    only.own_type_params().is_some_and(|(owner, _)| {
                        vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                            param, ctx,
                        )
                        .is_some_and(|(_, ret)| ret.mentions_type_param_of(ctx.db, owner))
                    })
                };
                let incompatible = neither_compatible(&only_params);
                // A pertinent conditional or switch is checked as an
                // argument expression. javac wraps the result's congruence
                // fault in the argument mismatch at that expression.
                if let Some(&(index, _, param)) = incompatible.iter().find(|&&(index, leaf, _)| {
                    args[index] != leaf && !structurally_checked(index, leaf)
                }) {
                    for &(position, leaf, _) in &incompatible {
                        if position == index {
                            ctx.lone_candidate_lambdas.remove(&leaf);
                        }
                    }
                    let printer = ctx.type_printer();
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
                            ctx.expr_diagnostic_range(args[index]),
                            [
                                smol_str::SmolStr::new((index + 1).to_string()),
                                smol_str::SmolStr::new(method_name),
                                smol_str::SmolStr::new(printer.display_type(param)),
                                smol_str::SmolStr::new(
                                    "a lambda neither void- nor value-compatible",
                                ),
                            ],
                        ));
                    return true;
                }
                let Some(&(index, leaf, param)) = incompatible
                    .iter()
                    .find(|(_, _, param)| names_variable(*param))
                else {
                    let mut poly_diagnostics = Vec::new();
                    let mut rejected_poly = false;
                    for &(index, leaf, param) in &incompatible {
                        if args[index] == leaf {
                            continue;
                        }
                        let Some((_, ret)) = vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(param, ctx) else { continue };
                        let void = vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret);
                        let implicit = vlie_inference_receiver_lookup::callback_signatures::lambda_is_implicitly_typed(ctx, leaf);
                        rejected_poly = true;
                        if !void
                            && structurally_checked(index, leaf)
                            && (only.is_generic() || !implicit)
                            && let vlie_hir_queries::Expr::Lambda { body, .. } =
                                ctx.bwsm.body.exprs[leaf]
                        {
                            poly_diagnostics.push(vlie_diagnostics::Diagnostic::new(
                                vlie_diagnostics::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                                ctx.expr_diagnostic_range(body),
                            ));
                        }
                        // Generic inference cannot supply an attributed poly
                        // argument after structural rejection. The proper
                        // descriptor still decides the congruence diagnostic.
                        if only.is_generic() {
                            let kind = if void {
                                vlie_diagnostics::DiagnosticKind::LambdaReturnsValueForVoid
                            } else {
                                vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue
                            };
                            poly_diagnostics.push(vlie_diagnostics::Diagnostic::new(
                                kind,
                                ctx.expr_diagnostic_range(leaf),
                            ));
                        }
                    }
                    ctx.in_progress.diagnostics.extend(poly_diagnostics);
                    return rejected_poly;
                };
                let report_structural = args[index] != leaf && structurally_checked(index, leaf);
                ctx.lone_candidate_lambdas.remove(&leaf);
                // A failed poly result is diagnosed structurally, before
                // javac can attribute its enclosing conditional or switch.
                if report_structural
                    && let vlie_hir_queries::Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[leaf]
                {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                        ctx.expr_diagnostic_range(body),
                    ));
                }
                let printer = ctx.type_printer();
                let diagnostic = vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new((index + 1).to_string()),
                        smol_str::SmolStr::new(method_name),
                        smol_str::SmolStr::new(printer.display_type(param)),
                        smol_str::SmolStr::new("a lambda neither void- nor value-compatible"),
                    ],
                );
                ctx.in_progress.diagnostics.push(diagnostic);
                return true;
            };
            let name = match &ctx.bwsm.body.exprs[arg] {
                vlie_hir_queries::Expr::MethodRef { method_name, .. } => method_name.to_string(),
                _ => return false,
            };
            let range = ctx.expr_diagnostic_range(arg);
            if vlie_inference_overload_applicability::callable_reference_signatures::method_ref_is_exact(ctx, arg)
                && let Some(owner) = vlie_inference_callback_attribution::method_reference_attribution::method_ref_owner_name(ctx, arg)
            {
                vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable,
                    range,
                    [smol_str::SmolStr::new(&name), smol_str::SmolStr::new(owner)],
                )
            } else {
                vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::MethodReferenceArityMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&name),
                        smol_str::SmolStr::new(arity.to_string()),
                    ],
                )
            }
        }
        _ => {
            // javac reports a neither-compatible lambda once, from the
            // structural check it runs against a candidate whose function
            // type returns a value (`DeferredAttr`), whichever candidate
            // selection then types it against.
            let mut reported: Vec<ExprId<'db>> = Vec::new();
            for sig in &fitting {
                let sig_params = params_of(ctx, sig, args.len());
                for (index, leaf, param) in neither_compatible(&sig_params) {
                    if !reported.contains(&leaf)
                        && structurally_checked(index, leaf)
                        && vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(param, ctx)
                            .is_some_and(|(_, ret)| !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret))
                    {
                        reported.push(leaf);
                    }
                }
            }
            let bodies: Vec<rowan::TextRange> = reported
                .iter()
                .filter_map(|&leaf| match ctx.bwsm.body.exprs[leaf] {
                    vlie_hir_queries::Expr::Lambda { body, .. } => {
                        Some(ctx.expr_diagnostic_range(body))
                    }
                    _ => None,
                })
                .collect();
            let call = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
            for range in bodies {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                        range,
                    ));
            }
            call
        }
    };
    ctx.in_progress.diagnostics.push(diagnostic);
    true
}

/// Resolve call return type.
pub fn resolve_call_return_type<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
    receiver_ty: Option<Type<'db>>,
) -> InferTy<'db> {
    match resolved {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => match receiver_ty {
            Some(recv) => crate::value_member_lookup::member_type_from_index_via_receiver(
                ctx,
                *owner,
                *member_index,
                recv,
            ),
            None => member_type_from_index(ctx, *owner, *member_index),
        },
        ResolvedName::Local(b) => {
            // Calling a local function / lambda — look up its type.
            ctx.binding_types
                .get(b)
                .cloned()
                .unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::Captured { owner, binding } => {
            vlie_inference_type_attribution::class_facts::captured_local_type(ctx, *owner, *binding)
                .unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_inference_type_attribution::member_type_projection::top_level_fn_return_type(
                ctx,
                *file,
                *item_index,
            )
        }
        _ => ctx.error_ty(),
    }
}
