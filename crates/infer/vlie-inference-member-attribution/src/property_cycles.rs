// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Detects recursively inferred properties and resolves their body declarations.

use vlie_hir_queries::{InnerClass, InnerMember, InnerStep, ItemLoc};
use vlie_item_tree::PropertyItem;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The property whose value or accessor the body under inference is.
use vlie_inference_receiver_lookup::property_declarations::BodyClassType;
use vlie_inference_type_attribution::property_typing_body::declared_typing_body;

/// The source of the type of `property` of the body class `class`, found
/// without recording that this body uses it.
pub fn body_class_property_source<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    property: &PropertyItem,
) -> Option<BodyClassType<'db>> {
    let file = ctx.func.file(ctx.db);
    if let Some(ty) = read_type_ref(ctx, Some(class), file, property) {
        return Some(BodyClassType::Written(
            vlie_inference_type_attribution::member_type_projection::resolve_body_class_signature_type(ctx, class, ty),
        ));
    }
    let (declaring, index) = vlie_hir_queries::declaring_body(ctx.db, class)?;
    let body = vlie_hir_queries::function_body(ctx.db, declaring);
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

/// The type of the property `property` of `class`, a Kotlin local or
/// anonymous class, read from a body that can name the class. `None` when
/// nothing gives it one.
pub fn body_class_property_type<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    property: &PropertyItem,
) -> Option<Type<'db>> {
    match body_class_property_source(ctx, class, property)? {
        BodyClassType::Written(ty) => Some(ty),
        BodyClassType::Inferred(body) => ctx.implicit_return_type(body),
    }
}

/// Whether the member at `index` of `owner`, a class or file facade of
/// Kotlin source, is a property with no declared type whose value's type
/// depends on itself. While kotlinc types such a property, a call of its name
/// can't mean the property.
pub fn depends_on_itself<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, index: u32) -> bool {
    use vlie_item_tree::{Item, MemberItem};
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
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
                    && !vlie_inference_interface::body_inference_hooks::implicit_return_is_acyclic(
                        ctx.db, body,
                    )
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
        let Some(loc) =
            vlie_declaration_index::locate_class_path(tree, &owner.fqn(ctx.db).class_path)
        else {
            return false;
        };
        let Some(MemberItem::Property(property)) =
            vlie_declaration_index::navigate_class_item(tree, &loc)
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
                && !vlie_inference_interface::body_inference_hooks::implicit_return_is_acyclic(
                    ctx.db, body,
                )
        }
    }
}

/// Whether `name` is a property whose implicit type depends on itself
/// ([`depends_on_itself`]), so that a call choosing among declarations
/// can't mean it.
pub fn is_recursive_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &vlie_name_resolution::ResolvedName<'db>,
) -> bool {
    use vlie_name_resolution::ResolvedName;
    matches!(
        *name,
        ResolvedName::Member { owner, member_index }
        | ResolvedName::Extension { receiver: owner, member_index }
            if depends_on_itself(ctx, owner, member_index)
    )
}

/// The type written for what a read of `property`, a member of `owner` or a
/// top-level declaration of `file`, gives the body under inference: its
/// explicit backing field's where that is in scope, in Kotlin code of the
/// class or the file that declares the property, and otherwise its own.
/// `None` when the value types it.
pub fn read_type_ref<'p, 'db>(
    ctx: &InferenceContext<'db>,
    owner: Option<TypeId<'db>>,
    file: vlie_core::FileId,
    property: &'p PropertyItem,
) -> Option<&'p vlie_item_tree::TypeRef> {
    let reads_field = property.explicit_field.is_some()
        && !vlie_inference_context::utils::is_java(ctx)
        && match owner {
            Some(owner) => !crate::member_access_and_type_resolution::member_access_denied(
                ctx,
                owner,
                vlie_item_tree::Visibility::Private,
            ),
            None => vlie_salsa::same_declaring_file(ctx.db, file, ctx.func.file(ctx.db)),
        };
    if reads_field {
        property.stored_type_ref()
    } else {
        property.type_ref.as_ref()
    }
}
