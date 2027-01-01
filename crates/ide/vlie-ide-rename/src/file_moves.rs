// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits that follow a file or directory the editor renames or moves
//! (SPC-0266, ADR-0445), in Java and Kotlin.
//!
//! A file renamed in its directory renames the top-level type the file is
//! named after, through rename (REQ-9865). A file moved to another
//! directory changes package (REQ-9866): its package declaration changes,
//! every import of a top-level name it declares follows it, and a file left
//! that uses a type or Kotlin top-level callable through its old package
//! gains an import when needed. A package-qualified use follows the
//! declaration to its new package. The editor moves the files.

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use crate::formatting::ImportLayout;
use crate::rename::{RenameError, rename};
use crate::structure::SymbolKind;
use crate::transaction::{FileValidator, RefactoringTransaction, TextEdit, TransactionError};

mod joined;
mod links;
mod modules;
mod package_name;
mod packages;
#[cfg(feature = "test-utils")]
pub use packages::LOOKED_UP;
mod reach;
mod signature_compatibility;
mod uses;

/// Replacement ranges keyed by a compilation view.
pub type PhysicalEdits = FxHashMap<FileId, Vec<(TextRange, String)>>;
type RewrittenImports = FxHashMap<FileId, Vec<TextRange>>;

pub use package_name::{PackageName, java_class_name};

/// One file the editor renames or moves.
#[derive(Clone, PartialEq, Eq)]
pub struct FileMove {
    /// The file.
    pub file: SourceFile,
    /// The checked package of the destination's compilation views, or
    /// `None` when the directory stays the same.
    pub package: Option<PackageName>,
    /// Its new file name without the extension, or `None` when the name
    /// stays the same.
    pub stem: Option<SmolStr>,
}

/// The edit that follows `moves`, with each edited file's imports ordered
/// by the layout `layout_of` gives it, which it asks for only the files whose
/// imports it edits, or why it can't be made whole. A file
/// whose new name doesn't name a type it declares renames nothing.
pub fn moved_files(
    db: &VlieDatabase,
    moves: &[FileMove],
    layout_of: &dyn Fn(FileId) -> ImportLayout,
) -> Result<RefactoringTransaction, RenameError> {
    if !crate::semantic(db) {
        return Err(crate::rename::UNANALYZED);
    }
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Ok(RefactoringTransaction::new("Move files"));
    }
    let moves = compilation_moves(db, moves)?;
    let moves = moves.as_slice();
    let renamed = renamed_types(db, moves)?;
    let (mut edits, rewritten) = packages::package_edits(db, moves, layout_of)?;
    // A rename's original reference may have been delivered in a different
    // compilation view from the import change.
    for (file, range, text) in renamed {
        let file = physical_file(db, file);
        if !rewritten
            .get(&file)
            .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)))
        {
            edits
                .entry(file)
                .or_default()
                .push((range, text.to_string()));
        }
    }
    physical_transaction(db, edits)
}

/// Expand a physical move into its compilation views, and reject conflicting
/// requests before collecting semantic edits.
fn compilation_moves(db: &dyn Db, moves: &[FileMove]) -> Result<Vec<FileMove>, RenameError> {
    let mut planned: FxHashMap<FileId, FileMove> = FxHashMap::default();
    let mut checked = FxHashSet::default();
    for each in moves {
        db.unwind_if_revision_cancelled();
        let id = each.file.file_id(db);
        let primary = physical_file(db, id);
        if checked.insert(primary) {
            shared_validator(db, primary)?;
        }
        let views = vlie_salsa::physical_views(db, id);
        for &view in views.iter() {
            let file = db
                .lookup_file(view)
                .ok_or(RenameError::Edit(TransactionError::MissingFile(view)))?;
            if let Some(package) = &each.package
                && package.language() != file.language(db)
            {
                return Err(RenameError::InvalidName(package.raw().into()));
            }
            let movement = FileMove {
                file,
                package: each.package.clone(),
                stem: each.stem.clone(),
            };
            if let Some(previous) = planned.insert(view, movement.clone())
                && previous != movement
            {
                return Err(RenameError::Edit(TransactionError::InvalidTarget(
                    file.path(db).to_string(),
                )));
            }
        }
    }
    let mut moves: Vec<_> = planned.into_values().collect();
    moves.sort_by_key(|each| each.file.file_id(db));
    Ok(moves)
}

/// The physical source whose text all the compilation views edit.
fn physical_file(db: &dyn Db, id: FileId) -> FileId {
    vlie_salsa::physical_views(db, id)
        .first()
        .copied()
        .unwrap_or(id)
}

