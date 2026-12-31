// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin implicit and explicit receivers: lexical receiver towers, `this` and
//! `super` typing, member-extension lookup, and dispatch-receiver tracking
//! (`Reached`).

mod tower;

pub(super) use tower::{
    ScopedReceiver, lexical_receivers, member_call_receivers, scoped_receivers_before,
    scoped_value_receivers_before, smart_cast_receiver,
};

use vlie_hir::{Expr, ExprId, FunctionLoc, PropertyReceiver, ScopeIdx};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::{InferenceContext, LambdaReceiver};

use tower::literals_around_class;

use super::candidate::{Candidate, Site};
use super::resolve::{
    FieldScope, enclosing_class_type_with_identity_args, implicit_receiver_candidates,
    inner_class_type, resolve_type_ref_in_body_scope,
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
/// body and that `func` belongs to.
fn inner_extension_type_of<'db>(
    ctx: &InferenceContext<'db>,
    func: FunctionLoc<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let (name, receiver) = match vlie_hir::anonymous_method_item(ctx.db, func) {
        Some(method) => (method.name, method.receiver_type),
        None => {
            let property = vlie_hir::inner_property_item(ctx.db, func)?;
            (property.name, property.receiver_type)
        }
    };
    if label.is_some_and(|label| name.as_str() != label) {
        return None;
    }
    Some(resolve_type_ref_in_body_scope(ctx, &receiver?, None))
}

/// The receiver of the extension that is a member of a class declared in a
/// body and that the body under inference belongs to.
fn inner_extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    inner_extension_type_of(ctx, ctx.func, label)
}

/// The outermost item-tree declared function or property enclosing `ctx.func`.
fn outermost_function<'db>(ctx: &InferenceContext<'db>) -> FunctionLoc<'db> {
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir::declaring_function(ctx.db, func);
    }
    func
}

/// The receivers around the class a body declares that the body under
/// inference is a member of, innermost first: those of the function literals
/// its declaration stands in and of the extension the outermost body is.
pub(super) fn receivers_around_class<'db>(ctx: &InferenceContext<'db>) -> Vec<ScopedReceiver<'db>> {
    let mut receivers = Vec::new();
    let mut inner = ctx.func;
    while let Some(site) = vlie_resolve::capture_site(ctx.db, inner) {
        receivers.extend(literals_around_class(ctx, &site));
        inner = site.owner;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        receivers.extend(declared_extension(ctx));
    }
    receivers
}

/// The receiver of the extension the item tree declares that holds the body
/// under inference, with its identity.
pub(super) fn declared_extension<'db>(ctx: &InferenceContext<'db>) -> Option<ScopedReceiver<'db>> {
    declared_extension_type(ctx, None).map(|ty| {
        let from_body_scope = ctx.func.inner_class(ctx.db).is_some();
        ScopedReceiver {
            id: PropertyReceiver::Extension(outermost_function(ctx)),
            ty,
            // `vlie-resolve` searches the receiver of the body's own function.
            resolves_members: from_body_scope,
            from_body_scope,
            smart_cast: false,
        }
    })
}

/// The receiver type of the extension the item tree declares that holds the
/// body under inference.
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

/// The function literals around `expr` that have a receiver, innermost first,
/// each paired with its `ScopeKind::Lambda` scope.
fn enclosing_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<(ScopeIdx<'db>, LambdaReceiver<'db>)> {
    if ctx.lambda_receiver_scopes.is_empty() {
        return Vec::new();
    }
    let scopes = &ctx.bwsm.scopes;
    let at = scopes.expr_scopes.get(&expr).copied();
    at.into_iter()
        .flat_map(|at| scopes.lambda_scopes(at))
        .filter_map(|scope| {
            ctx.lambda_receiver_scopes
                .get(&scope)
                .copied()
                .map(|literal| (scope, literal))
        })
        .collect()
}

