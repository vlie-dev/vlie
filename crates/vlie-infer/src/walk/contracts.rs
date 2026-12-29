// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `callsInPlace` contract resolution for call-argument lambdas.
//!
//! Reads normalized [`vlie_def::ContractEffect`]s from both decoded
//! `@kotlin.Metadata` (`TypeDecl::member_contract`) and source
//! `contract { ... }` blocks (`vlie_hir::function_contract`), maps each call
//! argument to its 0-based Kotlin value-parameter slot using positional order,
//! named arguments (`arg_names`), `vararg` spans, defaulted parameters, and
//! trailing-lambda attachment ([`vlie_def::map_kotlin_call_args`]), then
//! intersects unconditional `callsInPlace` kinds across applicable candidates.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{
    ContractEffect, ContractParam, InvocationKind, Item, ItemLoc, KotlinValueParam, LastArgument,
    MemberDecl, MemberDeclKind, Name, map_kotlin_call_args,
};
use vlie_hir::{Expr, ExprId, FunctionLoc};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

/// Where a Kotlin callable's contracts come from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ContractSource<'db> {
    /// A class, interface, object, or file-facade member (`Bytecode` or `Source`).
    Member {
        owner: TypeId<'db>,
        member_index: u32,
    },
    /// A source top-level function.
    TopLevel { file: FileId, item_index: u32 },
    /// A property getter, with the selected receiver types.
    Getter {
        owner: TypeId<'db>,
        member_index: u32,
        receiver: Type<'db>,
        dispatch: Option<Type<'db>>,
    },
}

/// Read normalized Kotlin contract effects from `source`, handling both
/// source `contract { ... }` blocks and bytecode `@kotlin.Metadata`.
pub(super) fn contract_effects<'db>(
    ctx: &InferenceContext<'db>,
    source: &ContractSource<'db>,
) -> Arc<[ContractEffect]> {
    match *source {
        ContractSource::Member {
            owner,
            member_index,
        } => {
            let decl = ctx.type_decl(owner);
            if let Some((file, item_loc, idx)) = decl.source_block_function_address(member_index) {
                let func = FunctionLoc::of_member(ctx.db, file, item_loc, idx);
                return vlie_hir::function_contract(ctx.db, func);
            }
            decl.member_contract(ctx.db, member_index)
        }
        ContractSource::TopLevel { file, item_index } => {
            let func = FunctionLoc::of_member(ctx.db, file, ItemLoc::top_level(item_index), 0);
            vlie_hir::function_contract(ctx.db, func)
        }
        ContractSource::Getter {
            owner,
            member_index,
            ..
        } => {
            let Some((file, loc, index, _)) =
                super::extension_property::source_property(ctx, owner, member_index)
            else {
                return ctx.type_decl(owner).member_contract(ctx.db, member_index);
            };
            let getter = FunctionLoc::accessor(ctx.db, file.file_id(ctx.db), loc, index, false);
            vlie_hir::function_contract(ctx.db, getter)
        }
    }
}

/// Preclassify calls with lambda arguments whose callee can already be
/// determined before the expression walk starts — receiverless calls (`run { }`,
/// source `inline fun` helpers) and receiver calls on a parameter or `this`
/// receiver (`xs.forEach { }`) — so flow checks that run ahead of a later call
/// (`narrow_to_assigned`, `class_facts`) already know which lambdas run in place.
pub(super) fn preclassify_in_place_closures<'db>(ctx: &mut InferenceContext<'db>) {
    if super::flow::is_java(ctx) || ctx.captured_mutable_locals.is_empty() {
        return;
    }
    ctx.unclassified_closures.extend(
        ctx.bwsm
            .body
            .exprs
            .iter()
            .flat_map(|(_, expr)| match expr {
                Expr::Call { args, .. } => args.as_ref(),
                _ => &[],
            })
            .filter_map(|&arg| unwrap_annotated_lambda(&ctx.bwsm.body, arg)),
    );
    let calls: Vec<(ExprId<'db>, Option<InferTy<'db>>)> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call { receiver, args, .. }
                if args
                    .iter()
                    .any(|&a| unwrap_annotated_lambda(&ctx.bwsm.body, a).is_some()) =>
            {
                match receiver {
                    None => Some((id, None)),
                    Some(recv) => preclassify_receiver_ty(ctx, *recv).map(|ty| (id, Some(ty))),
                }
            }
            _ => None,
        })
        .collect();
    for (call_id, recv_ty) in calls {
        record_in_place_lambda_args(ctx, call_id, recv_ty.as_ref());
    }
}