/// Check the common text before interpreting ranges or rendering an edit.
fn shared_validator(db: &dyn Db, primary: FileId) -> Result<FileValidator<'_>, RenameError> {
    let validator = FileValidator::new(db, primary).map_err(RenameError::Edit)?;
    for &view in vlie_salsa::physical_views(db, primary)
        .iter()
        .filter(|&&view| view != primary)
    {
        let other = FileValidator::new(db, view).map_err(RenameError::Edit)?;
        if other.content_hash() != validator.content_hash() {
            return Err(RenameError::Edit(TransactionError::StaleContent(view)));
        }
    }
    Ok(validator)
}

/// Combine compilation edits using the physical path, retaining one file ID
/// for protocol conversion. Check the merged edit on all views of the text.
/// Coalesce edits across compilation views of each physical source.
pub fn physical_transaction(
    db: &dyn Db,
    edits: PhysicalEdits,
) -> Result<RefactoringTransaction, RenameError> {
    let mut combined: FxHashMap<FileId, Vec<TextEdit>> = FxHashMap::default();
    for (id, file_edits) in edits {
        let primary = physical_file(db, id);
        combined
            .entry(primary)
            .or_default()
            .extend(file_edits.into_iter().map(|(range, text)| TextEdit {
                range,
                new_text: text.into(),
            }));
    }
    let mut ordered: Vec<_> = combined.into_iter().collect();
    ordered.sort_by_key(|(id, _)| *id);
    let mut transaction = RefactoringTransaction::new("Move files");
    for (id, mut edits) in ordered {
        db.unwind_if_revision_cancelled();
        let validator = shared_validator(db, id)?;
        let views = vlie_salsa::physical_views(db, id);
        for &view in views.iter().filter(|&&view| view != id) {
            FileValidator::new(db, view)
                .map_err(RenameError::Edit)?
                .validate(&mut edits)
                .map_err(RenameError::Edit)?;
        }
        transaction.file_edits.push(crate::transaction::FileEdit {
            file: id,
            content_hash: validator.content_hash(),
            edits,
        });
    }
    transaction.validate(db).map_err(RenameError::Edit)
}

/// The edits a file's new name asks for: the rename of the type its file
/// is named after, which renames a Kotlin file's facade class with it, or
/// else the facade's rename alone. The editor moves the files, so rename's
/// moves are dropped.
fn renamed_types(
    db: &VlieDatabase,
    moves: &[FileMove],
) -> Result<Vec<(FileId, TextRange, SmolStr)>, RenameError> {
    let mut edits = Vec::new();
    for each in moves {
        let Some(stem) = &each.stem else {
            continue;
        };
        db.unwind_if_revision_cancelled();
        let Some(old) = file_stem(db, each.file) else {
            continue;
        };
        let package = package_of(db, each.file);
        let named = crate::workspace_symbols::file_symbols(db, each.file)
            .iter()
            .find(|s| s.container == package && s.name == old && is_type(s.kind))
            .map(|s| s.selection_range.start());
        match named {
            Some(at) => {
                if each.file.language(db) == Language::Java {
                    let release = each.package.as_ref().map_or_else(
                        || vlie_salsa::resolve_target_versions(db, each.file.file_id(db)).java,
                        PackageName::release,
                    );
                    if !java_class_name(stem, release) {
                        return Err(RenameError::InvalidName(stem.clone()));
                    }
                }
                let renamed = rename(db, each.file, at, stem)?;
                for file_edit in renamed.file_edits {
                    edits.extend(
                        file_edit
                            .edits
                            .into_iter()
                            .map(|e| (file_edit.file, e.range, e.new_text)),
                    );
                }
            }
            None if each.file.language(db) == Language::Kotlin => {
                edits.extend(crate::rename::facade_edits(
                    db,
                    each.file,
                    &format!("{stem}.kt"),
                ));
            }
            None => {}
        }
    }
    Ok(edits)
}

fn is_type(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::Enum
            | SymbolKind::Record
            | SymbolKind::Annotation
            | SymbolKind::Object
    )
}

/// The package `file` declares, empty for the default package.
pub fn package_of(db: &dyn Db, file: SourceFile) -> SmolStr {
    vlie_item_tree::queries::item_tree(db, file)
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
                .into()
        })
        .unwrap_or_default()
}

fn file_stem(db: &dyn Db, file: SourceFile) -> Option<SmolStr> {
    let path = file.path(db);
    let name = &path[path.rfind('/').map_or(0, |i| i + 1)..];
    Some(name.rsplit_once('.').map_or(name, |(stem, _)| stem).into())
}
