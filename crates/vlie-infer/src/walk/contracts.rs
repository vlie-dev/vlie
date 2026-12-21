// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `callsInPlace` contract resolution for call-argument lambdas.
//!
//! Maps each call argument to its 0-based Kotlin value-parameter slot using
//! positional order, named arguments (`arg_names`), `vararg` spans, defaulted
//! parameters, and trailing-lambda attachment ([`vlie_def::map_kotlin_call_args`]),
//! then intersects unconditional `callsInPlace` kinds across applicable
//! candidates to distinguish a single invocation from possible repetition.

use smol_str::SmolStr;
use vlie_def::{
    InvocationKind, KotlinValueParam, MemberDecl, MemberDeclKind, Name, TrailingLambda,
    map_kotlin_call_args,
};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

/// Record any guaranteed Kotlin `callsInPlace` (`ExactlyOnce` / `AtLeastOnce`)
/// contract for each lambda argument of `expr_id` before scheduling its body.
pub(super) fn record_in_place_lambda_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
) {
    if super::flow::is_java(ctx) {
        return;
    }
    let (receiver, method_name, args, arg_names) = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call {
            receiver,
            method_name,
            args,
            arg_names,
            ..
        } => (
            *receiver,
            method_name.clone(),
            args.clone(),
            arg_names.clone(),
        ),
        _ => return,
    };
    if !args
        .iter()
        .any(|&a| unwrap_annotated_lambda(&ctx.bwsm.body, a).is_some())
    {
        return;
    }

    let trailing_lambda = if ctx.bwsm.source_map.trailing_lambda_calls.contains(&expr_id) {
        TrailingLambda::Present
    } else {
        TrailingLambda::Absent
    };
    let has_explicit_receiver = receiver.is_some();
    let has_implicit_this = !has_explicit_receiver
        && (super::receivers::kotlin_this(ctx, None).is_some()
            || super::call::enclosing_lambda_receiver(ctx, expr_id).is_some());
    let shape = CallShape {
        method_name: method_name.as_str(),
        arg_count: args.len(),
        arg_names: &arg_names,
        trailing_lambda,
        has_explicit_receiver,
        has_implicit_this,
    };

    let member_hits = receiver_ty
        .and_then(|ty| match ty {
            InferTy::Resolved(t) => Some(*t),
            _ => None,
        })
        .map(|recv| receiver_member_candidates(ctx, recv, &shape))
        .unwrap_or_default();

    let candidates = if !member_hits.is_empty() {
        member_hits
    } else {
        let scope = ctx
            .bwsm
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(ctx.bwsm.scopes.root);
        let resolved = vlie_resolve::resolve_callee_in_body(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            shape.method_name,
            &crate::InferredSupertypes,
        );
        expand_contract_candidates(ctx, &resolved, &shape)
    };
    if candidates.is_empty() {
        return;
    }

    for (arg_idx, &arg) in args.iter().enumerate() {
        let Some(lambda_id) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) else {
            continue;
        };
        if let Some(kind) = combined_invocation_kind(ctx, &candidates, arg_idx) {
            ctx.in_place_lambdas.insert(lambda_id, kind);
        }
    }
}

struct CallShape<'a> {
    method_name: &'a str,
    arg_count: usize,
    arg_names: &'a [Option<SmolStr>],
    trailing_lambda: TrailingLambda,
    has_explicit_receiver: bool,
    has_implicit_this: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ReceiverRule {
    /// Ordinary member dispatch on `recv.foo(...)` (no Kotlin extension receiver).
    DirectMember,
    /// Scope-resolved `ResolvedName::Member` (top-level facade or enclosing member).
    ScopeMember,
    /// Scope-resolved `ResolvedName::Extension` (extension receiver already matched).
    Extension,
}

enum ContractCandidate<'db> {
    Metadata {
        owner: TypeId<'db>,
        member_index: u32,
        arg_to_param: Vec<Option<usize>>,
    },
    Opaque,
}

fn unwrap_annotated_lambda<'db>(
    body: &vlie_hir::Body<'db>,
    mut expr: ExprId<'db>,
) -> Option<ExprId<'db>> {
    while let Expr::Annotated { expr: inner, .. } = &body.exprs[expr] {
        expr = *inner;
    }
    matches!(body.exprs[expr], Expr::Lambda { .. }).then_some(expr)
}

