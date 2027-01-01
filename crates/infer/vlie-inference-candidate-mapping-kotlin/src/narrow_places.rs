// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a smart cast refines that an expression reads: its key, and
//! whether what it reads is stable enough to carry one.

use vlie_hir_queries::{Expr, ExprId, PropertyReceiver};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_refinements::{NarrowTarget, place_read};

use vlie_inference_functional::body_scope_type_lookup::{
    implicit_receiver_candidates, value_candidate,
};
use vlie_inference_invocation_java::member_access_and_type_resolution::path_candidates;
use vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers;
use vlie_inference_receiver_lookup::receiver_scope::class_with_members_of;
use vlie_inference_receiver_lookup::receiver_scope::kotlin_this;
use vlie_inference_type_attribution::member_type_projection::path_scope;

/// Use the same key for guards, reads, contracts and writes, including writes
/// found before expression evaluation by the loop and exception prepasses.
pub fn resolve_narrow_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    if vlie_inference_context::utils::is_java(ctx) {
        return ctx.resolve_local(expr).map(NarrowTarget::Local);
    }
    if let Some(target) = resolved_classifier_target(ctx, expr) {
        return Some(target);
    }
    let (receiver, name) = match &body.exprs[expr] {
        Expr::LocalRef(local) => return Some(NarrowTarget::Local(*local)),
        Expr::This { qualifier } => {
            let (selected, _ty) = kotlin_this(ctx, expr, qualifier.as_deref())?;
            return Some(NarrowTarget::Receiver(selected));
        }
        Expr::Path(path) if path.segments.len() == 1 => {
            if let Some(it) =
                vlie_inference_functional::implicit_parameter_context::implicit_it(ctx, expr)
            {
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
                        && vlie_inference_functional::body_scope_type_lookup::is_local_read(
                            ctx,
                            &ResolvedName::Local(local),
                        )
                    {
                        return Some(NarrowTarget::Local(local));
                    }
                    let candidates = path_candidates(ctx, path_scope(ctx, expr), name);
                    resolved = if !candidates.first().is_some_and(|candidate| {
                        vlie_inference_functional::body_scope_type_lookup::is_local_read(
                            ctx, candidate,
                        )
                    }) && let Some(
                        crate::extension_property_lookup::ImplicitProperty::Declared(found, _),
                    ) = crate::extension_property_lookup::before::<Walk>(
                        ctx,
                        expr,
                        name,
                        &candidates,
                    ) {
                        found
                    } else {
                        value_candidate(ctx, &candidates)
                    };
                    &resolved
                }
            };
            if !vlie_inference_functional::body_scope_type_lookup::is_read_candidate(ctx, value) {
                return None;
            }
            match value {
                ResolvedName::Local(local) => return Some(NarrowTarget::Local(*local)),
                ResolvedName::Captured { owner, binding } => {
                    return Some(NarrowTarget::Captured {
                        owner: *owner,
                        binding: *binding,
                    });
                }
                ResolvedName::Type(tid) => return Some(classifier_target(ctx, *tid)),
                ResolvedName::Member {
                    owner,
                    member_index,
                } => (
                    PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, *owner)),
                    declared_place_name(ctx, *owner, *member_index, name),
                ),
                ResolvedName::Extension {
                    receiver,
                    member_index,
                } => {
                    let supplier = ctx
                        .property_receivers
                        .get(&expr)
                        .copied()
                        .unwrap_or_else(|| supplying_receiver(ctx, expr, *receiver));
                    (
                        supplier,
                        declared_place_name(ctx, *receiver, *member_index, name),
                    )
                }
                _ => return None,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            let Expr::This { qualifier } = &body.exprs[*receiver] else {
                return qualified_target::<Walk>(ctx, expr);
            };
            let (selected, _ty) = kotlin_this(ctx, *receiver, qualifier.as_deref())?;
            (selected, name.clone())
        }
        _ => return None,
    };
    Some(NarrowTarget::Property { receiver, name })
}

