// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegate operator selection.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use crate::kotlin_call_diagnostics::KotlinChoice;
use crate::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::Candidate;

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by [`super::invoke_modifier_checks`] for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
use vlie_inference_candidate_mapping_kotlin::delegate_extension_probe::extension_result;
use vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution;
use vlie_inference_receiver_lookup::delegate_operator_contracts::Extension;
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;
use vlie_inference_receiver_lookup::delegate_operator_contracts::declaring_type;
use vlie_inference_receiver_lookup::delegate_operator_contracts::extensions_named;
use vlie_inference_receiver_lookup::delegate_operator_contracts::receiver_is_as_specific;

/// The class member `name` is, when an operator can call it.
pub fn operator_member<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(vlie_salsa::TypeId<'db>, u32)> {
    vlie_inference_candidate_mapping_kotlin::operator_extension_lookup::is_operator(ctx, name)
        .then(|| vlie_inference_context::utils::called_member(ctx, name))
        .flatten()
}

/// Whether `candidate` takes arguments of the types `args`.
pub fn applies<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[Type<'db>],
) -> bool {
    KotlinSelection::among::<Walk>(ctx, vec![candidate.clone()], args, &[])
        .applicable_candidate()
        .is_some()
}

/// What the extensions `extensions`, which take the arity, answer a
/// convention call on `receiver` with arguments of the types `args`.
pub fn extension_outcome<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    extensions: &[Extension<'db>],
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let full_args: Vec<Type<'db>> = std::iter::once(receiver)
        .chain(args.iter().copied())
        .collect();
    // A lone extension answers whatever its parameters, as a lone method does.
    let mut pool: Vec<&Extension<'db>> = extensions.iter().collect();
    let mut none_takes = false;
    if pool.len() > 1 {
        let applicable: Vec<&Extension<'db>> = extensions
            .iter()
            .filter(|extension| {
                extension
                    .candidate
                    .as_ref()
                    .is_none_or(|candidate| applies::<Walk>(ctx, candidate, &full_args))
            })
            .collect();
        none_takes = applicable.is_empty();
        if !none_takes {
            pool = applicable;
        }
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let best: Vec<&Extension<'db>> = pool
        .iter()
        .copied()
        .filter(|one| {
            pool.iter()
                .all(|other| receiver_is_as_specific(ctx, &mut checker, one.formal, other.formal))
        })
        .collect();
    let candidates: Vec<&Candidate<'db>> = best
        .iter()
        .filter_map(|extension| extension.candidate.as_ref())
        .collect();
    let selected = if none_takes {
        Vec::new()
    } else {
        select_overloads::<Walk>(ctx, &candidates, &full_args)
    };
    let chosen = best.iter().find(|extension| {
        extension.candidate.as_ref().is_some_and(|candidate| {
            selected
                .first()
                .is_some_and(|first| first.name == candidate.name)
        })
    });
    let Some(first) = chosen.or_else(|| best.first()) else {
        return OperatorLookup::Ambiguous;
    };
    let functions = selected
        .iter()
        .filter_map(|candidate| operator_member::<Walk>(ctx, &candidate.name))
        .collect();
    // Only the chosen operator contributes constraints. Recovery through an
    // arity-compatible declaration or an ambiguous set has no such effect.
    let pairs = if first.operator && !none_takes {
        match first.candidate.as_ref() {
            Some(candidate)
                if selected.len() == 1
                    && candidate.accessible
                    && applies::<Walk>(ctx, candidate, &full_args) =>
            {
                let solved = receiver_solution(ctx, candidate, receiver);
                full_args
                    .iter()
                    .copied()
                    .zip(candidate.params.iter().copied())
                    .map(|(actual, formal)| {
                        let formal = match (&candidate.type_params, &solved) {
                            (Some(own), Some(solved)) => {
                                vlie_inference_context::utils::substitute_type_params(
                                    ctx, own.owner, formal, solved,
                                )
                            }
                            _ => formal,
                        };
                        (actual, formal)
                    })
                    .collect()
            }
            None if best.len() == 1 => full_args
                .iter()
                .copied()
                .zip(std::iter::once(first.formal).chain(first.local_params.iter().copied()))
                .collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    OperatorLookup::Found(
        InferTy::Resolved(first.result),
        functions,
        !first.operator,
        pairs,
    )
}

/// Resolve the operator convention `name` over `receiver`, called with
/// arguments of the types `args`: the methods of the receiver's type first,
/// its own and inherited ones, then the extension functions in scope at the
/// expression `at` whose receiver type takes it.
///
/// A function without the `operator` modifier answers only where no operator
/// takes the arity, so it hides none. The argument types choose among
/// overloads. A lone candidate of the right arity whose parameter types don't
/// take the arguments still answers, so such a call goes unreported rather
/// than misreported. Two of the receiver's methods that apply are ambiguous
/// only when different types declare them.
pub fn lookup_operator<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let arity = args.len();
    let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver);
    let members: Vec<_> =
        vlie_inference_candidate_mapping_kotlin::kotlin_candidate_members::members_of_classes(
            ctx, &classes, name, false,
        )
        .into_iter()
        .map(|(_, member)| member)
        .collect();
    let applicable: Vec<&Candidate<'db>> = members
        .iter()
        .map(|member| &member.candidate)
        .filter(|candidate| candidate.takes_arity(arity))
        .collect();
    let operators: Vec<&Candidate<'db>> = applicable
        .iter()
        .copied()
        .filter(|candidate| {
            vlie_inference_candidate_mapping_kotlin::operator_extension_lookup::is_operator(
                ctx,
                &candidate.name,
            )
        })
        .collect();
    if !operators.is_empty() {
        return member_outcome::<Walk>(ctx, &operators, args);
    }

    // Of several extensions of other types that source declares, kotlinc says
    // that none applies, and a lone one is no function of the delegate.
    let mut none_applicable = !members.is_empty();
    let mut extensions: Vec<Extension<'db>> = Vec::new();
    for name in vlie_inference_references_kotlin::qualified_call_candidates::extensions_in_scope(
        ctx, at, name, receiver,
    ) {
        if let ResolvedName::Local(binding) = name.name {
            if let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding)
                && let TypeKind::Function {
                    receiver: Some(formal),
                    params,
                    ret,
                    ..
                } = ty.kind(ctx.db)
            {
                if params.len() == arity {
                    extensions.push(Extension {
                        formal: *formal,
                        result: *ret,
                        candidate: None,
                        operator: true,
                        local_params: params.to_vec(),
                    });
                } else {
                    none_applicable = true;
                }
            }
            continue;
        }
        // An extension's receiver is its first parameter here.
        let Some(extension) =
            vlie_inference_candidate_mapping_kotlin::operator_extension_lookup::operator_extension(
                ctx, &name,
            )
        else {
            continue;
        };
        let (Some(&formal), Some(result)) = (
            extension.params.first(),
            extension_result(ctx, &extension, receiver),
        ) else {
            // An extension of the value a nullable delegate holds is one of
            // its functions that doesn't apply, and any other is none.
            let held = Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull);
            none_applicable |= receiver.nullability(ctx.db) == Nullability::Nullable
                && extension_result(ctx, &extension, held).is_some();
            continue;
        };
        if extension.takes_arity(arity + 1) {
            let operator =
                vlie_inference_candidate_mapping_kotlin::operator_extension_lookup::is_operator(
                    ctx, &name,
                );
            extensions.push(Extension {
                formal,
                result,
                candidate: Some(extension),
                operator,
                local_params: Vec::new(),
            });
        } else {
            none_applicable = true;
        }
    }
    if extensions.iter().any(|extension| extension.operator) {
        extensions.retain(|extension| extension.operator);
    } else if !applicable.is_empty() {
        return member_outcome::<Walk>(ctx, &applicable, args);
    }
    if extensions.is_empty() {
        return if none_applicable || extensions_named(ctx, at, name) > 1 {
            OperatorLookup::NoneApplicable
        } else {
            OperatorLookup::Missing
        };
    }
    extension_outcome::<Walk>(ctx, receiver, &extensions, args)
}

