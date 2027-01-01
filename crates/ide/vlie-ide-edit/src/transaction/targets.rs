// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Target-path validation and cross-platform collision identity for
//! [`RefactoringTransaction`] creates and moves.

use std::path::{Component, Path};

use rustc_hash::FxHashSet;
use vlie_core::{FileId, Language};
use vlie_parse_queries::queries::text_error_count;
use vlie_salsa::Db;

use super::{RefactoringTransaction, TransactionError};

/// Validate every create and move target in `tx`, rejecting malformed paths,
/// syntax errors in created files, invalid extensions, and destination
/// collisions against existing workspace files or sibling operations, and a
/// move of one of the `deleted` files. The path of a moved file is free to
/// that file, which can so change the case of its name.
pub(super) fn validate(
    tx: &RefactoringTransaction,
    db: &dyn Db,
    deleted: &FxHashSet<FileId>,
    syntax: bool,
) -> Result<(), TransactionError> {
    let mut occupied = FxHashSet::default();
    if let Some(workspace) = db.workspace() {
        for &file in workspace.files(db).iter() {
            if let Some(source) = db.lookup_file(file) {
                occupied.insert(target_identity(source.path(db).as_str()));
            }
        }
    }
    let mut reserve = |raw: &str| {
        if !occupied.insert(target_identity(raw)) {
            return Err(TransactionError::InvalidTarget(raw.to_owned()));
        }
        Ok(())
    };
    for (path, text) in &tx.creates {
        let file_name = file_name_of(path);
        let language = file_name
            .and_then(extension_of)
            .map(Language::from_extension);
        if file_name.is_none()
            || path.contains('\0')
            || path.ends_with(['/', '\\'])
            || path.split(['/', '\\']).any(|s| matches!(s, "." | ".."))
            || language.is_none_or(|lang| {
                !matches!(
                    lang,
                    Language::Java | Language::Kotlin | Language::KotlinScript
                ) || syntax && text_error_count(path, text, lang) > 0
            })
        {
            return Err(TransactionError::InvalidTarget(path.clone()));
        }
        reserve(path)?;
    }
    let mut moved = FxHashSet::default();
    for (file, name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(TransactionError::MissingFile(*file))?;
        let source_path = source.path(db);
        let old_name = file_name_of(source_path.as_str());
        let old_ext = old_name.and_then(extension_of);
        let target = Path::new(name);
        let new_ext = extension_of(name);
        if !matches!(target.components().next(), Some(Component::Normal(_)))
            || name.contains(['/', '\\', '\0', ':'])
            || new_ext.is_none()
            || old_ext != new_ext
            || old_name == Some(name.as_str())
            || !moved.insert(*file)
            || deleted.contains(file)
        {
            return Err(TransactionError::InvalidTarget(name.clone()));
        }
        let destination = with_file_name(source_path.as_str(), name)
            .ok_or_else(|| TransactionError::InvalidTarget(name.clone()))?;
        if target_identity(&destination) != target_identity(source_path.as_str()) {
            reserve(&destination)?;
        }
    }
    Ok(())
}

