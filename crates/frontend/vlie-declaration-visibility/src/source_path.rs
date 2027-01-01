// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which compilations read a source file through a source path, and how the
//! file ranks there (ADR-0570).
//!
//! javac reads a class it compiles nothing of from the first entry of its
//! `-sourcepath` that holds it, and writes the class into its own output. So
//! a compilation reads the classes on its own source path from source, and
//! those on the source path of a compilation it depends on from that
//! compilation's output.

use smol_str::SmolStr;
use vlie_salsa::{CompilationId, Db, FileCompilations, FileId};

use crate::compilation_scope::{compilation_distance, compilation_of_file, own_module_closure, sees_other_module};

/// The distance of a file on the first entry of the reader's own source path.
/// Each later entry adds one, so the entries rank in the order given, after
/// every compilation the reader depends on.
const OWN_ENTRY: u32 = u32::MAX / 2;

/// The distance of a file on the source path of a compilation of its module
/// the reader depends on.
const THROUGH_OUTPUT: u32 = u32::MAX - 2;

/// The distance of a file of another module.
const OTHER_MODULE: u32 = u32::MAX;

/// The index of the first of `entries` that `path` lies under.
fn entry_of(entries: &[SmolStr], path: &str) -> Option<usize> {
    entries.iter().position(|entry| {
        let trimmed = entry.trim_end_matches('/');
        if trimmed.is_empty() {
            return entry.is_empty() || path.starts_with('/');
        }
        path.strip_prefix(trimmed)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The index of the entry of `compilation`'s source path that holds `file`.
fn entry_in(db: &dyn Db, compilation: &CompilationId, file: FileId) -> Option<usize> {
    let entries = db.source_paths()?.entries_of_compilation(db, compilation)?;
    entry_of(entries, db.lookup_file(file)?.path(db))
}

/// The distance from `from` to `file` on the source path of `from` itself, or
/// `None` when no entry holds it.
pub(crate) fn own_distance(db: &dyn Db, from: &CompilationId, file: FileId) -> Option<u32> {
    let index = u32::try_from(entry_in(db, from, file)?).unwrap_or(u32::MAX);
    Some(OWN_ENTRY.saturating_add(index).min(THROUGH_OUTPUT - 1))
}

/// The distance from `from` to the source path file `file`, which no
/// compilation compiles, or `None` when `from` doesn't read it.
pub(crate) fn distance(
    db: &dyn Db,
    compilations: FileCompilations,
    from: &CompilationId,
    file: FileId,
) -> Option<u32> {
    if let Some(own) = own_distance(db, from, file) {
        return Some(own);
    }
    let table = compilations.compilations(db);
    let module = db.module_assignments()?.module_of(db, file)?;
    if module == from.module {
        return own_module_closure(db, compilations, from)
            .any(|id| entry_in(db, id, file).is_some())
            .then_some(THROUGH_OUTPUT);
    }
    let mut readers = compilations_of(table, &module).peekable();
    // A module with no recorded compilation is seen whole, as its compiled
    // files are.
    if readers.peek().is_none() {
        return Some(OTHER_MODULE);
    }
    readers
        .any(|id| entry_in(db, id, file).is_some() && sees_other_module(db, compilations, from, id))
        .then_some(OTHER_MODULE)
}

/// The compilations `table` records for `module`, in name order.
fn compilations_of<'t>(
    table: &'t std::collections::BTreeMap<CompilationId, vlie_salsa::Compilation>,
    module: &'t SmolStr,
) -> impl Iterator<Item = &'t CompilationId> {
    table.keys().filter(move |id| id.module == *module)
}

/// The compilation the source path file `file` of `module` reads as: the
/// module's `main` when its source path holds the file, else the first
/// compilation whose source path does. javac attributes the file within the
/// compilation that asks for it, and one file has one reading here.
pub(crate) fn reading_compilation(
    db: &dyn Db,
    compilations: FileCompilations,
    main: &CompilationId,
    file: FileId,
) -> Option<CompilationId> {
    if !vlie_salsa::is_source_path_file(db, file) {
        return None;
    }
    let table = compilations.compilations(db);
    table
        .get_key_value(main)
        .map(|(id, _)| id)
        .into_iter()
        .chain(compilations_of(table, &main.module))
        .find(|id| entry_in(db, id, file).is_some())
        .cloned()
}

/// Whether the compilation of `from` reads the classes `declaring` declares
/// from source: it compiles the file itself, or finds it on its own source
/// path when no compilation it depends on compiles it. Any other class
/// reaches it as a class file, which javac's class reader reads.
pub fn reads_from_source(db: &dyn Db, from: FileId, declaring: FileId) -> bool {
    if vlie_item_tree::same_compilation(db, from, declaring) {
        return true;
    }
    let Some(reader) = compilation_of_file(db, from) else {
        return false;
    };
    compilation_distance(db, &reader, declaring)
        .is_some_and(|distance| (OWN_ENTRY..THROUGH_OUTPUT).contains(&distance))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_ranks_by_the_first_entry_whose_directory_holds_it() {
        let entries = |list: &[&str]| -> Vec<SmolStr> { list.iter().map(SmolStr::new).collect() };
        let first = |list: &[&str], path: &str| entry_of(&entries(list), path);
        assert_eq!(first(&["a", "b"], "b/p/C.java"), Some(1));
        assert_eq!(first(&["b", "b/p"], "b/p/C.java"), Some(0));
        assert_eq!(first(&["src"], "src2/p/C.java"), None);
        assert_eq!(first(&[""], "p/C.java"), Some(0));
        assert_eq!(first(&[], "p/C.java"), None);
    }

    #[test]
    fn entry_of_handles_trailing_slash() {
        let entries = |list: &[&str]| -> Vec<SmolStr> { list.iter().map(SmolStr::new).collect() };
        let first = |list: &[&str], path: &str| entry_of(&entries(list), path);
        assert_eq!(first(&["src/"], "src/p/C.java"), Some(0));
        assert_eq!(first(&["src/"], "src2/p/C.java"), None);
        assert_eq!(first(&["/"], "/p/C.java"), Some(0));
        assert_eq!(first(&["/"], "p/C.java"), None);
        assert_eq!(first(&["a/", "b/"], "b/p/C.java"), Some(1));
        assert_eq!(first(&["/w/src///"], "/w/src/A.java"), Some(0));
    }
}
