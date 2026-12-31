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

use rustc_hash::FxHashSet;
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
    let hir = Arc::clone(&ctx.bwsm);
    let mut calls = Vec::new();
    for (id, expr) in hir.body.exprs.iter() {
        let Expr::Call { receiver, args, .. } = expr else {
            continue;
        };
        let mut has_lambda = false;
        for &arg in args.iter() {
            if let Some(lambda) = unwrap_annotated_lambda(&hir.body, arg) {
                ctx.unclassified_closures.insert(lambda);
                has_lambda = true;
            }
        }
        if has_lambda {
            match receiver {
                None => calls.push((id, None)),
                Some(recv) => {
                    if let Some(ty) = preclassify_receiver_ty(ctx, *recv) {
                        calls.push((id, Some(ty)));
                    }
                }
            }
        }
    }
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
        for &arg in args.iter() {
            if let Some(lambda_id) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) {
                ctx.in_place_lambdas.remove(&lambda_id);
                ctx.in_place_closures.remove(&lambda_id);
            }
        }
        if receiver.is_none() {
            complete_lambda_classification(ctx, &args);
        }
        return;
    }

    let candidate_effects: Vec<Option<Arc<[ContractEffect]>>> = candidates
        .iter()
        .map(|candidate| match candidate {
            ContractCandidate::Mapped { source, .. } => Some(contract_effects(ctx, source)),
            ContractCandidate::Opaque => None,
        })
        .collect();

    for (arg_idx, &arg) in args.iter().enumerate() {
        let Some(lambda_id) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) else {
            continue;
        };
        ctx.unclassified_closures.remove(&lambda_id);
        if let Some(kind) = combined_invocation_kind(&candidates, &candidate_effects, arg_idx) {
            ctx.in_place_lambdas.insert(lambda_id, kind);
        } else {
            ctx.in_place_lambdas.remove(&lambda_id);
        }
        if runs_in_place(ctx, &candidates, &candidate_effects, arg_idx) {
            ctx.in_place_closures.insert(lambda_id);
        } else {
            ctx.in_place_closures.remove(&lambda_id);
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

/// Refine the `callsInPlace` classification of `expr_id`'s lambda arguments
/// once overload resolution selects a single concrete declaration, so an
/// escaping sibling overload (such as an inherited method of different
/// parameter types) does not prevent an `inline` overload from running in
/// place.
pub(super) fn refine_selected_in_place_lambda_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
) {
    if super::flow::is_java(ctx) {
        return;
    }
    let Some(Some((owner, member_index))) = ctx.in_progress.call_resolutions.get(expr_id).copied()
    else {
        return;
    };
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
    if vlie_hir::is_local_or_anonymous(ctx.db, owner) {
        return;
    }
    let decl = ctx.type_decl(owner);
    let Some(member) = decl.member(ctx.db, member_index) else {
        return;
    };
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
    let Some(candidate) =
        match_member_candidate(ctx, owner, &decl, &member, ReceiverRule::Extension, &shape)
    else {
        return;
    };
    let effect = match &candidate {
        ContractCandidate::Mapped { source, .. } => Some(contract_effects(ctx, source)),
        ContractCandidate::Opaque => None,
    };
    let candidates = [candidate];
    let effects = [effect];
    for (arg_idx, &arg) in args.iter().enumerate() {
        let Some(lambda_id) = unwrap_annotated_lambda(&ctx.bwsm.body, arg) else {
            continue;
        };
        ctx.unclassified_closures.remove(&lambda_id);
        if let Some(kind) = combined_invocation_kind(&candidates, &effects, arg_idx) {
            ctx.in_place_lambdas.insert(lambda_id, kind);
        } else {
            ctx.in_place_lambdas.remove(&lambda_id);
        }
        if runs_in_place(ctx, &candidates, &effects, arg_idx) {
            ctx.in_place_closures.insert(lambda_id);
        } else {
            ctx.in_place_closures.remove(&lambda_id);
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

struct BoundContractCandidate<'db> {
    class_ty: Type<'db>,
    class: TypeId<'db>,
    is_private: bool,
    sig: Option<(super::candidate::Candidate<'db>, Vec<Type<'db>>)>,
    candidate: ContractCandidate<'db>,
}

fn class_extends<'db>(ctx: &InferenceContext<'db>, sub: Type<'db>, target: TypeId<'db>) -> bool {
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, sub)
        .iter()
        .any(|ty| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == target))
}

