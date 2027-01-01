// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked query for ItemTree extraction.
//!
//! Provides [`item_tree`] and related file-level declaration queries.

use std::sync::Arc;

use vlie_parse_queries::queries::diet_cst;
use vlie_salsa::{Db, SharedArtifacts, SourceFile};

use crate::{FileHeader, ImportSpan, ItemTree, compact_unit, extract_import_spans};

/// The package `file` declares, or `None` for the unnamed package.
///
/// A projection of [`item_tree`] that carries the package alone: an edit to
/// any other declaration or import changes the tree but leaves this value
/// equal, so Salsa backdates the query and its readers, the workspace module
/// graph among them, stay memoized.
#[salsa::tracked(returns(ref))]
pub fn file_package(db: &dyn Db, file: SourceFile) -> Option<crate::PackageName> {
    item_tree(db, file).package.clone()
}

/// Salsa tracked query that extracts the ItemTree from a source file.
///
/// Returns a reference into Salsa's memo storage (`returns(ref)`) to avoid
/// cloning the `Arc<ItemTree>` on every call. Callers needing ownership call `.clone()`.
///
/// This serves as the invalidation barrier: body edits leave the ItemTree
/// unchanged, preventing unnecessary downstream re-computation.
///
/// A tree the persistent store held for the file's current content hash is
/// returned as it is, without parsing the file (REQ-9895). Any other content
/// misses it and extracts the tree from the parse.
#[salsa::tracked(returns(ref))]
pub fn item_tree(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    let _stage = vlie_runtime::stage_spans::stage_span("item_tree", "item_tree", || {
        (file.trace_path(db), None)
    });
    let tree = unversioned_item_tree(db, file);
    if file.language(db) == vlie_core::Language::Java {
        if !has_any_permits(&tree.items)
            || vlie_core::JavaFeature::SealedClasses
                .parsed_in(&vlie_salsa::resolve_target_versions(db, file.file_id(db)))
        {
            return Arc::clone(tree);
        }
        let mut tree = tree.as_ref().clone();
        clear_permits(&mut tree.items);
        crate::collector::java::fill_implicit_permits(
            tree.package.as_ref(),
            &tree.imports,
            &mut tree.items,
        );
        return Arc::new(tree);
    }
    Arc::clone(tree)
}

fn has_any_permits(items: &[crate::Item]) -> bool {
    let mut classes: Vec<&crate::ClassItem> = items
        .iter()
        .filter_map(|item| match item {
            crate::Item::Class(class) => Some(class.as_ref()),
            _ => None,
        })
        .collect();
    while let Some(class) = classes.pop() {
        if !class.permits.is_empty() {
            return true;
        }
        classes.extend(class.members.iter().filter_map(|member| match member {
            crate::MemberItem::Nested(class) => Some(class.as_ref()),
            _ => None,
        }));
    }
    false
}

fn clear_permits(items: &mut [crate::Item]) {
    let mut classes: Vec<&mut Arc<crate::ClassItem>> = items
        .iter_mut()
        .filter_map(|item| match item {
            crate::Item::Class(class) => Some(class),
            _ => None,
        })
        .collect();
    while let Some(class) = classes.pop() {
        let class = Arc::make_mut(class);
        class.permits = Box::default();
        classes.extend(class.members.iter_mut().filter_map(|member| match member {
            crate::MemberItem::Nested(class) => Some(class),
            _ => None,
        }));
    }
}

/// The content-addressed store is shared by all language levels.
#[salsa::tracked(returns(ref))]
pub fn unversioned_item_tree(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    use vlie_runtime::counters::AnalysisPhase;
    let shared = shared_item_tree_slot(db, file);
    if let Some((artifacts, module_info)) = &shared
        && let Some(tree) = read_shared_tree(db, file, artifacts.as_ref(), *module_info)
    {
        return adopt_shared_item_tree(tree, file.file_id(db), file.path(db));
    }
    let tree = if let Some(tree) =
        crate::persist::stored_unadopted::<crate::persist::ItemTreeIndex>(db, file)
    {
        Arc::new(tree)
    } else {
        vlie_runtime::alloc_stats::measure_allocs(
            vlie_runtime::alloc_stats::Phase::ItemTree,
            || {
                vlie_runtime::phase_spans::phase_span(AnalysisPhase::ItemTree, || {
                    let tree = compact_unit::path_free_item_tree(db, file);
                    crate::counters::ITEM_TREES.incr();
                    crate::counters::TOP_LEVEL_ITEMS.add(tree.items.len() as u64);
                    crate::counters::IMPORTS.add(tree.imports.len() as u64);
                    Arc::new(tree)
                })
            },
        )
    };
    // Both stores hold a compact compilation unit before naming its class;
    // synthesized permits must use the stem of the file that reads the tree.
    if let Some((artifacts, module_info)) = &shared {
        artifacts.set_item_tree(
            *module_info,
            Arc::clone(&tree) as Arc<dyn std::any::Any + Send + Sync>,
        );
    }
    adopt_shared_item_tree(tree, file.file_id(db), file.path(db))
}

/// The interner slot for the file's content and parser entry point.
fn shared_item_tree_slot(
    db: &dyn Db,
    file: SourceFile,
) -> Option<(Arc<dyn SharedArtifacts>, bool)> {
    let hash = file.content_hash(db);
    let language = file.language(db);
    let shared = file
        .shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned())?;
    let module_info =
        language == vlie_core::Language::Java && vlie_core::is_java_module_info_path(file.path(db));
    Some((shared, module_info))
}

