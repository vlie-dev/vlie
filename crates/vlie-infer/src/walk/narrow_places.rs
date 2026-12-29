// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a smart cast refines that an expression reads: its key, and
//! whether what it reads is stable enough to carry one.

use vlie_hir::{Expr, ExprId, PropertyReceiver};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{Nullability, TypeKind};

use crate::context::InferenceContext;
use crate::refinements::{NarrowTarget, place_read};

use super::receivers::{class_with_members_of, kotlin_this, lexical_receivers};
use super::resolve::{implicit_receiver_candidates, path_candidates, path_scope, value_candidate};

/// Use the same key for guards, reads, contracts and writes, including writes
/// found before expression evaluation by the loop and exception prepasses.
pub(crate) fn resolve_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    if super::flow::is_java(ctx) {
        return ctx.resolve_local(expr).map(NarrowTarget::Local);
    }
    let (receiver, name) = match &body.exprs[expr] {
        Expr::LocalRef(local) => return Some(NarrowTarget::Local(*local)),
        Expr::This { qualifier } => {
            let (selected, _ty) = kotlin_this(ctx, expr, qualifier.as_deref())?;
            return Some(NarrowTarget::Receiver(selected));
        }
        Expr::Path(path) if path.segments.len() == 1 => {
            if let Some(it) = super::implicit_it::implicit_it(ctx, expr) {
                return Some(NarrowTarget::ImplicitIt(it.lambda));
            }
            let name = &path.segments[0];
            let resolved;
            let value = match ctx.in_progress.path_resolutions.get(expr) {
                Some(value) => value,
                None => {
                    // A prepass can identify local writes directly in the
                    // scope tree. Only a member needs the receiver tower.
                    if let Some(local) = ctx.resolve_local(expr)
                        && !super::call::is_local_function_declaration(
                            ctx,
                            &ResolvedName::Local(local),
                        )
                    {
                        return Some(NarrowTarget::Local(local));
                    }
                    let candidates = path_candidates(ctx, path_scope(ctx, expr), name);
                    resolved = if !matches!(
                        candidates.first(),
                        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. })
                    ) && let Some(
                        super::extension_property::ImplicitProperty::Declared(found, _),
                    ) =
                        super::extension_property::before(ctx, expr, name, &candidates)
                    {
                        found
                    } else {
                        value_candidate(ctx, &candidates)
                    };
                    &resolved
                }
            };
            match value {
                ResolvedName::Local(local) => return Some(NarrowTarget::Local(*local)),
                ResolvedName::Captured { owner, binding } => {
                    return Some(NarrowTarget::Captured {
                        owner: *owner,
                        binding: *binding,
                    });
                }
                ResolvedName::Member { owner, .. } => (
                    PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, *owner)),
                    name,
                ),
                // The property may be one the receiver inherits; select the
                // innermost non-dispatch receiver in the lexical tower that
                // supplies `receiver`'s members so nested receivers of the
                // same class never share smart-cast facts and guards on an
                // outer lambda match reads inside a local or anonymous class.
                ResolvedName::Extension { receiver, .. } => {
                    let matching: Vec<_> = lexical_receivers(ctx, expr)
                        .into_iter()
                        .filter(|r| {
                            !matches!(r.id, PropertyReceiver::Dispatch(_))
                                && class_with_members_of(ctx, r.ty, *receiver).is_some()
                        })
                        .collect();
                    // A class receiver that inherits the property, or that
                    // a smart cast gave it, keys it as `this.name` does.
                    let selected = matching
                        .iter()
                        .find(|r| r.ty.nullability(ctx.db) != Nullability::Nullable)
                        .or_else(|| matching.first())
                        .map(|r| r.id)
                        .unwrap_or_else(|| {
                            PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, *receiver))
                        });
                    (selected, name)
                }
                _ => return None,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            let Expr::This { qualifier } = &body.exprs[*receiver] else {
                return qualified_target(ctx, expr);
            };
            let (selected, _ty) = kotlin_this(ctx, *receiver, qualifier.as_deref())?;
            (selected, name)
        }
        _ => return None,
    };
    Some(NarrowTarget::Property {
        receiver,
        name: name.clone(),
    })
}

