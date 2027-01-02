// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `returns(...) implies` contract application at call sites.
//!
//! Translates normalized [`vlie_declaration_types::ContractEffect::ReturnsImplies`] effects
//! into narrowings on normal return (applied immediately to `ctx.refinements`)
//! or on conditional return values (`true`, `false`, `null`, non-null, stored
//! in `ctx.call_contract_narrowings`).

use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_core::FileId;
use vlie_declaration_types::{
    ContractCond, ContractEffect, ContractParam, ContractReturn, ItemLoc, MemberDeclKind,
};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::{Item, TypeRef, map_kotlin_call_args};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::{
    CallContractNarrowings, InferenceContext, substitute_owner_type_params,
};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};

use vlie_inference_contract_attribution_kotlin::contracts::{ContractSource, contract_effects};

/// Apply any `returns(...) implies` contract effects of the selected callee of
/// `expr_id`: unconditional `returns()` effects narrow `ctx.refinements`
/// immediately, while conditional `returns(true | false | null)` and
/// `returnsNotNull()` effects are stored in `ctx.call_contract_narrowings` for
/// branch, logical, null-check, safe-call, Elvis, and `when` consumers.
pub fn apply_return_contracts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
    type_args: &[TypeRef],
) {
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let Some(source) = selected_contract_source(ctx, expr_id) else {
        return;
    };
    let effects = contract_effects(ctx, &source);
    if !effects
        .iter()
        .any(|e| matches!(e, ContractEffect::ReturnsImplies { .. }))
    {
        return;
    }

    let arg_names = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call { arg_names, .. } => arg_names.clone(),
        _ => return,
    };
    let Some(kt_params) = contract_source_value_params(ctx, &source) else {
        return;
    };
    let last_argument = vlie_inference_receiver_lookup::call_site::last_argument_of(ctx, expr_id);
    let Some(arg_to_param) =
        map_kotlin_call_args(&kt_params, args.len(), &arg_names, last_argument)
    else {
        return;
    };
    let mut param_to_arg = vec![None; kt_params.len()];
    for (&argument, slot) in args.iter().zip(arg_to_param) {
        if let Some(param_idx) = slot {
            param_to_arg[param_idx] = Some(argument);
        }
    }

    apply_effects::<Walk>(
        ctx,
        expr_id,
        &source,
        receiver,
        &param_to_arg,
        type_args,
        &effects,
    );
}

/// Apply the selected property's getter (a read has no value arguments).
pub fn apply_getter_contracts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    source: ContractSource<'db>,
) {
    ctx.call_contract_narrowings.remove(&expr);
    if ctx.is_assignment_target(expr) {
        return;
    }
    let effects = contract_effects(ctx, &source);
    apply_effects::<Walk>(ctx, expr, &source, Some(receiver_expr), &[], &[], &effects);
}

fn apply_effects<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
    receiver: Option<ExprId<'db>>,
    param_to_arg: &[Option<ExprId<'db>>],
    type_args: &[TypeRef],
    effects: &[ContractEffect],
) {
    let mut conditional = CallContractNarrowings::default();
    let mut normal = Vec::new();
    for effect in effects.iter() {
        let ContractEffect::ReturnsImplies {
            outcome,
            conclusion,
        } = effect
        else {
            continue;
        };
        let facts = eval_contract_cond::<Walk>(
            ctx,
            expr_id,
            source,
            receiver,
            param_to_arg,
            type_args,
            conclusion,
        );
        match outcome {
            ContractReturn::Normal => normal.extend(facts),
            ContractReturn::True => conditional.on_true.extend(facts),
            ContractReturn::False => conditional.on_false.extend(facts),
            ContractReturn::Null => conditional.on_null.extend(facts),
            ContractReturn::NotNull => conditional.on_not_null.extend(facts),
        }
    }
    for (target, narrowing) in normal {
        ctx.refinements.narrow_target(&target, narrowing);
    }
    if !conditional.is_empty() {
        ctx.call_contract_narrowings.insert(expr_id, conditional);
    }
}

fn selected_contract_source<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ContractSource<'db>> {
    if let Some((owner, member_index)) = ctx
        .in_progress
        .call_resolutions
        .get(expr_id)
        .copied()
        .flatten()
    {
        return Some(ContractSource::Member {
            owner,
            member_index,
        });
    }
    match ctx.in_progress.path_resolutions.get(expr_id)? {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some(ContractSource::Member {
            owner: *owner,
            member_index: *member_index,
        }),
        ResolvedName::TopLevelFn { file, item_index } => Some(ContractSource::TopLevel {
            file: *file,
            item_index: *item_index,
        }),
        _ => None,
    }
}

