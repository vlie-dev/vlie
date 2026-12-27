// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin smart casts follow the receiver selected by name resolution.
//! A loop can ask about a write before the walk has typed its target.

use vlie_hir::{Expr, ExprId, ImplicitReceiverKind};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::{InferenceContext, LambdaReceiver};
use crate::refinements::{NarrowTarget, resolve_local};

use super::resolve::{
    enclosing_class_type_with_identity_args, field_type_through_receiver,
    implicit_receiver_candidates, lookup_field_in_type, resolve_type_ref_in_body_scope,
    resolve_value_path,
};

/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.
pub(super) fn extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    if ctx.func.inner_class(ctx.db).is_some() {
        let own = inner_extension_type(ctx, label);
        if own.is_some() || label.is_none() {
            return own;
        }
    }
    declared_extension_type(ctx, label)
}

/// The receiver of the extension that is a member of a class declared in a
/// body and that the body under inference belongs to.
fn inner_extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let (name, receiver) = match vlie_hir::anonymous_method_item(ctx.db, ctx.func) {
        Some(method) => (method.name, method.receiver_type),
        None => {
            let property = vlie_hir::inner_property_item(ctx.db, ctx.func)?;
            (property.name, property.receiver_type)
        }
    };
    if label.is_some_and(|label| name.as_str() != label) {
        return None;
    }
    Some(resolve_type_ref_in_body_scope(ctx, &receiver?, None))
}

/// The receivers around the class a body declares that the body under
/// inference is a member of, innermost first: those of the function literals
/// its declaration stands in and of the extension the outermost body is.
/// Those literals' types come from the declaring body's inference.
pub(super) fn receivers_around_class<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut receivers = Vec::new();
    let mut inner = ctx.func;
    while let Some(site) = vlie_resolve::capture_site(ctx.db, inner) {
        let inferred = crate::inference_cyclic(ctx.db, site.owner);
        receivers.extend(
            site.body
                .scopes
                .lambda_scopes(site.scope)
                .filter_map(|scope| inferred.lambda_receiver(scope)),
        );
        inner = site.owner;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        receivers.extend(declared_extension_type(ctx, None));
    }
    receivers
}

/// The receiver of the extension the item tree declares that holds the body
/// under inference.
fn declared_extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let tree = ctx.declarations(file);
    let (name, receiver) = match ctx.func.function_item(ctx.db, tree) {
        Some(function) => (&function.name, &function.receiver_type),
        None => {
            let property = ctx.func.property_item(ctx.db, tree)?;
            (&property.name, &property.receiver_type)
        }
    };
    if label.is_some_and(|label| name.as_str() != label) {
        return None;
    }
    let ty = receiver.as_ref()?;
    Some(resolve_type_ref_in_body_scope(ctx, ty, None))
}

/// The function literals around `expr` that have a receiver, innermost first.
fn enclosing_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<LambdaReceiver<'db>> {
    if ctx.lambda_receiver_scopes.is_empty() {
        return Vec::new();
    }
    let scopes = ctx.scopes();
    let at = scopes.expr_scopes.get(&expr).copied();
    at.into_iter()
        .flat_map(|at| scopes.lambda_scopes(at))
        .filter_map(|scope| ctx.lambda_receiver_scopes.get(&scope).copied())
        .collect()
}

/// The receivers of the function literals around `expr`, innermost first,
/// and of the extension around them when a class declared in a body has it
/// for a member. A bare name can select a member of each.
pub(super) fn lambda_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<Type<'db>> {
    enclosing_receivers(ctx, expr)
        .into_iter()
        .map(|literal| literal.ty)
        .chain(inner_extension_type(ctx, None))
        .collect()
}

/// The class types whose members the body reads without a receiver, innermost
/// first, the function literals' apart: those of the extension it belongs
/// to, of the enclosing classes and of the receivers around them.
pub(super) fn body_receivers<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    extension_type(ctx, None)
        .into_iter()
        .chain(implicit_receiver_candidates(ctx))
        .chain(receivers_around_class(ctx))
        .flat_map(|receiver| member_classes(ctx, receiver))
        .collect()
}

