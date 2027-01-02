// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An edit's expected outcome, derived from the facts rather than from a second
//! compile (ADR-0487): a signature change breaks its callers' files, and a
//! removed import breaks each use of its type.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::Facts;
use super::positions::{Expected, Location, Site};
use super::schema::{Call, Decl, Pos};

/// Whether adding a parameter to `method` makes javac reject each of its
/// `calls` (REQ-3994). A method that overrides, implements or hides a
/// supertype method, or that a call reaches among several overloads, leaves
/// the call resolving to the other method, and javac reports nothing there.
pub(super) fn edit_breaks_every_call<'c>(
    method: &Decl,
    mut calls: impl Iterator<Item = &'c Call>,
) -> bool {
    !method.overrides && calls.all(|c| c.overloads <= 1)
}

impl Facts {
    /// The files a change to the signature of the method declared at `method`
    /// leaves with an error: every file that calls it, in path order. Empty
    /// when no method's name starts at the site, or when javac would still
    /// resolve its calls after the change.
    pub fn signature_edit_dependents(&self, method: &Site) -> Vec<PathBuf> {
        let file = self.relative(&method.file);
        let Some(decl) = self.decls.iter().find(|d| {
            d.file == file && d.kind == "method" && d.name_range.start() == method.position
        }) else {
            return Vec::new();
        };
        let calls: Vec<&Call> = self
            .calls
            .iter()
            .filter(|c| c.callee == decl.sym && c.callee_file.as_deref() == Some(file.as_str()))
            .collect();
        if !edit_breaks_every_call(decl, calls.iter().copied()) {
            return Vec::new();
        }
        let files: BTreeSet<&str> = calls.iter().map(|c| c.file.as_str()).collect();
        files.into_iter().map(|f| self.absolute(f)).collect()
    }

    /// Where removing the import whose name starts at `import` leaves an error:
    /// each use of the imported type by its simple name in that file. Empty when
    /// no single-type import starts at the site.
    pub fn removed_import_errors(&self, import: &Site) -> Vec<Location> {
        let file = self.relative(&import.file);
        self.imports
            .iter()
            .find(|i| i.file == file && !i.is_static && i.range.start() == import.position)
            .and_then(|i| i.sym.as_deref())
            .map(|sym| self.import_uses(&file, sym))
            .unwrap_or_default()
    }

    /// The 0-based lines javac reports an error on in `file`, for a planted
    /// error's check and for a clean file, which has none.
    pub fn error_lines(&self, file: &std::path::Path) -> Vec<u32> {
        let file = self.relative(file);
        let lines: BTreeSet<u32> = self
            .diags
            .iter()
            .filter(|d| d.file == file && d.kind == "error")
            .map(|d| d.line)
            .collect();
        lines.into_iter().collect()
    }
}

/// What completing after a removed import needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRemoval<'s> {
    /// The type's simple name.
    pub name: &'s str,
    /// The type's package, empty for the unnamed one.
    pub package: &'s str,
    /// The end of the type's first use once the import's line is gone.
    pub cursor: Pos,
}

/// The removal of the import on line `line` of a site expecting `expected`,
/// or `None` when the type has no use below it.
pub fn import_removal<'a>(
    expected: &'a Expected,
    file: &Path,
    line: u32,
) -> Option<ImportRemoval<'a>> {
    let Expected::Target(target) = expected else {
        return None;
    };
    let used = target
        .occurrences
        .iter()
        .filter(|o| o.file == file && o.range.0 > line && o.range.2 >= o.range.0)
        .min_by_key(|o| o.range)?;
    let package = target
        .class_name
        .as_deref()
        .and_then(|c| c.rsplit_once('.'))
        .map_or("", |(package, _)| package);
    Some(ImportRemoval {
        name: &target.name,
        package,
        cursor: Pos(used.range.2 - 1, used.range.3),
    })
}