fn contract_source_value_params<'db>(
    ctx: &InferenceContext<'db>,
    source: &ContractSource<'db>,
) -> Option<Vec<KotlinValueParam>> {
    match *source {
        ContractSource::Getter { .. } => Some(Vec::new()),
        ContractSource::Member {
            owner,
            member_index,
        } => {
            let decl = ctx.type_decl(owner);
            if let Some(params) = decl.member_kotlin_value_params(ctx.db, member_index) {
                return Some(params);
            }
            if decl.is_source_facade() {
                let (file, loc, _) = decl.source_block_function_address(member_index)?;
                let sf = ctx.db.lookup_file(file)?;
                let Item::Function(f) = ctx.declarations(sf).items.get(loc.top_level as usize)?
                else {
                    return None;
                };
                return Some(
                    f.params
                        .iter()
                        .map(|p| KotlinValueParam {
                            name: SmolStr::new(p.name.as_str()),
                            has_default: p.has_default(),
                            is_vararg: p.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
                        })
                        .collect(),
                );
            }
            let member = decl.member(ctx.db, member_index)?;
            let MemberDeclKind::Method { params, .. } = &member.kind else {
                return None;
            };
            Some(
                params
                    .iter()
                    .map(|p| KotlinValueParam {
                        name: SmolStr::new(p.name.as_str()),
                        has_default: p.has_default,
                        is_vararg: p.is_vararg,
                    })
                    .collect(),
            )
        }
        ContractSource::TopLevel { file, item_index } => {
            let sf = ctx.db.lookup_file(file)?;
            let Item::Function(f) = ctx.declarations(sf).items.get(item_index as usize)? else {
                return None;
            };
            Some(
                f.params
                    .iter()
                    .map(|p| KotlinValueParam {
                        name: SmolStr::new(p.name.as_str()),
                        has_default: p.has_default(),
                        is_vararg: p.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
                    })
                    .collect(),
            )
        }
    }
}

fn eval_contract_cond<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
    receiver: Option<ExprId<'db>>,
    param_to_arg: &[Option<ExprId<'db>>],
    type_args: &[TypeRef],
    conclusion: &ContractCond,
) -> Vec<(NarrowTarget<'db>, Narrowing<'db>)> {
    let mut worklist: Vec<(&ContractCond, bool)> = vec![(conclusion, true)];
    let mut out = Vec::new();
    while let Some((cond, holds)) = worklist.pop() {
        match cond {
            ContractCond::Not(inner) => worklist.push((inner, !holds)),
            ContractCond::And(ops) if holds => {
                for op in ops.iter().rev() {
                    worklist.push((op, true));
                }
            }
            ContractCond::Or(ops) if !holds => {
                for op in ops.iter().rev() {
                    worklist.push((op, false));
                }
            }
            ContractCond::And(_) | ContractCond::Or(_) => {}
            ContractCond::IsNull { param, negated } => {
                let is_null = holds ^ *negated;
                if let Some(arg_expr) = param_expr(*param, receiver, param_to_arg) {
                    if is_null {
                        if let Some(target) =
                            vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<Walk>(
                                ctx,
                                vlie_inference_flow_facts::place_read(&ctx.bwsm.body, arg_expr),
                            )
                        {
                            if let Some(imp) = ctx.refinements.implications_for(&target) {
                                out.extend(imp.on_null.iter().cloned());
                            }
                            out.push((target, Narrowing::Null));
                        }
                        if let Some(facts) = ctx.call_contract_narrowings.get(&arg_expr) {
                            out.extend(facts.on_null.iter().cloned());
                        }
                    } else {
                        out.extend(crate::refinements_facts::non_null_facts::<Walk>(
                            ctx, arg_expr,
                        ));
                    }
                } else if *param == ContractParam::Receiver
                    && let Some((target, _)) = implicit_receiver_target(ctx, expr_id, source)
                {
                    out.push((
                        target,
                        if is_null {
                            Narrowing::Null
                        } else {
                            Narrowing::NotNull
                        },
                    ));
                }
            }
            ContractCond::IsType {
                param,
                target_type,
                negated,
            } => {
                let (arg_expr, implicit_target) =
                    if let Some(arg_expr) = param_expr(*param, receiver, param_to_arg) {
                        (Some(arg_expr), None)
                    } else if *param == ContractParam::Receiver {
                        let Some(implicit) = implicit_receiver_target(ctx, expr_id, source) else {
                            continue;
                        };
                        (None, Some(implicit))
                    } else {
                        continue;
                    };
                let Some(ty) =
                    resolve_contract_type(ctx, expr_id, source, receiver, type_args, target_type)
                else {
                    continue;
                };
                let is_type = holds ^ *negated;
                if let Some(arg_expr) = arg_expr {
                    let ty = vlie_inference_type_lookup::bare_type::complete(
                        ctx,
                        &ctx.expr_ty(arg_expr),
                        ty,
                    );
                    if is_type {
                        out.extend(crate::refinements_facts::type_facts::<Walk>(
                            ctx, arg_expr, ty,
                        ));
                    } else if let Some(target) =
                        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<
                            Walk,
                        >(
                            ctx,
                            vlie_inference_flow_facts::place_read(&ctx.bwsm.body, arg_expr),
                        )
                    {
                        out.push((target, Narrowing::IsNotType(ty)));
                    }
                } else if let Some((target, recv_ty)) = implicit_target {
                    let ty = vlie_inference_type_lookup::bare_type::complete(
                        ctx,
                        &InferTy::Resolved(recv_ty),
                        ty,
                    );
                    out.push((
                        target,
                        if is_type {
                            Narrowing::IsType(ty)
                        } else {
                            Narrowing::IsNotType(ty)
                        },
                    ));
                }
            }
            ContractCond::BoolParam(param) => {
                let Some(arg_expr) = param_expr(*param, receiver, param_to_arg) else {
                    continue;
                };
                let (pos, neg) =
                    vlie_inference_type_attribution::operand_attribution::narrowings_of::<Walk>(
                        ctx, arg_expr,
                    );
                out.extend(if holds { pos } else { neg });
            }
        }
    }
    out
}