/// The declared enclosing classes of `ctx.func` that are in scope as implicit
/// receivers in Kotlin, innermost first:
/// - Instance receivers stay in scope across `inner` classes and stop after the
///   first non-`inner` class.
/// - Enclosing `object` and `companion object` declarations are singletons, so
///   they remain in scope even outside a non-`inner` nested class (without
///   re-opening an ordinary class enclosing the object).
/// - When `include_companions` is `true`, each enclosing class's companion
///   object is yielded immediately after that class (even if the class's own
///   instance is not in scope).
pub(super) fn declared_kotlin_enclosing_receivers<'db>(
    ctx: &InferenceContext<'db>,
    include_companions: bool,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut push = |ty: Type<'db>| {
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && seen.insert(*base)
        {
            out.push(ty);
        }
    };
    let mut has_instance = true;
    for class in super::resolve::declared_enclosing_classes(ctx) {
        let (is_inner, is_object) = match class.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                let decl = ctx.type_decl(*base);
                (
                    decl.modifiers(ctx.db).contains(vlie_def::Modifiers::INNER),
                    matches!(
                        decl.kind(ctx.db),
                        vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
                    ),
                )
            }
            _ => (false, false),
        };
        if has_instance || is_object {
            push(class);
        }
        if has_instance {
            has_instance = is_inner;
        }
        if include_companions {
            for companion in companions_of(ctx, class) {
                push(companion);
            }
        }
    }
    out
}

/// The enclosing class instance receivers in scope for `ctx.func` in Kotlin,
/// innermost first: local/anonymous classes enclosing the body, then declared
/// enclosing classes stopping ordinary instances at the first non-`inner`
/// nested class while keeping enclosing `object` / `companion object`
/// receivers in scope.
pub(super) fn enclosing_instance_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    if !is_in_class(ctx) {
        return out;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        out.push(enclosing_class_type_with_identity_args(ctx));
        let mut func = ctx.func;
        while func.inner_class(ctx.db).is_some() {
            func = vlie_hir::declaring_function(ctx.db, func);
            if let Some(ty) = inner_class_type(ctx, func) {
                out.push(ty);
            }
        }
    }
    out.extend(declared_kotlin_enclosing_receivers(ctx, false));
    out
}

/// The enclosing class and companion receivers of `ctx.func` in Kotlin,
/// innermost first: local/anonymous classes with their companions, then
/// declared enclosing classes stopping ordinary instance receivers at the first
/// non-`inner` class while keeping enclosing `object` / `companion object`
/// receivers and outer companion objects once without duplicating the current
/// companion.
pub(super) fn kotlin_enclosing_class_and_companion_receivers<'db>(
    ctx: &InferenceContext<'db>,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut push_unique = |ty: Type<'db>| {
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && seen.insert(*base)
        {
            out.push(ty);
        }
    };
    if !is_in_class(ctx) {
        return out;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        let first = enclosing_class_type_with_identity_args(ctx);
        push_unique(first);
        for comp in companions_of(ctx, first) {
            push_unique(comp);
        }
        let mut func = ctx.func;
        while func.inner_class(ctx.db).is_some() {
            func = vlie_hir::declaring_function(ctx.db, func);
            if let Some(ty) = inner_class_type(ctx, func) {
                push_unique(ty);
                for comp in companions_of(ctx, ty) {
                    push_unique(comp);
                }
            }
        }
    }
    for class in declared_kotlin_enclosing_receivers(ctx, true) {
        push_unique(class);
    }
    out
}

/// The class types whose members the body reads without a receiver, innermost
/// first, the function literals' apart: those of the extension it belongs
/// to, of the enclosing classes and of the receivers around them.
pub(super) fn body_receivers<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let classes = if super::flow::is_java(ctx) {
        implicit_receiver_candidates(ctx)
    } else {
        kotlin_enclosing_class_and_companion_receivers(ctx)
    };
    extension_type(ctx, None)
        .into_iter()
        .chain(classes)
        .chain(
            receivers_around_class(ctx)
                .into_iter()
                .map(|around| around.ty),
        )
        .flat_map(|receiver| member_classes(ctx, receiver))
        .collect()
}

/// The implicit receivers at `expr`, innermost first, in exact lexical order.
/// Empty at a file's scope.
pub(super) fn implicit_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<Type<'db>> {
    lexical_receivers(ctx, expr)
        .into_iter()
        .map(|receiver| receiver.ty)
        .collect()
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