fn receiver_allows(rule: ReceiverRule, shape: &CallShape<'_>, has_ext_receiver: bool) -> bool {
    match rule {
        ReceiverRule::DirectMember => !has_ext_receiver,
        ReceiverRule::ScopeMember => {
            if shape.has_explicit_receiver {
                has_ext_receiver
            } else {
                !has_ext_receiver || shape.has_implicit_this
            }
        }
        ReceiverRule::Extension => true,
    }
}

fn match_member_candidate<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    decl: &vlie_def::TypeDecl,
    member: &MemberDecl,
    rule: ReceiverRule,
    shape: &CallShape<'_>,
) -> Option<ContractCandidate<'db>> {
    let MemberDeclKind::Method {
        params: source_params,
        receiver_type_index,
        ..
    } = &member.kind
    else {
        return None;
    };

    if let Some((has_recv, _)) = decl.member_kotlin_param_shape(ctx.db, member.member_index)
        && let Some(kt_params) = decl.member_kotlin_value_params(ctx.db, member.member_index)
    {
        if !receiver_allows(rule, shape, has_recv) {
            return None;
        }
        let arg_to_param = map_kotlin_call_args(
            &kt_params,
            shape.arg_count,
            shape.arg_names,
            shape.trailing_lambda,
        )?;
        return Some(ContractCandidate::Metadata {
            owner,
            member_index: member.member_index,
            arg_to_param,
        });
    }

    if matches!(owner.origin(ctx.db), DeclOrigin::Source(_)) {
        if !receiver_allows(rule, shape, receiver_type_index.is_some()) {
            return None;
        }
        let kt_params: Vec<KotlinValueParam> = source_params
            .iter()
            .map(|p| KotlinValueParam {
                name: SmolStr::new(p.name.as_str()),
                has_default: p.has_default,
                is_vararg: p.is_vararg,
            })
            .collect();
        map_kotlin_call_args(
            &kt_params,
            shape.arg_count,
            shape.arg_names,
            shape.trailing_lambda,
        )?;
        return Some(ContractCandidate::Opaque);
    }

    // Plain Java bytecode method without `@kotlin.Metadata`: Kotlin forbids
    // named arguments on Java methods, and Java methods carry no Kotlin
    // `callsInPlace` contracts.
    if shape.arg_names.iter().any(Option::is_some) {
        return None;
    }
    let param_count = decl.member_param_count(ctx.db, member.member_index)?;
    let expected = param_count.checked_sub(usize::from(
        rule == ReceiverRule::ScopeMember
            && shape.has_explicit_receiver
            && decl.is_kotlin_file_facade(ctx.db),
    ))?;
    let is_vararg = member.modifiers.contains(vlie_def::Modifiers::VARARG);
    let arity_ok = expected == shape.arg_count || (is_vararg && shape.arg_count + 1 >= expected);
    arity_ok.then_some(ContractCandidate::Opaque)
}