fn param_expr<'db>(
    param: ContractParam,
    receiver: Option<ExprId<'db>>,
    param_to_arg: &[Option<ExprId<'db>>],
) -> Option<ExprId<'db>> {
    match param {
        ContractParam::Receiver => receiver,
        ContractParam::Value(idx) => param_to_arg.get(idx).copied().flatten(),
    }
}

fn contract_source_name<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
) -> ResolvedName<'db> {
    match *source {
        ContractSource::Member {
            owner,
            member_index,
        }
        | ContractSource::Getter {
            owner,
            member_index,
            ..
        } => match ctx.in_progress.path_resolutions.get(expr_id) {
            Some(resolved @ ResolvedName::Extension { .. }) => resolved.clone(),
            _ => ResolvedName::Member {
                owner,
                member_index,
            },
        },
        ContractSource::TopLevel { file, item_index } => {
            ResolvedName::TopLevelFn { file, item_index }
        }
    }
}

/// Narrow target and type for an implicit `this` receiver when a contract
/// references `ContractParam::Receiver` at a receiverless call site.
fn implicit_receiver_target<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
) -> Option<(NarrowTarget<'db>, Type<'db>)> {
    let resolved = contract_source_name(ctx, expr_id, source);
    let recv_ty =
        vlie_inference_candidate_preparation::bare_call_receiver_selection::implicit_receiver_of(
            ctx, expr_id, &resolved,
        )
        .or_else(|| {
            ctx.in_progress
                .dispatch_receiver_types
                .get(&expr_id)
                .copied()
        })?;
    let recv =
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(ctx, expr_id)
            .into_iter()
            .find(|r| r.ty == recv_ty)?;
    let target = ctx
        .refinements
        .representative(&NarrowTarget::Receiver(recv.id));
    Some((target, recv.ty))
}

/// Substitute class and enclosing-class type parameters on `ty` from
/// `receiver` and reject any uninstantiated non-rigid class type parameter
/// that would otherwise leak into body refinements.
fn substitute_class_and_check_leaks<'db>(
    ctx: &InferenceContext<'db>,
    mut ty: Type<'db>,
    class: TypeId<'db>,
    receiver: Option<Type<'db>>,
) -> Option<Type<'db>> {
    if let Some(recv_ty) = receiver {
        if ty.has_type_param(ctx.db)
            && let Some(owner_args) = receiver_args_for_owner(ctx, recv_ty, class)
        {
            ty = substitute_owner_type_params(ctx.db, class, ty, &owner_args, None);
        }
        if ty.has_type_param(ctx.db) {
            ty = vlie_inference_type_lookup::body_scope_type_lookup::EnclosingTypes::of(
                ctx, class, recv_ty,
            )
            .substitute(ctx.db, ty);
        }
    }
    if ty.has_type_param(ctx.db) {
        let rigid =
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx);
        if std::iter::successors(Some(class), |owner| {
            vlie_declaration_index::enclosing_class_type_id_in(ctx.db, ctx.view, *owner)
        })
        .any(|owner| !rigid.contains(&owner) && ty.mentions_type_param_of(ctx.db, owner))
        {
            return None;
        }
    }
    Some(ty)
}

