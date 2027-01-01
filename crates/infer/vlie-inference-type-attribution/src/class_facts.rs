// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The smart casts a class declared in a Kotlin body starts from.
//!
//! The members of an object literal or a local class are bodies of their
//! own, and the facts that hold where the class is declared hold in them
//! too. The declaring body records those facts by class, and each member's
//! body starts from them.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_hir_queries::{
    ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep, NarrowRoot, NarrowTarget, Narrowing,
    ParameterlessLambda,
};
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, LivePclaFrame};

use vlie_inference_context::expression_walk::Step;

/// Record the facts that hold where the body declares `class`, and what `it`
/// names there.
pub fn record<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    class: InnerClass,
) {
    ctx.refinements
        .record_point(vlie_hir_queries::flow::FlowPoint::Class(class));
    let visible_it = Walk::record_implicit_it_at_class(ctx, class);
    let mut facts = ctx.refinements.facts().collect();
    let mut aliases = ctx.refinements.value_aliases().into_vec();
    project_it(&mut facts, &mut aliases, visible_it);
    facts.retain(|(target, _)| {
        let Some(local) = target.root_local() else {
            return true;
        };
        // A reassignable receiver cannot preserve a fact about one of
        // its properties, even if its own type stays the same.
        matches!(target, NarrowTarget::Local(_))
            || !crate::member_type_projection::closure_reassigns(ctx, local)
    });
    if aliases.is_empty() {
        ctx.class_aliases.remove(&class);
    } else {
        ctx.class_aliases.insert(class, aliases.into_boxed_slice());
    }
    if facts.is_empty() {
        ctx.class_facts.remove(&class);
    } else {
        ctx.class_facts.insert(class, facts.into_boxed_slice());
    }
    attribute_postponed_members::<Walk>(ctx, class);
    // The creation's environment is recorded before its constructor runs.
    // Its in-place initializer then supplies a normal-continuation transfer.
    if ctx.stage == vlie_inference_context::InferenceStage::Types {
        return;
    }
    if let Some(flow) = ctx.captured_mutable_locals.initializer_flow(class) {
        let owner = ctx.func;
        let project = |target: &NarrowTarget<'db>| {
            target.map_root(|root| match root {
                NarrowRoot::Captured {
                    owner: captured,
                    binding,
                } if *captured == owner => Some(NarrowRoot::Local(*binding)),
                kept => Some(kept.clone()),
            })
        };
        for target in &flow.cleared {
            if let Some(target) = project(target) {
                ctx.refinements.clear_target(&target);
            }
        }
        for (place, representative) in &flow.aliases {
            if let (Some(place), Some(representative)) = (project(place), project(representative)) {
                ctx.refinements.alias(&place, &representative);
            }
        }
        for (target, fact) in &flow.facts {
            if let Some(target) = project(target) {
                ctx.refinements.narrow_target(&target, fact.clone());
            }
        }
    }
}