/// The place a Kotlin field access `a.b`, or a longer chain such as
/// `this.a.b.c`, reads. Stability of the intermediate receivers and the leaf
/// property is judged by [`receiver_chain_stability`] once the receivers have
/// been typed, so the write prepass can also resolve chains before typing and
/// unstable intermediate receivers report `K17001`–`K17007` rather than going
/// silent. A link `a?.b` reads the same place as `a.b`. A chain is walked
/// with a loop, however long.
fn qualified_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    // Each name read along the chain, the last read first.
    let mut names = Vec::new();
    let mut innermost = expr;
    while let Expr::FieldAccess { receiver, name } = &body.exprs[innermost] {
        if matches!(body.exprs[*receiver], Expr::This { .. }) {
            break;
        }
        names.push(name.clone());
        innermost = place_read(body, *receiver);
    }
    // The chain starts at a name, `it`, or a `this.x` read, none of which
    // leads back here.
    let base = resolve_narrow_target(ctx, innermost)?;
    Some(NarrowTarget::qualified(base, names.into_iter().rev()))
}

/// Smart-cast stability of a property read or a qualified chain `a.b.c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChainStability {
    /// Every receiver along the chain and the leaf property are stable.
    /// `is_kotlin_property` is `false` for a plain Java field read directly on
    /// `this` or as a bare member.
    Stable { is_kotlin_property: bool },
    /// At least one property along the chain, or the leaf property itself, is
    /// unstable and reports this diagnostic code naming the offending property
    /// (`inner` for `c.inner.text` when `inner` is `var` and `text` is `val`).
    Unstable {
        kind: vlie_common::DiagnosticKind,
        property_name: smol_str::SmolStr,
    },
    /// An intermediate receiver cannot carry a stable smart cast (a captured
    /// mutable local, a closure-reassigned local, or a non-property receiver).
    Untrackable,
}

/// Judge the stability of the receiver chain `receiver` leading up to a leaf
/// member `(leaf_owner, leaf_member, leaf_name)` (Kotlin specification,
/// "Smart cast sink stability").
pub(super) fn receiver_chain_stability<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
    leaf_owner: TypeId<'db>,
    leaf_member: u32,
    leaf_name: &smol_str::SmolStr,
) -> ChainStability {
    let leaf = super::resolve::member_property_stability(ctx, leaf_owner, leaf_member);
    let body = &ctx.bwsm.body;
    if matches!(body.exprs[receiver], Expr::This { .. }) {
        return match leaf {
            Some(Ok(())) => ChainStability::Stable {
                is_kotlin_property: true,
            },
            Some(Err(kind)) => ChainStability::Unstable {
                kind,
                property_name: leaf_name.clone(),
            },
            None => ChainStability::Stable {
                is_kotlin_property: false,
            },
        };
    }
    // Collect intermediate receivers from innermost to outermost so an earlier
    // unstable property along the chain reports first with its own name.
    let mut chain = Vec::new();
    let mut cur = place_read(body, receiver);
    loop {
        chain.push(cur);
        match &body.exprs[cur] {
            Expr::FieldAccess {
                receiver: inner, ..
            } if !matches!(body.exprs[*inner], Expr::This { .. }) => {
                cur = place_read(body, *inner);
            }
            _ => break,
        }
    }
    let mut first_err: Option<(vlie_common::DiagnosticKind, smol_str::SmolStr)> = None;
    for node in chain.into_iter().rev() {
        match &body.exprs[node] {
            Expr::FieldAccess { name, .. } => {
                let Some((owner, member_index)) = ctx
                    .in_progress
                    .field_resolutions
                    .get(node)
                    .copied()
                    .flatten()
                else {
                    return ChainStability::Untrackable;
                };
                match super::resolve::member_property_stability(ctx, owner, member_index) {
                    Some(Ok(())) => {}
                    Some(Err(kind)) => {
                        first_err.get_or_insert_with(|| (kind, name.clone()));
                    }
                    None => return ChainStability::Untrackable,
                }
            }
            _ => match resolve_narrow_target(ctx, node) {
                Some(NarrowTarget::Local(local)) => {
                    if super::resolve::closure_reassigns(ctx, local) {
                        return ChainStability::Untrackable;
                    }
                }
                Some(NarrowTarget::ImplicitIt(_)) => {}
                Some(NarrowTarget::Captured { owner, binding }) => {
                    if vlie_hir::function_body(ctx.db, owner).body.bindings[binding].is_mutable {
                        return ChainStability::Untrackable;
                    }
                }
                Some(NarrowTarget::Property { name, .. }) => {
                    let member = match ctx.in_progress.path_resolutions.get(node) {
                        Some(
                            ResolvedName::Member {
                                owner,
                                member_index,
                            }
                            | ResolvedName::Extension {
                                receiver: owner,
                                member_index,
                            },
                        ) => Some((*owner, *member_index)),
                        _ => None,
                    };
                    let Some((owner, member_index)) = member else {
                        return ChainStability::Untrackable;
                    };
                    match super::resolve::member_property_stability(ctx, owner, member_index) {
                        Some(Ok(())) => {}
                        Some(Err(kind)) => {
                            first_err.get_or_insert((kind, name));
                        }
                        None => return ChainStability::Untrackable,
                    }
                }
                _ => return ChainStability::Untrackable,
            },
        }
    }
    if let Some((kind, property_name)) = first_err {
        return ChainStability::Unstable {
            kind,
            property_name,
        };
    }
    match leaf {
        Some(Ok(())) => ChainStability::Stable {
            is_kotlin_property: true,
        },
        Some(Err(kind)) => ChainStability::Unstable {
            kind,
            property_name: leaf_name.clone(),
        },
        None => ChainStability::Untrackable,
    }
}

