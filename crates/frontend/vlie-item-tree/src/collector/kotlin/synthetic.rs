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

pub(super) fn append(class: &mut ClassItem) {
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
    } else if let Some(MemberItem::Constructor(ctor)) = members.first() {
        let mut params = ctor.params.clone();
        let constructor_visibility = ctor.visibility;
        let mut methods = Vec::new();
        for (index, param) in params.iter_mut().enumerate() {
            let Some(MemberItem::Property(property)) = members.get(index + 1) else {
                break;
            };
            if property.name != param.name {
                break;
            }
            // The implicit default is the corresponding property of this.
            param.has_default = false;
            param.modifiers |= Modifiers::IMPLICIT_DEFAULT;
            methods.push(method(
                property.ast_id,
                &format!("component{}", index + 1),
                property.visibility,
                Modifiers::OPERATOR,
                Box::default(),
                param.type_ref.clone(),
            ));
        }
        if !params.is_empty() && methods.len() == params.len() {
            members.extend(methods);
            // `copy` has the constructor's visibility only on request.
            let copy = if class
                .annotations
                .iter()
                .any(|a| a.simple_name_is("ConsistentCopyVisibility"))
            {
                constructor_visibility
            } else {
                Visibility::Public
            };
            members.push(method(id, "copy", copy, Modifiers(0), params, owner));
        }
    }
    class.members = members.into_boxed_slice();
}