fn override_candidate_signature<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    class_ty: Type<'db>,
    whole: Type<'db>,
) -> Option<(super::candidate::Candidate<'db>, Vec<Type<'db>>)> {
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    let site = super::candidate::Site::Receiver(super::candidate::Receiver {
        ty: class_ty,
        whole,
        written: Some(whole),
    });
    let candidate = super::candidate::Candidate::of(ctx, &name, site)?;
    let erased = candidate
        .params
        .iter()
        .map(|&p| super::overload::erasure(ctx, p))
        .collect();
    Some((candidate, erased))
}

fn insert_bound_candidate<'db>(
    ctx: &InferenceContext<'db>,
    kept: &mut Vec<BoundContractCandidate<'db>>,
    entry: BoundContractCandidate<'db>,
) {
    if let Some((ref cand, ref erased)) = entry.sig {
        let overridden_by_existing = kept.iter().any(|prev| {
            !prev.is_private
                && prev.class != entry.class
                && class_extends(ctx, prev.class_ty, entry.class)
                && prev.sig.as_ref().is_some_and(|(pc, pe)| {
                    super::kotlin_call::same_override_parameters(ctx, (pc, pe), (cand, erased))
                })
        });
        if overridden_by_existing {
            return;
        }
        if !entry.is_private {
            kept.retain(|prev| {
                !(prev.class != entry.class
                    && class_extends(ctx, entry.class_ty, prev.class)
                    && prev.sig.as_ref().is_some_and(|(pc, pe)| {
                        super::kotlin_call::same_override_parameters(ctx, (cand, erased), (pc, pe))
                    }))
            });
        }
    }
    kept.push(entry);
}

#[derive(Clone, Copy)]
struct BoundClass<'db> {
    bound_ty: Type<'db>,
    class_ty: Type<'db>,
    class: TypeId<'db>,
    inherited: bool,
}

fn receiver_member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    recv_ty: Type<'db>,
    shape: &CallShape<'_>,
) -> Vec<ContractCandidate<'db>> {
    let name = Name::new(shape.method_name);
    let mut out = Vec::new();
    for bound_ty in super::receivers::member_classes(ctx, recv_ty) {
        let TypeKind::Applied { base, .. } = bound_ty.kind(ctx.db) else {
            continue;
        };
        let mut seen = FxHashSet::default();
        let mut classes = Vec::new();
        if seen.insert(*base) {
            classes.push(BoundClass {
                bound_ty,
                class_ty: bound_ty,
                class: *base,
                inherited: false,
            });
        }
        for supertype in
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, bound_ty).iter()
        {
            if let TypeKind::Applied { base: s_base, .. } = supertype.kind(ctx.db)
                && seen.insert(*s_base)
            {
                classes.push(BoundClass {
                    bound_ty,
                    class_ty: *supertype,
                    class: *s_base,
                    inherited: true,
                });
            }
        }
        // Walk the bound's hierarchy and drop only inherited members whose
        // override-equivalent signature is already declared by a closer
        // subclass, keeping inherited non-overridden overloads intact.
        let mut kept = Vec::new();
        for step in classes {
            collect_class_contract_candidates(ctx, step, &name, shape, &mut kept);
        }
        out.extend(kept.into_iter().map(|entry| entry.candidate));
    }
    out
}

