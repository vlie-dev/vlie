// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin members implied by a class header. Navigation uses the originating
//! class or constructor property, without allocating an extra syntax id.

use crate::item_tree::{
    ClassItem, ClassKind, FileAstId, FunctionItem, MemberItem, Modifiers, Name, Nullability,
    ParamItem, PropertyItem, TypeRef, Visibility,
};

fn named(path: &str, type_args: Box<[TypeRef]>) -> TypeRef {
    let mut segments = path.split('.');
    let name = Name::new(segments.next_back().unwrap_or_default());
    TypeRef::Named {
        qualifier: segments.map(Name::new).collect(),
        name,
        type_args,
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

fn method(
    ast_id: FileAstId,
    name: &str,
    visibility: Visibility,
    modifiers: Modifiers,
    params: Box<[ParamItem]>,
    result: TypeRef,
) -> MemberItem {
    MemberItem::Method(FunctionItem {
        ast_id,
        name: Name::new(name),
        modifiers: modifiers | Modifiers::SYNTHETIC,
        params,
        visibility,
        return_type: Some(result),
        receiver_type: None,
        type_params: Box::default(),
        context_params: Box::default(),
        annotations: Box::default(),
        has_body: false,
        has_expression_body: false,
        has_default_value: false,
        throws: Box::default(),
    })
}

/// Append to `class` the members that the compiler gives an enum class or a
/// data class. The first `properties` members after the primary constructor are
/// the properties it declares.
pub(super) fn append(class: &mut ClassItem, properties: usize) {
    if class.kind != ClassKind::Enum && !class.modifiers.contains(Modifiers::DATA) {
        return;
    }
    let Some(name) = &class.name else { return };
    let owner = named(
        name.as_str(),
        class
            .type_params
            .iter()
            .map(|p| named(p.name.as_str(), Box::default()))
            .collect(),
    );
    let id = class.ast_id;
    let mut members = std::mem::take(&mut class.members).into_vec();
    if class.kind == ClassKind::Enum {
        members.push(method(
            id,
            "values",
            Visibility::Public,
            Modifiers::STATIC,
            Box::default(),
            named("kotlin.Array", Box::new([owner.clone()])),
        ));
        members.push(method(
            id,
            "valueOf",
            Visibility::Public,
            Modifiers::STATIC,
            Box::new([ParamItem {
                name: Name::new("value"),
                type_ref: named("kotlin.String", Box::default()),
                has_default: false,
                annotations: Box::default(),
                modifiers: Modifiers(0),
            }]),
            owner.clone(),
        ));
        members.push(MemberItem::Property(PropertyItem {
            ast_id: id,
            name: Name::new("entries"),
            visibility: Visibility::Public,
            modifiers: Modifiers::STATIC | Modifiers::SYNTHETIC,
            type_ref: Some(named("kotlin.enums.EnumEntries", Box::new([owner]))),
            is_var: false,
            has_getter: false,
            has_setter: false,
            accessors: Box::default(),
            type_params: Box::default(),
            setter_visibility: None,
            has_delegate: false,
            has_initializer: false,
            explicit_field: None,
            annotations: Box::default(),
            receiver_type: None,
            context_params: Box::default(),
        }));
    } else if let [MemberItem::Constructor(primary), rest @ ..] = &members[..] {
        let mut written = primary.params.iter();
        let mut params = Vec::new();
        let mut generated = Vec::new();
        for (index, member) in rest.iter().take(properties).enumerate() {
            let MemberItem::Property(property) = member else {
                break;
            };
            let Some(param) = written.find(|param| param.name == property.name) else {
                break;
            };
            // The implicit default is the corresponding property of this.
            params.push(ParamItem {
                has_default: false,
                modifiers: param.modifiers | Modifiers::IMPLICIT_DEFAULT,
                ..param.clone()
            });
            generated.push(method(
                property.ast_id,
                &format!("component{}", index + 1),
                property.visibility,
                Modifiers::OPERATOR,
                Box::default(),
                property.type_ref.clone().unwrap_or(TypeRef::Error),
            ));
        }
        if !params.is_empty() {
            members.extend(generated);
            members.push(method(
                id,
                "copy",
                Visibility::Public,
                Modifiers::EMPTY,
                params.into_boxed_slice(),
                owner,
            ));
        }
    }
    class.members = members.into_boxed_slice();
}
