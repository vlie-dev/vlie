// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The methods and constructors of a class, whether the file, a library or a
//! body declares it: `type_decl` has no entry for a class a body declares.

use std::sync::Arc;

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{MemberDecl, MemberDeclKind};
use vlie_item_tree::{MemberItem, Name};
use vlie_hir_queries::MemberId;
use vlie_salsa::{Db, TypeId};

use vlie_ide_symbol_queries::navigation::type_decl;

/// The members of `owner`, only its methods and constructors when a body
/// declares it.
pub(super) fn members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Arc<[MemberDecl]> {
    match vlie_hir_queries::local_or_anon_members(db, owner) {
        Some(items) => body_members(&items).collect(),
        None => type_decl(db, view, owner).members(db),
    }
}

/// The members of `owner` named `name`.
pub(super) fn members_named<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &Name,
) -> Vec<MemberDecl> {
    match vlie_hir_queries::local_or_anon_members(db, owner) {
        Some(items) => body_members(&items)
            .filter(|member| member.name == *name)
            .collect(),
        None => type_decl(db, view, owner)
            .members_by_name(db, name)
            .iter()
            .cloned()
            .collect(),
    }
}

/// The declaration of `member`, a method or a constructor.
pub(super) fn member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<MemberDecl> {
    match vlie_hir_queries::local_or_anon_members(db, member.owner) {
        Some(items) => body_member(member.index, items.get(member.index as usize)?),
        None => type_decl(db, view, member.owner).member(db, member.index),
    }
}

/// The methods and constructors among `items`, what a class of a body declares.
fn body_members(items: &[MemberItem]) -> impl Iterator<Item = MemberDecl> {
    (0..)
        .zip(items)
        .filter_map(|(index, item)| body_member(index, item))
}

/// The method or constructor `item` as a class's declaration gives it, without
/// its parameters, which `render::parameters` reads.
fn body_member(index: u32, item: &MemberItem) -> Option<MemberDecl> {
    let (name, kind, visibility, modifiers, annotations) = match item {
        MemberItem::Method(f) => (
            f.name.clone(),
            MemberDeclKind::Method {
                params: Box::default(),
                receiver_type_index: f.receiver_type.as_ref().map(|_| 0),
                is_default: false,
            },
            f.visibility,
            f.modifiers,
            f.annotations.clone(),
        ),
        MemberItem::Constructor(c) => (
            Name::new(vlie_item_tree::CONSTRUCTOR_NAME),
            MemberDeclKind::Constructor {
                params: Box::default(),
            },
            c.visibility,
            c.modifiers,
            c.annotations.clone(),
        ),
        _ => return None,
    };
    Some(MemberDecl {
        name,
        kind,
        visibility,
        modifiers,
        annotations,
        member_index: index,
        source_location: None,
        setter_visibility: None,
    })
}