/// The extension functions named `name` that a receiver a function literal,
/// an extension, or a smart cast gives at `expr` has as members, as a DSL's
/// `operator fun String.unaryPlus()` is one of its builder: those `accepts`
/// takes of the nearest receiver with one.
pub(super) fn member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let receivers = lexical_receivers(ctx, expr);
    let smart_cast_end = receivers
        .iter()
        .rposition(|receiver| receiver.smart_cast)
        .map_or(0, |outermost| outermost + 1);
    receivers
        .into_iter()
        .enumerate()
        .filter(|(index, receiver)| {
            *index < smart_cast_end
                || receiver.resolves_members
                || matches!(receiver.id, PropertyReceiver::Extension(_))
        })
        .map(|(_, receiver)| extension_functions_of(ctx, receiver.ty, name, accepts))
        .find(|functions| !functions.is_empty())
        .unwrap_or_default()
}

/// The extension functions named `name` that `class` declares and the code
/// can access through `site_ty`, the class it is reached through (whose
/// parameterized supertypes are `supers`).
fn declared_extension_functions<'db>(
    ctx: &InferenceContext<'db>,
    site_ty: Type<'db>,
    supers: &[Type<'db>],
    class: Type<'db>,
    name: &str,
) -> Vec<ResolvedName<'db>> {
    let (TypeKind::Applied { base: site, .. }, TypeKind::Applied { base: owner, .. }) =
        (site_ty.kind(ctx.db), class.kind(ctx.db))
    else {
        return Vec::new();
    };
    let (site, owner) = (*site, *owner);
    super::call::declared_methods_named(ctx, owner, name)
        .into_iter()
        .filter(|&index| {
            !super::resolve::kotlin_member_hidden(ctx, site, owner, index)
                && !super::call::replaced_by_delegation(ctx, site, supers, (owner, index))
        })
        .map(|member_index| ResolvedName::Member {
            owner,
            member_index,
        })
        .filter(|function| {
            super::call::is_extension_function(ctx, function)
                && vlie_resolve::is_kotlin_callable_available(ctx.db, function, ctx.file)
        })
        .collect()
}

/// The extension functions named `name` that `accepts` takes among the
/// members of a receiver of type `receiver`, those of the first of its
/// classes and supertypes with one.
fn extension_functions_of<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let declared = |site: Type<'db>, supers: &[Type<'db>], class: Type<'db>| {
        declared_extension_functions(ctx, site, supers, class, name)
            .into_iter()
            .map(|function| Reached::through(ctx, function, receiver))
            .filter(|function| accepts(function))
            .collect::<smallvec::SmallVec<[_; 1]>>()
    };
    member_classes(ctx, receiver)
        .into_iter()
        .find_map(|class| {
            let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            std::iter::once(class)
                .chain(super::call::overriders_first(ctx, &supers, &|class| {
                    super::call::declares_method_named(ctx, class, name)
                }))
                .map(|declaring| declared(class, &supers, declaring))
                .find(|functions| !functions.is_empty())
        })
        .unwrap_or_default()
}

/// Every member extension named `name` of the implicit receivers at `expr`
/// that the code can access: the functions, and for a property access the
/// properties too. A call resolves among those of the first class that has
/// one it takes; a call that none takes counts them all.
pub(super) fn all_member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    access: super::call::ReceiverAccess,
) -> Vec<ResolvedName<'db>> {
    let mut found = Vec::new();
    for receiver in lexical_receivers(ctx, expr) {
        let sites: Vec<(Type<'db>, std::sync::Arc<[Type<'db>]>)> = member_classes(ctx, receiver.ty)
            .into_iter()
            .map(|site| {
                let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, site);
                (site, supers)
            })
            .collect();
        let functions = sites.iter().flat_map(|(site, supers)| {
            let site = *site;
            std::iter::once(site)
                .chain(super::call::overriders_first(ctx, supers, &|class| {
                    super::call::declares_method_named(ctx, class, name)
                }))
                .flat_map(move |declaring| {
                    declared_extension_functions(ctx, site, supers, declaring, name)
                        .into_iter()
                        .map(move |function| {
                            let signature =
                                Candidate::member_extension_function(ctx, &function, site);
                            (function, signature)
                        })
                })
        });
        found.extend(one_per_signature(ctx, functions));
        if let super::call::ReceiverAccess::Property(use_site) = access {
            let properties = sites.iter().flat_map(|(site, supers)| {
                let site = *site;
                let extra_supers: &[Type<'db>] = match site.kind(ctx.db) {
                    TypeKind::Applied { base, .. }
                        if vlie_hir::is_local_or_anonymous(ctx.db, *base) =>
                    {
                        supers
                    }
                    _ => &[],
                };
                std::iter::once(site)
                    .chain(extra_supers.iter().copied())
                    .flat_map(move |declaring| {
                        super::extension_property::declared_by(ctx, declaring, name, use_site)
                            .into_iter()
                            .map(move |property| {
                                let signature =
                                    Candidate::extension_property(ctx, &property, Some(site));
                                (property, signature)
                            })
                    })
            });
            found.extend(one_per_signature(ctx, properties));
        }
    }
    found
}

