// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call resolution through a receiver: the members a call through a
//! receiver type chooses among, its own and inherited ones together, which
//! the shared selection (`overload::CallSelection`) selects among once
//! (ADR-0862 step 4, SPC-0550 "Inherited member lookup"), and how a Kotlin
//! call's explicit type arguments narrow its candidates.

use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

use super::candidate::{Candidate, KotlinArgumentMapping, Receiver, Site};

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
pub(super) struct ReceiverMember<'db> {
    pub(super) candidate: Candidate<'db>,
    pub(super) outer: Option<Type<'db>>,
}

/// The methods named `method_name` a Kotlin call through the class `tid`
/// with the arguments `receiver_args` chooses among: the ones `tid`
/// declares, then those of each supertype in `supers`, the receiver's
/// supertypes with each declaring one ordered before those it overrides,
/// each read as a member of the receiver through that supertype's
/// arguments. A Kotlin class's members are its own and the ones it inherits
/// and doesn't override, so a supertype's method whose parameter types, read
/// through the receiver and erased, are those of a method already met in
/// another class is overridden there and is no member of the receiver. Each
/// class's methods include those of every part of a multi-file facade.
pub(super) fn receiver_members<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    receiver_args: &[TypeArg<'db>],
    written: Option<Type<'db>>,
    supers: &[Type<'db>],
    method_name: &str,
) -> Vec<ReceiverMember<'db>> {
    let applied = |base: TypeId<'db>, args: &[TypeArg<'db>]| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base,
                args: args.into(),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let whole = applied(tid, receiver_args);
    let classes = std::iter::once((tid, receiver_args.to_vec(), None)).chain(
        super::call::overriders_first(ctx, supers, method_name)
            .into_iter()
            .filter_map(|s| match s.kind(ctx.db) {
                TypeKind::Applied { base, args, outer } => Some((*base, args.to_vec(), *outer)),
                _ => None,
            }),
    );
    let mut met: Vec<(TypeId<'db>, Vec<Type<'db>>, ReceiverMember<'db>)> = Vec::new();
    for (class, args, outer) in classes {
        for part in vlie_def::source_facade_parts(ctx.db, class) {
            let receiver = Receiver {
                ty: applied(part, &args),
                whole,
                written,
            };
            for member_index in super::call::declared_methods_named(ctx, part, method_name) {
                let name = ResolvedName::Member {
                    owner: part,
                    member_index,
                };
                if met.iter().any(|(_, _, m)| m.candidate.name == name) {
                    continue;
                }
                let Some(candidate) = Candidate::of(ctx, &name, Site::Receiver(receiver)) else {
                    continue;
                };
                let erased: Vec<Type<'db>> = candidate
                    .params
                    .iter()
                    .map(|p| super::overload::erasure(ctx, *p))
                    .collect();
                let overridden = met.iter().any(|(declaring, params, m)| {
                    *declaring != class
                        && *params == erased
                        && m.candidate.varargs == candidate.varargs
                });
                if !overridden {
                    met.push((class, erased, ReceiverMember { candidate, outer }));
                }
            }
        }
    }
    met.into_iter().map(|(_, _, member)| member).collect()
}

/// Whether a Kotlin call through a receiver that finds no member of its
/// arity may answer with a member of another arity, as a best-effort type
/// for a call nothing else resolves.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ArityFallback {
    /// It may, because no extension of the name is in scope.
    Allowed,
    /// It may not, because an extension in scope is still to be asked.
    Refused,
}

/// The type of the Kotlin call `lookup` through its receiver, selected once
/// among the members of the name the receiver's type has
/// ([`receiver_members`]) and typed as a member of the supertype that
/// declares it. A call no member applies to takes, when `fallback` allows
/// it, the member recovery takes among those of the call's arity, else the
/// declared result of the first member of the name, a best-effort type for
/// a call nothing fits; `None` when it refuses.
pub(super) fn type_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &super::call::SelectionLookup<'_, 'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let call = lookup.call;
    let members = receiver_members(
        ctx,
        lookup.tid,
        &lookup.receiver_args,
        lookup.written,
        &lookup.supers,
        call.method_name,
    );
    if members.is_empty() {
        return None;
    }
    let mut candidates: Vec<_> = members.iter().map(|m| m.candidate.clone()).collect();
    for candidate in &mut candidates {
        apply_argument_mapping(ctx, candidate, call.expr_id, call.args);
    }
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let selection = super::overload::CallSelection::of_candidates(
        ctx,
        candidates,
        call.arg_tys,
        call.args,
        &witnesses,
    );
    let chosen = match fallback {
        ArityFallback::Refused => selection.applicable_candidate(),
        ArityFallback::Allowed => selection.typed_candidate(call.arg_tys.len()),
    };
    let Some(candidate) = chosen.cloned() else {
        return match fallback {
            ArityFallback::Refused => {
                ctx.in_progress
                    .refused_call_candidates
                    .entry(call.expr_id)
                    .or_default()
                    .extend(members.iter().map(|member| member.candidate.name.clone()));
                None
            }
            ArityFallback::Allowed => {
                selection.record_navigation_candidates(
                    ctx,
                    call.expr_id,
                    members.iter().map(|member| member.candidate.name.clone()),
                    call.args,
                );
                Some(InferTy::Resolved(members[0].candidate.result.read(ctx)))
            }
        };
    };
    // An extension in scope answers before a member the call can't reach.
    if fallback == ArityFallback::Refused
        && let ResolvedName::Member {
            owner,
            member_index,
        } = &candidate.name
        && super::resolve::kotlin_member_hidden(ctx, lookup.tid, *owner, *member_index)
    {
        return None;
    }
    // An inner supertype carries the enclosing type the clause naming it
    // gives (`extends Out<Long>.A`), which a return type naming an
    // enclosing class's parameter reads.
    let outer = members
        .iter()
        .find(|m| m.candidate.name == candidate.name)
        .and_then(|m| m.outer);
    let result = super::call::type_selected_member(
        ctx,
        call.expr_id,
        &candidate,
        call.arg_tys,
        call.args,
        call.type_args,
        lookup.written,
    )?;
    selection.record_navigation_candidates(
        ctx,
        call.expr_id,
        members.iter().map(|member| member.candidate.name.clone()),
        call.args,
    );
    Some(match result {
        InferTy::Resolved(t) => {
            InferTy::Resolved(crate::context::substitute_enclosing(ctx.db, outer, t))
        }
        result => result,
    })
}