fn receiver_member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    recv_ty: Type<'db>,
    shape: &CallShape<'_>,
) -> Vec<ContractCandidate<'db>> {
    let TypeKind::Applied { base, .. } = recv_ty.kind(ctx.db) else {
        return Vec::new();
    };
    let name = Name::new(shape.method_name);
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, recv_ty);
    let classes =
        std::iter::once((*base, false)).chain(supertypes.iter().filter_map(
            |s| match s.kind(ctx.db) {
                TypeKind::Applied { base: s_base, .. } if s_base != base => Some((*s_base, true)),
                _ => None,
            },
        ));
    let mut out = Vec::new();
    for (class, inherited) in classes {
        let decl = ctx.type_decl(class);
        for m in decl.members_by_name(ctx.db, &name).iter() {
            if inherited && !vlie_resolve::is_inherited(ctx.db, class, m) {
                continue;
            }
            if let Some(cand) =
                match_member_candidate(ctx, class, &decl, m, ReceiverRule::DirectMember, shape)
            {
                out.push(cand);
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn expand_contract_candidates<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &[ResolvedName<'db>],
    shape: &CallShape<'_>,
) -> Vec<ContractCandidate<'db>> {
    let name = Name::new(shape.method_name);
    let mut out = Vec::new();
    for cand in resolved {
        match cand {
            ResolvedName::Member {
                owner,
                member_index,
            } => {
                let decl = ctx.type_decl(*owner);
                if decl.is_kotlin_file_facade(ctx.db) {
                    for m in decl.members_by_name(ctx.db, &name).iter() {
                        if let Some(matched) = match_member_candidate(
                            ctx,
                            *owner,
                            &decl,
                            m,
                            ReceiverRule::ScopeMember,
                            shape,
                        ) {
                            out.push(matched);
                        }
                    }
                } else if let Some(m) = decl.member(ctx.db, *member_index)
                    && let Some(matched) = match_member_candidate(
                        ctx,
                        *owner,
                        &decl,
                        &m,
                        ReceiverRule::ScopeMember,
                        shape,
                    )
                {
                    out.push(matched);
                }
            }
            ResolvedName::Extension {
                receiver,
                member_index,
            } => {
                let decl = ctx.type_decl(*receiver);
                if let Some(m) = decl.member(ctx.db, *member_index)
                    && let Some(matched) = match_member_candidate(
                        ctx,
                        *receiver,
                        &decl,
                        &m,
                        ReceiverRule::Extension,
                        shape,
                    )
                {
                    out.push(matched);
                }
            }
            ResolvedName::TopLevelFn { file, item_index } => {
                let matches = ctx
                    .db
                    .lookup_file(*file)
                    .and_then(|sf| ctx.declarations(sf).items.get(*item_index as usize))
                    .is_some_and(|item| match item {
                        vlie_def::Item::Function(f) => {
                            if !receiver_allows(
                                ReceiverRule::ScopeMember,
                                shape,
                                f.receiver_type.is_some(),
                            ) {
                                return false;
                            }
                            let kt_params: Vec<KotlinValueParam> = f
                                .params
                                .iter()
                                .map(|p| KotlinValueParam {
                                    name: SmolStr::new(p.name.as_str()),
                                    has_default: p.has_default,
                                    is_vararg: p.modifiers.contains(vlie_def::Modifiers::VARARG),
                                })
                                .collect();
                            map_kotlin_call_args(
                                &kt_params,
                                shape.arg_count,
                                shape.arg_names,
                                shape.trailing_lambda,
                            )
                            .is_some()
                        }
                        _ => false,
                    });
                if matches {
                    out.push(ContractCandidate::Opaque);
                }
            }
            ResolvedName::Local(_) | ResolvedName::Captured { .. } => {
                out.push(ContractCandidate::Opaque);
            }
            _ => {}
        }
    }
    out
}

/// Conservative intersection of `callsInPlace` kinds across matching candidates
/// for argument `arg_idx`: returns `ExactlyOnce` only if every candidate maps
/// `arg_idx` to a non-`vararg` parameter and declares `ExactlyOnce`,
/// `AtLeastOnce` if every candidate declares `ExactlyOnce` or `AtLeastOnce`,
/// and `None` otherwise.
fn combined_invocation_kind<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ContractCandidate<'db>],
    arg_idx: usize,
) -> Option<InvocationKind> {
    let mut combined: Option<InvocationKind> = None;
    for candidate in candidates {
        let ContractCandidate::Metadata {
            owner,
            member_index,
            arg_to_param,
        } = candidate
        else {
            return None;
        };
        let param_idx = arg_to_param.get(arg_idx).copied().flatten()?;
        let kind = ctx
            .type_decl(*owner)
            .member_calls_in_place(ctx.db, *member_index, param_idx)?;
        if !matches!(
            kind,
            InvocationKind::ExactlyOnce | InvocationKind::AtLeastOnce
        ) {
            return None;
        }
        combined = Some(match (combined, kind) {
            (None, k) => k,
            (Some(InvocationKind::ExactlyOnce), InvocationKind::ExactlyOnce) => {
                InvocationKind::ExactlyOnce
            }
            _ => InvocationKind::AtLeastOnce,
        });
    }
    combined
}
