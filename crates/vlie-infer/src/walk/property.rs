// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bodies of a Kotlin property, its value and its accessors: what the
//! property's declaration tells each one, and the type each one gives a
//! property that declares none.

use vlie_def::{PropertyItem, TypeRef};
use vlie_hir::{BodyOwner, ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep, ItemLoc};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, SourceFile, TypeId};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

use super::entry::resolve_inner_signature_type;
use super::extension_property::ImplicitProperty;
use super::flow::{infer_pat, let_binding_type};

/// The property whose value or accessor the body under inference is.
pub(super) fn property_under_inference(ctx: &InferenceContext<'_>) -> Option<PropertyItem> {
    if super::flow::is_java(ctx) {
        return None;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        return vlie_hir::inner_property_item(ctx.db, ctx.func);
    }
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    ctx.func
        .property_item(ctx.db, ctx.declarations(file))
        .cloned()
}

/// `ty`, written in the declaration of `property`, the one under inference,
/// whose own type parameters it may name.
pub(super) fn signature_type<'db>(
    ctx: &InferenceContext<'db>,
    property: &PropertyItem,
    ty: &TypeRef,
) -> Type<'db> {
    let own: Vec<(&str, u16)> = property
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, param)| Some((param.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let own_owner = (!own.is_empty())
        .then(|| super::resolve::own_type_param_owner(ctx))
        .flatten();
    if ctx.func.inner_class(ctx.db).is_some() {
        if !own.is_empty() && own_owner.is_none() {
            return Type::new_error(ctx.db);
        }
        return resolve_inner_signature_type(ctx, own_owner.map(|o| (own.as_slice(), o)), ty);
    }
    let class = super::resolve::enclosing_owner_type_id(ctx);
    if own.is_empty() {
        return crate::context::resolve_type_ref_with_owner(ctx.db, ctx.fim(), ty, class);
    }
    let Some(own_owner) = own_owner else {
        return Type::new_error(ctx.db);
    };
    let class_params = class
        .map(|class| vlie_hir::class_type_params(ctx.db, ctx.view, class))
        .unwrap_or_default();
    let class_names: Vec<(&str, u16)> = class_params
        .iter()
        .enumerate()
        .filter_map(|(i, param)| Some((param.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    crate::context::resolve_type_ref_with_type_params(
        ctx.db,
        ctx.fim(),
        ty,
        &own,
        own_owner,
        class.map(|class| (class_names.as_slice(), class)),
    )
}

/// Whether the body under inference is a property's accessor, and which one.
fn accessor_setter(ctx: &InferenceContext<'_>) -> Option<bool> {
    match ctx.func.inner_step(ctx.db).map(|step| step.member) {
        Some(InnerMember::Accessor { setter, .. }) => Some(setter),
        Some(_) => None,
        None => match ctx.func.owner(ctx.db) {
            BodyOwner::Accessor { setter, .. } => Some(setter),
            _ => None,
        },
    }
}

/// The declared type of the variable or property a Kotlin assignment to
/// `target` writes, whatever a smart cast makes of it when read; an unknown
/// type for a target only its own typing finds. The target names what a read
/// at its place would, so a function literal's receiver comes before the
/// classes around the literal.
pub(super) fn assigned_type<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
) -> InferTy<'db> {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let declared = match &hir.body.exprs[target] {
        vlie_hir::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir::Expr::Path(path) if path.segments.len() == 1 => {
            let name = &path.segments[0];
            let found = super::resolve::resolve_value_path(ctx, target, name);
            let nearer = match &found {
                candidate if super::resolve::is_local_read(ctx, candidate) => None,
                ResolvedName::Error => super::extension_property::before(ctx, target, name, &[]),
                _ => super::extension_property::before(
                    ctx,
                    target,
                    name,
                    std::slice::from_ref(&found),
                ),
            };
            if let Some(nearer) = nearer {
                Some(InferTy::Resolved(match nearer {
                    ImplicitProperty::Declared(property, ty) => {
                        ctx.in_progress.path_resolutions.insert(target, property);
                        ty
                    }
                    ImplicitProperty::Extension(property) => {
                        ctx.in_progress
                            .path_resolutions
                            .insert(target, property.name);
                        property.ty
                    }
                    ImplicitProperty::Java(property) => property.ty(ctx),
                }))
            } else {
                let declared = match &found {
                    ResolvedName::Local(binding) => ctx.binding_types.get(binding).cloned(),
                    ResolvedName::Member {
                        owner,
                        member_index,
                    } if !has_explicit_field(ctx, *owner, *member_index) => {
                        Some(super::resolve::member_type_from_index_via_receiver(
                            ctx,
                            *owner,
                            *member_index,
                            super::resolve::implicit_receiver_for_property(
                                ctx,
                                *owner,
                                *member_index,
                            ),
                        ))
                    }
                    _ => None,
                };
                if !matches!(found, ResolvedName::Error) {
                    ctx.in_progress.path_resolutions.insert(target, found);
                }
                declared
            }
        }
        _ => None,
    };
    match declared {
        Some(InferTy::Resolved(ty)) if !ty.has_error(ctx.db) => InferTy::Resolved(ty),
        _ => ctx.table.fresh_var(),
    }
}

/// The type written for what a read of `property`, a member of `owner` or a
/// top-level declaration of `file`, gives the body under inference: its
/// explicit backing field's where that is in scope, in Kotlin code of the
/// class or the file that declares the property, and otherwise its own.
/// `None` when the value types it.
pub(super) fn read_type_ref<'p, 'db>(
    ctx: &InferenceContext<'db>,
    owner: Option<TypeId<'db>>,
    file: vlie_common::FileId,
    property: &'p PropertyItem,
) -> Option<&'p vlie_def::TypeRef> {
    let reads_field = property.explicit_field.is_some()
        && !super::flow::is_java(ctx)
        && match owner {
            Some(owner) => {
                !super::resolve::member_access_denied(ctx, owner, vlie_def::Visibility::Private)
            }
            None => vlie_salsa::same_declaring_file(ctx.db, file, ctx.func.file(ctx.db)),
        };
    if reads_field {
        property.stored_type_ref()
    } else {
        property.type_ref.as_ref()
    }
}

