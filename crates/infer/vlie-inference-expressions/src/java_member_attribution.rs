// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes Java member invocations through their selected receiver.

use vlie_hir_queries::ExprId;
use vlie_inference_candidate_preparation::candidate_diagnostics::ReceiverSelectionOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;

use vlie_inference_call_completion::java_invocation_completion::check_against_formal;
use vlie_inference_candidate_mapping::java_argument_mapping::formal_at;
use vlie_inference_candidate_mapping::java_argument_mapping::invocation_type;
/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_functional::java_poly_arguments::split_leaves;

/// The check phase of the Java invocation `call` of `selected`, a method or
/// constructor whose formal parameters, `formals` as the call's site gives
/// them, `owner`'s type variables may name: an invocation of a generic
/// method is checked by its own inference (`resolve_generic_method`), so
/// here each argument at a formal naming none of them is checked against
/// it, the way the inference's `finish` checks the rest (JLS 15.12.2.6):
/// a lambda is attributed, a method reference typed and a nested generic
/// invocation or diamond typed against it. A variable-arity invocation
/// passes each trailing argument as an element (JLS 15.12.4.2).
pub fn check_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    formals: &[Type<'db>],
    varargs: bool,
    owner: Option<TypeId<'db>>,
    args: &[ExprId<'db>],
) {
    let db = ctx.db;
    for (k, &arg) in args.iter().enumerate() {
        let arg_ty =
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(arg));
        let Some(formal) = formal_at(ctx, formals, varargs, args.len(), k, arg_ty) else {
            continue;
        };
        if owner.is_some_and(|o| formal.mentions_type_param_of(db, o)) {
            continue;
        }
        let leaves = split_leaves(ctx, arg);
        let split = leaves.len() > 1 || leaves.first() != Some(&arg);
        for leaf in leaves {
            check_against_formal::<Walk>(ctx, call, leaf, formal, false);
        }
        if split
            && vlie_inference_type_attribution::application_diagnostics::met_by_form(ctx, arg)
            && !formal.has_error(ctx.db)
        {
            let recorded =
                vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
                    ctx.db, ctx.view, formal,
                );
            ctx.in_progress
                .record_expr(arg, InferTy::Resolved(recorded));
        }
    }
}

/// The type of the Java call `lookup` of the method at `member_index` of
/// `owner`, which its selection chose, as a member of the class the
/// receiver reaches it through: the receiver's own, the supertype that
/// declares it, whose arguments and enclosing type the receiver's
/// supertypes give, or the one whose Kotlin multi-file facade parts include
/// the part declaring it; or as a member of its own class type when no
/// supertype reaches it, as an interface has `Object`'s public methods (JLS
/// 9.2).
pub fn type_member_through<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lookup: &vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup<
        '_,
        'db,
    >,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<InferTy<'db>> {
    let db = ctx.db;
    let call = lookup.call;
    let reached = |class: TypeId<'db>| {
        class == owner || vlie_declaration_index::source_facade_parts(db, class).contains(&owner)
    };
    // The enclosing type goes with it: inference reads a bound that names an
    // enclosing class's type variable through it.
    let applied = |args: Box<[vlie_type_model::TypeArg<'db>]>, outer: Option<Type<'db>>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args,
                outer,
            },
            Nullability::NotNull,
        )
    };
    let (owner_type, owner_outer) = if reached(lookup.tid) {
        (applied(lookup.receiver_args.clone(), lookup.outer), None)
    } else {
        lookup
            .supers
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, outer } if reached(*base) => {
                    Some((applied(args.clone(), *outer), *outer))
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                (
                    vlie_type_hierarchy::supertypes::erased_class_type(
                        db,
                        ctx.view,
                        owner,
                        Nullability::NotNull,
                    ),
                    None,
                )
            })
    };
    let receiver = vlie_inference_context::state::Receiver {
        ty: owner_type,
        whole: lookup.receiver_type(ctx),
        written: lookup.written,
    };
    let candidate = Candidate::of(
        ctx,
        &ResolvedName::Member {
            owner,
            member_index,
        },
        vlie_inference_context::state::Site::Receiver(receiver),
    )?;
    let result =
        vlie_inference_call_completion::call_result_completion::type_selected_member::<Walk>(
            ctx,
            call.expr_id,
            &candidate,
            call.arg_tys,
            call.args,
            call.type_args,
            lookup.written,
        )?;
    Some(match result {
        InferTy::Resolved(t) => InferTy::Resolved(
            vlie_inference_context::context::substitute_enclosing(db, owner_outer, t),
        ),
        result => result,
    })
}

