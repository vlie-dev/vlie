// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Client URI mapping and open-document metadata detached from server state.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_core::FileId;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::library_uris::LibraryUris;
use crate::uri;

/// One document the client has open.
#[derive(Debug, Clone)]
pub struct OpenDocument {
    /// The file the document is.
    pub file: FileId,
    /// The version the client gave its last change.
    pub version: i32,
}

/// Maps a file's canonical path to the URI the client names it by, away
/// from the server's state, so a request on another thread can name files.
#[derive(Clone, Debug, Default)]
pub struct UriMapper {
    open: FxHashMap<FileId, PathBuf>,
    /// Each workspace folder as its canonical path and as the client gave it.
    roots: Vec<(PathBuf, PathBuf)>,
    /// How library documents are named (ADR-0448).
    library: LibraryUris,
    /// Resolve a physical path through the editor-owned filesystem port.
    canonicalize: Option<fn(&Path) -> PathBuf>,
}

impl UriMapper {
    /// Builds a mapper from open-file spellings, canonical/client root pairs,
    /// library URI configuration, and the filesystem path resolver.
    pub fn new(
        open: FxHashMap<FileId, PathBuf>,
        roots: Vec<(PathBuf, PathBuf)>,
        library: LibraryUris,
        canonicalize: fn(&Path) -> PathBuf,
    ) -> Self {
        Self {
            open,
            roots,
            library,
            canonicalize: Some(canonicalize),
        }
    }

    /// Whether library document locations can be named for this client.
    pub(crate) fn library_locations_available(&self) -> bool {
        self.library.locations_available()
    }

    /// The client's URI for the library document `document`, or `None`
    /// when it has none.
    pub(crate) fn library_uri(
        &self,
        document: &vlie_ide_declaration_rendering::library::LibraryDocument,
    ) -> Option<gen_lsp_types::Uri> {
        self.library.uri(document)
    }

    /// The client's URI for a filesystem path under the workspace, mapping it
    /// back under the deepest matching client workspace folder (preserving this
    /// connection's spelling on ties).
    pub fn path_uri(&self, canonical: &std::path::Path) -> gen_lsp_types::Uri {
        let map = |candidate: &std::path::Path| {
            self.roots
                .iter()
                .enumerate()
                .filter_map(|(index, (canonical_root, root))| {
                    let relative = candidate.strip_prefix(canonical_root).ok()?;
                    Some((
                        canonical_root.components().count(),
                        std::cmp::Reverse(index),
                        root,
                        relative,
                    ))
                })
                .max_by_key(|&(depth, order, _, _)| (depth, order))
                .map(|(_, _, root, relative)| uri::from_path(&vlie_core::join_path(root, relative)))
        };
        if let Some(mapped) = map(canonical) {
            return mapped;
        }
        if let Some(resolve) = self.canonicalize {
            let resolved = resolve(canonical);
            if resolved != canonical
                && let Some(mapped) = map(&resolved)
            {
                return mapped;
            }
        }
        uri::from_path(canonical)
    }

    /// The client's URI for `file`, whose canonical path is `canonical`.
    pub fn uri(&self, file: FileId, canonical: &std::path::Path) -> gen_lsp_types::Uri {
        if let Some(path) = self.open.get(&file) {
            return uri::from_path(path);
        }
        self.path_uri(canonical)
    }

    /// The client's URI for an existing source, using its recorded path.
    pub(crate) fn source_uri(&self, db: &VlieDatabase, source: SourceFile) -> gen_lsp_types::Uri {
        let path = vlie_core::path_from_logical(source.path(db).as_str());
        self.uri(source.file_id(db), &path)
    }
}