/// The declarations of `members` without those an earlier one has the
/// signature of: a receiver's member scope holds one for an override and the
/// declaration it overrides, or for the same one of two bounds.
fn one_per_signature<'db>(
    ctx: &InferenceContext<'db>,
    members: impl Iterator<Item = (ResolvedName<'db>, Option<Candidate<'db>>)>,
) -> Vec<ResolvedName<'db>> {
    let mut met: Vec<(Candidate<'db>, Vec<Type<'db>>)> = Vec::new();
    let mut found = Vec::new();
    for (name, signature) in members {
        if let Some(candidate) = signature {
            let erased: Vec<Type<'db>> = candidate
                .params
                .iter()
                .map(|&param| super::overload::erasure(ctx, param))
                .collect();
            let repeated = met.iter().any(|(other, params)| {
                super::kotlin_call::same_override_parameters(
                    ctx,
                    (other, params),
                    (&candidate, &erased),
                )
            });
            if repeated {
                continue;
            }
            met.push((candidate, erased));
        }
        found.push(name);
    }
    found
}

/// The class types whose members a receiver of type `ty` has. Kotlin
/// member selection and extension applicability read the same bounds, including
/// the member scope of a platform type's lower bound.
pub(super) fn member_classes<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Vec<Type<'db>> {
    if crate::kotlin_view::is_kotlin(ctx.view) {
        let ty = ctx.pcla.receiver_lookup_type(ctx.db, ty);
        return super::receiver_bounds::receiver_bound_classes(ctx, ty)
            .into_classes()
            .into_vec();
    }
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

/// A declaration that a lookup of a Kotlin call's name found, with how the
/// call reaches it. A member extension of a generic class takes that class's
/// type arguments from its dispatch receiver, so one declaration is another
/// candidate through each implicit receiver that has it for a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reached<'db> {
    pub(crate) name: ResolvedName<'db>,
    /// The dispatch receiver, for a member extension of a generic class.
    dispatch: Option<Type<'db>>,
}

impl<'db> std::ops::Deref for Reached<'db> {
    type Target = ResolvedName<'db>;

    fn deref(&self) -> &ResolvedName<'db> {
        &self.name
    }
}

impl<'db> Reached<'db> {
    /// `name` as it is declared.
    pub(super) fn declared(name: ResolvedName<'db>) -> Self {
        Self {
            name,
            dispatch: None,
        }
    }

    /// The last sighting of a declaration in unsuccessful tower resolution.
    /// K2's override filtering replaces an earlier occurrence of the same
    /// declaration with the later one even when their dispatch types differ.
    pub(super) fn refused(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
    ) -> Self {
        Self::each(ctx, expr, name)
            .pop()
            .unwrap_or_else(|| Self::declared(name.clone()))
    }

    /// The member extension `name` through the dispatch receiver `dispatch`.
    fn through(ctx: &InferenceContext<'db>, name: ResolvedName<'db>, dispatch: Type<'db>) -> Self {
        let dispatch = generic_owner(ctx, &name).map(|_| dispatch);
        Self { name, dispatch }
    }