/// The implicit receivers at `expr`, innermost first: those of the function
/// literals around it, the extension's the body belongs to and those of the
/// enclosing classes. Empty at a file's scope.
pub(super) fn implicit_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<Type<'db>> {
    let mut receivers = lambda_receivers(ctx, expr);
    receivers.extend(extension_type(ctx, None));
    if is_in_class(ctx) {
        for class in implicit_receiver_candidates(ctx) {
            receivers.push(class);
            receivers.extend(companions_of(ctx, class));
        }
    }
    receivers.extend(receivers_around_class(ctx));
    receivers
}

/// Whether the body belongs to a class. At a file's scope no class gives
/// `this`, and the type the enclosing one would have is `Object`.
pub(super) fn is_in_class(ctx: &InferenceContext<'_>) -> bool {
    ctx.func.inner_class(ctx.db).is_some() || super::resolve::enclosing_owner_type_id(ctx).is_some()
}

/// The companion objects whose members the body of a class of type `class`
/// has: its own, then those of its superclasses.
pub(super) fn companions_of<'db>(ctx: &InferenceContext<'db>, class: Type<'db>) -> Vec<Type<'db>> {
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
    std::iter::once(&class)
        .chain(supertypes.iter())
        .filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                vlie_def::companion_type_id_in(ctx.db, ctx.view, *base)
            }
            _ => None,
        })
        .map(|companion| super::resolve::identity_class_type(ctx, companion))
        .collect()
}

/// The extension functions named `name` that a receiver a function literal or
/// an extension gives at `expr` has as members, as a DSL's
/// `operator fun String.unaryPlus()` is one of its builder: those `accepts`
/// takes of the nearest receiver with one.
pub(super) fn member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    let declared = |site: TypeId<'db>, class: Type<'db>| {
        let TypeKind::Applied { base: owner, .. } = *class.kind(ctx.db) else {
            return smallvec::SmallVec::new();
        };
        super::call::declared_methods_named(ctx, owner, name)
            .into_iter()
            .filter(|&index| !super::resolve::kotlin_member_hidden(ctx, site, owner, index))
            .map(|member_index| ResolvedName::Member {
                owner,
                member_index,
            })
            .filter(|function| {
                super::call::is_extension_function(ctx, function) && accepts(function)
            })
            .collect::<smallvec::SmallVec<[_; 1]>>()
    };
    lambda_receivers(ctx, expr)
        .into_iter()
        .chain(extension_type(ctx, None))
        .chain(receivers_around_class(ctx))
        .flat_map(|receiver| member_classes(ctx, receiver))
        .find_map(|class| {
            let TypeKind::Applied { base: site, .. } = *class.kind(ctx.db) else {
                return None;
            };
            let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            std::iter::once(class)
                .chain(super::call::overriders_first(ctx, &supers, name))
                .map(|class| declared(site, class))
                .find(|functions| !functions.is_empty())
        })
        .unwrap_or_default()
}

/// The class types whose members a receiver of type `ty` has: its own, or
/// those of a type variable's bounds or of an intersection's parts.
pub(super) fn member_classes<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Vec<Type<'db>> {
    match ty.kind(ctx.db) {
        TypeKind::TypeParam { owner, index } => {
            super::call::type_param_member_bounds(ctx, *owner, *index)
        }
        TypeKind::Intersection(parts) => parts
            .iter()
            .flat_map(|part| member_classes(ctx, *part))
            .collect(),
        _ => vec![ty],
    }
}

/// The class type through which a receiver of type `ty` has the members of
/// `owner`, a class it is or inherits from.
pub(super) fn class_with_members_of<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    member_classes(ctx, ty).into_iter().find(|class| {
        let is_owner = |ty: &Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner);
        is_owner(class)
            || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, *class)
                .iter()
                .any(is_owner)
    })
}

/// Whether `this@label` names the receiver of the function literal
/// `lambda`: the label it is written under, or the name of the function it
/// is an argument of.
fn is_labeled<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>, label: &str) -> bool {
    match super::func::lambda_label(ctx, lambda) {
        Some(written) => ctx.bwsm.body.labels[written].name == label,
        None => ctx
            .implicit_lambda_labels
            .get(&lambda)
            .is_some_and(|function| function == label),
    }
}