/// The data-flow receiver of a classifier name. Object names denote the
/// same singleton as its dispatch receiver; a normal class qualifier is
/// distinct from its instance and from its explicitly named companion.
fn classifier_target<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> NarrowTarget<'db> {
    let tid = vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, tid);
    let receiver = if matches!(
        ctx.type_decl(tid).kind(ctx.db),
        vlie_declaration_types::DeclKind::Object
            | vlie_declaration_types::DeclKind::CompanionObject
    ) || tid.is(ctx.db, vlie_salsa::WellKnownType::KotlinUnit)
    {
        PropertyReceiver::Dispatch(tid)
    } else {
        PropertyReceiver::Classifier(tid)
    };
    NarrowTarget::Receiver(receiver)
}

/// A qualified or unqualified name already resolved to a classifier.
/// Its written qualifier is a root, not a series of property reads.
fn resolved_classifier_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let tid = ctx.in_progress.type_name(expr).or_else(|| {
        match ctx.in_progress.path_resolutions.get(expr) {
            Some(ResolvedName::Type(tid)) => Some(*tid),
            _ => None,
        }
    })?;
    Some(classifier_target(ctx, tid))
}

/// An import alias changes the written name, not the declaration's slot.
/// Local and anonymous members cannot be imported, and a Java accessor
/// retains its Kotlin property name.
fn declared_place_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    written: &smol_str::SmolStr,
) -> smol_str::SmolStr {
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .filter(|member| {
            matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Property { .. }
                    | vlie_declaration_types::MemberDeclKind::Field { .. }
                    | vlie_declaration_types::MemberDeclKind::EnumConstant
            )
        })
        .map_or_else(
            || written.clone(),
            |member| smol_str::SmolStr::new(member.name.as_str()),
        )
}

/// The local storage at the root of a value read, including a qualified
/// property read off that local.
pub fn root_binding<'db>(
    ctx: &InferenceContext<'db>,
    place: &NarrowTarget<'db>,
) -> Option<(
    vlie_hir_queries::FunctionLoc<'db>,
    vlie_hir_queries::BindingId<'db>,
)> {
    match place {
        NarrowTarget::Local(binding) => Some((ctx.func, *binding)),
        NarrowTarget::Captured { owner, binding } => Some((*owner, *binding)),
        NarrowTarget::Qualified { root, .. } => match root.as_ref() {
            vlie_hir_queries::NarrowRoot::Local(binding) => Some((ctx.func, *binding)),
            vlie_hir_queries::NarrowRoot::Captured { owner, binding } => Some((*owner, *binding)),
            _ => None,
        },
        _ => None,
    }
}

/// The `by` delegate of a local runs a new getter when it is read and a
/// setter when it is assigned, so neither operation establishes identity.
pub fn delegated_local<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_hir_queries::FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> bool {
    let delegated = |body: &vlie_hir_queries::Body<'db>| {
        body.local_declarations.get(binding).is_some_and(|&stmt| {
            matches!(
                body.stmts[stmt],
                vlie_hir_queries::Stmt::Let {
                    delegate: Some(_),
                    ..
                }
            )
        })
    };
    if owner == ctx.func {
        delegated(&ctx.bwsm.body)
    } else {
        delegated(&vlie_hir_queries::function_body(ctx.db, owner).body)
    }
}

/// Whether the place read at this expression can have its identity changed
/// by a closure. Unlike a read's type demand, identity requires every
/// capturing write to be excluded.
pub fn identity_unstable<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    place: &NarrowTarget<'db>,
) -> bool {
    let Some((owner, binding)) = root_binding(ctx, place) else {
        return false;
    };
    let read = vlie_inference_context::refinements::LocalRead {
        body: ctx.func,
        expr,
        scope: ctx.bwsm.scopes.scope_of(expr),
        at: ctx.expr_diagnostic_range(expr).start(),
        narrowed: None,
    };
    ctx.local_read_unstable(owner, binding, &read, |lambda| {
        ctx.in_place_closures.contains(&lambda)
    })
}

