// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin aliases declared by workspace files.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, SourceFile};

use crate::decl_queries::FileTypes;
use crate::item_tree::{ArchivedItem, Item};
use crate::persist::{ItemTreeIndex, with_archived};
use crate::queries::item_tree;

type SourceAliases = FxHashMap<(SmolStr, SmolStr), Vec<(FileId, u32)>>;

/// A file's contribution to the package alias lookup, independent of bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileTypeAliases {
    package: SmolStr,
    names: Box<[(SmolStr, u32)]>,
}

#[salsa::tracked(returns(ref))]
fn file_type_aliases(db: &dyn Db, source: SourceFile) -> Option<FileTypeAliases> {
    // Keep the content-hash dependency here so an unchanged contribution
    // backdates. The archive can rule out aliases without retaining a tree.
    if with_archived::<ItemTreeIndex, _>(db, source, |tree| {
        tree.items
            .iter()
            .all(|item| !matches!(item, ArchivedItem::TypeAlias(_)))
    }) == Some(true)
    {
        return None;
    }
    let tree = item_tree(db, source);
    let names: Box<[_]> = tree
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            Item::TypeAlias(alias) => Some((SmolStr::new(alias.name.as_str()), index as u32)),
            _ => None,
        })
        .collect();
    (!names.is_empty()).then(|| FileTypeAliases {
        package: FileTypes::package(tree),
        names,
    })
}

/// The workspace's top-level typealiases by package and name.
#[salsa::tracked(returns(clone))]
pub(super) fn source_type_aliases(db: &dyn Db) -> Arc<SourceAliases> {
    let mut aliases = SourceAliases::default();
    let files = db.workspace().map(|w| w.files(db));
    for &file in files.iter().flat_map(|files| files.iter()) {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if !source.language(db).is_kotlin() {
            continue;
        }
        let Some(file_aliases) = file_type_aliases(db, source) else {
            continue;
        };
        for (name, index) in &file_aliases.names {
            aliases
                .entry((file_aliases.package.clone(), name.clone()))
                .or_default()
                .push((file, *index));
        }
    }
    Arc::new(aliases)
}
