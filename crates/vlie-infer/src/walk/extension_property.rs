// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin extension properties, `val String.half: Int get() = length / 2`,
//! read through a receiver or, by a bare name, through an implicit one. A
//! member of the receiver always wins over an extension, the property of a
//! Java getter included.

use vlie_def::{Item, MemberItem};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;

use super::candidate::Candidate;
use super::java_property::{Getters, JavaProperty};
use super::kotlin_call::KotlinSelection;

/// A selected extension property and its type through both receivers.
pub(super) struct Property<'db> {
    /// The selected declaration.
    pub(super) name: ResolvedName<'db>,
    /// Its type with both receivers' type arguments substituted.
    pub(super) ty: Type<'db>,
    /// The extension receiver used to solve the property's type parameters.
    receiver: Type<'db>,
    /// The implicit dispatch receiver, when the property has one.
    pub(super) dispatch: Option<Type<'db>>,
}

impl<'db> Property<'db> {
    /// Check the selected dispatch receiver and publish constraints of the
    /// selected extension receiver.
    pub(super) fn check_dispatch(&self, ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
        if let Some(dispatch) = self.dispatch {
            super::flow::check_unsafe_dispatch(ctx, expr, dispatch);
        }
        if super::call::type_contains_any_postponed(ctx, self.receiver)
            && let Some(candidate) = Candidate::extension_property(ctx, &self.name, self.dispatch)
            && let Some(&formal) = candidate.params.first()
        {
            let formal = if let Some(own) = &candidate.type_params {
                let Some(solved) =
                    super::delegate::receiver_solution(ctx, &candidate, self.receiver)
                else {
                    return;
                };
                super::call::substitute_type_params(ctx, own.owner, formal, &solved)
            } else {
                formal
            };
            super::call::record_postponed_from_expected(ctx, expr, self.receiver, formal, None);
        }
    }
}

/// The nearest applicable extension property on a receiver, observing Kotlin
/// API-version bounds for `use_site`.
pub(super) fn on_receiver_for_use<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<Property<'db>> {
    on_receiver_matching_for_use(ctx, expr, name, receiver, use_site, &|_| true)
}

/// Search the property tower with the invocation's applicability predicate.
pub(super) fn on_receiver_matching<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    on_receiver_matching_for_use(
        ctx,
        expr,
        name,
        receiver,
        vlie_def::KotlinApiUseSite::Read,
        accepts,
    )
}

fn on_receiver_matching_for_use<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_def::KotlinApiUseSite,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    if receiver.has_error(ctx.db) {
        return None;
    }
    taking_receiver_for_use(ctx, expr, name, receiver, use_site, accepts).or_else(|| {
        // Recovery for a nullable receiver no property takes: the access
        // itself reports it.
        (receiver.nullability(ctx.db) == Nullability::Nullable).then(|| {
            let not_null = Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull);
            taking_receiver_for_use(ctx, expr, name, not_null, use_site, accepts)
        })?
    })
}

/// Whether a property `name` can be read at `expr` on a value of type
/// `receiver` as it is: a member of its type, unless the value may be null,
/// or an extension in scope.
pub(super) fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> bool {
    use super::resolve::{FieldScope, select_field};
    let member = receiver.nullability(ctx.db) == Nullability::NotNull
        && super::receivers::member_classes(ctx, receiver)
            .into_iter()
            .any(|class| select_field(ctx, class, name, FieldScope::InstanceOnly).is_some());
    member || taking_receiver(ctx, expr, name, receiver, &|_| true).is_some()
}

/// The accepted extension property of the nearest level that takes `receiver`
/// as it is written, a nullable one included (Kotlin specification, "Overload
/// resolution": a candidate is applicable only when the receiver is a subtype
/// of the one it declares). Only the chosen property's type counts as used.
pub(super) fn taking_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    taking_receiver_for_use(
        ctx,
        expr,
        name,
        receiver,
        vlie_def::KotlinApiUseSite::Read,
        accepts,
    )
}

fn taking_receiver_for_use<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_def::KotlinApiUseSite,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    if let Some(property) = schema_property(ctx, name, receiver).filter(accepts) {
        return Some(property);
    }
    let probe = |name: &ResolvedName<'db>, dispatch| {
        let property = Candidate::extension_property(ctx, name, dispatch)?;
        let result = super::delegate::extension_probe(ctx, &property, receiver)?;
        let property = Property {
            name: name.clone(),
            ty: result.probe(),
            receiver,
            dispatch,
        };
        Some((property, result))
    };
    let level = in_scope(ctx, expr, name, use_site, &|candidate, dispatch| {
        ctx.reads_if(|| probe(candidate, dispatch).is_some_and(|(property, _)| accepts(&property)))
    })?;
    let (mut property, result) = probe(&most_specific(ctx, &level, receiver), level.dispatch)?;
    property.ty = result.read(ctx);
    Some(property)
}