    /// `name` through each implicit receiver at `expr` that can dispatch it,
    /// innermost first, reusing cached receiver-to-owner sets when provided.
    fn each_with(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        implicits: &mut Option<Vec<(Type<'db>, rustc_hash::FxHashSet<TypeId<'db>>)>>,
        name: &ResolvedName<'db>,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let owner =
            generic_owner(ctx, name).filter(|_| super::call::is_extension_function(ctx, name));
        let mut each: smallvec::SmallVec<[Self; 1]> = smallvec::SmallVec::new();
        if let Some(owner) = owner {
            let receivers = implicits.get_or_insert_with(|| {
                implicit_receivers(ctx, expr)
                    .into_iter()
                    .map(|receiver| {
                        let mut owners = rustc_hash::FxHashSet::default();
                        for class in member_classes(ctx, receiver) {
                            if let TypeKind::Applied { base, .. } = class.kind(ctx.db) {
                                owners.insert(*base);
                            }
                            for sup in
                                crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                                    .iter()
                            {
                                if let TypeKind::Applied { base, .. } = sup.kind(ctx.db) {
                                    owners.insert(*base);
                                }
                            }
                        }
                        (receiver, owners)
                    })
                    .collect()
            });
            for (receiver, owners) in receivers.iter() {
                if owners.contains(&owner) {
                    each.push(Self {
                        name: name.clone(),
                        dispatch: Some(*receiver),
                    });
                }
            }
        }
        if each.is_empty() {
            each.push(Self::declared(name.clone()));
        }
        each
    }

    /// `name` through each implicit receiver at `expr` that can dispatch it,
    /// innermost first. Never empty: a declaration that needs no dispatch
    /// receiver's type arguments is there once.
    fn each(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let mut implicits = None;
        Self::each_with(ctx, expr, &mut implicits, name)
    }

    /// `name` as the call that found `reached` reaches it.
    pub(super) fn among(reached: &[Self], name: &ResolvedName<'db>) -> Self {
        let found = reached.iter().find(|found| found.name == *name);
        found.map_or_else(|| Self::declared(name.clone()), Self::clone)
    }

    /// `name` through the innermost implicit receiver at `expr` with which
    /// `accepts` takes it.
    pub(super) fn find(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
        accepts: &dyn Fn(&Self) -> bool,
    ) -> Option<Self> {
        Self::each(ctx, expr, name).into_iter().find(accepts)
    }

    /// The declarations `names`, which a lookup found for `accepts`, each
    /// through the receiver with which it takes it.
    pub(super) fn all(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl IntoIterator<Item = ResolvedName<'db>>,
        accepts: &dyn Fn(&Self) -> bool,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let mut implicits = None;
        names
            .into_iter()
            .map(|name| {
                let mut each = Self::each_with(ctx, expr, &mut implicits, &name);
                let taken = match each.len() {
                    1 => 0,
                    _ => each.iter().position(accepts).unwrap_or_default(),
                };
                each.swap_remove(taken)
            })
            .collect()
    }

    /// The extension `name` as a call at `expr` on a value of type `receiver`
    /// reaches it: through the innermost implicit receiver with which it takes
    /// that value, or the innermost of all when it takes it with none.
    pub(crate) fn on_value(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
        receiver: Type<'db>,
    ) -> Self {
        let mut each = Self::each(ctx, expr, name);
        let taken = each
            .iter()
            .position(|name| super::call::takes_receiver(ctx, name, Some(receiver)))
            .unwrap_or_default();
        each.swap_remove(taken)
    }

    /// Where the call reaches the declaration's class's type arguments from.
    pub(crate) fn site(&self, ctx: &InferenceContext<'db>) -> Site<'db> {
        match (self.dispatch, generic_owner(ctx, &self.name)) {
            (Some(dispatch), Some(owner)) => Site::dispatched(ctx, dispatch, owner),
            _ => Site::Declared,
        }
    }

    /// The dispatch receiver type, when this candidate is reached through one.
    pub(super) fn dispatch_type(&self) -> Option<Type<'db>> {
        self.dispatch
    }

    /// Whether the declaration is reached through a dispatch receiver whose
    /// type arguments it takes.
    pub(super) fn is_dispatched(&self) -> bool {
        self.dispatch.is_some()
    }
}

/// The class that declares the member `name`, when it or a class around it
/// has type parameters. A file's facade has none.
fn generic_owner<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<TypeId<'db>> {
    let (ResolvedName::Member { owner, .. }
    | ResolvedName::Extension {
        receiver: owner, ..
    }) = *name
    else {
        return None;
    };
    vlie_def::class_and_enclosing(ctx.db, owner)
        .into_iter()
        .any(|class| !vlie_hir::class_type_params(ctx.db, ctx.view, class).is_empty())
        .then_some(owner)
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