/// What the methods `candidates`, which take the arity, answer a convention
/// call with arguments of the types `args`.
pub fn member_outcome<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    candidates: &[&Candidate<'db>],
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let selected = select_overloads::<Walk>(ctx, candidates, args);
    // kotlinc takes none of them; one still gives the call its type.
    let pool = if selected.is_empty() {
        candidates
    } else {
        &selected
    };
    let Some(first) = pool.first() else {
        return OperatorLookup::Missing;
    };
    let declaring = declaring_type(first);
    if pool.iter().any(|other| declaring_type(other) != declaring) {
        return OperatorLookup::Ambiguous;
    }
    let functions = selected
        .iter()
        .filter_map(|candidate| operator_member::<Walk>(ctx, &candidate.name))
        .collect();
    let unmarked = !vlie_inference_candidate_mapping_kotlin::operator_extension_lookup::is_operator(
        ctx,
        &first.name,
    );
    let pairs = if let [candidate] = selected.as_slice()
        && !unmarked
        && candidate.accessible
        && candidate.type_params.is_none()
        && applies::<Walk>(ctx, candidate, args)
    {
        args.iter()
            .copied()
            .zip(candidate.params.iter().copied())
            .collect()
    } else {
        Vec::new()
    };
    OperatorLookup::Found(
        InferTy::Resolved(first.result.read(ctx)),
        functions,
        unmarked,
        pairs,
    )
}

/// The candidates of `candidates` that a call with arguments of the types
/// `args` may call: the most specific one that takes them, each that does
/// where inference can't prefer one, or none. A lone candidate is that of
/// the call whatever it takes.
pub fn select_overloads<'a, 'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    candidates: &[&'a Candidate<'db>],
    args: &[Type<'db>],
) -> Vec<&'a Candidate<'db>> {
    if candidates.len() < 2 {
        return candidates.to_vec();
    }
    let applicable: Vec<&Candidate<'db>> = candidates
        .iter()
        .copied()
        .filter(|candidate| applies::<Walk>(ctx, candidate, args))
        .collect();
    let lists = applicable
        .iter()
        .map(|&candidate| candidate.clone())
        .collect();
    let selection = KotlinSelection::among::<Walk>(ctx, lists, args, &[]);
    let arg_tys: Vec<InferTy<'db>> = args.iter().copied().map(InferTy::Resolved).collect();
    match crate::kotlin_call_diagnostics::kotlin_choice(ctx, &selection, &arg_tys, None) {
        KotlinChoice::One(one) => applicable
            .iter()
            .copied()
            .filter(|candidate| candidate.name == one.name)
            .collect(),
        KotlinChoice::None | KotlinChoice::Several | KotlinChoice::Undecided => applicable,
    }
}