/// The type of the Java call `lookup` through its receiver, selected once
/// among every method of the name the receiver's class has (JLS 15.12.2.1)
/// and typed as a member of the supertype that declares it. The selection
/// is kept for the call's diagnosis. `None` when the receiver's class has no
/// method of the name.
pub fn type_receiver_selection<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lookup: &vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup<
        '_,
        'db,
    >,
) -> Option<InferTy<'db>> {
    let call = lookup.call;
    let candidates =
        vlie_inference_candidate_mapping::receiver_call_candidates::receiver_call_candidates(
            ctx,
            lookup.tid,
            call.method_name,
        );
    if candidates.is_empty() {
        return None;
    }
    let made = vlie_inference_candidate_preparation::candidate_preparation::select_through_receiver(
        ctx,
        call,
        lookup.site,
        &candidates,
    );
    // A call no method applies to, which its diagnosis reports, is typed
    // through the method recovery takes among the same candidates, and one
    // no method of whose arity takes has no type.
    if let Some(candidate) = &made.diagnosis.selected
        && let ResolvedName::Member {
            owner,
            member_index,
        } = candidate.name
    {
        vlie_inference_type_lookup::body_scope_type_lookup::report_overridden_default_super_call(
            ctx,
            call.expr_id,
            lookup.site,
            (owner, member_index),
        );
    }
    let selected = made
        .selection
        .typed_candidate(call.arg_tys.len())
        .map(|c| c.name.clone());
    ctx.receiver_selections.insert(call.expr_id, made);
    let typed = match selected {
        Some(ResolvedName::Member {
            owner,
            member_index,
        }) => type_member_through::<Walk>(ctx, lookup, owner, member_index)?,
        _ => ctx.error_ty(),
    };
    Some(invocation_type(ctx, call.expr_id, typed))
}

/// The type of the Java call `call` through a receiver whose members are
/// those of every class type in `classes`, an intersection's parts or a type
/// variable's bounds (JLS 4.4, 4.9), with the one of them the method it
/// selects is a member of, which its diagnosis names. The call selects once
/// among the methods of the name all of them have, deduplicating only
/// identical declarations and retaining distinct methods with equal erasures.
/// Thus `t.m(1, 2)` through
/// `<T extends A & B>` selects `B.m(int, int)` beside `A.m(int)`. The
/// selection is kept for the call's diagnosis. `None` when none of them has
/// a method of the name.
pub fn type_selection_among<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<'_, 'db>,
    classes: &[Type<'db>],
) -> Option<(Type<'db>, InferTy<'db>)> {
    let lookups: Vec<vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup<'_, 'db>> = classes
        .iter()
        .filter_map(|&class| vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup::at_site(ctx, call, class))
        .collect();
    if let [lookup] = lookups.as_slice() {
        return type_receiver_selection::<Walk>(ctx, lookup).map(|result| (lookup.site, result));
    }
    #[derive(Copy, Clone, PartialEq, Eq, Hash)]
    enum CandidateKey<'db> {
        Member(TypeId<'db>, u32),
        Extension(TypeId<'db>, u32),
        TopLevelFn(vlie_core::FileId, u32),
    }

    // Each candidate with the index of the lookup that reaches it.
    let mut seen: rustc_hash::FxHashSet<CandidateKey<'db>> = rustc_hash::FxHashSet::default();
    let mut met: Vec<(usize, Candidate<'db>)> = Vec::new();
    for (i, lookup) in lookups.iter().enumerate() {
        for name in
            vlie_inference_candidate_mapping::receiver_call_candidates::receiver_call_candidates(
                ctx,
                lookup.tid,
                call.method_name,
            )
        {
            let key = match name {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => Some(CandidateKey::Member(owner, member_index)),
                ResolvedName::Extension {
                    receiver,
                    member_index,
                } => Some(CandidateKey::Extension(receiver, member_index)),
                ResolvedName::TopLevelFn { file, item_index } => {
                    Some(CandidateKey::TopLevelFn(file, item_index))
                }
                _ => None,
            };
            if key.is_some_and(|k| seen.contains(&k))
                || (key.is_none() && met.iter().any(|(_, c)| c.name == name))
            {
                continue;
            }
            let site = vlie_inference_context::state::Site::Receiver(
                vlie_inference_context::state::Receiver::written(lookup.site),
            );
            let Some(candidate) = Candidate::of(ctx, &name, site) else {
                continue;
            };
            if let Some(k) = key {
                seen.insert(k);
            }
            // Equal parameter erasures do not identify a declaration;
            // most-specific selection considers covariant abstract results
            // across the bounds (JLS 15.12.2.5).
            met.push((i, candidate));
        }
    }
    if met.is_empty() {
        return None;
    }
    let (reached_by, lists): (Vec<usize>, Vec<Candidate<'db>>) = met.into_iter().unzip();
    let candidates: Vec<ResolvedName<'db>> = lists.iter().map(|c| c.name.clone()).collect();
    let type_args = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
        ctx,
        call.expr_id,
    );
    let selection = vlie_inference_context::state::CallSelection::of_candidates(
        ctx,
        lists,
        call.arg_tys,
        call.args,
        &type_args,
    );
    let selected = selection.typed_candidate(call.arg_tys.len()).map(|c| {
        let at = candidates.iter().position(|n| *n == c.name).unwrap_or(0);
        (c.name.clone(), reached_by[at])
    });
    let through = selected.as_ref().map_or(reached_by[0], |(_, i)| *i);
    let lookup = &lookups[through];
    let made = vlie_inference_context::state::ReceiverSelection::diagnosed(
        ctx,
        call,
        lookup.site,
        &candidates,
        selection,
    );
    ctx.receiver_selections.insert(call.expr_id, made);
    let result = match selected {
        Some((
            ResolvedName::Member {
                owner,
                member_index,
            },
            _,
        )) => type_member_through::<Walk>(ctx, lookup, owner, member_index)?,
        _ => ctx.error_ty(),
    };
    let result = invocation_type(ctx, call.expr_id, result);
    Some((lookup.site, result))
}
