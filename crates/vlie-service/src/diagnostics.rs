// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which files may receive full-CST diagnostics (REQ-1837, REQ-1838).
//!
//! `syntax_diagnostics` and `syntax_check_diagnostics` parse a file in full
//! and run every structural check over it, so they are for files someone is
//! looking at or asked for, never for every file of a workspace. A
//! [`DiagnosticScope`] names those files, and a front end builds each
//! diagnostic request through it, so a file outside it can't reach the
//! full-CST queries by accident.

use rustc_hash::FxHashSet;
use vlie_common::{DiagnosticReport, FileId};
use vlie_salsa::{Db, SourceFile};

/// Why a file receives full-CST diagnostics.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Demand {
    /// An editor has the file open.
    Open,
    /// A request names the file: a pull, `vlie check`, or a code action.
    Requested,
    /// The file is closed and holds a report the editor still shows, which
    /// an edit elsewhere can change (REQ-8804).
    PriorReport,
}

/// The files that may receive full-CST diagnostics.
#[derive(Clone, Debug, Default)]
pub struct DiagnosticScope {
    open: FxHashSet<FileId>,
    requested: FxHashSet<FileId>,
    reported: FxHashSet<FileId>,
}

impl DiagnosticScope {
    /// A scope that admits no file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Admit `files`, which an editor has open.
    #[must_use]
    pub fn with_open(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.open.extend(files);
        self
    }

    /// Admit `files`, which a request names.
    #[must_use]
    pub fn with_requested(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.requested.extend(files);
        self
    }

    /// Admit `files`, which are closed and hold a report the editor shows.
    #[must_use]
    pub fn with_reported(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.reported.extend(files);
        self
    }

    /// Why `file` receives full-CST diagnostics, or `None` when it doesn't.
    /// An open file is open whatever else asks for it, and a named file is
    /// named whether or not it held a report.
    pub fn demand(&self, file: FileId) -> Option<Demand> {
        if self.open.contains(&file) {
            Some(Demand::Open)
        } else if self.requested.contains(&file) {
            Some(Demand::Requested)
        } else if self.reported.contains(&file) {
            Some(Demand::PriorReport)
        } else {
            None
        }
    }
}

/// The diagnostics of `file` that `scope` allows.
///
/// A file `scope` admits gets what `full` computes, the whole pipeline's
/// answer. Any other file gets the findings of the lexer and the diet
/// parse, the two phases background indexing already runs, and `full` is
/// never called, so neither full-CST query runs for it.
pub fn compute_file_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    scope: &DiagnosticScope,
    full: impl FnOnce() -> DiagnosticReport,
) -> DiagnosticReport {
    if scope.demand(file.file_id(db)).is_some() {
        return full();
    }
    let mut diagnostics = vlie_parser::queries::lexer_diagnostics(db, file).to_vec();
    diagnostics.extend(
        vlie_parser::queries::parser_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    diagnostics.sort_by_key(|d| (d.range.start(), d.code()));
    DiagnosticReport {
        diagnostics: diagnostics.into(),
        partial: false,
        capped: false,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use parking_lot::Mutex;
    use vlie_salsa::TestDb;

    use super::*;

    fn executed(logs: &Arc<Mutex<Option<Vec<String>>>>, query: &str) -> usize {
        let needle = format!("{query}(");
        logs.lock().as_ref().map_or(0, |events| {
            events.iter().filter(|e| e.contains(&needle)).count()
        })
    }

    #[test]
    fn demand_prefers_open_then_requested_then_prior_report() {
        let [a, b, c, d] = [1, 2, 3, 4].map(FileId::new);
        let scope = DiagnosticScope::new()
            .with_open([a])
            .with_requested([a, b])
            .with_reported([a, b, c]);
        assert_eq!(scope.demand(a), Some(Demand::Open));
        assert_eq!(scope.demand(b), Some(Demand::Requested));
        assert_eq!(scope.demand(c), Some(Demand::PriorReport));
        assert_eq!(scope.demand(d), None);
        assert_eq!(DiagnosticScope::new().demand(a), None);
    }

    /// A closed file nobody asked about never runs the validator or the
    /// aggregate, and its indexing-safe findings still come back.
    #[test]
    fn a_closed_file_gets_no_full_cst_diagnostics() {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(logs.clone());
        // A varargs parameter that is not last, which only the validator
        // reports, and a stray character the lexer reports.
        let (file, id) = db.add_java("class A { void f(int... a, int b) { } }\n#\n");
        let called = Cell::new(false);
        let scope = DiagnosticScope::new().with_open([FileId::new(id.index() + 1)]);
        let found = compute_file_diagnostics(db.db(), file, &scope, || {
            called.set(true);
            DiagnosticReport {
                diagnostics: vlie_parser::queries::syntax_diagnostics(db.db(), file),
                partial: true,
                capped: false,
            }
        });
        assert!(!called.get());
        assert!(!found.partial);
        assert!(!found.diagnostics.is_empty(), "the lexer's finding is kept");
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 0);
        assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
        assert_eq!(executed(&logs, "full_cst"), 0);
    }

    /// Every demand reaches the full pipeline.
    #[test]
    fn open_requested_and_reported_files_get_full_cst_diagnostics() {
        let mut db = TestDb::new();
        let (file, id) = db.add_java("class A { void f(int... a, int b) { } }\n");
        for scope in [
            DiagnosticScope::new().with_open([id]),
            DiagnosticScope::new().with_requested([id]),
            DiagnosticScope::new().with_reported([id]),
        ] {
            let called = Cell::new(false);
            let found = compute_file_diagnostics(db.db(), file, &scope, || {
                called.set(true);
                DiagnosticReport {
                    diagnostics: vlie_parser::queries::syntax_diagnostics(db.db(), file),
                    partial: true,
                    capped: false,
                }
            });
            assert!(called.get());
            assert!(found.partial);
            assert!(
                !found.diagnostics.is_empty(),
                "the validator's finding is kept"
            );
        }
    }
}
