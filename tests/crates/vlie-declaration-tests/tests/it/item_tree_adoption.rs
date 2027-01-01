// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_item_tree::queries::{adopt_shared_item_tree, item_tree};
use vlie_salsa::{Language, SourceFile, VlieDatabase};

/// REQ-3001: the tree locates a declaration by its `FileAstId` alone. A
/// syntax node can't cross a query boundary, and a source offset moves
/// with every edit above it, which would break the tree's equality
/// across a body edit (REQ-3003).
#[test]
fn item_tree_names_no_syntax_node_and_no_source_offset() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/frontend/vlie-item-tree/src/item_tree.rs"
    ));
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