/// Whether member `index` of `owner` is a property with an explicit backing
/// field, which an assignment in its class initializes whatever type the
/// property declares.
fn has_explicit_field<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, index: u32) -> bool {
    super::extension_property::source_property(ctx, owner, index)
        .is_some_and(|(.., property)| property.explicit_field.is_some())
}

/// Whether the body under inference is a property's getter.
pub(super) fn is_getter(ctx: &InferenceContext<'_>) -> bool {
    accessor_setter(ctx) == Some(false)
}

/// Type the parameters an accessor has, `field` and a setter's value, as the
/// property. Returns whether the body is one.
pub(super) fn bind_accessor_params<'db>(
    ctx: &mut InferenceContext<'db>,
    property: &PropertyItem,
) -> bool {
    let Some(setter) = accessor_setter(ctx) else {
        return false;
    };
    let ty = match &property.type_ref {
        Some(ty) => signature_type(ctx, property, ty),
        None => own_value_type(ctx, property, setter),
    };
    if let Some(field) = ctx.bwsm.body.backing_field {
        let field_ty = if property.explicit_field.is_some() {
            match property.stored_type_ref() {
                Some(stored) => signature_type(ctx, property, stored),
                None => own_value_type(ctx, property, setter),
            }
        } else {
            ty
        };
        ctx.binding_types.insert(field, InferTy::Resolved(field_ty));
    }
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    for pat in &hir.body.params {
        infer_pat(ctx, *pat, InferTy::Resolved(ty));
    }
    true
}

