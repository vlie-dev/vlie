// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A document the syntax-only requests answer on: a workspace file or a
//! library document (ADR-0458, SPC-0282).
//!
//! Outline, folding, selection ranges, links, linked editing and lexical
//! tokens read a document's syntax alone, so they take a [`SyntaxDocument`]
//! and answer a library class's read-only text as they answer a workspace
//! file. A workspace file's trees come from the database's queries; a
//! library document's are parsed for the request, because it isn't a
//! workspace file and must not become one, whose classes would clash with
//! the classpath's.

use std::sync::Arc;

use vlie_core::{FileId, Language};
use vlie_item_tree::ItemTree;
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_salsa::{Db, SourceFile};

use crate::archive::LibraryDocument;

/// A workspace file or a library document, as its syntax.
#[derive(Clone, PartialEq, Eq)]
pub enum SyntaxDocument {
    /// A workspace file.
    File(SourceFile),
    /// A library class's document.
    Library(Arc<LibraryDocument>),
}

impl SyntaxDocument {
    /// The document's language.
    pub fn language(&self, db: &dyn Db) -> Language {
        match self {
            SyntaxDocument::File(file) => file.language(db),
            SyntaxDocument::Library(document) => document.language,
        }
    }

    /// The document's text.
    pub fn text(&self, db: &dyn Db) -> Arc<str> {
        match self {
            SyntaxDocument::File(file) => file.content(db).clone(),
            SyntaxDocument::Library(document) => document.text.clone(),
        }
    }

    /// The whole syntax tree, bodies included.
    pub fn root(&self, db: &dyn Db) -> SyntaxNode {
        match self {
            SyntaxDocument::File(file) => SyntaxNode::new_root(
                vlie_parse_queries::queries::full_cst(db, *file)
                    .green()
                    .clone(),
            ),
            SyntaxDocument::Library(document) => parse(document, ParseMode::Full),
        }
    }

    /// The item tree and the tree its declarations' ids index, the one an
    /// outline reads.
    pub fn declarations(&self, db: &dyn Db) -> (Arc<ItemTree>, SyntaxNode) {
        match self {
            SyntaxDocument::File(file) => (
                vlie_item_tree::queries::item_tree(db, *file).clone(),
                SyntaxNode::new_root(
                    vlie_parse_queries::queries::diet_cst(db, *file)
                        .green()
                        .clone(),
                ),
            ),
            SyntaxDocument::Library(document) => {
                let (tree, root) = library_declarations(document);
                (Arc::new(tree), root)
            }
        }
    }
}

/// A library document's item tree and the diet tree its ids index, which
/// locating a symbol in the document reads as well.
pub fn library_declarations(document: &LibraryDocument) -> (ItemTree, SyntaxNode) {
    let root = parse(document, ParseMode::Diet);
    // A library document has no file id; the tree's ids index its own
    // nodes alone.
    let tree = vlie_item_tree::extract_item_tree(FileId::new(u32::MAX), &root, document.language);
    (tree, root)
}

fn parse(document: &LibraryDocument, mode: ParseMode) -> SyntaxNode {
    let green = if document.language == Language::Kotlin {
        vlie_parse_queries::parse_kotlin(&document.text, mode)
            .green()
            .clone()
    } else {
        vlie_parse_queries::parse_java(&document.text, mode)
            .green()
            .clone()
    };
    SyntaxNode::new_root(green)
}