/// A generated extension property is supplied by the receiver's schema
/// and precedes source or binary extensions of the same name.
/// Like an ordinary non-null extension it answers a nullable access only
/// through the caller's recovery path.
fn schema_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    receiver: Type<'db>,
) -> Option<Property<'db>> {
    if !super::dataframe::is_configured(ctx) {
        return None;
    }
    let (member, _, ty) = crate::schema_properties(ctx.db, ctx.view, receiver)
        .into_iter()
        .find(|(_, column_name, _)| column_name == name)?;
    Some(Property {
        name: ResolvedName::Extension {
            receiver: member.owner,
            member_index: member.index,
        },
        ty,
        receiver,
        dispatch: None,
    })
}

/// The accepted properties of the nearest level of the tower that has one.
struct Level<'db> {
    /// The properties, in lookup order and never none.
    names: Vec<ResolvedName<'db>>,
    /// The implicit dispatch receiver that supplies them.
    dispatch: Option<Type<'db>>,
}

/// The property of `level` whose extension receiver is the most specific, by
/// the rule that selects among overloaded functions (Kotlin specification,
/// "Choosing the most specific candidate from the overload candidate set").
/// The first one stands for an ambiguous level.
fn most_specific<'db>(
    ctx: &InferenceContext<'db>,
    level: &Level<'db>,
    receiver: Type<'db>,
) -> ResolvedName<'db> {
    let first = level.names[0].clone();
    if level.names.len() == 1 {
        return first;
    }
    let candidates = level
        .names
        .iter()
        .filter_map(|name| Candidate::extension_property(ctx, name, level.dispatch))
        .collect();
    KotlinSelection::among(ctx, candidates, &[receiver], &[])
        .applicable_candidate()
        .map_or(first, |candidate| candidate.name.clone())
}

/// A property a bare name reads through an implicit receiver.
pub(super) enum ImplicitProperty<'db> {
    /// One a class or an extension declares, with its type.
    Declared(ResolvedName<'db>, Type<'db>),
    /// An extension property reached through both receivers.
    Extension(Property<'db>),
    /// One a Java getter gives the receiver.
    Java(Box<JavaProperty<'db>>),
}

/// The property a bare `name` at `expr` reads through an implicit receiver
/// it asks before `found`, the declarations a lookup by name alone gives it.
/// Each receiver, innermost first, is asked for a member, where it is a
/// function literal's, for the property of a Java getter, and then for an
/// extension. A member the body can't access comes last. One around the
/// class the body belongs to is asked for a member when nothing else has the
/// name.
pub(super) fn before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: &[ResolvedName<'db>],
) -> Option<ImplicitProperty<'db>> {
    // A recovery candidate that is a function cannot stop a property read
    // at its implicit receiver. Only a declared value sets that boundary.
    let found = found
        .iter()
        .position(|candidate| super::resolve::is_read_candidate(ctx, candidate))
        .map_or(&[][..], |index| &found[index..]);
    let use_site = if ctx.is_assignment_target(expr) {
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    let extends = in_scope(ctx, expr, name, use_site, &|_, _| true).is_some();
    let member = |receiver: Type<'db>| {
        super::receivers::member_property_for_use(
            ctx,
            receiver,
            name,
            super::resolve::FieldScope::InstanceOnly,
            use_site,
        )
        .map(|(property, ty)| ImplicitProperty::Declared(property, ty))
    };
    // What an accessible getter or extension gives beside a declared member.
    let accessible_provided = |receiver: Type<'db>| {
        super::java_property::find(ctx, expr, receiver, name, Getters::Accessible)
            .map(|property| ImplicitProperty::Java(Box::new(property)))
            .or_else(|| {
                (extends || super::dataframe::is_configured(ctx))
                    .then(|| on_receiver_for_use(ctx, expr, name, receiver, use_site))
                    .flatten()
                    .map(ImplicitProperty::Extension)
            })
    };
    let hidden_getter = |receiver: Type<'db>| {
        super::java_property::find(ctx, expr, receiver, name, Getters::Any)
            .map(|property| ImplicitProperty::Java(Box::new(property)))
    };
    let hidden = |receiver: Type<'db>| {
        super::resolve::kotlin_property_hidden_for_use(
            ctx,
            receiver,
            name,
            super::resolve::FieldScope::InstanceOnly,
            use_site,
        )
    };
    // Walk the interleaved lexical receiver tower up to the receiver
    // whose value supplied `found`. When the first resolved declaration
    // is a method or a static field, the owning receiver is included too:
    // its accessible instance property comes before the Java getter.
    // A nullable receiver gives a member only when nothing else does.
    // An inaccessible member or getter is a fallback after accessible
    // properties, getters, and extensions on the remaining receivers.
    // A readable accessor also prevents hidden-member recovery, even
    // though its method declaration still needs property projection.
    let found_has_accessible_value = found.iter().any(|candidate| match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            super::resolve::is_read_candidate(ctx, candidate)
                && !super::resolve::kotlin_member_denied(ctx, *owner, *member_index)
        }
        ResolvedName::ScriptProperty { .. } => true,
        _ => false,
    });
    let receivers = super::receivers::scoped_value_receivers_before(ctx, expr, found);
    for receiver in &receivers {
        if receiver.resolves_members
            && !found.is_empty()
            && receiver.ty.nullability(ctx.db) == Nullability::Nullable
        {
            continue;
        }
        // Each included receiver precedes the lexical value boundary and
        // selects its accessible declared property before a Java getter.
        if !hidden(receiver.ty)
            && let Some(read) = member(receiver.ty)
        {
            return Some(read);
        }
        if let Some(read) = accessible_provided(receiver.ty) {
            return Some(read);
        }
    }
    if extends
        && let Some(
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            },
        ) = found.first()
        && super::resolve::kotlin_member_denied(ctx, *owner, *member_index)
        && let Some(property) = on_implicit_receiver(ctx, expr, name)
    {
        return Some(ImplicitProperty::Extension(property));
    }
    // Defer reading the type of the nearest inaccessible member until
    // recovery. Its type can itself depend on the body being inferred.
    if !found_has_accessible_value {
        let mut hidden_fallback: Option<ImplicitProperty<'db>> = None;
        for receiver in receivers {
            if receiver.resolves_members
                && !found.is_empty()
                && receiver.ty.nullability(ctx.db) == Nullability::Nullable
            {
                continue;
            }
            let is_hidden = hidden(receiver.ty);
            hidden_fallback = if is_hidden {
                member(receiver.ty).or_else(|| hidden_getter(receiver.ty))
            } else {
                hidden_getter(receiver.ty)
            };
            if hidden_fallback.is_some() {
                break;
            }
        }
        return hidden_fallback;
    }
    None
}