/// Whether `path` uses a Windows prefix (`\\?\`, `\\`, or a drive letter).
fn is_windows_path(path: &str) -> bool {
    path.starts_with(r"\\?\")
        || path.starts_with(r"\\")
        || matches!(
            path.as_bytes(),
            [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic()
        )
}

/// Strip a Windows verbatim prefix without allocating, returning the remaining
/// slice and whether the path used `\\?\UNC\`.
fn without_verbatim_prefix(path: &str) -> (&str, bool) {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return (path, false);
    };
    if let Some(unc) = rest
        .strip_prefix(r"UNC\")
        .or_else(|| rest.strip_prefix("UNC/"))
    {
        return (unc, true);
    }
    (rest, false)
}

/// Canonical collision identity for a transaction target path, unifying
/// Windows verbatim (`\\?\C:\...`, `\\?\C:/...`, `\\?\UNC\...`), ordinary
/// (`C:\...`, `c:/...`, `\\server\share\...`), and slash/case spellings while
/// keeping relative and Unix paths distinct.
pub(super) fn target_identity(path: &str) -> String {
    let windows = is_windows_path(path) || cfg!(windows);
    let (rest, unc_verbatim) = without_verbatim_prefix(path);
    let mut text = if windows {
        rest.replace('\\', "/").to_ascii_lowercase()
    } else {
        rest.to_owned()
    };
    let unc = unc_verbatim || text.starts_with("//");
    let rooted = !unc && text.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in text.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        parts.push(segment);
    }
    let joined = parts.join("/");
    text.clear();
    if unc {
        text.push_str("//");
    } else if rooted {
        text.push('/');
    }
    text.push_str(&joined);
    text
}

/// Final path segment (file name) of `path`, handling both `/` and `\` on
/// Windows paths regardless of host OS.
fn file_name_of(path: &str) -> Option<&str> {
    let windows = is_windows_path(path) || cfg!(windows);
    let (trimmed, _) = without_verbatim_prefix(path);
    let name = if windows {
        trimmed.rsplit(['/', '\\']).next()?
    } else {
        trimmed.rsplit('/').next()?
    };
    (!name.is_empty() && name != "." && name != ".." && !(windows && name.contains(':')))
        .then_some(name)
}

/// File extension of a single path segment `name`, matching [`Path::extension`].
fn extension_of(name: &str) -> Option<&str> {
    Path::new(name).extension().and_then(|ext| ext.to_str())
}

/// Replace the trailing file name of `path` with `name`, preserving its
/// directory prefix on both Unix and Windows logical/native paths.
fn with_file_name(path: &str, name: &str) -> Option<String> {
    let old_name = file_name_of(path)?;
    let prefix_len = path.len().checked_sub(old_name.len())?;
    let mut out = String::with_capacity(prefix_len + name.len());
    out.push_str(&path[..prefix_len]);
    out.push_str(name);
    Some(out)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn target_identity_unifies_windows_verbatim_ordinary_and_drive_cases() {
        let expected = target_identity(r"\\?\C:/Users/alice/src/RenameMe.java");
        for spelling in [
            r"\\?\C:\Users\alice\src\RenameMe.java",
            r"C:\Users\alice\src\RenameMe.java",
            "c:/Users/alice/src/RenameMe.java",
            "C:/users/ALICE/src/renameme.java",
        ] {
            assert_eq!(target_identity(spelling), expected, "{spelling}");
        }
        assert_eq!(
            target_identity(r"\\?\UNC\server\share/src/App.java"),
            target_identity(r"\\server\share\src\App.java")
        );
        // Relative paths remain distinct from absolute paths and keep their structure.
        assert_ne!(
            target_identity("src/A.java"),
            target_identity("/src/A.java")
        );
    }

    #[test]
    fn validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions() {
        let mut db = TestDb::new();
        let (_, id) = db.add_file_at(
            r"\\?\C:/Users/alice/project/src/main/java/com/acme/RenameMe.java",
            "package com.acme;\npublic class RenameMe {}\n",
            Language::Java,
        );
        db.add_file_at(
            r"\\?\C:/Users/alice/project/src/main/java/com/acme/Existing.java",
            "package com.acme;\npublic class Existing {}\n",
            Language::Java,
        );
        db.seal_workspace();

        // Moving a verbatim-logical-path file to a fresh name succeeds.
        let mut ok_tx = RefactoringTransaction::new("rename");
        ok_tx.move_file(id, "Renamed.java");
        assert!(ok_tx.validate(db.db()).is_ok());

        // A name that differs in case alone is the file's own path.
        let mut recased = RefactoringTransaction::new("recase");
        recased.move_file(id, "RenameME.java");
        assert!(recased.validate(db.db()).is_ok());

        // Creating a file via an ordinary Windows path that aliases a verbatim
        // workspace file is rejected as a collision.
        for colliding in [
            r"C:\Users\alice\project\src\main\java\com\acme\Existing.java",
            "c:/Users/alice/project/src/main/java/com/acme/Existing.java",
            r"\\?\C:\Users\alice\project\src\main\java\com\acme\Existing.java",
        ] {
            let mut tx = RefactoringTransaction::new("create-existing");
            tx.creates
                .push((colliding.into(), "class Existing {}".into()));
            assert!(
                matches!(
                    tx.validate(db.db()),
                    Err(TransactionError::InvalidTarget(_))
                ),
                "expected collision for {colliding}"
            );
        }

        // Creating an ordinary Windows path and moving a verbatim file to the
        // same destination in one transaction is rejected as a collision.
        let mut both = RefactoringTransaction::new("create-and-move");
        both.creates.push((
            r"c:/Users/alice/project/src/main/java/com/acme/Target.java".into(),
            "package com.acme;\npublic class Target {}\n".into(),
        ));
        both.move_file(id, "Target.java");
        assert!(matches!(
            both.validate(db.db()),
            Err(TransactionError::InvalidTarget(_))
        ));

        // Moving onto an existing file collides regardless of verbatim form.
        let mut move_existing = RefactoringTransaction::new("move-existing");
        move_existing.move_file(id, "Existing.java");
        assert!(matches!(
            move_existing.validate(db.db()),
            Err(TransactionError::InvalidTarget(_))
        ));
    }
}
