// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural verification for CLI checks.

use std::path::Path;

use vlie_core::FileId;
use vlie_hir_queries::Body;
use vlie_salsa::{Db, SourceFile};
use vlie_vfs::Vfs;

use crate::CheckError;

pub fn validate_files(
    db: &dyn Db,
    vfs: &Vfs,
    root: &Path,
    files: &[FileId],
) -> Result<(), CheckError> {
    validate_files_until(db, vfs, root, files, &|| false).map(|_| ())
}

/// Returns false when a watch interruption stops validation between files.
pub fn validate_files_until(
    db: &dyn Db,
    vfs: &Vfs,
    root: &Path,
    files: &[FileId],
    interrupted: &dyn Fn() -> bool,
) -> Result<bool, CheckError> {
    validate_files_with(
        db,
        vfs,
        root,
        files,
        interrupted,
        vlie_hir_queries::validate_body,
    )
}

/// Validate files using the supplied structural body validator.
pub fn validate_files_with<'db>(
    db: &'db dyn Db,
    vfs: &Vfs,
    root: &Path,
    files: &[FileId],
    interrupted: &dyn Fn() -> bool,
    validate: impl Fn(&Body<'db>) -> Vec<String>,
) -> Result<bool, CheckError> {
    let mut violations = Vec::new();
    for &id in files {
        if interrupted() {
            return Ok(false);
        }
        vlie_runtime::cancellation::checkpoint();
        if let Some(file) = db.lookup_file(id) {
            let path = crate::relativize(vfs.file_path(id), root);
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            violations.extend(
                vlie_parse_queries::structural::validate_cst(&root)
                    .into_iter()
                    .map(|message| format!("{}: CST: {message}", path.display())),
            );
            validate_file(db, file, &path, &validate, &mut violations);
        }
    }
    if violations.is_empty() {
        Ok(true)
    } else {
        Err(CheckError::Structural(violations.join("\n")))
    }
}

fn validate_file<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    path: &Path,
    validate: impl Fn(&Body<'db>) -> Vec<String>,
    violations: &mut Vec<String>,
) {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let declared = vlie_analysis::navigation::file_bodies(db, file);
    let bodies = declared.iter().copied().chain(
        declared
            .iter()
            .flat_map(|&func| vlie_hir_queries::class_init_property_values(db, func)),
    );
    let mut seen = rustc_hash::FxHashSet::default();
    for func in bodies {
        if !seen.insert(func) {
            continue;
        }
        vlie_runtime::cancellation::checkpoint();
        let lowered = vlie_hir_queries::function_body(db, func);
        let problems = validate(&lowered.body);
        if problems.is_empty() {
            continue;
        }
        let name = func.declaration(db, tree).map(|decl| decl.name.to_string());
        let label = name.unwrap_or_else(|| format!("{:?}", func.owner(db)));
        for problem in problems {
            violations.push(format!(
                "{}: {label} ({:?}, {:?}, {:?}): {problem}",
                path.display(),
                func.item_loc(db),
                func.owner(db),
                func.inner_path(db)
            ));
        }
    }
}
