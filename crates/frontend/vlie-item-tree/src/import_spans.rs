// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where each import of a file is written.
//!
//! [`crate::ItemTree`] holds what each import names and nothing of where it
//! sits, because a source offset shifts with every edit above it and the
//! tree must compare equal across such an edit. The offsets live here
//! instead, index for index with [`crate::ItemTree::imports`], read only by
//! a check that reports at an import.

use std::cell::OnceCell;
use std::sync::Arc;

use text_size::{TextRange, TextSize};
use vlie_salsa::{Db, SourceFile};

/// Where one import declaration is written in its file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportSpan {
    /// The whole import declaration, which an import diagnostic covers.
    pub span: TextRange,
    /// Where javac reports a diagnostic about the class a single-type import
    /// names: the `.` that selects the path's last name, the position of
    /// javac's `JCFieldAccess`. The span's start for every other import.
    pub selected_at: TextSize,
    /// The `.` before each name of a Java import's path after the first,
    /// where javac reports a diagnostic about the class that name selects.
    /// Empty for an import of another kind.
    pub selectors: Box<[TextSize]>,
}

/// The [`ImportSpan`]s of one file's imports, which reads them from
/// [`crate::queries::import_spans`] the first time one is asked for.
///
/// A query that reports at an import holds one, so it parses the file only
/// when it reports: a file whose item tree the persistent store holds and
/// whose imports all resolve stays unparsed (REQ-9895).
pub struct LazyImportSpans<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    spans: OnceCell<Arc<[ImportSpan]>>,
}

impl<'db> LazyImportSpans<'db> {
    /// A reader of `file`'s import spans that has read none yet.
    pub fn new(db: &'db dyn Db, file: SourceFile) -> Self {
        Self {
            db,
            file,
            spans: OnceCell::new(),
        }
    }

    /// Where the import at `index` of the file's
    /// [`crate::ItemTree::imports`] is written.
    ///
    /// # Panics
    ///
    /// When `index` names no import of the file's item tree.
    pub fn get(&self, index: usize) -> &ImportSpan {
        let spans = self
            .spans
            .get_or_init(|| crate::queries::import_spans(self.db, self.file));
        spans
            .get(index)
            .expect("invariant: import spans pair index for index with the item tree's imports")
    }
}
