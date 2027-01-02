// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The public functions of `vlie-declaration-types`, one file per module.

use std::sync::Arc;

use vlie_core::FileId;
use vlie_item_tree::{
    ClassItem, ClassKind, FileAstId, FunctionItem, Item, ItemTree, MemberItem, Modifiers, Name,
    PackageName, TypeRef, Visibility,
};
use vlie_type_model::Nullability;

mod bytecode_mapping;
mod bytecode_members;
mod contracts;
mod item_nav;
mod kotlin_annotations;
mod kotlin_types;
mod mapped_types;
mod types;

const NULLNESS: [Nullability; 3] = [
    Nullability::NotNull,
    Nullability::Nullable,
    Nullability::Unknown,
];

fn tree(package: &[&str], items: Vec<Item>) -> ItemTree {
    ItemTree {
        file: FileId::new(0),
        items: items.into(),
        imports: Box::default(),
        package: (!package.is_empty()).then(|| PackageName(names(package))),
        file_annotations: Box::default(),
    }
}

fn function(name: &str) -> FunctionItem {
    FunctionItem {
        ast_id: FileAstId(0),
        name: Name::new(name),
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_params: Box::default(),
        params: Box::default(),
        return_type: None,
        receiver_type: None,
        context_params: Box::default(),
        annotations: Box::default(),
        has_body: true,
        has_expression_body: false,
        has_default_value: false,
        throws: Box::default(),
    }
}

fn declared_class(name: &str, members: Vec<MemberItem>) -> Arc<ClassItem> {
    Arc::new(ClassItem {
        ast_id: FileAstId(0),
        name: Some(Name::new(name)),
        kind: ClassKind::Class,
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_params: Box::default(),
        superclass: None,
        interfaces: Box::default(),
        permits: Box::default(),
        delegates: Box::default(),
        record_components: Box::default(),
        members: members.into(),
        annotations: Box::default(),
    })
}

fn names(segments: &[&str]) -> Box<[Name]> {
    segments.iter().copied().map(Name::new).collect()
}

/// The class type `path`, whose last segment is its own name.
fn class(path: &[&str], type_args: Vec<TypeRef>, nullable: Nullability) -> TypeRef {
    let (name, qualifier) = path.split_last().expect("a class has a name");
    TypeRef::Named {
        qualifier: names(qualifier),
        name: Name::new(*name),
        type_args: type_args.into(),
        qualifier_args: Box::default(),
        nullable,
    }
}
