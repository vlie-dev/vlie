// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds a property declaration, accessor and omitted type source.

use vlie_hir_queries::{BodyOwner, FunctionLoc, InnerMember, ItemLoc};
use vlie_item_tree::{PropertyItem, TypeRef};
use vlie_salsa::{SourceFile, TypeId};
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// Where the type of a property of a class declared in a body comes from.
pub enum BodyClassType<'db> {
    /// The type the property declares.
    Written(Type<'db>),
    /// The body that types a property declaring none.
    Inferred(FunctionLoc<'db>),
}

/// Whether the body under inference is a property's accessor, and which one.
pub fn accessor_setter(ctx: &InferenceContext<'_>) -> Option<bool> {
    match ctx.func.inner_step(ctx.db).map(|step| step.member) {
        Some(InnerMember::Accessor { setter, .. }) => Some(setter),
        Some(_) => None,
        None => match ctx.func.owner(ctx.db) {
            BodyOwner::Accessor { setter, .. } => Some(setter),
            _ => None,
        },
    }
}

/// [`vlie_inference_interface::body_inference_hooks::omitted_member_type`] read by this body, which records the
/// property body whose type it uses.
pub fn omitted_member_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    written: &TypeRef,
) -> Option<Type<'db>> {
    let (body, ty) = vlie_inference_interface::body_inference_hooks::omitted_member_type(
        ctx.db,
        ctx.view,
        owner,
        member_index,
        written,
    )?;
    ctx.record_implicit_return(body);
    Some(ty)
}

/// The property whose value or accessor the body under inference is.
pub fn property_under_inference(ctx: &InferenceContext<'_>) -> Option<PropertyItem> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        return vlie_hir_queries::inner_property_item(ctx.db, ctx.func);
    }
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    ctx.func
        .property_item(ctx.db, ctx.declarations(file))
        .cloned()
}

/// The body that types the property `property`, member `index` of the class
/// or position `loc` of `file`, which declares no type: its initializer or
/// delegate, or a getter's expression body.
pub fn typing_body<'db>(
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

/// The body that types the member at `member_index` of the class at `loc`
/// in `file`, as `view` lists the class's members, when the member comes
/// from a property that writes no type: its value, or its getter's body.
/// A field, getter or setter the JVM view lists has that property's type.
pub fn omitted_property_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    let (loc, index) =
        vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
    let tree = vlie_declaration_index::declarations_in(db, view.declared(), file);
    let top_level = match tree.items.get(loc.top_level as usize) {
        Some(vlie_item_tree::Item::Property(property)) if loc.nesting.is_empty() => Some(property),
        _ => None,
    };
    let property = match top_level {
        Some(property) => property,
        None => match vlie_declaration_index::navigate_class_item(tree, &loc)?
            .members
            .get(index as usize)?
        {
            vlie_item_tree::MemberItem::Property(property) => property,
            _ => return None,
        },
    };
    if property.type_ref.is_some() {
        return None;
    }
    typing_body(db, file, &loc, index, property)
}

/// The function the member at `member_index` of the class at `loc` in
/// `file`, as `view` lists the class's members, is declared as.
pub fn declared_member_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    omitted_property_body(db, view, file, loc, member_index).unwrap_or_else(|| {
        let (loc, index) =
            vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
        FunctionLoc::of_member(db, file.file_id(db), loc, index)
    })
}