/// The extension property a bare `name` at `expr` reads, with its type: one
/// for the innermost implicit receiver that fits any.
pub(super) fn on_implicit_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
) -> Option<Property<'db>> {
    let use_site = if ctx.is_assignment_target(expr) {
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    if !super::dataframe::is_configured(ctx) {
        in_scope(ctx, expr, name, use_site, &|_, _| true)?;
    }
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find_map(|receiver| on_receiver_for_use(ctx, expr, name, receiver, use_site))
}

/// The implicit receiver a bare name at `expr` that reads the extension
/// property `name` passes to it, the innermost one it takes. `None` when
/// `name` is no extension property.
pub(super) fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let dispatch = match *name {
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => super::receivers::implicit_receivers(ctx, expr)
            .into_iter()
            .find(|ty| super::receivers::class_with_members_of(ctx, *ty, owner).is_some()),
        _ => None,
    };
    let property = Candidate::extension_property(ctx, name, dispatch)?;
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find(|receiver| super::delegate::extension_result(ctx, &property, *receiver).is_some())
}

/// The type of the access `receiver.name` at `expr` when an extension
/// property gives it one. A class name stands for its companion object, or
/// for itself when it is an object.
pub(super) fn infer_access<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let receiver = match super::receivers::class_qualifier(ctx, receiver_expr) {
        Some(class) => super::receivers::companion_value(ctx, class)?,
        None => receiver,
    };
    let use_site = if ctx.is_assignment_target(expr) {
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    let property = on_receiver_for_use(ctx, expr, name, receiver, use_site)?;
    property.check_dispatch(ctx, expr);
    let mut ty = property.ty;
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = property.name
    {
        ctx.in_progress
            .field_resolutions
            .insert(expr, Some((owner, member_index)));
        if let Some(dispatch) = property.dispatch {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(expr, dispatch);
        }
        super::contract_returns::apply_getter_contracts(
            ctx,
            expr,
            receiver_expr,
            super::contracts::ContractSource::Getter {
                owner,
                member_index,
                receiver: property.receiver,
                dispatch: property.dispatch,
            },
        );
        ty = super::resolve::field_smartcast(
            ctx,
            expr,
            receiver_expr,
            name,
            owner,
            member_index,
            ty,
        );
    }
    Some(InferTy::Resolved(ty))
}