/// The class that the Kotlin receiver `receiver_expr` is the name of, where
/// that name gives no instance of it. A class's name reaches the class's static
/// members and its companion object ([`companion_value`]), never an instance
/// member; an `object`'s name is its instance.
pub(super) fn class_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    receiver_expr: ExprId<'db>,
) -> Option<TypeId<'db>> {
    use vlie_def::DeclKind;
    let class = ctx.in_progress.type_name(receiver_expr)?;
    if super::flow::is_java(ctx) || class.is(ctx.db, vlie_salsa::WellKnownType::KotlinUnit) {
        return None;
    }
    (!matches!(
        ctx.type_decl(class).kind(ctx.db),
        DeclKind::Object | DeclKind::CompanionObject
    ))
    .then_some(class)
}

/// `scope` as it applies to a receiver of type `receiver`: a Kotlin companion
/// object is a value, also where a class's name stands for it, so it gives no
/// static field.
pub(super) fn narrow_field_scope<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    scope: FieldScope,
) -> FieldScope {
    let companion = matches!(
        receiver.kind(ctx.db),
        TypeKind::Applied { base, .. }
            if ctx.type_decl(*base).kind(ctx.db) == vlie_def::DeclKind::CompanionObject
    );
    if companion && !super::flow::is_java(ctx) {
        FieldScope::InstanceOnly
    } else {
        scope
    }
}

/// The class that the call `expr_id` is written through the name of, where
/// `receiver`, the type of its receiver, is that class
/// ([`class_qualifier`]).
pub(super) fn call_class_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
) -> Option<TypeId<'db>> {
    let Expr::Call {
        receiver: Some(written),
        ..
    } = ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return None;
    };
    class_qualifier(ctx, written).filter(|class| class == base)
}

/// The companion object that the name of `class` stands for as a receiver.
pub(super) fn companion_value<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let companion = vlie_def::companion_type_id_in(ctx.db, ctx.view, class)?;
    Some(crate::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        companion,
        Nullability::NotNull,
    ))
}

/// The property `name` a receiver of type `receiver` has, its own or an
/// inherited one, and its type there.
pub(super) fn member_property<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    member_property_for_use(ctx, receiver, name, scope, vlie_def::KotlinApiUseSite::Read)
}

/// Like [`member_property`], observing Kotlin API-version bounds for
/// `use_site`.
pub(super) fn member_property_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let field =
        super::resolve::select_field_on_receiver_for_use(ctx, receiver, name, scope, use_site)?;
    let resolved = ResolvedName::Extension {
        receiver: field.owner,
        member_index: field.member_index,
    };
    Some((resolved, field.ty))
}

/// The labeled receiver around a local or anonymous class that `ctx.func`
/// belongs to, walking outward in lexical innermost-first order through each
/// enclosing inner class and the function literals around its declaration.
/// Each lambda scope's label is read in O(1) from `InferenceResult`.
fn labeled_receiver_around_class<'db>(
    ctx: &InferenceContext<'db>,
    label: &str,
) -> Option<(PropertyReceiver<'db>, Type<'db>)> {
    let mut inner = ctx.func;
    while let Some(site) = vlie_resolve::capture_site(ctx.db, inner) {
        if let Some(ty) = inner_class_type(ctx, inner)
            && let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && base
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|name| name.as_str() == label)
        {
            return Some((PropertyReceiver::Dispatch(*base), ty));
        }
        let live = ctx.live_pcla_ancestors.get(&site.owner);
        let inferred = live
            .is_none()
            .then(|| crate::inference_cyclic(ctx.db, site.owner));
        for scope in site.body.scopes.lambda_scopes(site.scope) {
            let receiver = live
                .and_then(|frame| frame.receivers.get(&scope))
                .map(|entry| (entry.ty, entry.label.as_deref()))
                .or_else(|| inferred.as_ref()?.lambda_receiver_with_label(scope));
            if let Some((ty, Some(recv_label))) = receiver
                && recv_label == label
            {
                return Some((
                    PropertyReceiver::Lambda {
                        owner: site.owner,
                        scope,
                    },
                    ty,
                ));
            }
        }
        if site.owner.inner_class(ctx.db).is_some()
            && let Some(ty) = inner_extension_type_of(ctx, site.owner, Some(label))
        {
            return Some((PropertyReceiver::Extension(site.owner), ty));
        }
        inner = site.owner;
    }
    None
}