/// The type of the property under inference as its initializer gives it, or
/// for a setter also as its getter does.
fn own_value_type<'db>(
    ctx: &InferenceContext<'db>,
    property: &PropertyItem,
    setter: bool,
) -> Type<'db> {
    let error = || Type::new_error(ctx.db);
    if !setter && !property.has_value() {
        return error();
    }
    if let Some(step) = ctx.func.inner_step(ctx.db) {
        let InnerMember::Accessor {
            property: prop_idx, ..
        } = step.member
        else {
            return error();
        };
        let member = if property.has_value() {
            InnerMember::Property(prop_idx)
        } else if setter
            && property
                .accessors
                .iter()
                .any(|accessor| !accessor.setter && accessor.has_body)
        {
            InnerMember::Accessor {
                property: prop_idx,
                setter: false,
            }
        } else {
            return error();
        };
        let body = ctx.func.parent(ctx.db).child(
            ctx.db,
            InnerStep {
                class: step.class,
                member,
            },
        );
        return ctx.implicit_return_type(body).unwrap_or_else(error);
    }
    let (Some(loc), Some(index)) = (ctx.func.item_loc(ctx.db), ctx.func.member(ctx.db)) else {
        return error();
    };
    ctx.db
        .lookup_file(ctx.func.file(ctx.db))
        .and_then(|file| inferred_property_type(ctx, file, loc, index, property))
        .unwrap_or_else(error)
}

/// Check the value `value` of the top-level or member property under
/// inference against the type it declares, as a local's initializer is.
pub(super) fn check_value<'db>(
    ctx: &mut InferenceContext<'db>,
    declared: Type<'db>,
    value: ExprId<'db>,
    value_ty: InferTy<'db>,
) {
    let declared = Some(InferTy::Resolved(declared));
    let_binding_type(ctx, None, Some(value), declared, Some(value_ty));
}

/// The body that types the property `property`, member `index` of the class
/// or position `loc` of `file`, which declares no type: its initializer or
/// delegate, or a getter's expression body.
pub(crate) fn typing_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<FunctionLoc<'db>> {
    let file = file.file_id(db);
    if property.has_value() {
        return Some(FunctionLoc::of_member(db, file, loc.clone(), index));
    }
    if property.type_ref.is_some() {
        return None;
    }
    property
        .accessors
        .iter()
        .any(|accessor| !accessor.setter && accessor.has_body)
        .then(|| FunctionLoc::accessor(db, file, loc.clone(), index, false))
}

/// The type of the property `property`, member `index` of the class or
/// position `loc` of `file`, which declares none, read by this body as
/// [`InferenceContext::inferred_return_type`] reads a function's. `None`
/// when no body gives it one, or the type depends on itself.
pub(super) fn inferred_property_type<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<Type<'db>> {
    let body = declared_typing_body(ctx, file, loc, index, property)?;
    ctx.record_implicit_return(body);
    ctx.viewed_implicit_return_type(file, body)
}

/// [`crate::omitted_member_type`] read by this body, which records the
/// property body whose type it uses.
pub(super) fn omitted_member_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    written: &TypeRef,
) -> Option<Type<'db>> {
    let (body, ty) = crate::omitted_member_type(ctx.db, ctx.view, owner, member_index, written)?;
    ctx.record_implicit_return(body);
    Some(ty)
}

/// The property body as addressed in its declaring file.
pub(super) fn declared_typing_body<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<FunctionLoc<'db>> {
    let (loc, index) = if loc.nesting.is_empty()
        && matches!(
            ctx.declarations(file).items.get(loc.top_level as usize),
            Some(vlie_def::Item::Property(_))
        ) {
        (loc.clone(), index)
    } else {
        vlie_def::declared_member_loc(ctx.db, ctx.view, file, loc, index)
    };
    typing_body(ctx.db, file, &loc, index, property)
}

/// Whether `name` is a property whose implicit type depends on itself
/// ([`depends_on_itself`]), so that a call choosing among declarations
/// can't mean it.
pub(super) fn is_recursive_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &vlie_resolve::ResolvedName<'db>,
) -> bool {
    use vlie_resolve::ResolvedName;
    matches!(
        *name,
        ResolvedName::Member { owner, member_index }
        | ResolvedName::Extension { receiver: owner, member_index }
            if depends_on_itself(ctx, owner, member_index)
    )
}