/// Whether the code can access the member property `candidate` names.
fn visible<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => !super::resolve::kotlin_member_denied(ctx, owner, member_index),
        _ => false,
    }
}

/// The extension properties named `name` that `accepts` takes among the
/// members of a dispatch receiver of type `dispatch` the code can access,
/// those of the first of its classes with one.
pub(super) fn of_dispatch<'db>(
    ctx: &InferenceContext<'db>,
    dispatch: Type<'db>,
    name: &str,
    use_site: vlie_def::KotlinApiUseSite,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Vec<ResolvedName<'db>> {
    super::receivers::member_classes(ctx, dispatch)
        .into_iter()
        .find_map(|class| {
            let TypeKind::Applied { base, .. } = *class.kind(ctx.db) else {
                return None;
            };
            let supers = if vlie_hir::is_local_or_anonymous(ctx.db, base) {
                crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class).to_vec()
            } else {
                Vec::new()
            };
            let names: Vec<_> = std::iter::once(class)
                .chain(supers)
                .flat_map(|ty| declared_by(ctx, ty, name, use_site))
                .filter(|candidate| accepts(candidate))
                .collect();
            (!names.is_empty()).then_some(names)
        })
        .unwrap_or_default()
}

/// The extension properties named `name` that the code can access among the
/// members of the class `ty`, its inherited ones included unless it is local
/// or anonymous, and that the Kotlin API version has for `use_site`.
pub(super) fn declared_by<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    name: &str,
    use_site: vlie_def::KotlinApiUseSite,
) -> Vec<ResolvedName<'db>> {
    let TypeKind::Applied { base, .. } = *ty.kind(ctx.db) else {
        return Vec::new();
    };
    vlie_resolve::extension_properties_of_dispatch_for_use(ctx.db, ctx.file, base, name, use_site)
        .into_iter()
        .filter(|candidate| visible(ctx, candidate))
        .collect()
}

/// The accepted properties of the nearest level and the dispatch receiver
/// that supplies them. The lexical resolver still handles imported and
/// top-level declarations.
fn in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    use_site: vlie_def::KotlinApiUseSite,
    accepts: &dyn Fn(&ResolvedName<'db>, Option<Type<'db>>) -> bool,
) -> Option<Level<'db>> {
    let level = |names: Vec<ResolvedName<'db>>, dispatch| {
        (!names.is_empty()).then_some(Level { names, dispatch })
    };
    let dispatches = super::receivers::implicit_receivers(ctx, expr);
    let through = |dispatch: Type<'db>| {
        let names = of_dispatch(ctx, dispatch, name, use_site, &|candidate| {
            accepts(candidate, Some(dispatch))
        });
        level(names, Some(dispatch))
    };
    // A nullable dispatch receiver answers only when no safe receiver or
    // lexical declaration can be used.
    if let Some(found) = dispatches
        .iter()
        .copied()
        .filter(|ty| ty.nullability(ctx.db) != Nullability::Nullable)
        .find_map(through)
    {
        return Some(found);
    }
    let lexical = vlie_resolve::resolve_extension_property_in_body_for_use(
        ctx.db,
        &vlie_resolve::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: super::resolve::path_scope(ctx, expr),
        },
        name,
        use_site,
        &ctx.resolution_facts(),
        &|candidate| {
            let (ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            }) = *candidate
            else {
                return false;
            };
            !dispatches
                .iter()
                .any(|ty| super::receivers::class_with_members_of(ctx, *ty, owner).is_some())
                && visible(ctx, candidate)
                && accepts(candidate, None)
        },
    );
    level(lexical.into_vec(), None).or_else(|| {
        dispatches
            .into_iter()
            .filter(|ty| ty.nullability(ctx.db) == Nullability::Nullable)
            .find_map(through)
    })
}

/// The source declaration of a property that is member `index` of `owner`,
/// or of its file when `owner` is the file's facade, with where it is.
pub(super) fn source_property<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u32,
) -> Option<(
    vlie_salsa::SourceFile,
    vlie_def::ItemLoc,
    u32,
    &'a vlie_def::PropertyItem,
)> {
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return None;
    };
    let file = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(file);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        let Item::Property(property) = tree.items.get(index as usize)? else {
            return None;
        };
        return Some((file, vlie_def::ItemLoc::top_level(index), 0, property));
    }
    let loc = vlie_def::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let MemberItem::Property(property) = vlie_def::class_member(tree, &loc, index)? else {
        return None;
    };
    Some((file, loc, index, property))
}