/// The property `name` a receiver of type `receiver` has, its own or an
/// inherited one, and its type there.
pub(super) fn member_property<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    member_classes(ctx, receiver).into_iter().find_map(|site| {
        std::iter::once(site)
            .chain(
                crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, site)
                    .iter()
                    .copied(),
            )
            .find_map(|owner_ty| {
                let TypeKind::Applied { base, .. } = owner_ty.kind(ctx.db) else {
                    return None;
                };
                let (ty, member_index) = lookup_field_in_type(ctx, *base, name)?;
                let ty = field_type_through_receiver(ctx, *base, member_index, ty, site, owner_ty);
                let resolved = ResolvedName::Extension {
                    receiver: *base,
                    member_index,
                };
                Some((resolved, ty))
            })
    })
}

/// Keep receiver identity separate from type. In `class C { fun C.f() }`,
/// `this@C` and `this@f` have equal types but can refer to different objects.
pub(super) fn kotlin_this<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    label: Option<&str>,
) -> Option<(ImplicitReceiverKind, Type<'db>)> {
    if let Some(literal) = enclosing_receivers(ctx, expr)
        .into_iter()
        .find(|literal| label.is_none_or(|label| is_labeled(ctx, literal.lambda, label)))
    {
        return Some((ImplicitReceiverKind::Extension, literal.ty));
    }
    if let Some(ty) = extension_type(ctx, label) {
        return Some((ImplicitReceiverKind::Extension, ty));
    }
    let ty = match label {
        None if is_in_class(ctx) => enclosing_class_type_with_identity_args(ctx),
        None => return None,
        Some(label) => labeled_class(ctx, label)?,
    };
    Some((ImplicitReceiverKind::Dispatch, ty))
}

/// The type of Kotlin's `super`, `super@Outer`, `super<I>` and
/// `super<I>@Outer`: the supertype of the labeled class, or of the innermost
/// one, that the brackets name. Without brackets it is the class's one
/// direct supertype, or all of them as an intersection that
/// [`select_super`] picks from. `None` when the label names no enclosing
/// class or the brackets none of its supertypes.
pub(super) fn kotlin_super<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    label: Option<&str>,
    supertype: Option<&vlie_def::TypeRef>,
) -> Option<Type<'db>> {
    let class = match label {
        None => enclosing_class_type_with_identity_args(ctx),
        Some(label) => labeled_class(ctx, label)?,
    };
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
    let Some(supertype) = supertype else {
        let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
            return None;
        };
        let direct: Box<[Type<'db>]> =
            crate::supertypes::direct_supertypes(ctx.db, ctx.view, *base)
                .into_iter()
                .filter_map(|direct| {
                    supertypes
                .iter()
                .find(
                    |s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == direct),
                )
                .copied()
                })
                .collect();
        return Some(match *direct {
            [] => crate::supertypes::object_type(ctx.db, ctx.view),
            [only] => only,
            _ => Type::new(ctx.db, TypeKind::Intersection(direct), Nullability::NotNull),
        });
    };
    let named = resolve_type_ref_in_body_scope(ctx, supertype, ctx.expr_position(expr_id));
    let TypeKind::Applied { base: wanted, .. } = named.kind(ctx.db) else {
        return None;
    };
    supertypes
        .iter()
        .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if base == wanted))
        .copied()
}

/// Give the unqualified `super` at `receiver`, in a class of several direct
/// supertypes, the type of the one whose member `name` the access through it
/// reaches: a method that takes `arity` arguments, or a property when that
/// is `None`. The first supertype that implements the member wins, then the
/// first that declares it, then `Any`, whose members a class of interfaces
/// only has too, then the first of all.
pub(super) fn select_super<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    name: &str,
    arity: Option<usize>,
) {
    if !matches!(ctx.bwsm.body.exprs[receiver], Expr::Super { .. }) {
        return;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return;
    };
    let TypeKind::Intersection(direct) = ty.kind(ctx.db) else {
        return;
    };
    let name = vlie_def::Name::new(name);
    // Whether the supertype has the member, and whether as an abstract one.
    let has_member = |supertype: Type<'db>| -> Option<bool> {
        let inherited = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, supertype);
        std::iter::once(supertype)
            .chain(inherited.iter().copied())
            .find_map(|class| {
                let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
                    return None;
                };
                let decl = ctx.type_decl(*base);
                let declared = decl.members_named_in(ctx.db, ctx.file_import_map.language, &name);
                let mut members = declared
                    .iter()
                    .filter(|m| {
                        matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }) == arity.is_some()
                    })
                    .peekable();
                members.peek()?;
                Some(match arity {
                    Some(arity) => {
                        super::resolve::method_is_abstract(ctx, *base, name.as_str(), arity)
                    }
                    None => members.all(|m| m.modifiers.contains(vlie_def::Modifiers::ABSTRACT)),
                })
            })
    };
    let selected = direct
        .iter()
        .find(|s| has_member(**s) == Some(false))
        .or_else(|| direct.iter().find(|s| has_member(**s).is_some()))
        .copied()
        .or_else(|| {
            let any = crate::kotlin_view::top_class(ctx.db, ctx.view);
            has_member(any).map(|_| any)
        })
        .or_else(|| direct.first().copied());
    if let Some(selected) = selected {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(selected));
    }
}