/// Resolve an `IsType` target `TypeRef` in the callee's declaration scope and
/// substitute the call's method and owner class type arguments.
fn resolve_contract_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
    receiver: Option<ExprId<'db>>,
    explicit_type_args: &[TypeRef],
    target_type: &TypeRef,
) -> Option<Type<'db>> {
    let (mut ty, method_tp_owner, class_owner) = match *source {
        ContractSource::Getter {
            owner,
            member_index,
            receiver,
            dispatch,
        } => {
            return resolve_getter_contract_type(
                ctx,
                owner,
                member_index,
                receiver,
                dispatch,
                target_type,
            );
        }
        ContractSource::TopLevel { file, item_index } => {
            resolve_top_level_contract_type(ctx, file, item_index, target_type)?
        }
        ContractSource::Member {
            owner,
            member_index,
        } => {
            let decl = ctx.type_decl(owner);
            if decl.is_source_facade() {
                let (file, loc, _) = decl.source_block_function_address(member_index)?;
                resolve_top_level_contract_type(ctx, file, loc.top_level, target_type)?
            } else {
                let ty = vlie_type_relations::member_parameters::resolve_kotlin_member_type_ref(
                    ctx.db,
                    ctx.fim(),
                    owner,
                    member_index,
                    target_type,
                )?;
                let method_owner = vlie_hir_queries::method_type_param_owner(
                    ctx.db,
                    ctx.file,
                    owner,
                    member_index,
                );
                (ty, method_owner, Some(owner))
            }
        }
    };

    if ty.has_type_param(ctx.db)
        && let Some((solved_owner, solved_args)) = ctx.in_progress.method_type_args.get(&expr_id)
    {
        ty = substitute_owner_type_params(ctx.db, *solved_owner, ty, solved_args, None);
    }
    if ty.has_type_param(ctx.db)
        && !explicit_type_args.is_empty()
        && let Some(method_owner) = method_tp_owner
    {
        let explicit = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            explicit_type_args,
            ctx.expr_position(expr_id),
        );
        ty = substitute_owner_type_params(ctx.db, method_owner, ty, &explicit, None);
    }
    if let Some(owner) = class_owner {
        let recv_ty = ty
            .has_type_param(ctx.db)
            .then(|| call_receiver_type(ctx, expr_id, source, owner, receiver))
            .flatten();
        ty = substitute_class_and_check_leaks(ctx, ty, owner, recv_ty)?;
    }

    if vlie_inference_constraints::contains_unresolved_type(ctx.db, ty) {
        return None;
    }
    if let Some(method_owner) = method_tp_owner
        && ty.mentions_type_param_of(ctx.db, method_owner)
    {
        return None;
    }
    Some(ty)
}