/// An unstable copy cannot establish a guard about its own value or about
/// another place reached through the copy's receiver path.
pub fn unstable_alias<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    target: &NarrowTarget<'db>,
) -> bool {
    let root = match target {
        NarrowTarget::Qualified { root, .. } => NarrowTarget::from_root((**root).clone()),
        other => other.clone(),
    };
    ctx.refinements.is_alias_or_closure_detached(&root) && identity_unstable(ctx, expr, &root)
}

/// The value that a guard, assertion or contract can establish facts about.
/// A captured copy whose identity is unstable cannot establish a fact about
/// its representative or its own value. A non-alias still records candidate
/// type facts for the ordinary typed stability check at reads.
pub fn resolve_fact_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let target = resolve_narrow_target::<Walk>(ctx, expr)?;
    (!unstable_alias(ctx, expr, &target)).then(|| ctx.refinements.representative(&target))
}

/// The implicit receiver around `expr` that supplies the property of `owner` a
/// bare name reads through a receiver. The property may be one the receiver
/// inherits. The innermost such receiver of an extension or a function literal
/// answers, so nested receivers of the same class never share smart-cast
/// facts, and guards on an outer lambda match reads inside a local or anonymous
/// class. A class receiver that a smart cast gave the property keys it as
/// `this.name` does.
fn supplying_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    owner: TypeId<'db>,
) -> PropertyReceiver<'db> {
    let (classes, matching): (Vec<_>, Vec<_>) = lexical_receivers(ctx, expr)
        .into_iter()
        .filter(|r| class_with_members_of(ctx, r.ty, owner).is_some())
        .partition(|r| matches!(r.id, PropertyReceiver::Dispatch(_)));
    matching
        .iter()
        .find(|r| r.ty.nullability(ctx.db) != Nullability::Nullable)
        .or_else(|| matching.first())
        .or_else(|| classes.first())
        .map_or_else(
            || PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, owner)),
            |r| r.id,
        )
}

/// What a call takes the property whose value it calls from.
#[derive(Copy, Clone)]
pub enum CalledOn<'db> {
    /// The receiver the call writes.
    Written,
    /// This implicit receiver.
    Implicit(PropertyReceiver<'db>),
}

impl<'db> CalledOn<'db> {
    /// The implicit receiver that supplies the property `name`, which a lookup
    /// in the scopes around a call found: the declared extension around the
    /// body, or an enclosing class. `None` for any other declaration.
    pub fn found_in_scope(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> Option<Self> {
        let receiver = match *name {
            ResolvedName::Member { owner, .. } => {
                PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, owner))
            }
            ResolvedName::Extension {
                receiver: owner, ..
            } => vlie_inference_receiver_lookup::receiver_scope::declared_extension(ctx)
                .filter(|extension| class_with_members_of(ctx, extension.ty, owner).is_some())
                .map_or_else(
                    || PropertyReceiver::Dispatch(dispatch_receiver_id(ctx, owner)),
                    |extension| extension.id,
                ),
            _ => return None,
        };
        Some(Self::Implicit(receiver))
    }
}

/// The place a Kotlin field access `a.b`, or a longer chain such as
/// `this.a.b.c`, reads. Stability of the intermediate receivers and the leaf
/// property is judged by [`receiver_chain_stability`] once the receivers have
/// been typed, so the write prepass can also resolve chains before typing and
/// unstable intermediate receivers report `K17001`–`K17007` rather than going
/// silent. A link `a?.b` reads the same place as `a.b`. A chain is walked
/// with a loop, however long.
fn qualified_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    // Each name read along the chain, the last read first.
    let mut names = Vec::new();
    let mut innermost = expr;
    while let Expr::FieldAccess { receiver, name } = &body.exprs[innermost] {
        if resolved_classifier_target(ctx, innermost).is_some()
            || matches!(body.exprs[*receiver], Expr::This { .. })
        {
            break;
        }
        names.push(name.clone());
        innermost = place_read(body, *receiver);
    }
    // The chain starts at a name, `it`, or a `this.x` read, none of which
    // leads back here.
    let base = resolve_narrow_target::<Walk>(ctx, innermost)?;
    Some(NarrowTarget::qualified(base, names.into_iter().rev()))
}