/// Attribute a class declared inside an open builder body while its lexical
/// receiver and captured locals still carry the enclosing variables.
/// The private child walk shares the pending constraints but does not
/// publish an inference result or its diagnostics. Its ordinary inference
/// query subsequently sees the parent's completed types.
fn attribute_postponed_members<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    class: InnerClass,
) {
    const MAX_LIVE_PCLA_DEPTH: usize = 32;
    if vlie_inference_context::utils::is_java(ctx)
        || ctx.live_pcla_ancestors.len() >= MAX_LIVE_PCLA_DEPTH
    {
        return;
    }
    if ctx.live_pcla_ancestors.is_empty() && !has_open_pcla_vars(ctx, class) {
        return;
    }
    let frame = live_frame(ctx, class);
    let captured = std::cell::RefCell::new(FxHashSet::default());
    let collect = |ty: Type<'db>| {
        let ty = ctx.pcla.substitute_fixed(ctx.db, ty);
        vlie_inference_context::utils::replace_infer_vars(ctx.db, ty, &|id, occurrence| {
            if matches!(
                occurrence.kind(ctx.db),
                TypeKind::InferVar {
                    flavour: InferVarFlavour::BuilderReceiver,
                    ..
                }
            ) {
                // The visitor may visit the same variable through several
                // lexical values.
                captured.borrow_mut().insert(id);
            }
            occurrence
        });
    };
    for frame in std::iter::once(&frame).chain(ctx.live_pcla_ancestors.values().map(Arc::as_ref)) {
        for &ty in frame.bindings.values() {
            collect(ty);
        }
        for receiver in frame.receivers.values() {
            collect(receiver.ty);
        }
        if let Some(params) = &frame.implicit_params {
            if let vlie_hir_queries::ImplicitParam::Typed(ty) = params.read {
                collect(ty);
            }
            for candidate in &params.calls {
                if let vlie_hir_queries::CapturedIt::Parameter {
                    param: vlie_hir_queries::ImplicitParam::Typed(ty),
                    ..
                } = candidate
                {
                    collect(*ty);
                }
            }
        }
    }
    let captured = captured.into_inner();
    if captured.is_empty() {
        return;
    }
    let captured: Vec<InferVarId> = captured.into_iter().collect();
    let hir = Arc::clone(&ctx.bwsm);
    let (bodies, methods, declaration) = match class {
        InnerClass::Local(index) => {
            let Some(info) = hir.body.local_classes.get(index as usize) else {
                return;
            };
            (
                &info.bodies,
                &info.methods,
                info.declaration_site.range_in_body(),
            )
        }
        InnerClass::Anonymous(index) => {
            let Some(info) = hir.body.anonymous_classes.get(index as usize) else {
                return;
            };
            let Some(site) = &info.declaration_site else {
                return;
            };
            (&info.bodies, &info.methods, site.range_in_body())
        }
    };
    let mut members: Vec<_> = bodies.sites_at(methods, 0.into()).collect();
    members.sort_by_key(|(_, range)| range.start());
    let mut seen = FxHashSet::default();
    let frame = Arc::new(frame);
    for (member, _) in members {
        ctx.db.unwind_if_revision_cancelled();
        if member == InnerMember::Annotations || !seen.insert(member) {
            continue;
        }
        let func = ctx.func.child(ctx.db, InnerStep { class, member });
        let body = vlie_hir_queries::function_body(ctx.db, func);
        if body.body.body_expr.is_none() {
            continue;
        }
        let mut child = InferenceContext::new(ctx.db, func, body, Arc::clone(&ctx.file_import_map));
        child.changed_signatures = ctx.changed_signatures.clone();
        child.live_pcla_ancestors = ctx.live_pcla_ancestors.clone();
        child
            .live_pcla_ancestors
            .insert(ctx.func, Arc::clone(&frame));
        child.pcla = ctx.pcla.fork_body(func, child.bwsm.body.exprs.len());
        Walk::walk_body(&mut child);
        for (id, ty) in ctx
            .pcla
            .merge_body(ctx.db, child.pcla, &captured, declaration)
        {
            vlie_inference_context::pcla::fix_implicit_receivers(ctx, id, ty);
        }
    }
}

/// Fast check for whether the current body has any lexical value that might
/// carry an open PCLA variable, avoiding constructing a [`LivePclaFrame`] for
/// non-PCLA bodies.
fn has_open_pcla_vars<'db>(ctx: &InferenceContext<'db>, class: InnerClass) -> bool {
    let db = ctx.db;
    if ctx
        .lambda_receiver_scopes
        .values()
        .any(|literal| literal.ty.has_infer_var(db))
    {
        return true;
    }
    if let Some(params) = ctx.class_implicit_params.get(&class) {
        if let vlie_hir_queries::ImplicitParam::Typed(ty) = params.read
            && ty.has_infer_var(db)
        {
            return true;
        }
        if params.calls.iter().any(|candidate| {
            matches!(
                candidate,
                vlie_hir_queries::CapturedIt::Parameter {
                    param: vlie_hir_queries::ImplicitParam::Typed(ty),
                    ..
                } if ty.has_infer_var(db)
            )
        }) {
            return true;
        }
    }
    ctx.binding_types.values().any(|ty| {
        ctx.table
            .peek_resolved(ty, db)
            .is_some_and(|resolved| resolved.has_infer_var(db))
    })
}