/// The enclosing class that `label` names.
fn labeled_class<'db>(ctx: &InferenceContext<'db>, label: &str) -> Option<Type<'db>> {
    implicit_receiver_candidates(ctx).into_iter().find(|ty| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if base.fqn(ctx.db).class_path.last().is_some_and(|name| name.as_str() == label))
    })
}

/// Use the same key for guards, reads, contracts and writes, including writes
/// found before expression evaluation by the loop and exception prepasses.
pub(crate) fn resolve_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    if super::flow::is_java(ctx) {
        return resolve_local(expr, body, ctx.scopes()).map(NarrowTarget::Local);
    }
    let (kind, receiver, name) = match &body.exprs[expr] {
        Expr::LocalRef(local) => return Some(NarrowTarget::Local(*local)),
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
                    if let Some(local) = resolve_local(expr, body, ctx.scopes()) {
                        return Some(NarrowTarget::Local(local));
                    }
                    resolved = resolve_value_path(ctx, expr, name);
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
                ResolvedName::Member { owner, .. } => {
                    let receiver = dispatch_receiver_id(ctx, *owner);
                    (ImplicitReceiverKind::Dispatch, receiver, name)
                }
                // The property may be one the receiver inherits, and `this.x`
                // keys the same place by the receiver's own class.
                ResolvedName::Extension { receiver, .. } => {
                    let own = lambda_receivers(ctx, expr)
                        .into_iter()
                        .chain(extension_type(ctx, None))
                        .find_map(|ty| class_with_members_of(ctx, ty, *receiver))
                        .and_then(|ty| match ty.kind(ctx.db) {
                            TypeKind::Applied { base, .. } => Some(*base),
                            _ => None,
                        });
                    (
                        ImplicitReceiverKind::Extension,
                        own.unwrap_or(*receiver),
                        name,
                    )
                }
                _ => return None,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            let Expr::This { qualifier } = &body.exprs[*receiver] else {
                return qualified_target(ctx, expr);
            };
            let (kind, ty) = kotlin_this(ctx, *receiver, qualifier.as_deref())?;
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return None;
            };
            (kind, *base, name)
        }
        _ => return None,
    };
    Some(NarrowTarget::Property {
        receiver,
        kind,
        name: name.clone(),
    })
}

/// The place a Kotlin field access `a.b`, or a longer chain such as
/// `this.a.b.c`, reads. Stability of the intermediate receivers and the leaf
/// property is judged by [`receiver_chain_stability`] once the receivers have
/// been typed, so the write prepass can also resolve chains before typing and
/// unstable intermediate receivers report `K17001`–`K17007` rather than going
/// silent. A chain is walked with a loop, however long.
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
        innermost = *receiver;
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
    let mut cur = receiver;
    loop {
        chain.push(cur);
        match &body.exprs[cur] {
            Expr::FieldAccess {
                receiver: inner, ..
            } if !matches!(body.exprs[*inner], Expr::This { .. }) => {
                cur = *inner;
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
    let (kind, receiver) = match *receiver {
        None => (
            ImplicitReceiverKind::Dispatch,
            dispatch_receiver_id(ctx, owner),
        ),
        Some(recv) => {
            let Expr::This { qualifier } = &body.exprs[recv] else {
                let base = resolve_narrow_target(ctx, recv)?;
                return Some(NarrowTarget::qualified(base, [method_name.clone()]));
            };
            let (kind, ty) = kotlin_this(ctx, recv, qualifier.as_deref())?;
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return None;
            };
            (kind, *base)
        }
    };
    Some(NarrowTarget::Property {
        receiver,
        kind,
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