/// Put a scope-resolved Kotlin candidate's formals in argument order before
/// applicability. Omitted defaults supply no formal at the call site. A
/// vararg supplies its element to each positional argument or spread and its
/// array to an unspread named argument.
pub(super) fn apply_argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &mut Candidate<'db>,
    call: vlie_hir::ExprId<'db>,
    args: &[vlie_hir::ExprId<'db>],
) {
    if candidate.params.is_empty() {
        return;
    }
    let source = super::overload::kt_candidate_params(ctx, &candidate.name);
    let from_source = source.is_some();
    let Some(params) = source.or_else(|| classpath_parameters(ctx, &candidate.name)) else {
        return;
    };
    if params.len() != candidate.params.len() {
        return;
    }
    let arg_names = super::call::call_arg_names(ctx, call);
    let Some(mapping) = vlie_def::map_kotlin_call_args(
        &params,
        args.len(),
        &arg_names,
        super::call::trailing_lambda_of(ctx, call),
    ) else {
        return;
    };
    let vararg = params.iter().position(|param| param.is_vararg);
    let fixed = vararg.unwrap_or(params.len());
    // Ordered positional calls already fit the formals of a fixed-arity
    // declaration or a declaration with a trailing vararg.
    let ordered = mapping
        .iter()
        .enumerate()
        .all(|(index, param)| *param == (index < fixed).then_some(index));
    if ordered
        && candidate.takes_arity(args.len())
        && (vararg.is_none() || candidate.varargs && arg_names.iter().all(Option::is_none))
    {
        return;
    }

    let vararg_is_bound = mapping.contains(&None);
    let omitted_defaults = params
        .iter()
        .enumerate()
        .filter(|(index, param)| {
            let bound = if param.is_vararg {
                vararg_is_bound
            } else {
                mapping.contains(&Some(*index))
            };
            param.has_default && !bound
        })
        .count();
    let Some(mapped_params) = mapping
        .into_iter()
        .enumerate()
        .map(|(index, parameter)| {
            let spread = matches!(ctx.bwsm.body.exprs[args[index]], vlie_hir::Expr::Spread(_));
            if let Some(parameter) = parameter {
                return (!spread).then_some(candidate.params[parameter]);
            }
            let formal = candidate.params[vararg?];
            let element = if from_source {
                formal
            } else {
                crate::kotlin_view::array_element(ctx.db, ctx.view, formal)?
            };
            let named = arg_names.get(index).is_some_and(Option::is_some);
            Some(if named && !spread {
                crate::kotlin_view::vararg_parameter(ctx.db, ctx.view, element)
            } else {
                element
            })
        })
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    candidate.params = mapped_params;
    candidate.kotlin_mapping = Some(KotlinArgumentMapping {
        omitted_defaults,
        varargs: vararg.is_some(),
    });
    candidate.varargs = false;
}

/// The value parameters of a Kotlin library function, excluding its receiver.
fn classpath_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<vlie_def::KotlinValueParam>> {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    ctx.type_decl(owner)
        .member_kotlin_value_params(ctx.db, member_index)
}

/// The candidates of a Kotlin call with the explicit type arguments
/// `witnesses`, each generic one that declares as many type parameters as
/// those arguments make it ([`super::overload::with_type_args_applied`]):
/// one that declares another number drops out, unless none declares this
/// many, when the list stays as it is. A function that isn't generic
/// ignores them.
pub(super) fn with_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    lists: Vec<Candidate<'db>>,
    witnesses: &[Type<'db>],
) -> Vec<Candidate<'db>> {
    if witnesses.is_empty() {
        return lists;
    }
    let applied: Vec<Candidate<'db>> = lists
        .iter()
        .filter_map(|sig| match sig.type_params.as_ref() {
            None => Some(sig.clone()),
            Some(own) if own.names.len() == witnesses.len() => Some(
                super::overload::with_type_args_applied(ctx, sig, own, witnesses),
            ),
            Some(_) => None,
        })
        .collect();
    if applied.is_empty() { lists } else { applied }
}