/// Smart-cast stability of a property read or a qualified chain `a.b.c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainStability {
    /// Every receiver along the chain and the leaf property are stable.
    /// `is_kotlin_property` is `false` for a plain Java field read directly on
    /// `this` or as a bare member.
    Stable { is_kotlin_property: bool },
    /// At least one property along the chain, or the leaf property itself, is
    /// unstable and reports this diagnostic code naming the offending property
    /// (`inner` for `c.inner.text` when `inner` is `var` and `text` is `val`).
    Unstable {
        kind: vlie_diagnostics::DiagnosticKind,
        property_name: smol_str::SmolStr,
    },
    /// An intermediate receiver cannot carry a stable smart cast (a captured
    /// mutable local, a closure-reassigned local, or a non-property receiver).
    Untrackable,
}

/// The type of the value `expr` gives, which is an error type before it is
/// inferred.
fn value_type<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Type<'db> {
    match ctx.expr_ty(expr) {
        InferTy::Resolved(ty) => ty,
        _ => Type::new_error(ctx.db),
    }
}

/// Effective receiver type of a property/field access on `receiver` targeting
/// a member of `owner`, resolving a class qualifier to its companion value
/// when the companion owns or inherits `owner`.
fn field_receiver_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
    owner: TypeId<'db>,
) -> Type<'db> {
    vlie_inference_receiver_lookup::receiver_scope::class_qualifier(ctx, receiver)
        .and_then(|class| {
            vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, class)
        })
        .filter(|companion| class_with_members_of(ctx, *companion, owner).is_some())
        .unwrap_or_else(|| value_type(ctx, receiver))
}

fn binding_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_hir_queries::FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> smol_str::SmolStr {
    if owner == ctx.func {
        ctx.bwsm.body.bindings[binding].name.clone()
    } else {
        vlie_hir_queries::function_body(ctx.db, owner).body.bindings[binding]
            .name
            .clone()
    }
}

