// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class files the compilations of a workspace complete, kept without a
//! borrow of the database so that a caller can collect them in waves.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, SourceFile, TypeId};

use super::{CompilationKey, UnitReport, class_files_completed, compilation_key, findings};
use crate::compilation::CompilationDiagnostic;

/// The class files one compilation completes, by the file that completes
/// them. The lowest [`FileId`] is the file whose target versions and enabled
/// checks the compilation's diagnostics follow.
type CompletedByFile = FxHashMap<FileId, Vec<(DeclOrigin, FqName)>>;

/// Owned accumulator of class files completed per compilation across analysis
/// waves, so batch callers can collect [`class_files_completed`] while each
/// wave's AST/HIR caches are hot and still call `db.gc_sweep()` between waves
/// without holding database-borrowed [`TypeId`] handles.
///
/// It keeps each file's class files apart, so a caller that analyzes files
/// again, as `vlie check --watch` does after each change, records only the
/// files it analyzed, forgets the removed ones, and still evaluates every
/// compilation over all of its files.
#[derive(Clone, Default)]
pub struct CompletedClassFiles {
    compilations: BTreeMap<CompilationKey, CompletedByFile>,
    key_of: FxHashMap<FileId, CompilationKey>,
}

impl CompletedClassFiles {
    /// Create an empty accumulator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the class files completed by `file` into its compilation's
    /// set, replacing what an earlier record of the same file held. A file
    /// that isn't Java or that a parse cap left without semantic analysis
    /// has no record.
    pub fn record_file(&mut self, db: &dyn Db, file: SourceFile) {
        let file_id = file.file_id(db);
        if file.language(db) != Language::Java
            || vlie_analysis_symbols::file_availability(
                db,
                file,
                vlie_salsa::AvailabilityLevel::FullSemantic,
            ) < vlie_salsa::AvailabilityLevel::FullSemantic
        {
            self.forget_file(file_id);
            return;
        }
        let classes = class_files_completed(db, file)
            .iter()
            .map(|&tid| (tid.origin(db), tid.fqn(db)))
            .collect();
        self.insert(compilation_key(db, file_id), file_id, classes);
    }

    /// Put the record of `file` into the compilation `key`, in place of any
    /// record it has there or in another compilation.
    fn insert(&mut self, key: CompilationKey, file: FileId, classes: Vec<(DeclOrigin, FqName)>) {
        if self.key_of.get(&file).is_some_and(|old| *old != key) {
            self.forget_file(file);
        }
        self.key_of.insert(file, key.clone());
        self.compilations
            .entry(key)
            .or_default()
            .insert(file, classes);
    }

    /// Record a complete, uncapped driver report, forgetting any stale record otherwise.
    pub fn record_report(&mut self, db: &dyn Db, report: &UnitReport) {
        if report.partial || report.capped {
            self.forget_file(report.unit.file_id(db));
        } else {
            self.record_file(db, report.unit);
        }
    }

    /// Drop what `file` was recorded with, as for a file deleted from the
    /// workspace. A compilation that loses its last file is gone.
    pub fn forget_file(&mut self, file: FileId) {
        if let Some(key) = self.key_of.remove(&file)
            && let Entry::Occupied(mut entry) = self.compilations.entry(key)
        {
            entry.get_mut().remove(&file);
            if entry.get().is_empty() {
                entry.remove();
            }
        }
    }

    /// Drop every recorded file and compilation.
    pub fn clear(&mut self) {
        self.compilations.clear();
        self.key_of.clear();
    }

    /// Merge every file recorded in `other` into `self`, replacing any prior
    /// entry for the same file without touching Salsa.
    pub fn merge(&mut self, other: Self) {
        for (key, files) in other.compilations {
            for (file, classes) in files {
                self.insert(key.clone(), file, classes);
            }
        }
    }

    /// Return a new accumulator holding only the recorded entries for `files`,
    /// without running any Salsa query.
    #[must_use]
    pub fn subset(&self, files: &[FileId]) -> Self {
        let mut out = Self::new();
        let recorded = files.iter().filter_map(|file| {
            let key = self.key_of.get(file)?;
            let classes = self.compilations.get(key)?.get(file)?;
            Some((key.clone(), *file, classes.clone()))
        });
        for (key, file, classes) in recorded {
            out.insert(key, file, classes);
        }
        out
    }

    /// Evaluate the per-compilation class-file diagnostics for all recorded
    /// compilations.
    pub fn diagnostics(&self, db: &dyn Db) -> Vec<CompilationDiagnostic> {
        let mut out = Vec::new();
        let compilations = self
            .compilations
            .values()
            .filter_map(|files| Some((*files.keys().min()?, files)));
        for (from, files) in compilations {
            let classes: FxHashSet<&(DeclOrigin, FqName)> = files.values().flatten().collect();
            let classes: Vec<TypeId<'_>> = classes
                .into_iter()
                .map(|(origin, fqn)| TypeId::new(db, origin.clone(), fqn.clone()))
                .collect();
            let module = crate::options_module(db, from);
            let versions = vlie_salsa::resolve_target_versions(db, from);
            let levels = findings::ClassFileLevels::of(db, from, files.keys().copied(), &versions);
            findings::collect(db, &module, from, &versions, &levels, classes, &mut out);
        }
        out
    }

    /// Evaluate the per-compilation class-file diagnostics for all recorded
    /// compilations, consuming the accumulator.
    pub fn into_diagnostics(self, db: &dyn Db) -> Vec<CompilationDiagnostic> {
        self.diagnostics(db)
    }
}
