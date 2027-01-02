// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What one Kotlin file contributes to its module's table of top-level
//! declarations.

use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};

use vlie_item_tree::file_types::FileTypes;
use vlie_item_tree::item_tree::{
    ArchivedItem, ArchivedItemTree, Item, ItemTree, Modifiers, Visibility,
};
use vlie_item_tree::persist::{ItemTreeIndex, with_archived};
use vlie_item_tree::queries::unversioned_item_tree;

/// The top-level functions, properties and typealiases of one file, without
/// anything their bodies or signatures hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileTopLevels {
    /// The package, dotted.
    pub(super) package: SmolStr,
    /// The file is a part of a `@file:JvmMultifileClass` facade.
    pub(super) multifile: bool,
    /// The declarations, in source order.
    pub(super) declarations: Box<[FileTopLevel]>,
}

/// One top-level declaration of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileTopLevel {
    pub(super) name: SmolStr,
    /// Its index among the file's top-level items.
    pub(super) item_index: u32,
    pub(super) visibility: Visibility,
    pub(super) kind: TopLevelKind,
    pub(super) paired_ast_id: Option<u32>,
}

/// What a top-level declaration is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum TopLevelKind {
    Function { is_extension: bool },
    Property { is_extension: bool },
    TypeAlias,
}

/// The package and JVM facade simple name of a Kotlin source file, regardless
/// of whether the file currently declares any top-level callables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileKotlinFacade {
    /// The package, dotted.
    pub(super) package: SmolStr,
    /// The facade simple name (`FooKt` or `@file:JvmName` override).
    pub(super) facade_name: SmolStr,
}

/// The package and JVM facade simple name of the Kotlin file `source`.
///
/// Reads a shared or archived item tree in place so workspace facade tables
/// preserve the `SPC-0120` / `SPC-0600` firewall and backdate on body edits.
#[salsa::tracked(returns(ref))]
pub(super) fn file_kotlin_facade(db: &dyn Db, source: SourceFile) -> FileKotlinFacade {
    let path = source.path(db);
    let basename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if let Some(tree) = vlie_item_tree::queries::shared_item_tree(db, source) {
        return FileKotlinFacade {
            package: FileTypes::package(&tree),
            facade_name: vlie_item_tree::jvm_names::file_facade_class_name(
                &tree.file_annotations,
                basename,
            ),
        };
    }
    with_archived::<ItemTreeIndex, _>(db, source, |tree| FileKotlinFacade {
        package: FileTypes::archived_package(tree),
        facade_name: vlie_item_tree::jvm_names::archived_file_facade_class_name(
            &tree.file_annotations,
            basename,
        ),
    })
    .unwrap_or_else(|| {
        let tree = unversioned_item_tree(db, source);
        FileKotlinFacade {
            package: FileTypes::package(tree),
            facade_name: vlie_item_tree::jvm_names::file_facade_class_name(
                &tree.file_annotations,
                basename,
            ),
        }
    })
}

/// The top-level declarations of the Kotlin file `source`, or `None` when it
/// has none.
///
/// A matching stored item tree is read in place, so a warm workspace builds
/// its tables without holding a tree for every file. The dependency on the
/// file's text ends here: a body edit leaves the answer equal, and no table
/// that joins it runs again.
#[salsa::tracked(returns(ref))]
pub(super) fn file_top_levels(db: &dyn Db, source: SourceFile) -> Option<FileTopLevels> {
    if let Some(tree) = vlie_item_tree::queries::shared_item_tree(db, source) {
        return of_tree(&tree);
    }
    with_archived::<ItemTreeIndex, _>(db, source, of_archive)
        .unwrap_or_else(|| of_tree(unversioned_item_tree(db, source)))
}

/// The declarations of a live item tree.
fn of_tree(tree: &ItemTree) -> Option<FileTopLevels> {
    let declarations = numbered(tree.items.iter().map(|item| {
        let (name, visibility, kind, paired_ast_id) = match item {
            Item::Function(f) => {
                let is_extension = f.receiver_type.is_some();
                (
                    &f.name,
                    f.visibility,
                    TopLevelKind::Function { is_extension },
                    f.modifiers
                        .contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                        .then_some(f.ast_id.0),
                )
            }
            Item::Property(p) => {
                let is_extension = p.receiver_type.is_some();
                (
                    &p.name,
                    p.visibility,
                    TopLevelKind::Property { is_extension },
                    p.modifiers
                        .contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                        .then_some(p.ast_id.0),
                )
            }
            Item::TypeAlias(a) => (&a.name, a.visibility, TopLevelKind::TypeAlias, None),
            Item::Class(_) | Item::Module(_) => return None,
        };
        Some((name.as_str(), visibility, kind, paired_ast_id))
    }));
    (!declarations.is_empty()).then(|| FileTopLevels {
        package: FileTypes::package(tree),
        multifile: (tree.file_annotations.iter()).any(|a| a.simple_name_is(MULTIFILE)),
        declarations,
    })
}

/// The declarations of a stored item tree, the same ones [`of_tree`] gives.
fn of_archive(tree: &ArchivedItemTree) -> Option<FileTopLevels> {
    let declarations = numbered(tree.items.iter().map(|item| {
        let (name, visibility, kind, paired_ast_id) = match item {
            ArchivedItem::Function(f) => {
                let is_extension = f.receiver_type.is_some();
                (
                    &f.name,
                    &f.visibility,
                    TopLevelKind::Function { is_extension },
                    Modifiers(f.modifiers.0.to_native())
                        .contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                        .then_some(f.ast_id.0.to_native()),
                )
            }
            ArchivedItem::Property(p) => {
                let is_extension = p.receiver_type.is_some();
                (
                    &p.name,
                    &p.visibility,
                    TopLevelKind::Property { is_extension },
                    Modifiers(p.modifiers.0.to_native())
                        .contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                        .then_some(p.ast_id.0.to_native()),
                )
            }
            ArchivedItem::TypeAlias(a) => (&a.name, &a.visibility, TopLevelKind::TypeAlias, None),
            ArchivedItem::Class(_) | ArchivedItem::Module(_) => return None,
        };
        Some((name.as_str(), visibility.to_live(), kind, paired_ast_id))
    }));
    (!declarations.is_empty()).then(|| FileTopLevels {
        package: FileTypes::archived_package(tree),
        multifile: (tree.file_annotations.iter()).any(|a| a.name.as_str() == MULTIFILE),
        declarations,
    })
}

/// The annotation that joins several files into one facade class.
const MULTIFILE: &str = "JvmMultifileClass";

/// The declarations among a file's items, each with its item's index.
fn numbered<'a>(
    items: impl Iterator<Item = Option<(&'a str, Visibility, TopLevelKind, Option<u32>)>>,
) -> Box<[FileTopLevel]> {
    items
        .enumerate()
        .filter_map(|(index, item)| {
            let (name, visibility, kind, paired_ast_id) = item?;
            Some(FileTopLevel {
                name: SmolStr::new(name),
                item_index: index as u32,
                visibility,
                kind,
                paired_ast_id,
            })
        })
        .collect()
}