/// Judge the stability of the receiver chain `receiver` leading up to a leaf
/// member `(leaf_owner, leaf_member, leaf_name)` (Kotlin specification,
/// "Smart cast sink stability").
pub fn receiver_chain_stability<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
    leaf_owner: TypeId<'db>,
    leaf_member: u32,
    leaf_name: &smol_str::SmolStr,
) -> ChainStability {
    let receiver_type = field_receiver_type(ctx, receiver, leaf_owner);
    let leaf = vlie_inference_functional::body_scope_type_lookup::member_property_stability(
        ctx,
        leaf_owner,
        leaf_member,
        receiver_type,
    );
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
        if resolved_classifier_target(ctx, cur).is_some() {
            break;
        }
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
    let mut first_err: Option<(vlie_diagnostics::DiagnosticKind, smol_str::SmolStr)> = None;
    for node in chain.into_iter().rev() {
        match &body.exprs[node] {
            Expr::FieldAccess {
                name,
                receiver: inner,
                ..
            } => {
                let Some((owner, member_index)) = ctx
                    .in_progress
                    .field_resolutions
                    .get(node)
                    .copied()
                    .flatten()
                else {
                    return ChainStability::Untrackable;
                };
                match vlie_inference_functional::body_scope_type_lookup::member_property_stability(
                    ctx,
                    owner,
                    member_index,
                    field_receiver_type(ctx, *inner, owner),
                ) {
                    Some(Ok(())) => {}
                    Some(Err(kind)) => {
                        first_err.get_or_insert_with(|| (kind, name.clone()));
                    }
                    None => return ChainStability::Untrackable,
                }
            }
            _ => match resolve_narrow_target::<Walk>(ctx, node) {
                Some(place @ (NarrowTarget::Local(_) | NarrowTarget::Captured { .. })) => {
                    if let Some((owner, binding)) = root_binding(ctx, &place)
                        && delegated_local(ctx, owner, binding)
                    {
                        let name = binding_name(ctx, owner, binding);
                        first_err.get_or_insert((
                            vlie_diagnostics::DiagnosticKind::KDelegatedPropertySmartcastImpossible,
                            name,
                        ));
                    }
                    let representative = ctx.refinements.representative(&place);
                    for target in [&place, &representative] {
                        if identity_unstable(ctx, node, target)
                            && let Some((owner, binding)) = root_binding(ctx, target)
                        {
                            let name = binding_name(ctx, owner, binding);
                            first_err.get_or_insert((vlie_diagnostics::DiagnosticKind::KCapturedVariableSmartcastImpossible, name));
                            break;
                        }
                    }
                }
                Some(NarrowTarget::ImplicitIt(_) | NarrowTarget::Receiver(_)) => {}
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
                    let implicit =
                        vlie_inference_invocation_java::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, owner);
                    match vlie_inference_functional::body_scope_type_lookup::member_property_stability(
                        ctx,
                        owner,
                        member_index,
                        implicit,
                    ) {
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
/// stability"). A local, captured or not, that a closure reassigns is for the
/// caller to judge.
pub fn is_stable_sink<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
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
            receiver_chain_stability::<Walk>(ctx, *receiver, owner, member_index, name),
            ChainStability::Stable {
                is_kotlin_property: true
            }
        );
    }
    match resolve_narrow_target::<Walk>(ctx, read) {
        Some(place @ (NarrowTarget::Local(_) | NarrowTarget::Captured { .. })) => {
            root_binding(ctx, &place).is_some_and(|(owner, binding)| {
                crate::value_member_lookup::local_property_instability(ctx, owner, binding, read).is_none()
            })
        }
        Some(NarrowTarget::ImplicitIt(_) | NarrowTarget::Receiver(_)) => true,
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
                vlie_inference_functional::body_scope_type_lookup::member_property_stability(
                    ctx,
                    *owner,
                    *member_index,
                    vlie_inference_invocation_java::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, *owner),
                ),
                Some(Ok(()))
            ),
            _ => false,
        },
        _ => false,
    }
}

/// The place the property a call names holds, for `f()` on the implicit
/// receiver `on`, for `this.f()`, and for a qualified `a.f()`, as
/// [`resolve_narrow_target`] keys a read of it.
pub fn callee_narrow_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    on: CalledOn<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    let Expr::Call {
        receiver: written,
        method_name,
        ..
    } = &body.exprs[call]
    else {
        return None;
    };
    let receiver = match on {
        CalledOn::Implicit(receiver) => receiver,
        CalledOn::Written => {
            let written = (*written)?;
            let Expr::This { qualifier } = &body.exprs[written] else {
                let base = resolve_narrow_target::<Walk>(ctx, place_read(body, written))?;
                return Some(NarrowTarget::qualified(base, [method_name.clone()]));
            };
            kotlin_this(ctx, written, qualifier.as_deref())?.0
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
    match dispatch_receiver(ctx, owner).map(|class| class.kind(ctx.db)) {
        Some(TypeKind::Applied { base, .. }) => *base,
        _ => owner,
    }
}

/// The innermost enclosing class that owns or inherits the members of `owner`,
/// applied to its own type parameters.
pub fn dispatch_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    implicit_receiver_candidates(ctx)
        .into_iter()
        .find(|class| class_with_members_of(ctx, *class, owner).is_some())
}
