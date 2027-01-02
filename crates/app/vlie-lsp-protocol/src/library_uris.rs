// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! URI naming for library documents, with an editor-owned copy resolver.

use std::path::PathBuf;
use std::sync::Arc;

use gen_lsp_types::Uri;
use vlie_ide_declaration_rendering::library::LibraryDocument;

use crate::uri;

type CopyResolver = dyn Fn(&LibraryDocument) -> Option<PathBuf> + Send + Sync;

/// How a request names library documents, carried onto another thread.
#[derive(Clone, Default)]
pub struct LibraryUris {
    content: bool,
    available: Option<fn() -> bool>,
    copy: Option<Arc<CopyResolver>>,
}

impl std::fmt::Debug for LibraryUris {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibraryUris")
            .field("content", &self.content)
            .field("has_copy_resolver", &self.copy.is_some())
            .finish()
    }
}

impl LibraryUris {
    /// A client that fetches library documents over LSP.
    pub fn content() -> Self {
        Self {
            content: true,
            ..Self::default()
        }
    }

    /// A client that opens copies supplied by the editor's document cache.
    /// `available` is evaluated within the requesting worker's grants.
    pub fn copies(
        available: fn() -> bool,
        copy: impl Fn(&LibraryDocument) -> Option<PathBuf> + Send + Sync + 'static,
    ) -> Self {
        Self {
            content: false,
            available: Some(available),
            copy: Some(Arc::new(copy)),
        }
    }

    /// Whether library document locations can be named for the client.
    pub(crate) fn locations_available(&self) -> bool {
        self.content || self.available.is_some_and(|available| available())
    }

    /// The URI the client opens `document` by, or `None` when no location
    /// can be named under the worker's grants.
    pub fn uri(&self, document: &LibraryDocument) -> Option<Uri> {
        if self.content {
            return Some(uri::library(&document.path()));
        }
        if !self.locations_available() {
            return None;
        }
        self.copy.as_ref()?(document).map(|path| uri::from_path(&path))
    }
}
