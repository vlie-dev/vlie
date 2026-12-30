// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin smart casts follow the receiver selected by name resolution.
//! A loop can ask about a write before the walk has typed its target.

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
    declared_extension_type(ctx, None).map(|ty| ScopedReceiver {
        id: PropertyReceiver::Extension(outermost_function(ctx)),
        ty,
        // `vlie-resolve` searches the receiver of the body's own function.
        resolves_members: ctx.func.inner_class(ctx.db).is_some(),
        smart_cast: false,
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

/// The class types whose members the body reads without a receiver, innermost
/// first, the function literals' apart: those of the extension it belongs
/// to, of the enclosing classes and of the receivers around them.
pub(super) fn body_receivers<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    extension_type(ctx, None)
        .into_iter()
        .chain(implicit_receiver_candidates(ctx))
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

/// The extension functions named `name` that a receiver a function literal or
/// an extension gives at `expr` has as members, as a DSL's
/// `operator fun String.unaryPlus()` is one of its builder: those `accepts`
/// takes of the nearest receiver with one.
pub(super) fn member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    member_call_receivers(ctx, expr)
        .into_iter()
        .map(|receiver| receiver.ty)
        .chain(extension_type(ctx, None))
        .chain(
            receivers_around_class(ctx)
                .into_iter()
                .map(|around| around.ty),
        )
        .map(|receiver| extension_functions_of(ctx, receiver, name, accepts))
        .find(|functions| !functions.is_empty())
        .unwrap_or_default()
}

/// The extension functions named `name` that `class` declares and the code
/// can access through `site_ty`, the class it is reached through.
fn declared_extension_functions<'db>(
    ctx: &InferenceContext<'db>,
    site_ty: Type<'db>,
    class: Type<'db>,
    name: &str,
) -> Vec<ResolvedName<'db>> {
    let (TypeKind::Applied { base: site, .. }, TypeKind::Applied { base: owner, .. }) =
        (site_ty.kind(ctx.db), class.kind(ctx.db))
    else {
        return Vec::new();
    };
    let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, site_ty);
    let (site, owner) = (*site, *owner);
    super::call::declared_methods_named(ctx, owner, name)
        .into_iter()
        .filter(|&index| {
            !super::resolve::kotlin_member_hidden(ctx, site, owner, index)
                && !super::call::replaced_by_delegation(ctx, site, &supers, (owner, index))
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
    let declared = |site: Type<'db>, class: Type<'db>| {
        declared_extension_functions(ctx, site, class, name)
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
                .map(|declaring| declared(class, declaring))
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
        // The receiver's classes and bounds and their supertypes, a class
        // before what it inherits from.
        let classes: Vec<Type<'db>> = member_classes(ctx, receiver.ty)
            .into_iter()
            .flat_map(|class| {
                let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
                std::iter::once(class).chain(super::call::overriders_first(
                    ctx,
                    &supers,
                    &|class| super::call::declares_method_named(ctx, class, name),
                ))
            })
            .collect();
        let functions = classes.iter().flat_map(|&class| {
            declared_extension_functions(ctx, class, class, name)
                .into_iter()
                .map(move |function| {
                    let signature = Candidate::member_extension_function(ctx, &function, class);
                    (function, signature)
                })
        });
        found.extend(one_per_signature(ctx, functions));
        if let super::call::ReceiverAccess::Property(use_site) = access {
            let properties = classes.iter().flat_map(|&class| {
                super::extension_property::declared_by(ctx, class, name, use_site)
                    .into_iter()
                    .map(move |property| {
                        let signature = Candidate::extension_property(ctx, &property, Some(class));
                        (property, signature)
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
    /// innermost first. Never empty: a declaration that needs no dispatch
    /// receiver's type arguments is there once.
    fn each(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let owner =
            generic_owner(ctx, name).filter(|_| super::call::is_extension_function(ctx, name));
        let mut each: smallvec::SmallVec<[Self; 1]> = owner
            .into_iter()
            .flat_map(|owner| {
                implicit_receivers(ctx, expr)
                    .into_iter()
                    .filter(move |receiver| class_with_members_of(ctx, *receiver, owner).is_some())
            })
            .map(|dispatch| Self {
                name: name.clone(),
                dispatch: Some(dispatch),
            })
            .collect();
        if each.is_empty() {
            each.push(Self::declared(name.clone()));
        }
        each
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
        names
            .into_iter()
            .map(|name| {
                let mut each = Self::each(ctx, expr, &name);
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
    implicit_receiver_candidates(ctx).into_iter().find(|ty| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if base.fqn(ctx.db).class_path.last().is_some_and(|name| name.as_str() == label))
    })
}