/// Owned facts used only by the live child pass, with existing fixed
/// substitutions applied and remaining open variables preserved.
fn live_frame<'db>(ctx: &mut InferenceContext<'db>, class: InnerClass) -> LivePclaFrame<'db> {
    let bindings = ctx
        .binding_types
        .iter()
        .map(|(&binding, ty)| {
            let ty = ctx.table.resolve_completely(ty.clone(), None, ctx.db);
            (binding, ctx.pcla.substitute_fixed(ctx.db, ty))
        })
        .collect();
    let receivers = ctx
        .lambda_receiver_scopes
        .iter()
        .map(|(&scope, literal)| {
            let ty = ctx.pcla.substitute_fixed(ctx.db, literal.ty);
            let label = match ctx.bwsm.body.exprs[literal.lambda] {
                vlie_hir_queries::Expr::Lambda {
                    label: Some(written),
                    ..
                } => Some(ctx.bwsm.body.labels[written].name.clone()),
                _ => ctx.implicit_lambda_labels.get(&literal.lambda).cloned(),
            };
            (scope, vlie_hir_queries::LambdaReceiverEntry { ty, label })
        })
        .collect();
    LivePclaFrame {
        bindings,
        receivers,
        class,
        facts: ctx.class_facts.get(&class).cloned().unwrap_or_default(),
        aliases: ctx.class_aliases.get(&class).cloned().unwrap_or_default(),
        implicit_params: ctx.class_implicit_params.get(&class).cloned(),
    }
}

/// Project a lambda's implicit parameter onto the `it` visible inside the
/// new class. Its expression indices belong to the declaring body, so the
/// visible parameter becomes `Enclosing`. An outer, shadowed parameter
/// has no name in the member body; its surviving copies still hold one
/// value and can keep the facts under their oldest copy.
fn project_it<'db>(
    facts: &mut Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
    aliases: &mut Vec<(NarrowTarget<'db>, NarrowTarget<'db>)>,
    visible: Option<ParameterlessLambda<'db>>,
) {
    let parameter = |target: &NarrowTarget<'db>| match target {
        NarrowTarget::ImplicitIt(it) => Some(*it),
        NarrowTarget::Qualified { root, .. } => match root.as_ref() {
            NarrowRoot::ImplicitIt(it) => Some(*it),
            _ => None,
        },
        _ => None,
    };
    let mut hidden: Vec<(NarrowTarget<'db>, NarrowTarget<'db>)> = Vec::new();
    let mut ordered: Vec<_> = aliases.iter().collect();
    ordered.sort_by_key(|(_, representative)| representative.path_len());
    for (copy, representative) in ordered {
        if parameter(representative).is_some_and(|it| Some(it) != visible)
            && parameter(copy).is_none()
            && !hidden.iter().any(|(old, _)| representative.is_within(old))
        {
            hidden.push((representative.clone(), copy.clone()));
        }
    }
    let map = |target: &NarrowTarget<'db>| match parameter(target) {
        None => Some(target.clone()),
        Some(it) if Some(it) == visible => {
            target.map_root(|_| Some(NarrowRoot::ImplicitIt(ParameterlessLambda::Enclosing)))
        }
        Some(_) => hidden
            .iter()
            .filter(|(old, _)| target.is_within(old))
            .max_by_key(|(old, _)| old.path_len())
            .and_then(|(old, new)| target.replace_prefix(old, new.clone())),
    };
    facts.retain_mut(|(target, _)| {
        let Some(mapped) = map(target) else {
            return false;
        };
        *target = mapped;
        true
    });
    aliases.retain_mut(|(place, representative)| {
        let (Some(new_place), Some(new_representative)) = (map(place), map(representative)) else {
            return false;
        };
        *place = new_place;
        *representative = new_representative;
        place != representative
    });
}