fn collect_class_contract_candidates<'db>(
    ctx: &InferenceContext<'db>,
    step: BoundClass<'db>,
    name: &Name,
    shape: &CallShape<'_>,
    kept: &mut Vec<BoundContractCandidate<'db>>,
) {
    let BoundClass {
        bound_ty,
        class_ty,
        class,
        inherited,
    } = step;
    if vlie_hir::is_local_or_anonymous(ctx.db, class) {
        if let Some(methods) = vlie_hir::local_or_anon_methods(ctx.db, class) {
            for (member_index, f) in methods {
                if f.name.as_str() != shape.method_name {
                    continue;
                }
                if inherited && f.visibility == vlie_def::Visibility::Private {
                    continue;
                }
                if super::resolve::member_access_denied(ctx, class, f.visibility) {
                    continue;
                }
                if !receiver_allows(ReceiverRule::DirectMember, shape, f.receiver_type.is_some()) {
                    continue;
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
                if map_kotlin_call_args(
                    &kt_params,
                    shape.arg_count,
                    shape.arg_names,
                    shape.last_argument,
                )
                .is_some()
                {
                    let sig =
                        override_candidate_signature(ctx, class, member_index, class_ty, bound_ty);
                    insert_bound_candidate(
                        ctx,
                        kept,
                        BoundContractCandidate {
                            class_ty,
                            class,
                            is_private: f.visibility == vlie_def::Visibility::Private,
                            sig,
                            candidate: ContractCandidate::Opaque,
                        },
                    );
                }
            }
        }
        return;
    }
    let decl = ctx.type_decl(class);
    for m in decl
        .members_named_in(ctx.db, ctx.file_import_map.language, name)
        .iter()
    {
        if inherited && !vlie_resolve::is_inherited(ctx.db, class, m) {
            continue;
        }
        if super::resolve::member_access_denied(ctx, class, m.visibility) {
            continue;
        }
        if let Some(cand) =
            match_member_candidate(ctx, class, &decl, m, ReceiverRule::DirectMember, shape)
        {
            let sig = override_candidate_signature(ctx, class, m.member_index, class_ty, bound_ty);
            insert_bound_candidate(
                ctx,
                kept,
                BoundContractCandidate {
                    class_ty,
                    class,
                    is_private: m.visibility == vlie_def::Visibility::Private,
                    sig,
                    candidate: cand,
                },
            );
        }
    }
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
    candidate_effects: &[Option<Arc<[ContractEffect]>>],
    arg_idx: usize,
) -> bool {
    !candidates.is_empty()
        && candidates
            .iter()
            .zip(candidate_effects)
            .all(|(candidate, effects)| match candidate {
                ContractCandidate::Mapped {
                    source,
                    arg_to_param,
                    inlined_args,
                } => {
                    let Some(param_idx) = arg_to_param.get(arg_idx).copied().flatten() else {
                        return false;
                    };
                    if effects
                        .as_deref()
                        .is_some_and(|e| calls_in_place_for_param(e, param_idx).is_some())
                    {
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
    candidates: &[ContractCandidate<'db>],
    candidate_effects: &[Option<Arc<[ContractEffect]>>],
    arg_idx: usize,
) -> Option<InvocationKind> {
    let mut combined: Option<InvocationKind> = None;
    for (candidate, effects) in candidates.iter().zip(candidate_effects) {
        let ContractCandidate::Mapped { arg_to_param, .. } = candidate else {
            return None;
        };
        let param_idx = arg_to_param.get(arg_idx).copied().flatten()?;
        let kind = calls_in_place_for_param(effects.as_deref()?, param_idx)??;
        combined = Some(match (combined, kind) {
            (None | Some(InvocationKind::ExactlyOnce), kind) => kind,
            (Some(prev), InvocationKind::ExactlyOnce) => prev,
            (Some(prev), kind) if prev == kind => prev,
            _ => return None,
        });
    }
    combined
}

#[cfg(test)]
mod tests {
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;

    #[test]
    fn escaping_member_run_on_type_param_and_anonymous_object_not_marked_in_place() {
        let mut db = TestDb::new();
        db.add_kotlin("package kotlin\ninline fun <T, R> T.run(block: T.() -> R): R = block()");
        let (sf, _) = db.add_kotlin(
            r#"
            open class Box {
                fun run(block: () -> Unit) {}
            }
            class Plain
            fun <T : Box> onTypeParam(t: T, p: String?) {
                var x = p
                t.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            fun onAnonymous(p: String?) {
                val box = object {
                    fun run(block: () -> Unit) {}
                }
                var x = p
                box.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            fun onPlain(plain: Plain, p: String?) {
                var x = p
                plain.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let type_param_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let anon_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(3), 0);
        let plain_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(4), 0);

        let tp_res = crate::inference_cyclic(db, type_param_fn);
        assert!(
            tp_res.capture_in_place_closures().is_empty(),
            "escaping member `Box.run` on `<T : Box>` must not be marked in-place via `kotlin.run`"
        );
        let anon_res = crate::inference_cyclic(db, anon_fn);
        assert!(
            anon_res.capture_in_place_closures().is_empty(),
            "escaping member `run` on anonymous object must not be marked in-place via `kotlin.run`"
        );
        let plain_res = crate::inference_cyclic(db, plain_fn);
        assert!(
            !plain_res.capture_in_place_closures().is_empty(),
            "control: `Plain` has no member `run`, so `kotlin.run` must classify the lambda in-place"
        );
    }
}
