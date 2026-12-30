// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The smart casts a class declared in a Kotlin body starts from.
//!
//! The members of an object literal or a local class are bodies of their
//! own, and the facts that hold where the class is declared hold in them
//! too. The declaring body records those facts by class, and each member's
//! body starts from them.

use vlie_hir::{ExprId, FunctionLoc, InnerClass, NarrowRoot, NarrowTarget};
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;

use super::drive::Step;

/// Record the facts that hold where the body declares `class`, and what `it`
/// names there.
pub(super) fn record<'db>(ctx: &mut InferenceContext<'db>, class: InnerClass) {
    ctx.refinements
        .record_point(vlie_hir::flow::FlowPoint::Class(class));
    super::implicit_it::record_at_class(ctx, class);
    let facts: Vec<_> = ctx
        .refinements
        .facts()
        .filter(|(target, _)| {
            let Some(local) = target.root_local() else {
                return true;
            };
            // A reassignable receiver cannot preserve a fact about one of
            // its properties, even if its own type stays the same.
            matches!(target, NarrowTarget::Local(_))
                || !super::resolve::closure_reassigns(ctx, local)
        })
        .collect();
    let aliases = ctx.refinements.value_aliases();
    if !aliases.is_empty() {
        ctx.class_aliases.insert(class, aliases);
    }
    if !facts.is_empty() {
        ctx.class_facts.insert(class, facts.into_boxed_slice());
    }
}

/// Start the body under inference from the facts recorded for the classes
/// it is a member of, the outermost first, and from what `it` names around
/// the innermost.
pub(super) fn assume<'db>(ctx: &mut InferenceContext<'db>) {
    let mut facts = Vec::new();
    let mut inner = ctx.func;
    while let Some(site) = vlie_resolve::capture_site(ctx.db, inner) {
        let declaring = ctx.enclosing_inference(site.owner);
        ctx.enclosing_has_captures |= declaring.has_capture_candidates();
        if ctx.stage != crate::InferenceStage::Types && declaring.has_capture_candidates() {
            let captures = if let Some(environment) = ctx.enclosing_overrides.get(&site.owner) {
                environment.captures.clone()
            } else {
                crate::refinements::completed_capture_relation(ctx.db, site.owner)
            };
            ctx.enclosing_captures.insert(site.owner, captures);
        }
        if inner == ctx.func
            && let Some(params) = declaring.class_implicit_params(site.class)
        {
            ctx.enclosing_it = params.read;
            ctx.enclosing_it_calls = params.calls.clone();
        }
        facts.push((
            site.owner,
            declaring.class_facts(site.class).to_vec(),
            declaring.class_aliases(site.class).to_vec(),
        ));
        inner = site.owner;
    }
    for (owner, facts, aliases) in facts.into_iter().rev() {
        let captured = |target: &NarrowTarget<'db>| {
            target.map_root(|root| match root {
                NarrowRoot::Local(binding) => Some(NarrowRoot::Captured {
                    owner,
                    binding: *binding,
                }),
                // `enclosing_it` is narrowed already.
                NarrowRoot::ImplicitIt(_) => None,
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
                ctx.refinements.narrow_target(target, fact);
            }
        }
    }
}

/// The type the local `binding` of `owner` has before any smart cast.
pub(super) fn captured_declared_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> Option<Type<'db>> {
    ctx.enclosing_inference(owner)
        .binding_types
        .get(binding)
        .copied()
}

/// The type a read of the local `binding` of `owner`, a body around the
/// class the body under inference is a member of, has here. The declaring
/// body types the local, and its binding id means nothing here.
pub(super) fn captured_local_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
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
pub(super) fn declared_in_block<'db>(
    ctx: &InferenceContext<'db>,
    block: ExprId<'db>,
    stmts: &[vlie_hir::StmtId<'db>],
) -> Vec<(usize, InnerClass)> {
    if ctx.bwsm.body.local_classes.is_empty() || super::flow::is_java(ctx) {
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
pub(super) fn schedule_statements<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    block: ExprId<'db>,
    stmts: &[vlie_hir::StmtId<'db>],
) {
    let mut classes = declared_in_block(ctx, block, stmts);
    for (index, &stmt) in stmts.iter().enumerate().rev() {
        while let Some((_, class)) = classes.pop_if(|(before, _)| *before > index) {
            stack.push(Step::DeclareClass(class));
        }
        super::drive::sched_stmt(stack, stmt);
    }
    for (_, class) in classes.into_iter().rev() {
        stack.push(Step::DeclareClass(class));
    }
}
