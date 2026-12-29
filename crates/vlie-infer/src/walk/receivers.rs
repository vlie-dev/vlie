// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin smart casts follow the receiver selected by name resolution.
//! A loop can ask about a write before the walk has typed its target.

use vlie_hir::{Expr, ExprId, FunctionLoc, PropertyReceiver, ScopeIdx};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::{InferenceContext, LambdaReceiver};
use crate::refinements::NarrowTarget;

use super::candidate::Site;
use super::resolve::{
    FieldScope, declared_enclosing_classes, enclosing_class_type_with_identity_args,
    implicit_receiver_candidates, inner_class_type, is_java_static_field, member_is_value,
    resolve_type_ref_in_body_scope, select_field_on_receiver,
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

/// One implicit receiver in the Kotlin lexical tower around an expression,
/// carrying its receiver identity and type.
#[derive(Copy, Clone)]
pub(super) struct ScopedReceiver<'db> {
    pub(super) id: PropertyReceiver<'db>,
    pub(super) ty: Type<'db>,
    /// True for receivers whose own members `vlie-resolve` does not include in
    /// `path_candidates` (function literals, inner-class extension members,
    /// and receivers around an enclosing local/anonymous class).
    pub(super) resolves_members: bool,
    /// Whether a smart cast gives the receiver a type other than the declared
    /// one.
    pub(super) smart_cast: bool,
}

/// The implicit receivers at `expr`, interleaved in exact lexical
/// innermost-first order (`REQ-8373`): current body lambdas, current body
/// extension, then each local/anonymous class followed by the lambdas and
/// extension around its declaration, and finally the enclosing item-tree
/// declared extension and classes (with their companions).
pub(super) fn lexical_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<ScopedReceiver<'db>> {
    let mut out = Vec::new();
    for (scope, literal) in enclosing_receivers(ctx, expr) {
        out.push(ScopedReceiver {
            id: PropertyReceiver::Lambda {
                owner: ctx.func,
                scope,
            },
            ty: literal.ty,
            resolves_members: true,
            smart_cast: false,
        });
    }
    let in_inner = ctx.func.inner_class(ctx.db).is_some();
    if in_inner {
        if let Some(ty) = inner_extension_type(ctx, None) {
            out.push(ScopedReceiver {
                id: PropertyReceiver::Extension(ctx.func),
                ty,
                resolves_members: true,
                smart_cast: false,
            });
        }
    } else if let Some(ty) = declared_extension_type(ctx, None) {
        out.push(ScopedReceiver {
            id: PropertyReceiver::Extension(ctx.func),
            ty,
            resolves_members: false,
            smart_cast: false,
        });
    }
    let push_class = |out: &mut Vec<ScopedReceiver<'db>>, class: Type<'db>| {
        if let TypeKind::Applied { base, .. } = class.kind(ctx.db) {
            out.push(ScopedReceiver {
                id: PropertyReceiver::Dispatch(*base),
                ty: class,
                resolves_members: false,
                smart_cast: false,
            });
        }
        for companion in companions_of(ctx, class) {
            if let TypeKind::Applied { base, .. } = companion.kind(ctx.db) {
                out.push(ScopedReceiver {
                    id: PropertyReceiver::Dispatch(*base),
                    ty: companion,
                    resolves_members: false,
                    smart_cast: false,
                });
            }
        }
    };
    let mut inner = ctx.func;
    while let Some(site) = vlie_resolve::capture_site(ctx.db, inner) {
        if let Some(class) = inner_class_type(ctx, inner) {
            push_class(&mut out, class);
        }
        let inferred = crate::inference_cyclic(ctx.db, site.owner);
        for scope in site.body.scopes.lambda_scopes(site.scope) {
            if let Some(ty) = inferred.lambda_receiver(scope) {
                out.push(ScopedReceiver {
                    id: PropertyReceiver::Lambda {
                        owner: site.owner,
                        scope,
                    },
                    ty,
                    resolves_members: true,
                    smart_cast: false,
                });
            }
        }
        if site.owner.inner_class(ctx.db).is_some()
            && let Some(ty) = inner_extension_type_of(ctx, site.owner, None)
        {
            out.push(ScopedReceiver {
                id: PropertyReceiver::Extension(site.owner),
                ty,
                resolves_members: true,
                smart_cast: false,
            });
        }
        inner = site.owner;
    }
    if in_inner && let Some(ty) = declared_extension_type(ctx, None) {
        out.push(ScopedReceiver {
            id: PropertyReceiver::Extension(outermost_function(ctx)),
            ty,
            resolves_members: true,
            smart_cast: false,
        });
    }
    for class in declared_enclosing_classes(ctx) {
        push_class(&mut out, class);
    }
    // `vlie-resolve` searched a receiver's declared type only, so a receiver a
    // smart cast narrows is asked for its members here.
    for receiver in &mut out {
        let narrowed = smart_cast_receiver(ctx, receiver.id, receiver.ty);
        if narrowed != receiver.ty {
            receiver.ty = narrowed;
            receiver.resolves_members = true;
            receiver.smart_cast = true;
        }
    }
    out
}

/// The type of the implicit receiver `id`, declared as `declared`, under the
/// smart casts in force.
pub(super) fn smart_cast_receiver<'db>(
    ctx: &InferenceContext<'db>,
    id: PropertyReceiver<'db>,
    declared: Type<'db>,
) -> Type<'db> {
    ctx.refinements
        .narrowed_type_target(&NarrowTarget::Receiver(id), declared, ctx.db)
}