fn preclassify_receiver_ty<'db>(
    ctx: &InferenceContext<'db>,
    recv: ExprId<'db>,
) -> Option<InferTy<'db>> {
    match &ctx.bwsm.body.exprs[recv] {
        Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        Expr::Path(path) if path.segments.len() == 1 => {
            let binding = ctx
                .bwsm
                .scopes
                .local_named(recv, path.segments[0].as_str())?;
            ctx.binding_types.get(&binding).cloned()
        }
        Expr::This { qualifier } => super::receivers::kotlin_this(ctx, recv, qualifier.as_deref())
            .map(|(_, ty)| InferTy::Resolved(ty)),
        _ => None,
    }
}

/// Record the common Kotlin `callsInPlace` contract for each lambda argument
/// of `expr_id` before scheduling its body.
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

    let last_argument = super::call::last_argument_of(ctx, expr_id);
    let has_explicit_receiver = receiver.is_some();
    let has_implicit_this =
        !has_explicit_receiver && super::receivers::kotlin_this(ctx, expr_id, None).is_some();
    let shape = CallShape {
        method_name: method_name.as_str(),
        arg_count: args.len(),
        arg_names: &arg_names,
        last_argument,
        has_explicit_receiver,
        has_implicit_this,
    };

    let member_hits = receiver_ty
        .and_then(|ty| match ty {
            InferTy::Resolved(t) => Some(*t),
            _ => None,
        })
        // A class's name calls into its companion object; no static function
        // carries a contract.
        .and_then(
            |t| match super::receivers::call_class_qualifier(ctx, expr_id, t) {
                Some(class) => super::receivers::companion_value(ctx, class),
                None => Some(t),
            },
        )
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
            &ctx.resolution_facts(),
        );
        expand_contract_candidates(ctx, &resolved, &shape)
    };
    if candidates.is_empty() {
        if receiver.is_none() {
            complete_lambda_classification(ctx, &args);
        }
        return;
    }

    for (arg_idx, &arg) in args.iter().enumerate() {
        let Some(lambda_id) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) else {
            continue;
        };
        ctx.unclassified_closures.remove(&lambda_id);
        if let Some(kind) = combined_invocation_kind(ctx, &candidates, arg_idx) {
            ctx.in_place_lambdas.insert(lambda_id, kind);
        }
        if runs_in_place(ctx, &candidates, arg_idx) {
            ctx.in_place_closures.insert(lambda_id);
        }
    }
}

/// Once a call is visited, lambda arguments without a known in-place contract
/// count as escaping. Receiverless calls can also complete this classification
/// during the prepass, even when no contract candidate exists.
pub(super) fn complete_lambda_classification<'db>(
    ctx: &mut InferenceContext<'db>,
    args: &[ExprId<'db>],
) {
    for &arg in args {
        if let Some(lambda) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) {
            ctx.unclassified_closures.remove(&lambda);
        }
    }
}

struct CallShape<'a> {
    method_name: &'a str,
    arg_count: usize,
    arg_names: &'a [Option<SmolStr>],
    last_argument: LastArgument,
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

/// A callee a call may resolve to, as the contract scan reads it.
enum ContractCandidate<'db> {
    /// A Kotlin callable whose arguments are mapped to its value parameters.
    Mapped {
        source: ContractSource<'db>,
        arg_to_param: Vec<Option<usize>>,
        /// For a source top-level function, whether each argument is inlined.
        inlined_args: Option<Vec<bool>>,
    },
    /// A callee nothing is known of.
    Opaque,
}