fn read_shared_tree(
    db: &dyn Db,
    file: SourceFile,
    artifacts: &dyn SharedArtifacts,
    module_info: bool,
) -> Option<Arc<ItemTree>> {
    let tree = artifacts
        .item_tree(module_info)?
        .downcast::<ItemTree>()
        .ok()?;
    // Track `persisted` on the shared-cache hit path as well: an earlier
    // execution may have missed the OnceLock, read `persisted`, and
    // populated the cache. Re-execution after `persisted` updates must not
    // drop that dependency and backdate to an older revision.
    let _ = file.persisted(db);
    Some(tree)
}

/// Adapt a content-addressed tree to the reader's file id and compact-unit
/// class name. An ordinary tree with a matching file id can be reused as is.
fn adopt_shared_item_tree(
    mut tree: Arc<ItemTree>,
    file_id: vlie_core::FileId,
    path: &str,
) -> Arc<ItemTree> {
    if tree.file == file_id && !compact_unit::declares_implicit_class(&tree) {
        return tree;
    }
    compact_unit::adopt_item_tree(Arc::make_mut(&mut tree), file_id, path);
    tree
}

/// Return the path-independent shared item tree, when present. Both the
/// persistent and in-memory stores keep the same form.
pub fn shared_path_free_item_tree(db: &dyn Db, file: SourceFile) -> Option<Arc<ItemTree>> {
    let (artifacts, module_info) = shared_item_tree_slot(db, file)?;
    read_shared_tree(db, file, artifacts.as_ref(), module_info)
}

/// Return the live in-memory shared [`ItemTree`] attached to `file`, adapted
/// to its file id and Java compact-file stem, without creating an item-tree
/// Salsa memo for an untouched sibling file.
pub fn shared_item_tree(db: &dyn Db, file: SourceFile) -> Option<Arc<ItemTree>> {
    let tree = shared_path_free_item_tree(db, file)?;
    Some(adopt_shared_item_tree(
        tree,
        file.file_id(db),
        file.path(db),
    ))
}

/// Where each import of `file` is written, index for index with its
/// [`ItemTree::imports`].
///
/// It reads the parse, so it changes with any edit that moves an import,
/// while [`item_tree`] stays equal; a query that reads it reruns only when
/// an import moves. Read it through [`crate::LazyImportSpans`] where only a
/// reported diagnostic needs a span, so a file whose item tree the
/// persistent store holds stays unparsed (REQ-9895).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn import_spans(db: &dyn Db, file: SourceFile) -> Arc<[ImportSpan]> {
    let parse = diet_cst(db, file);
    Arc::from(extract_import_spans(&parse.cst(), file.language(db)))
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    import_spans::set_lru_capacity(db, cap);
}

/// The package and imports of `file`, which every declaration of the file
/// resolves its type names through. It compares equal across an edit that
/// leaves them alone, so a declaration holding it backdates (ADR-0862).
#[salsa::tracked(returns(clone))]
pub fn file_header(db: &dyn Db, file: SourceFile) -> Arc<FileHeader> {
    let tree = item_tree(db, file);
    Arc::new(FileHeader {
        file: tree.file,
        package: tree.package.clone(),
        imports: tree.imports.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vlie_core::ContentHash;
    use vlie_salsa::{Language, SourceFile, VlieDatabase};


    /// REQ-3001: the tree locates a declaration by its `FileAstId` alone. A
    /// syntax node can't cross a query boundary, and a source offset moves
    /// with every edit above it, which would break the tree's equality
    /// across a body edit (REQ-3003).
    #[test]
    fn item_tree_names_no_syntax_node_and_no_source_offset() {
        let source = include_str!("item_tree.rs");
        for forbidden in [
            "SyntaxNode",
            "SyntaxToken",
            "TextRange",
            "TextSize",
            "text_size",
            "rowan",
        ] {
            assert!(
                !source.contains(forbidden),
                "the item tree model names `{forbidden}`"
            );
        }
    }

















    #[test]
    fn adopt_shared_item_tree_rebases_file_id_and_matches_fresh_parse() {
        let src = "package p;\npublic class Alpha { void run() {} }\n";
        let hash = ContentHash::of(src);

        let mut db_a = VlieDatabase::new();
        let file_a = vlie_core::FileId::new(1);
        let sf_a = SourceFile::new(
            &db_a,
            file_a,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/a/src/p/Alpha.java"),
        );
        db_a.insert_file(file_a, sf_a);
        let tree_a = item_tree(&db_a, sf_a).clone();

        let mut db_b = VlieDatabase::new();
        let file_b = vlie_core::FileId::new(7);
        let sf_b = SourceFile::new(
            &db_b,
            file_b,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/b/src/p/Alpha.java"),
        );
        db_b.insert_file(file_b, sf_b);
        let fresh_b = item_tree(&db_b, sf_b).clone();

        let adopted = adopt_shared_item_tree(Arc::clone(&tree_a), file_b, "/b/src/p/Alpha.java");
        assert!(!Arc::ptr_eq(&tree_a, &adopted));
        assert_eq!(adopted.file, file_b);
        assert_eq!(*adopted, *fresh_b);
    }

}