/// Keep receiver identity separate from type. In `class C { fun C.f() }`,
/// `this@C` and `this@f` have equal types but can refer to different objects,
/// and two nested `with(a) { with(b) { ... } }` lambdas of one class carry
/// distinct lambda-scope identities.
pub(super) fn kotlin_this<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    label: Option<&str>,
) -> Option<(PropertyReceiver<'db>, Type<'db>)> {
    if let Some((scope, literal)) = enclosing_receivers(ctx, expr)
        .into_iter()
        .find(|(_, literal)| label.is_none_or(|label| is_labeled(ctx, literal.lambda, label)))
    {
        return Some((
            PropertyReceiver::Lambda {
                owner: ctx.func,
                scope,
            },
            literal.ty,
        ));
    }
    if ctx.func.inner_class(ctx.db).is_some()
        && let Some(ty) = inner_extension_type(ctx, label)
    {
        return Some((PropertyReceiver::Extension(ctx.func), ty));
    }
    if let Some(label) = label {
        if let Some(found) = labeled_receiver_around_class(ctx, label) {
            return Some(found);
        }
        if let Some(ty) = declared_extension_type(ctx, Some(label)) {
            return Some((PropertyReceiver::Extension(outermost_function(ctx)), ty));
        }
        let ty = labeled_class(ctx, label)?;
        let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
            return None;
        };
        return Some((PropertyReceiver::Dispatch(*base), ty));
    }
    if ctx.func.inner_class(ctx.db).is_none()
        && let Some(ty) = declared_extension_type(ctx, None)
    {
        return Some((PropertyReceiver::Extension(ctx.func), ty));
    }
    let ty = is_in_class(ctx).then(|| enclosing_class_type_with_identity_args(ctx))?;
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return None;
    };
    Some((PropertyReceiver::Dispatch(*base), ty))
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
        None => {
            if !is_in_class(ctx) {
                return None;
            }
            enclosing_class_type_with_identity_args(ctx)
        }
        Some(label) => labeled_class(ctx, label)?,
    };
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return None;
    };
    let direct: Box<[Type<'db>]> = crate::supertypes::direct_supertypes(ctx.db, ctx.view, *base)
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
    let Some(supertype) = supertype else {
        return Some(match *direct {
            [] => crate::kotlin_view::top_class(ctx.db, ctx.view),
            [only] => only,
            _ => Type::new(ctx.db, TypeKind::Intersection(direct), Nullability::NotNull),
        });
    };
    let named = resolve_type_ref_in_body_scope(ctx, supertype, ctx.expr_position(expr_id));
    let TypeKind::Applied { base: wanted, .. } = named.kind(ctx.db) else {
        return None;
    };
    if let Some(&found) = direct
        .iter()
        .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if base == wanted))
    {
        return Some(found);
    }
    let top = crate::kotlin_view::top_class(ctx.db, ctx.view);
    let is_top = matches!(top.kind(ctx.db), TypeKind::Applied { base, .. } if base == wanted);
    if is_top
        && !direct.iter().any(|s| {
            matches!(
                s.kind(ctx.db),
                TypeKind::Applied { base, .. }
                    if ctx.type_decl(*base).kind(ctx.db) == vlie_def::DeclKind::Class
            )
        })
    {
        return Some(top);
    }
    None
}