pub(super) fn unwrap_annotated_lambda<'db>(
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
            shape.last_argument,
        )?;
        return Some(ContractCandidate::Mapped {
            source: ContractSource::Member {
                owner,
                member_index: member.member_index,
            },
            arg_to_param,
            inlined_args: None,
        });
    }

    if matches!(owner.origin(ctx.db), DeclOrigin::Source(_)) {
        let has_ext = receiver_type_index.is_some();
        if !receiver_allows(rule, shape, has_ext) {
            return None;
        }
        // `SourceFacadeDecl` prepends a synthetic `$this$<fn>` parameter for
        // extension functions; Kotlin value-parameter mapping excludes it.
        let value_params = if decl.is_source_facade() && has_ext {
            source_params.get(1..).unwrap_or_default()
        } else {
            &source_params[..]
        };
        let kt_params: Vec<KotlinValueParam> = value_params
            .iter()
            .map(|p| KotlinValueParam {
                name: SmolStr::new(p.name.as_str()),
                has_default: p.has_default,
                is_vararg: p.is_vararg,
            })
            .collect();
        let arg_to_param = map_kotlin_call_args(
            &kt_params,
            shape.arg_count,
            shape.arg_names,
            shape.last_argument,
        )?;
        return Some(ContractCandidate::Mapped {
            source: ContractSource::Member {
                owner,
                member_index: member.member_index,
            },
            arg_to_param,
            inlined_args: None,
        });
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
        for m in decl
            .members_named_in(ctx.db, ctx.file_import_map.language, &name)
            .iter()
        {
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
                    for m in decl
                        .members_named_in(ctx.db, ctx.file_import_map.language, &name)
                        .iter()
                    {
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
                let matched = ctx
                    .db
                    .lookup_file(*file)
                    .and_then(|sf| ctx.declarations(sf).items.get(*item_index as usize))
                    .and_then(|item| match item {
                        Item::Function(f) => {
                            if !receiver_allows(
                                ReceiverRule::ScopeMember,
                                shape,
                                f.receiver_type.is_some(),
                            ) {
                                return None;
                            }
                            let kt_params: Vec<KotlinValueParam> = f
                                .params
                                .iter()
                                .map(|p| KotlinValueParam {
                                    name: SmolStr::new(p.name.as_str()),
                                    has_default: p.has_default(),
                                    is_vararg: p.modifiers.contains(vlie_def::Modifiers::VARARG),
                                })
                                .collect();
                            let arg_to_param = map_kotlin_call_args(
                                &kt_params,
                                shape.arg_count,
                                shape.arg_names,
                                shape.last_argument,
                            )?;
                            let inlined_args = arg_to_param
                                .iter()
                                .map(|param| {
                                    param.and_then(|p| vlie_def::inline_param(f, p)) == Some(true)
                                })
                                .collect();
                            Some(ContractCandidate::Mapped {
                                source: ContractSource::TopLevel {
                                    file: *file,
                                    item_index: *item_index,
                                },
                                arg_to_param,
                                inlined_args: Some(inlined_args),
                            })
                        }
                        _ => None,
                    });
                out.extend(matched);
            }
            ResolvedName::Local(_) | ResolvedName::Captured { .. } => {
                out.push(ContractCandidate::Opaque);
            }
            _ => {}
        }
    }
    out
}

fn calls_in_place_for_param(
    effects: &[ContractEffect],
    param_idx: usize,
) -> Option<Option<InvocationKind>> {
    effects.iter().find_map(|effect| match *effect {
        ContractEffect::CallsInPlace {
            param: ContractParam::Value(p),
            kind,
        } if p == param_idx => Some(kind),
        _ => None,
    })
}

/// Whether every candidate runs the lambda at argument `arg_idx` in place,
/// as kotlinc's `FirCallCompleter` gives a lambda an invocation kind: its
/// parameter declares `callsInPlace` of any kind, or belongs to an `inline`
/// function and is neither `noinline` nor `crossinline`.
fn runs_in_place<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ContractCandidate<'db>],
    arg_idx: usize,
) -> bool {
    candidates.iter().all(|candidate| match candidate {
        ContractCandidate::Mapped {
            source,
            arg_to_param,
            inlined_args,
        } => {
            let Some(param_idx) = arg_to_param.get(arg_idx).copied().flatten() else {
                return false;
            };
            let effects = contract_effects(ctx, source);
            if calls_in_place_for_param(&effects, param_idx).is_some() {
                return true;
            }
            if let Some(inlined) = inlined_args {
                return inlined.get(arg_idx).copied().unwrap_or(false);
            }
            match *source {
                ContractSource::Member {
                    owner,
                    member_index,
                } => {
                    ctx.type_decl(owner).member_param_allows_non_local_return(
                        ctx.db,
                        member_index,
                        param_idx,
                    ) == Some(true)
                }
                ContractSource::TopLevel { .. } | ContractSource::Getter { .. } => false,
            }
        }
        ContractCandidate::Opaque => false,
    })
}

/// Conservative intersection of `callsInPlace` kinds across matching candidates
/// for argument `arg_idx`: returns `ExactlyOnce` only if every candidate maps
/// `arg_idx` to a non-`vararg` parameter and declares `ExactlyOnce`,
/// `AtLeastOnce` if every candidate declares `ExactlyOnce` or `AtLeastOnce`,
/// `Optional` if each declares `ExactlyOnce` or `Optional`, and `None`
/// otherwise.
fn combined_invocation_kind<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ContractCandidate<'db>],
    arg_idx: usize,
) -> Option<InvocationKind> {
    let mut combined: Option<InvocationKind> = None;
    for candidate in candidates {
        let ContractCandidate::Mapped {
            source,
            arg_to_param,
            ..
        } = candidate
        else {
            return None;
        };
        let param_idx = arg_to_param.get(arg_idx).copied().flatten()?;
        let effects = contract_effects(ctx, source);
        let kind = calls_in_place_for_param(&effects, param_idx)??;
        combined = Some(match (combined, kind) {
            (None | Some(InvocationKind::ExactlyOnce), kind) => kind,
            (Some(prev), InvocationKind::ExactlyOnce) => prev,
            (Some(prev), kind) if prev == kind => prev,
            _ => return None,
        });
    }
    combined
}