/// Resolve a property getter's type reference in the property's declaration,
/// then substitute exactly the extension and dispatch receiver arguments.
fn resolve_getter_contract_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver: Type<'db>,
    dispatch: Option<Type<'db>>,
    target_type: &TypeRef,
) -> Option<Type<'db>> {
    let decl = ctx.type_decl(owner);
    let source = vlie_inference_overload_applicability::source_extension_property::source_property(
        ctx,
        owner,
        member_index,
    );
    let (own, params, imports) = if let Some((file, loc, index, property)) = source {
        let own = (!property.type_params.is_empty()).then(|| {
            vlie_declaration_index::source_method_type_param_owner(
                ctx.db,
                file.file_id(ctx.db),
                &loc,
                index,
                property.name.as_str(),
            )
        });
        let params: Vec<_> = property
            .type_params
            .iter()
            .map(|p| p.name.to_string())
            .collect();
        (
            own,
            params,
            Some(vlie_name_resolution::file_import_map(ctx.db, file)),
        )
    } else {
        let params: Vec<_> = decl
            .kotlin_type_parameters(member_index)?
            .into_iter()
            .map(|p| p.name.to_string())
            .collect();
        let own = if params.is_empty() {
            None
        } else {
            Some(vlie_hir_queries::method_type_param_owner(
                ctx.db,
                ctx.file,
                owner,
                member_index,
            )?)
        };
        (own, params, None)
    };
    let class = (!decl.is_kotlin_file_facade(ctx.db)).then_some(owner);
    let names: Vec<_> = params
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i as u16))
        .collect();
    let class_params = class
        .map(|class| vlie_hir_queries::class_type_params(ctx.db, ctx.view, class))
        .unwrap_or_default();
    let class_names: Vec<_> = class_params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i as u16))
        .collect();
    let enclosing = class.map(|class| (class_names.as_slice(), class));
    let (tp_names, tp_owner) = match own {
        Some(own) => (names.as_slice(), own),
        None => (&[][..], owner),
    };
    let mut ty = match imports.as_deref() {
        Some(imports) => vlie_inference_context::context::resolve_type_ref_with_type_params(
            ctx.db,
            imports,
            target_type,
            tp_names,
            tp_owner,
            enclosing,
        ),
        None => vlie_inference_context::context::resolve_classfile_type_ref(
            ctx.db,
            ctx.view,
            target_type,
            tp_names,
            tp_owner,
            enclosing,
        ),
    };
    ty = vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, ty);
    if let Some(own) = own
        && !names.is_empty()
        && ty.mentions_type_param_of(ctx.db, own)
    {
        let name = ResolvedName::Member {
            owner,
            member_index,
        };
        let candidate =
            vlie_inference_context::state::Candidate::extension_property(ctx, &name, dispatch)?;
        let solved =
            vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution(
                ctx, &candidate, receiver,
            )?;
        ty = substitute_owner_type_params(ctx.db, own, ty, &solved, None);
    }
    let receiver = dispatch.unwrap_or(receiver);
    if let Some(class) = class {
        ty = substitute_class_and_check_leaks(ctx, ty, class, Some(receiver))?;
    }
    (!vlie_inference_constraints::contains_unresolved_type(ctx.db, ty)
        && own.is_none_or(|own| !ty.mentions_type_param_of(ctx.db, own)))
    .then_some(ty)
}

fn resolve_top_level_contract_type<'db>(
    ctx: &InferenceContext<'db>,
    file: FileId,
    item_index: u32,
    target_type: &TypeRef,
) -> Option<(Type<'db>, Option<TypeId<'db>>, Option<TypeId<'db>>)> {
    let sf = ctx.db.lookup_file(file)?;
    let Item::Function(f) = ctx.declarations(sf).items.get(item_index as usize)? else {
        return None;
    };
    let callee_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
    let method_owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        file,
        &ItemLoc::top_level(item_index),
        0,
        f.name.as_str(),
    );
    let tp_names: Vec<(&str, u16)> = f
        .type_params
        .iter()
        .enumerate()
        .map(|(i, tp)| (tp.name.as_str(), i as u16))
        .collect();
    let ty = vlie_inference_context::context::resolve_type_ref_with_type_params(
        ctx.db,
        &callee_fim,
        target_type,
        &tp_names,
        method_owner,
        None,
    );
    Some((ty, Some(method_owner), None))
}

/// Class parameters come from the selected dispatch receiver. The written
/// receiver of a member extension belongs to the extension itself.
fn call_receiver_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: &ContractSource<'db>,
    owner: TypeId<'db>,
    receiver: Option<ExprId<'db>>,
) -> Option<Type<'db>> {
    if let Some(dispatch) = ctx
        .in_progress
        .dispatch_receiver_types
        .get(&expr_id)
        .copied()
        && !vlie_inference_constraints::contains_unresolved_type(ctx.db, dispatch)
    {
        return Some(dispatch);
    }
    let name = contract_source_name(ctx, expr_id, source);
    if let Some(recv) = receiver
        && !vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, &name)
    {
        let ty = ctx.expr_ty(recv);
        match ctx.table.shallow_resolve(ty) {
            InferTy::Resolved(t)
                if !vlie_inference_constraints::contains_unresolved_type(ctx.db, t) =>
            {
                Some(t)
            }
            _ => None,
        }
    } else {
        vlie_inference_type_attribution::invocation_types::implicit_dispatch_receiver_for(
            ctx, expr_id, owner,
        )
    }
}

fn receiver_args_for_owner<'db>(
    ctx: &InferenceContext<'db>,
    recv_ty: Type<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    if let TypeKind::Applied { base, args, .. } = recv_ty.kind(ctx.db)
        && *base == owner
        && !args.is_empty()
    {
        return Some(vlie_inference_context::context::type_args_as_types(
            ctx.db, owner, args,
        ));
    }
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, recv_ty);
    supertypes.iter().find_map(|sup| {
        if let TypeKind::Applied { base, args, .. } = sup.kind(ctx.db)
            && *base == owner
            && !args.is_empty()
        {
            Some(vlie_inference_context::context::type_args_as_types(
                ctx.db, owner, args,
            ))
        } else {
            None
        }
    })
}