/// Whether a later read of `expr` gives the value this one did, as a smart
/// cast needs of the place it casts (Kotlin specification, "Smart cast sink
/// stability"). A local that a closure reassigns is for the caller to judge.
pub(super) fn is_stable_sink<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let body = &ctx.bwsm.body;
    let read = place_read(body, expr);
    if let Expr::FieldAccess { receiver, name } = &body.exprs[read] {
        let Some((owner, member_index)) = ctx
            .in_progress
            .field_resolutions
            .get(read)
            .copied()
            .flatten()
        else {
            return false;
        };
        return matches!(
            receiver_chain_stability(ctx, *receiver, owner, member_index, name),
            ChainStability::Stable {
                is_kotlin_property: true
            }
        );
    }
    match resolve_narrow_target(ctx, read) {
        Some(NarrowTarget::Local(_) | NarrowTarget::ImplicitIt(_)) => true,
        Some(NarrowTarget::Captured { owner, binding }) => {
            !vlie_hir::function_body(ctx.db, owner).body.bindings[binding].is_mutable
        }
        Some(NarrowTarget::Property { .. }) => match ctx.in_progress.path_resolutions.get(read) {
            Some(
                ResolvedName::Member {
                    owner,
                    member_index,
                }
                | ResolvedName::Extension {
                    receiver: owner,
                    member_index,
                },
            ) => matches!(
                super::resolve::member_property_stability(ctx, *owner, *member_index),
                Some(Ok(()))
            ),
            _ => false,
        },
        _ => false,
    }
}

/// The place the property a call names holds, for `f()` on an implicit
/// dispatch receiver of `owner`, for `this.f()`, and for a qualified `a.f()`,
/// as [`resolve_narrow_target`] keys a read of it.
pub(super) fn callee_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    let Expr::Call {
        receiver,
        method_name,
        ..
    } = &body.exprs[call]
    else {
        return None;
    };
    let receiver = match *receiver {
        None => PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, owner)),
        Some(recv) => {
            let Expr::This { qualifier } = &body.exprs[recv] else {
                let base = resolve_narrow_target(ctx, place_read(body, recv))?;
                return Some(NarrowTarget::qualified(base, [method_name.clone()]));
            };
            kotlin_this(ctx, recv, qualifier.as_deref())?.0
        }
    };
    Some(NarrowTarget::Property {
        receiver,
        name: method_name.clone(),
    })
}

/// The enclosing dispatch receiver that owns or inherits `owner`, falling back
/// to `owner` itself for non-instance owners such as top-level file facades.
fn dispatch_receiver_id<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> TypeId<'db> {
    implicit_receiver_candidates(ctx)
        .into_iter()
        .find_map(|self_ty| {
            let TypeKind::Applied { base, .. } = self_ty.kind(ctx.db) else {
                return None;
            };
            if *base == owner
                || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, self_ty)
                    .iter()
                    .any(|s| {
                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                    })
            {
                Some(*base)
            } else {
                None
            }
        })
        .unwrap_or(owner)
}
