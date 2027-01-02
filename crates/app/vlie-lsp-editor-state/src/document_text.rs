// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor text changes across all compilation views.

use salsa::Durability;
use std::path::Path;
use std::sync::Arc;
use vlie_core::{FileId, Language};
use vlie_salsa::{Db as _, VfsChange, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};

/// Whether any id in `ids` lacks a Salsa `SourceFile` or is missing from
/// `Workspace::files`.
pub fn missing_from_db_or_workspace(db: &VlieDatabase, ids: &[FileId]) -> bool {
    let workspace_files = db.workspace().map(|w| w.files(db));
    ids.iter().any(|&id| {
        db.lookup_file(id).is_none()
            || workspace_files
                .as_ref()
                .is_some_and(|files| !files.contains(&id))
    })
}

/// Prepare changed text values for every existing compilation view.
pub fn text_changes(
    db: &VlieDatabase,
    vfs: &Vfs,
    file: FileId,
    text: &Arc<str>,
    undecodable: Option<&Arc<vlie_core::Undecodable>>,
    durability: Durability,
) -> Vec<VfsChange> {
    vfs.ids_of(file)
        .into_iter()
        .filter(|&id| db.lookup_file(id).is_some())
        .map(|id| {
            VfsChange::modify(id, text.clone(), durability).decoded_from_disk(undecodable.cloned())
        })
        .filter(|change| change.writes(db))
        .collect()
}

/// Whether two texts are equal, without comparing one shared allocation.
pub fn same_text(left: &Arc<str>, right: &Arc<str>) -> bool {
    Arc::ptr_eq(left, right) || left == right
}

/// The language a file is written in, by its extension.
pub fn language_of(path: &Path) -> Language {
    match path.extension().and_then(|e| e.to_str()) {
        Some("java") => Language::Java,
        Some("kt") => Language::Kotlin,
        Some("kts") => Language::KotlinScript,
        _ => Language::Unknown,
    }
}

/// The kind of file the file table records for a source in `language`.
pub fn file_language(language: Language) -> FileLanguage {
    match language {
        Language::Java => FileLanguage::Java,
        Language::Kotlin => FileLanguage::Kotlin,
        Language::KotlinScript => FileLanguage::KotlinScript,
        _ => FileLanguage::Unknown,
    }
}