/// The implicit receivers at `expr` that a bare name asks before reaching
/// `found`, innermost first: stops at the receiver whose own members
/// `vlie-resolve` resolved `found` from, while never stopping at a nearer
/// lambda or outer-class-enclosing receiver of the same type. A local
/// declaration comes before every receiver.
pub(super) fn scoped_receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<ScopedReceiver<'db>> {
    scoped_receivers_before_impl(ctx, expr, found, false)
}

/// Like [`scoped_receivers_before`], for bare property/value lookups: when
/// `found` holds only a non-value member (such as `AbstractMap.values()`),
/// includes the owning receiver so inference can still select an accessible
/// mapped Kotlin property (`Map.values`) on it. Inaccessible members do
/// not stop a value lookup at that receiver.
pub(super) fn scoped_value_receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<ScopedReceiver<'db>> {
    scoped_receivers_before_impl(ctx, expr, found, true)
}

fn scoped_receivers_before_impl<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
    include_non_value: bool,
) -> Vec<ScopedReceiver<'db>> {
    let (declaring, include_matching_owner) = match found.first() {
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. }) => return Vec::new(),
        Some(ResolvedName::Member {
            owner,
            member_index,
        }) => (
            Some((*owner, *member_index)),
            is_java_static_field(ctx, *owner, *member_index)
                || (include_non_value && !member_is_value(ctx, *owner, *member_index)),
        ),
        Some(ResolvedName::Extension {
            receiver: owner,
            member_index,
        }) => (
            Some((*owner, *member_index)),
            include_non_value
                && (is_java_static_field(ctx, *owner, *member_index)
                    || !member_is_value(ctx, *owner, *member_index)),
        ),
        _ => (None, false),
    };
    let mut out = Vec::new();
    for receiver in lexical_receivers(ctx, expr) {
        let matches_owner = !receiver.resolves_members
            && declaring.is_some_and(|(owner, index)| {
                class_with_members_of(ctx, receiver.ty, owner).is_some_and(|class| {
                    matches!(class.kind(ctx.db), TypeKind::Applied { base, .. }
                        if !include_non_value || !super::resolve::kotlin_member_hidden(ctx, *base, owner, index))
                })
            });
        if matches_owner {
            if include_matching_owner {
                out.push(receiver);
            }
            break;
        }
        out.push(receiver);
    }
    out
}

/// The receivers a call of a bare name asks for a member before it looks the
/// name up in scope, innermost first: those of the function literals around
/// `expr` and of the extension around them when a class declared in a body has
/// it for a member. `vlie-resolve` can't see what a smart cast adds to a
/// receiver, so with one in force every receiver out to the outermost smart
/// cast one is asked here too, and a nearer one still answers first.
pub(super) fn member_call_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<Type<'db>> {
    if !ctx.refinements.narrows_receivers() {
        return enclosing_receivers(ctx, expr)
            .into_iter()
            .map(|(_, literal)| literal.ty)
            .chain(inner_extension_type(ctx, None))
            .collect();
    }
    let receivers = lexical_receivers(ctx, expr);
    let smart_cast_end = receivers
        .iter()
        .rposition(|receiver| receiver.smart_cast)
        .map_or(0, |outermost| outermost + 1);
    let in_inner = ctx.func.inner_class(ctx.db).is_some();
    receivers
        .into_iter()
        .enumerate()
        .filter(|(index, receiver)| {
            *index < smart_cast_end
                || match receiver.id {
                    PropertyReceiver::Lambda { owner, .. } => owner == ctx.func,
                    PropertyReceiver::Extension(owner) => owner == ctx.func && in_inner,
                    PropertyReceiver::Dispatch(_) => false,
                }
        })
        .map(|(_, receiver)| receiver.ty)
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
    let declared = |receiver: Type<'db>, site: TypeId<'db>, class: Type<'db>| {
        let TypeKind::Applied { base: owner, .. } = *class.kind(ctx.db) else {
            return smallvec::SmallVec::new();
        };
        super::call::declared_methods_named(ctx, owner, name)
            .into_iter()
            .filter(|&index| !super::resolve::kotlin_member_hidden(ctx, site, owner, index))
            .map(|member_index| {
                let function = ResolvedName::Member {
                    owner,
                    member_index,
                };
                Reached::through(ctx, function, receiver)
            })
            .filter(|function| {
                super::call::is_extension_function(ctx, function) && accepts(function)
            })
            .collect::<smallvec::SmallVec<[_; 1]>>()
    };
    member_call_receivers(ctx, expr)
        .into_iter()
        .chain(extension_type(ctx, None))
        .chain(receivers_around_class(ctx))
        .flat_map(|receiver| {
            let classes = member_classes(ctx, receiver);
            classes.into_iter().map(move |class| (receiver, class))
        })
        .find_map(|(receiver, class)| {
            let TypeKind::Applied { base: site, .. } = *class.kind(ctx.db) else {
                return None;
            };
            let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            std::iter::once(class)
                .chain(super::call::overriders_first(ctx, &supers, name))
                .map(|class| declared(receiver, site, class))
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
    let field = select_field_on_receiver(ctx, receiver, name, scope)?;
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
        let inferred = crate::inference_cyclic(ctx.db, site.owner);
        for scope in site.body.scopes.lambda_scopes(site.scope) {
            if let Some((ty, Some(recv_label))) = inferred.lambda_receiver_with_label(scope)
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
