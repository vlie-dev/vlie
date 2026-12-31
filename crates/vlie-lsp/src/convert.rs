// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Service results as LSP locations, through one converter per request
//! (ADR-0462, SPC-0280).
//!
//! A request builds one `Converter` and converts every place a result
//! names through it: a declaration, a reference or a bare range, in a
//! workspace file or a library document. The converter keeps each file's
//! URI and line index for the request, so a result naming one file many
//! times reads its text once. A declaration always converts with its whole
//! extent as the full range and its name as the selection, and a file the
//! converter can't name is an error the request reports. A confined
//! client unable to fetch library content has no library locations.

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{Location, LocationLink, Range, Uri};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_common::FileId;
use vlie_salsa::VlieDatabase;
use vlie_service::library::LibraryDocument;
use vlie_service::{Destination, NavTarget};

use crate::position::Encoding;
use crate::server::UriMapper;
use crate::structure::Text;

/// A declaration as the client takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The document that holds it.
    pub(crate) uri: Uri,
    /// The whole declaration.
    pub(crate) full: Range,
    /// Its name, where the editor puts the cursor.
    pub(crate) selection: Range,
}

/// Converts one request's results, caching each document it reads.
pub(crate) struct Converter<'a> {
    db: &'a VlieDatabase,
    uris: &'a UriMapper,
    encoding: Encoding,
    files: FxHashMap<FileId, (Uri, Text)>,
    documents: FxHashMap<String, (Uri, Text)>,
}

impl<'a> Converter<'a> {
    /// A converter for one request on `db`, naming files as `uris` does,
    /// in the negotiated `encoding`.
    pub(crate) fn new(db: &'a VlieDatabase, uris: &'a UriMapper, encoding: Encoding) -> Self {
        Converter {
            db,
            uris,
            encoding,
            files: FxHashMap::default(),
            documents: FxHashMap::default(),
        }
    }

    /// The URI and text of the workspace file `file`.
    pub(crate) fn file(&mut self, file: FileId) -> Result<&(Uri, Text), ResponseError> {
        use std::collections::hash_map::Entry;
        let entry = match self.files.entry(file) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let source = self.db.lookup_file(file).ok_or_else(|| {
                    unconvertible("a result names a file the workspace no longer has")
                })?;
                let uri = self.uris.source_uri(self.db, source);
                entry.insert((uri, Text::of(self.db, source, self.encoding)))
            }
        };
        Ok(entry)
    }

    /// The URI and text of the library document `document`.
    fn document(
        &mut self,
        document: &LibraryDocument,
    ) -> Result<Option<&(Uri, Text)>, ResponseError> {
        if !self.uris.library_locations_available() {
            return Ok(None);
        }
        let key = document.path();
        if !self.documents.contains_key(&key) {
            let uri = self
                .uris
                .library_uri(document)
                .ok_or_else(|| unconvertible("a library document's copy can't be written"))?;
            self.documents.insert(
                key.clone(),
                (uri, Text::new(document.text.clone(), self.encoding)),
            );
        }
        Ok(Some(&self.documents[&key]))
    }

    /// The range `range` of `file`, as a location.
    pub(crate) fn range(
        &mut self,
        file: FileId,
        range: TextRange,
    ) -> Result<Location, ResponseError> {
        let (uri, text) = self.file(file)?;
        Ok(Location {
            uri: uri.clone(),
            range: text.range(range),
        })
    }

    /// The range `range` of the library document `document`, as a
    /// location.
    pub(crate) fn library_range(
        &mut self,
        document: &LibraryDocument,
        range: TextRange,
    ) -> Result<Option<Location>, ResponseError> {
        Ok(self.document(document)?.map(|(uri, text)| Location {
            uri: uri.clone(),
            range: text.range(range),
        }))
    }

    /// The declaration `target` in the workspace.
    pub(crate) fn target(&mut self, target: &NavTarget) -> Result<Place, ResponseError> {
        let (uri, text) = self.file(target.file)?;
        Ok(Place {
            uri: uri.clone(),
            full: text.range(target.full_range),
            selection: text.range(target.focus_range),
        })
    }

    /// The declaration `destination`, in the workspace or a library.
    pub(crate) fn place(
        &mut self,
        destination: &Destination,
    ) -> Result<Option<Place>, ResponseError> {
        match destination {
            Destination::Workspace(target) => self.target(target).map(Some),
            Destination::Library(location) => {
                Ok(self.document(&location.document)?.map(|(uri, text)| Place {
                    uri: uri.clone(),
                    full: text.range(location.full_range),
                    selection: text.range(location.focus_range),
                }))
            }
        }
    }

    /// The content hash of the exact document used to convert a place.
    /// A request naming many declarations in one file hashes it once.
    pub(crate) fn content_hash(
        &mut self,
        destination: &Destination,
    ) -> Result<Option<vlie_common::ContentHash>, ResponseError> {
        match destination {
            Destination::Workspace(target) => Ok(Some(self.file(target.file)?.1.content_hash())),
            Destination::Library(location) => Ok(self
                .document(&location.document)?
                .map(|(_, text)| text.content_hash())),
        }
    }

    /// The declaration `destination` as a plain location: its name.
    pub(crate) fn location(
        &mut self,
        destination: &Destination,
    ) -> Result<Option<Location>, ResponseError> {
        Ok(self.place(destination)?.map(|place| Location {
            uri: place.uri,
            range: place.selection,
        }))
    }

    /// The declaration `destination` as a link from the name at `origin`.
    pub(crate) fn link(
        &mut self,
        destination: &Destination,
        origin: Range,
    ) -> Result<Option<LocationLink>, ResponseError> {
        Ok(self.place(destination)?.map(|place| LocationLink {
            origin_selection_range: Some(origin),
            target_uri: place.uri,
            target_range: place.full,
            target_selection_range: place.selection,
        }))
    }
}

fn unconvertible(why: &'static str) -> ResponseError {
    ResponseError::new(ErrorCode::INTERNAL_ERROR, why)
}