/// Give the unqualified `super` at `receiver` the type of the supertype
/// whose member `name` the access through it reaches: a method that takes
/// `arity` arguments, or a property when that is `None`. One of
/// [`crate::kotlin_super_candidates`] is that supertype, and none leaves the
/// first supertype of all. Two or more make the access ambiguous, which
/// reaches no member: `super` then has the error type, so nothing is said of
/// a member picked at random.
pub(super) fn select_super<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    name: &str,
    arity: Option<usize>,
) {
    if super::flow::is_java(ctx)
        || !matches!(
            ctx.bwsm.body.exprs[receiver],
            Expr::Super {
                supertype: None,
                ..
            }
        )
    {
        return;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return;
    };
    let lone = [ty];
    let direct: &[Type<'db>] = match ty.kind(ctx.db) {
        TypeKind::Intersection(direct) => direct,
        TypeKind::Applied { .. } => &lone,
        _ => return,
    };
    let class_of = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    let classes: Vec<_> = direct.iter().filter_map(|&t| class_of(t)).collect();
    let access = arity.map_or(crate::SuperAccess::Property, |arguments| {
        crate::SuperAccess::Call { arguments }
    });
    let name = vlie_def::Name::new(name);
    let selected = match crate::kotlin_super_candidates(ctx.db, ctx.view, &classes, &name, access)[..]
    {
        [] => direct.first().copied().map(InferTy::Resolved),
        [class] => Some(InferTy::Resolved(
            direct
                .iter()
                .copied()
                .find(|&t| class_of(t) == Some(class))
                // A candidate that is no direct supertype is `Any`.
                .unwrap_or_else(|| crate::kotlin_view::top_class(ctx.db, ctx.view)),
        )),
        _ => Some(ctx.error_ty()),
    };
    if let Some(selected) = selected {
        ctx.in_progress.record_expr(receiver, selected);
    }
}

/// The enclosing class that `label` names.
fn labeled_class<'db>(ctx: &InferenceContext<'db>, label: &str) -> Option<Type<'db>> {
    enclosing_instance_classes(ctx).into_iter().find(|ty| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if base.fqn(ctx.db).class_path.last().is_some_and(|name| name.as_str() == label))
    })
}

#[cfg(test)]
mod tests {
    use vlie_hir::{Expr, FunctionLoc};
    use vlie_salsa::{TestDb, WellKnownType};
    use vlie_types::TypeKind;

    use crate::context::InferenceContext;

    #[test]
    fn kotlin_super_without_explicit_supertype_resolves_to_kotlin_any() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "class Plain {
                fun s(): String = super.toString()
            }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let super_expr = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Super { .. }).then_some(id))
            .expect("super expression in body");
        let inferred = crate::inference_cyclic(db, func);
        let super_ty = inferred
            .expr_types
            .get(super_expr)
            .expect("super expression typed");
        let TypeKind::Applied { base, .. } = super_ty.kind(db) else {
            panic!(
                "expected Applied type for super, got {:?}",
                super_ty.kind(db)
            );
        };
        assert!(
            base.is(db, WellKnownType::KotlinAny),
            "expected kotlin.Any for super on Plain, got {:?}",
            base.fqn(db)
        );
        let diags = crate::type_diagnostics(db, sf);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }

    #[test]
    fn this_at_outer_does_not_resolve_inside_non_inner_nested_class() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "class Outer {
                class Nested {
                    fun f() { this@Outer }
                }
                inner class Inner {
                    fun g() { this@Outer }
                }
            }",
        );
        db.seal_workspace();
        let db = db.db();
        let sf = db.lookup_file(file_id).expect("source file");
        let imports = vlie_resolve::file_import_map(db, sf);

        let nested_loc = vlie_def::ItemLoc::top_level(0).nested(0);
        let nested_fn = FunctionLoc::of_member(db, file_id, nested_loc, 0);
        let nested_body = vlie_hir::function_body(db, nested_fn);
        let nested_this = nested_body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
            .expect("this@Outer in Nested");
        let nested_ctx = InferenceContext::new(db, nested_fn, nested_body, imports.clone());
        assert!(
            super::kotlin_this(&nested_ctx, nested_this, Some("Outer")).is_none(),
            "this@Outer must not resolve inside a non-inner nested class"
        );

        let inner_loc = vlie_def::ItemLoc::top_level(0).nested(1);
        let inner_fn = FunctionLoc::of_member(db, file_id, inner_loc, 0);
        let inner_body = vlie_hir::function_body(db, inner_fn);
        let inner_this = inner_body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
            .expect("this@Outer in Inner");
        let inner_ctx = InferenceContext::new(db, inner_fn, inner_body, imports);
        assert!(
            super::kotlin_this(&inner_ctx, inner_this, Some("Outer")).is_some(),
            "this@Outer must resolve inside an inner class"
        );
    }
}