/// Start the body under inference from the facts recorded for the classes
/// it is a member of, the outermost first, and from what `it` names around
/// the innermost.
pub fn assume<'db>(ctx: &mut InferenceContext<'db>) {
    let mut facts = Vec::new();
    let mut inner = ctx.func;
    while let Some(site) = vlie_name_resolution::capture_site(ctx.db, inner) {
        if let Some(frame) = ctx.live_pcla_ancestors.get(&site.owner) {
            if frame.class == site.class {
                if inner == ctx.func
                    && let Some(params) = &frame.implicit_params
                {
                    ctx.enclosing_it = params.read;
                    ctx.enclosing_it_calls = params.calls.clone();
                }
                let visible = (inner == ctx.func).then_some(ParameterlessLambda::Enclosing);
                let mut class_facts = frame.facts.to_vec();
                let mut aliases = frame.aliases.to_vec();
                project_it(&mut class_facts, &mut aliases, visible);
                facts.push((site.owner, class_facts, aliases));
            }
            inner = site.owner;
            continue;
        }
        let declaring = ctx.enclosing_inference(site.owner);
        ctx.enclosing_has_captures |= declaring.has_capture_candidates();
        if ctx.stage != vlie_inference_context::InferenceStage::Types
            && declaring.has_capture_candidates()
        {
            let captures = if let Some(environment) = ctx.enclosing_overrides.get(&site.owner) {
                environment.captures.clone()
            } else {
                vlie_inference_context::refinements::completed_capture_relation(ctx.db, site.owner)
            };
            ctx.enclosing_captures.insert(site.owner, captures);
        }
        if inner == ctx.func
            && let Some(params) = declaring.class_implicit_params(site.class)
        {
            ctx.enclosing_it = params.read;
            ctx.enclosing_it_calls = params.calls.clone();
        }
        let visible = (inner == ctx.func).then_some(ParameterlessLambda::Enclosing);
        let mut class_facts = declaring.class_facts(site.class).to_vec();
        let mut aliases = declaring.class_aliases(site.class).to_vec();
        project_it(&mut class_facts, &mut aliases, visible);
        facts.push((site.owner, class_facts, aliases));
        inner = site.owner;
    }
    for (owner, facts, aliases) in facts.into_iter().rev() {
        let captured = |target: &NarrowTarget<'db>| {
            target.map_root(|root| match root {
                NarrowRoot::Local(binding) => Some(NarrowRoot::Captured {
                    owner,
                    binding: *binding,
                }),
                kept => Some(kept.clone()),
            })
        };
        for (place, representative) in aliases {
            if let (Some(place), Some(representative)) =
                (captured(&place), captured(&representative))
            {
                ctx.refinements.alias(&place, &representative);
            }
        }
        for (target, fact) in facts {
            if let Some(target) = captured(&target) {
                ctx.refinements.narrow_target(&target, fact);
            }
        }
    }
    ctx.remember_initializer_entry();
}

/// The type the local `binding` of `owner` has before any smart cast.
pub fn captured_declared_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<Type<'db>> {
    if let Some(frame) = ctx.live_pcla_ancestors.get(&owner) {
        return frame.bindings.get(&binding).copied();
    }
    ctx.enclosing_inference(owner)
        .binding_types
        .get(binding)
        .copied()
}

/// The type a read of the local `binding` of `owner`, a body around the
/// class the body under inference is a member of, has here. The declaring
/// body types the local, and its binding id means nothing here.
pub fn captured_local_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<InferTy<'db>> {
    let declared = captured_declared_type(ctx, owner, binding)?;
    let target = NarrowTarget::Captured { owner, binding };
    Some(InferTy::Resolved(
        ctx.refinements
            .narrowed_type_target(&target, declared, ctx.db),
    ))
}

/// The local classes the Kotlin block `block` declares, each with the number
/// of the block's statements before it.
fn declared_in_block<'db>(
    ctx: &InferenceContext<'db>,
    block: ExprId<'db>,
    stmts: &[vlie_hir_queries::StmtId<'db>],
) -> Vec<(usize, InnerClass)> {
    if ctx.bwsm.body.local_classes.is_empty() || vlie_inference_context::utils::is_java(ctx) {
        return Vec::new();
    }
    let range = ctx.expr_range(block);
    let mut declared: Vec<_> = (0u32..)
        .zip(ctx.kotlin_sites().local_class_scopes())
        .filter_map(|(index, site)| {
            let site = site.filter(|site| site.block_in_body() == range)?;
            let before = stmts
                .iter()
                .take_while(|&&stmt| {
                    ctx.stmt_position(stmt)
                        .is_none_or(|at| at < site.declared_in_body().start())
                })
                .count();
            Some((before, InnerClass::Local(index)))
        })
        .collect();
    declared.sort_by_key(|(before, _)| *before);
    declared
}

/// Schedule the statements of a block, and each local class it declares
/// where the class is declared.
pub fn schedule_statements<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    block: ExprId<'db>,
    stmts: &[vlie_hir_queries::StmtId<'db>],
) {
    let mut classes = declared_in_block(ctx, block, stmts);
    for (index, &stmt) in stmts.iter().enumerate().rev() {
        while let Some((_, class)) = classes.pop_if(|(before, _)| *before > index) {
            stack.push(Step::DeclareClass(class));
        }
        vlie_inference_context::expression_walk::sched_stmt(stack, stmt);
    }
    for (_, class) in classes.into_iter().rev() {
        stack.push(Step::DeclareClass(class));
    }
}
