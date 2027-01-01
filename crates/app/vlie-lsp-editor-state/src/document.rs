// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locate and resolve editor documents from a file table or library view.

use std::path::Path;
use std::sync::Arc;

use vlie_core::FileId;
use vlie_ide_symbol_queries::archive::{LibraryDocument, extracted_document_path};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_lsp_protocol::{position::Encoding, text::Text, uri};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::Vfs;

/// Where a request's URI points, as the main loop can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Located {
    /// A workspace file.
    File(FileId),
    /// A library document, by its document path.
    Library(String),
    /// Nothing the server holds.
    Nothing,
}

/// Where `uri` points: a `vlie-lib` URI or a path under the extracted
/// copies' root names a library document, and any other path a workspace
/// file.
pub fn locate(vfs: &Vfs, library_root: &Path, uri: &gen_lsp_types::Uri) -> Located {
    if let Some(path) = uri::library_path(uri) {
        return Located::Library(path);
    }
    let Some(path) = uri::to_path(uri) else {
        return Located::Nothing;
    };
    if let Some(document) = extracted_document_path(library_root, &path) {
        return Located::Library(document);
    }
    vfs.lookup(&path)
        .map_or(Located::Nothing, Located::File)
}

/// The document a request answers on.
#[derive(Clone)]
pub enum Document {
    /// A workspace file.
    Workspace(SourceFile),
    /// A library class's read-only document.
    Library(Arc<LibraryDocument>),
}

impl Document {
    /// The document `located` names on `db`, or `None` when it has none.
    pub fn resolve(db: &VlieDatabase, located: &Located) -> Option<Self> {
        match located {
            Located::File(file) => db.lookup_file(*file).map(Document::Workspace),
            Located::Library(path) => {
                vlie_ide_declaration_rendering::library::library_document_at(db, path)
                    .map(Document::Library)
            }
            Located::Nothing => None,
        }
    }

    /// The workspace file, or `None` for a library document, which a
    /// request that edits or analyzes a body answers without.
    pub fn workspace(&self) -> Option<SourceFile> {
        match self {
            Document::Workspace(file) => Some(*file),
            Document::Library(_) => None,
        }
    }

    /// The document as its syntax, which the syntax-only requests read.
    pub fn syntax(&self) -> SyntaxDocument {
        match self {
            Document::Workspace(file) => SyntaxDocument::File(*file),
            Document::Library(document) => SyntaxDocument::Library(document.clone()),
        }
    }

    /// The document's text, for converting its byte ranges.
    pub fn text(&self, db: &VlieDatabase, encoding: Encoding) -> Text {
        match self {
            Document::Workspace(file) => Text::of(db, *file, encoding),
            Document::Library(document) => Text::new(document.text.clone(), encoding),
        }
    }
}

