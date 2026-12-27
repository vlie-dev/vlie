// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Each file's contributions to the workspace type and JVM facade indexes.

use smol_str::SmolStr;
use vlie_salsa::{Db, Language, SourceFile};

use crate::item_tree::Item;
use crate::persist::{TypeIndexPersist, with_archived};
use crate::queries::unversioned_item_tree;

/// Source names needed by the workspace index, independent of process-local IDs.
#[derive(Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct FileTypes {
    /// Dot-separated package.
    pub package: SmolStr,
    /// Named top-level classes in declaration order.
    pub classes: Box<[SmolStr]>,
    /// JVM facade of a Kotlin source file, if any.
    pub kotlin_facade: Option<SmolStr>,
}

impl FileTypes {
    /// The dotted package of a live item tree.
    pub(crate) fn package(tree: &crate::ItemTree) -> SmolStr {
        let segments = tree.package.iter().flat_map(|p| p.segments());
        dotted(segments.map(|segment| segment.as_str()))
    }

    /// The dotted package of a stored item tree.
    pub(crate) fn archived_package(tree: &crate::item_tree::ArchivedItemTree) -> SmolStr {
        let segments = tree.package.iter().flat_map(|p| p.0.iter());
        dotted(segments.map(|segment| segment.as_str()))
    }

    /// Collect the live declarations for persistence or a cold lookup.
    pub(crate) fn collect(db: &dyn Db, file: SourceFile) -> Self {
        let tree = unversioned_item_tree(db, file);
        Self::from_tree(tree, file.language(db), file.path(db).as_str())
    }

    /// Project declaration names directly from an [`ItemTree`] without
    /// creating extra per-file Salsa memos when reading a shared sibling tree.
    pub(crate) fn from_tree(tree: &crate::ItemTree, language: Language, path: &str) -> Self {
        let package = Self::package(tree);
        let classes = tree
            .items
            .iter()
            .filter_map(|item| {
                let Item::Class(class) = item else {
                    return None;
                };
                Some(SmolStr::new(class.name.as_ref()?.as_str()))
            })
            .collect();
        let kotlin_facade = if language == Language::Kotlin {
            let basename = path.rsplit(['/', '\\']).next().unwrap_or(path);
            crate::jvm_names::facade_class(tree, basename).map(|jvm| jvm.name)
        } else {
            None
        };
        Self {
            package,
            classes,
            kotlin_facade,
        }
    }
}

fn dotted<'a>(segments: impl Iterator<Item = &'a str>) -> SmolStr {
    SmolStr::from(segments.collect::<Vec<_>>().join("."))
}

/// Memoize declaration names so content-hash changes revalidate one file
/// and backdate when its contribution to the workspace index stays equal.
#[salsa::tracked(returns(ref))]
pub(super) fn indexed_file_types(db: &dyn Db, file: SourceFile) -> FileTypes {
    if let Some(tree) = crate::queries::shared_item_tree(db, file) {
        return FileTypes::from_tree(&tree, file.language(db), file.path(db).as_str());
    }
    with_archived::<TypeIndexPersist, _>(db, file, |types| FileTypes {
        package: SmolStr::new(types.package.as_str()),
        classes: types
            .classes
            .iter()
            .map(|name| SmolStr::new(name.as_str()))
            .collect(),
        kotlin_facade: types
            .kotlin_facade
            .as_ref()
            .map(|name| SmolStr::new(name.as_str())),
    })
    .unwrap_or_else(|| FileTypes::collect(db, file))
}
