// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Alias declaration identities and the source or metadata items they name.

use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, TypeId};

use vlie_declaration_index::decl_queries::{ClassViewKey, type_decl_in};
use vlie_item_tree::item_tree::{Item, MemberItem, TypeAliasItem};
use vlie_item_tree::queries::item_tree;

use super::{TypeAliasLoc, source_class_members, source_type_alias};

/// The source item and its file for an alias, if it is written in source.
pub fn source_alias_item<'db>(
    db: &'db dyn Db,
    loc: TypeAliasLoc<'db>,
) -> Option<(FileId, &'db TypeAliasItem)> {
    match loc {
        TypeAliasLoc::Source { file, item_index } => {
            Some((file, source_type_alias(db, file, item_index)?))
        }
        TypeAliasLoc::Member { owner, index } => {
            let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
                return None;
            };
            let MemberItem::TypeAlias(alias) =
                source_class_members(db, owner)?.get(index as usize)?
            else {
                return None;
            };
            Some((file, alias))
        }
        TypeAliasLoc::Library { .. } => None,
    }
}

/// The name of the alias at its declaration slot, in the supplied view.
pub fn type_alias_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    loc: TypeAliasLoc<'db>,
) -> Option<SmolStr> {
    if let Some((_, alias)) = source_alias_item(db, loc) {
        return Some(alias.name.as_str().into());
    }
    let TypeAliasLoc::Library { facade, index } = loc else {
        return None;
    };
    Some(
        type_decl_in(db, view, facade)
            .kotlin_type_aliases()
            .get(index as usize)?
            .name
            .clone(),
    )
}

/// The source alias declared by `ast_id`, in a file or a class.
pub fn source_alias_at<'db>(
    db: &'db dyn Db,
    file: FileId,
    owner: Option<TypeId<'db>>,
    ast_id: vlie_item_tree::FileAstId,
) -> Option<TypeAliasLoc<'db>> {
    if let Some(owner) = owner {
        let index = source_class_members(db, owner)?.iter().position(
            |member| matches!(member, MemberItem::TypeAlias(alias) if alias.ast_id == ast_id),
        )?;
        return Some(TypeAliasLoc::Member {
            owner,
            index: index as u32,
        });
    }
    let tree = item_tree(db, db.lookup_file(file)?);
    let item_index = tree
        .items
        .iter()
        .position(|item| matches!(item, Item::TypeAlias(alias) if alias.ast_id == ast_id))?;
    Some(TypeAliasLoc::Source {
        file,
        item_index: item_index as u32,
    })
}
