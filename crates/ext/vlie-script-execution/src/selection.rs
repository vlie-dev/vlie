// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compiled file selection and workspace-relative glob matching for a script run.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use smol_str::SmolStr;
use vlie_extension_abi::FilePrecondition;
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use crate::run::{Run, refuse};

/// The globs a script gives, matched against workspace paths. A `*` stays
/// in its directory and `**` crosses them, as in a shell.
pub fn globs<'a>(patterns: impl IntoIterator<Item = &'a str>) -> starlark::Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    let invalid = |e: globset::Error| refuse(e.to_string());
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern).literal_separator(true).build();
        set.add(glob.map_err(invalid)?);
    }
    set.build().map_err(invalid)
}

/// Preconditions compiled once per run, before selecting source files.
pub struct Selection {
    names: Vec<SmolStr>,
    paths: GlobSet,
}

impl Selection {
    pub fn new(entries: &[FilePrecondition]) -> starlark::Result<Self> {
        let mut names = Vec::new();
        let mut patterns = Vec::new();
        for entry in entries {
            match entry {
                FilePrecondition::Name(name) => {
                    names.push(name.rsplit('.').next().unwrap_or(name).into());
                }
                FilePrecondition::Glob(pattern) => patterns.push(pattern.as_str()),
            }
        }
        Ok(Self {
            names,
            paths: globs(patterns)?,
        })
    }

    pub(crate) fn admits(&self, run: &Run, db: &VlieDatabase, file: SourceFile) -> bool {
        self.paths.is_match(run.shown_path(file.path(db)))
            || (!self.names.is_empty()
                && vlie_source_index::word_filter::may_spell(db, file, &self.names))
    }
}

/// The workspace's files `globs` matches (or all files when `globs` is `None`),
/// in path order. A file several compilations read is listed once.
pub fn matching_files(
    run: &Run,
    db: &VlieDatabase,
    globs: Option<&GlobSet>,
) -> Vec<SourceFile> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    let mut found: Vec<SourceFile> = workspace
        .files(db)
        .iter()
        .copied()
        .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
        .filter_map(|id| db.lookup_file(id))
        .filter(|file| globs.is_none_or(|globs| globs.is_match(run.shown_path(file.path(db)))))
        .filter(|&file| {
            run.selection
                .as_ref()
                .is_none_or(|selection| selection.admits(run, db, file))
        })
        .collect();
    found.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    found
}

