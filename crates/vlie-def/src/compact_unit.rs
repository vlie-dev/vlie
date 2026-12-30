// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a compact compilation unit declares implicitly (JLS 7.3, 8.1.8).
//!
//! Its name comes from the file's path, so a tree that files with one text
//! share, as the persistent store keeps it, leaves the class without one, and
//! each reader names it after its own file.

use std::sync::Arc;

use vlie_common::{FileId, Language, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_parser::queries::expanded_cst;
use vlie_salsa::{Db, SourceFile};

use crate::{ClassKind, Item, ItemTree, Modifiers, Name, extract_item_tree};

/// The item tree of a text parsed outside any database into `root`, as
/// [`crate::queries::item_tree`] gives it for a file at `path` holding the
/// text at the latest language level. Its [`ItemTree::file`] names no file.
pub fn item_tree_of_text(path: &str, root: &SyntaxNode, language: Language) -> ItemTree {
    let mut tree = extract_item_tree(FileId::new(0), root, language);
    if language == Language::Java {
        mark_implicit_class(&mut tree, root);
        name_implicit_class(&mut tree, path);
    }
    tree
}

/// The item tree of `file` as its text alone gives it: the class a compact
/// compilation unit declares implicitly is marked and has no name, since that
/// comes from the file's path, so files with one text have one such tree.
pub(crate) fn path_free_item_tree(db: &dyn Db, file: SourceFile) -> ItemTree {
    let root = expanded_cst(db, file).cst();
    let language = file.language(db);
    let mut tree = extract_item_tree(file.file_id(db), &root, language);
    if language == Language::Java {
        mark_implicit_class(&mut tree, &root);
    }
    tree
}

/// JLS 7.3, 8.1.8: a compact compilation unit declares one implicitly
/// declared final top-level class, holding its top-level methods and fields.
/// The parser shapes it as a `CLASS_DECL` with no `class` keyword and no
/// name, which tells it from a class whose name is missing.
fn mark_implicit_class(tree: &mut ItemTree, root: &SyntaxNode) {
    let implicit = root.children().any(|c| {
        c.kind() == SyntaxKind::CLASS_DECL
            && !c
                .children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::CLASS_KW)
    });
    if !implicit {
        return;
    }
    for item in &mut tree.items {
        if let Item::Class(class) = item
            && class.name.is_none()
            && class.kind == ClassKind::Class
        {
            Arc::make_mut(class).modifiers |= Modifiers::FINAL | Modifiers::IMPLICIT;
        }
    }
}

/// Adapt a path-independent item tree to the reading file's identity.
pub(crate) fn adopt_item_tree(tree: &mut ItemTree, file_id: FileId, path: &str) {
    tree.file = file_id;
    name_implicit_class(tree, path);
}

/// Whether `tree` holds the implicitly declared class of a compact
/// compilation unit, whose name its file's path gives.
pub(crate) fn declares_implicit_class(tree: &ItemTree) -> bool {
    tree.items
        .iter()
        .any(|item| matches!(item, Item::Class(c) if c.modifiers.contains(Modifiers::IMPLICIT)))
}

/// Name the implicitly declared class of `tree`, if any, after the file at
/// `path`, which holds the compact compilation unit (JLS 8.1.8).
pub(crate) fn name_implicit_class(tree: &mut ItemTree, path: &str) {
    if !declares_implicit_class(tree) {
        return;
    }
    let stem = path
        .rsplit('/')
        .next()
        .and_then(|file| file.strip_suffix(".java"))
        .unwrap_or("Main");
    for item in &mut tree.items {
        if let Item::Class(class) = item
            && class.name.is_none()
            && class.modifiers.contains(Modifiers::IMPLICIT)
        {
            Arc::make_mut(class).name = Some(Name::new(stem));
        }
    }
    // Re-run implicit permits now that the implicit enclosing class carries its
    // file-stem name, so sealed member types without a `permits` clause record
    // qualified `TypeRef::named(&[stem], subtype)` entries (JLS 7.3, 8.1.6).
    crate::collector::java::fill_implicit_permits(&mut tree.items);
}