/// Whether the member at `index` of `owner`, a class or file facade of
/// Kotlin source, is a property with no declared type whose value's type
/// depends on itself. While kotlinc types such a property, a call of its name
/// can't mean the property.
pub(super) fn depends_on_itself<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> bool {
    use vlie_def::{Item, MemberItem};
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        let Some(MemberItem::Property(property)) = members.get(index as usize) else {
            return false;
        };
        let Some(BodyClassType::Inferred(body)) = body_class_property_source(ctx, owner, property)
        else {
            return false;
        };
        return match ctx.implicit_return_type(body) {
            None => true,
            Some(ty) => {
                matches!(ty.kind(ctx.db), TypeKind::Error)
                    && !crate::implicit_return(ctx.db, body).acyclic
            }
        };
    }
    let DeclOrigin::Source(file_id) = owner.origin(ctx.db) else {
        return false;
    };
    let Some(file) = ctx.db.lookup_file(file_id) else {
        return false;
    };
    let tree = ctx.declarations(file);
    let (loc, position, property) = if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        let Some(Item::Property(property)) = tree.items.get(index as usize) else {
            return false;
        };
        (ItemLoc::top_level(index), 0, property)
    } else {
        let Some(loc) = vlie_def::locate_class_path(tree, &owner.fqn(ctx.db).class_path) else {
            return false;
        };
        let Some(MemberItem::Property(property)) = vlie_def::navigate_class_item(tree, &loc)
            .and_then(|class| class.members.get(index as usize))
        else {
            return false;
        };
        (loc, index, property)
    };
    if read_type_ref(ctx, Some(owner), file_id, property).is_some() {
        return false;
    }
    let Some(body) = declared_typing_body(ctx, file, &loc, position, property) else {
        return false;
    };
    ctx.record_implicit_return(body);
    match ctx.viewed_implicit_return_type(file, body) {
        None => true,
        // While a cycle is being solved, the type is not yet known to
        // depend on itself: it reads as an error on a path that may cycle.
        Some(ty) => {
            matches!(ty.kind(ctx.db), TypeKind::Error)
                && !crate::implicit_return(ctx.db, body).acyclic
        }
    }
}

/// The type of the property `property` of `class`, a Kotlin local or
/// anonymous class, read from a body that can name the class. `None` when
/// nothing gives it one.
pub(super) fn body_class_property_type<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    property: &PropertyItem,
) -> Option<Type<'db>> {
    match body_class_property_source(ctx, class, property)? {
        BodyClassType::Written(ty) => Some(ty),
        BodyClassType::Inferred(body) => ctx.implicit_return_type(body),
    }
}

/// Where the type of a property of a class declared in a body comes from.
pub(super) enum BodyClassType<'db> {
    /// The type the property declares.
    Written(Type<'db>),
    /// The body that types a property declaring none.
    Inferred(FunctionLoc<'db>),
}

/// The source of the type of `property` of the body class `class`, found
/// without recording that this body uses it.
pub(super) fn body_class_property_source<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    property: &PropertyItem,
) -> Option<BodyClassType<'db>> {
    let file = ctx.func.file(ctx.db);
    if let Some(ty) = read_type_ref(ctx, Some(class), file, property) {
        return Some(BodyClassType::Written(
            super::resolve::resolve_body_class_signature_type(ctx, class, ty),
        ));
    }
    let (declaring, index) = vlie_hir::declaring_body(ctx.db, class)?;
    let body = vlie_hir::function_body(ctx.db, declaring);
    let (class, bodies) = match class.origin(ctx.db) {
        DeclOrigin::Local { .. } => (
            InnerClass::Local(index),
            &body.body.local_classes.get(index as usize)?.bodies,
        ),
        _ => (
            InnerClass::Anonymous(index),
            &body.body.anonymous_classes.get(index as usize)?.bodies,
        ),
    };
    let position = bodies
        .properties
        .iter()
        .position(|p| p.name.as_str() == property.name.as_str())?;
    let index = position as u32;
    let member = if property.has_value() {
        InnerMember::Property(index)
    } else if bodies.properties[position].has_getter() {
        InnerMember::Accessor {
            property: index,
            setter: false,
        }
    } else {
        return None;
    };
    let value = declaring.child(ctx.db, InnerStep { class, member });
    Some(BodyClassType::Inferred(value))
}
