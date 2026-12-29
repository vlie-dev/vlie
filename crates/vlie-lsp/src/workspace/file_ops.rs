// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-operation edit builders for `didCreateFiles`, `willCreateFiles`, and
//! `willRenameFiles`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use gen_lsp_types::{
    ApplyWorkspaceEditParams, ApplyWorkspaceEditRequest, CreateFilesParams, RenameFilesParams, Uri,
    WorkspaceEdit,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::json;
use vlie_service::formatting::ImportLayout;
use vlie_vfs::Vfs;

use crate::server::ServerState;
use crate::uri;

/// Maximum number of in-flight file-creation guards retained per connection.
const MAX_IN_FLIGHT: usize = 1024;

/// Per-connection guard preventing duplicate or re-entrant file-creation edits.
#[derive(Debug, Default)]
pub(crate) struct FileOpsGuard {
    will_create_in_flight: FxHashSet<PathBuf>,
    did_create_in_flight: FxHashMap<PathBuf, u64>,
    next_seed: u64,
}

impl FileOpsGuard {
    fn begin_will_create(&mut self, canonical: PathBuf) -> bool {
        if self.will_create_in_flight.len() >= MAX_IN_FLIGHT {
            return false;
        }
        self.will_create_in_flight.insert(canonical)
    }

    fn finish_will_create(&mut self, canonical: &Path) -> bool {
        self.will_create_in_flight.remove(canonical)
    }

    fn begin_did_create(&mut self, canonical: PathBuf) -> Option<u64> {
        if self.did_create_in_flight.len() >= MAX_IN_FLIGHT
            || self.did_create_in_flight.contains_key(&canonical)
        {
            return None;
        }
        self.next_seed += 1;
        self.did_create_in_flight.insert(canonical, self.next_seed);
        Some(self.next_seed)
    }

    pub(super) fn finish_did_create(&mut self, seeds: &[(PathBuf, u64)]) {
        for (path, generation) in seeds {
            if self.did_create_in_flight.get(path) == Some(generation) {
                self.did_create_in_flight.remove(path);
            }
        }
    }

    pub(super) fn clear_deleted(&mut self, canonical: &Path) {
        self.will_create_in_flight
            .retain(|path| !path.starts_with(canonical));
        self.did_create_in_flight
            .retain(|path, _| !path.starts_with(canonical));
    }
}

/// Internal event emitted when a `workspace/applyEdit` request seeding newly
/// created files has finished.
pub(super) struct SeedFinished(pub(super) Vec<(PathBuf, u64)>);

/// The package a source file at `path` belongs to, from the deepest source
/// root that holds it, canonicalizing both the candidate roots and `path` so
/// symlinked workspace folders, Windows 8.3 short paths, verbatim prefixes,
/// and differing drive-letter cases all resolve consistently.
pub fn package_of(source_roots: &[PathBuf], path: &Path) -> Option<String> {
    let canonical_path = Vfs::canonical_path(path);
    if let Some((_, root)) = source_roots
        .iter()
        .filter_map(|root| {
            let canonical_root = Vfs::canonical_path(root);
            canonical_path
                .starts_with(&canonical_root)
                .then_some((canonical_root.components().count(), canonical_root))
        })
        .max_by_key(|(depth, _)| *depth)
    {
        return package_under(&root, &canonical_path);
    }
    let root = source_roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())?;
    package_under(root, path)
}

fn package_under(root: &Path, path: &Path) -> Option<String> {
    let relative = path.parent()?.strip_prefix(root).ok()?;
    let segments: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let valid = segments.iter().all(|s| {
        let mut chars = s.chars();
        chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && chars.all(|c| c.is_alphanumeric() || c == '_')
    });
    valid.then(|| segments.join("."))
}

/// The text a new source file at `path` starts with (REQ-9867): its package
/// declaration and, for Java, a class named after the file.
pub fn new_file_text(source_roots: &[PathBuf], path: &Path) -> Option<String> {
    let package = package_of(source_roots, path);
    let stem = path.file_stem()?.to_str()?;
    let mut text = String::new();
    match path.extension().and_then(|e| e.to_str()) {
        Some("java") => {
            // A file named for no legal class gets no class, so it still
            // parses; the user names the class.
            let class = vlie_service::rename::is_identifier(stem, vlie_common::Language::Java);
            if let Some(package) = package.filter(|p| !p.is_empty()) {
                let _ = writeln!(text, "package {package};");
                if class {
                    text.push('\n');
                }
            }
            if class {
                let _ = writeln!(text, "public class {stem} {{\n}}");
            }
        }
        Some("kt") => {
            let package = package.filter(|p| !p.is_empty())?;
            let _ = writeln!(text, "package {package}");
        }
        _ => return None,
    }
    Some(text)
}

/// The open document and the connection's spelling of its path.
fn open_document<'a>(
    state: &'a ServerState,
    path: &Path,
) -> Option<(&'a PathBuf, &'a crate::server::OpenDocument)> {
    state.open.get_key_value(path).or_else(|| {
        let id = state.workspace.vfs.lookup(path)?;
        state.open.iter().find(|(_, document)| document.file == id)
    })
}

/// Whether the source file at `path` is empty, checking editor
/// buffers first and falling back to disk metadata.
fn is_empty_source(state: &mut ServerState, path: &Path, must_exist: bool) -> bool {
    if let Some(file) = state.workspace.vfs.lookup(path)
        && state.workspace.vfs.has_overlay(file)
    {
        return state.workspace.vfs.content(file).is_empty();
    }
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.len() == 0,
        Err(error) => !must_exist && error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The edit `willCreateFiles` answers with for clients that do not declare
/// `workspace.applyEdit` (REQ-9867). Clients that declare `workspace.applyEdit`
/// receive starting text after creation in `didCreateFiles` via
/// `workspace/applyEdit`, avoiding both confirmation dialogs and re-entrant
/// `CreateFile` loops. A per-path in-flight guard ensures a client that raises
/// `willCreateFiles` for its own `CreateFile` edit still cannot loop.
pub(super) fn will_create(
    state: &mut ServerState,
    params: CreateFilesParams,
) -> Option<WorkspaceEdit> {
    let negotiated = state.client.filter().negotiated();
    if negotiated.apply_edit || !negotiated.takes_resource_operation("create") {
        return None;
    }
    let mut changes = Vec::new();
    for file in params.files {
        let Some(path) = uri::to_path(&file.uri) else {
            continue;
        };
        if !is_empty_source(state, &path, false) {
            continue;
        }
        let Some(text) = new_file_text(&state.workspace.source_roots, &path) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let canonical = Vfs::canonical_path(&path);
        if !state.file_ops.begin_will_create(canonical) {
            continue;
        }
        changes.push(
            json!({"kind": "create", "uri": file.uri.0, "options": {"ignoreIfExists": true}}),
        );
        changes.push(json!({
            "textDocument": {"uri": file.uri.0, "version": null},
            "edits": [{
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                "newText": text
            }]
        }));
    }
    if changes.is_empty() {
        return None;
    }
    serde_json::from_value(json!({"documentChanges": changes})).ok()
}

/// Inserts starting text into newly created empty source files via
/// `workspace/applyEdit` for clients declaring `workspace.applyEdit`
/// (REQ-9867). Uses plain text edits with no `CreateFile` resource operation.
pub(super) fn seed_created_files(state: &mut ServerState, uris: &[Uri]) {
    let apply_edit = state.client.filter().negotiated().apply_edit;
    let mut changes = Vec::new();
    let mut seeded = Vec::new();
    for uri in uris {
        let Some(path) = uri::to_path(uri) else {
            continue;
        };
        let canonical = Vfs::canonical_path(&path);
        let seeded_in_will_create = state.file_ops.finish_will_create(&canonical);
        if !apply_edit || seeded_in_will_create {
            continue;
        }
        if !is_empty_source(state, &path, true) {
            continue;
        }
        let Some(text) = new_file_text(&state.workspace.source_roots, &path) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let Some(generation) = state.file_ops.begin_did_create(canonical.clone()) else {
            continue;
        };
        let (target, version) = open_document(state, &path).map_or_else(
            || (uri.clone(), None),
            |(path, doc)| (uri::from_path(path), Some(doc.version)),
        );
        changes.push(json!({
            "textDocument": {"uri": target.0, "version": version},
            "edits": [{
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                "newText": text
            }]
        }));
        seeded.push((canonical, generation));
    }
    if changes.is_empty() {
        return;
    }
    let Ok(edit) = serde_json::from_value::<WorkspaceEdit>(json!({"documentChanges": changes}))
    else {
        state.file_ops.finish_did_create(&seeded);
        return;
    };
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        match client
            .request::<ApplyWorkspaceEditRequest>(ApplyWorkspaceEditParams {
                label: Some("Initialize new file".to_owned()),
                edit,
                metadata: None,
            })
            .await
        {
            Ok(applied) if !applied.applied => {
                let reason = applied
                    .failure_reason
                    .as_deref()
                    .unwrap_or("no reason given");
                tracing::warn!(
                    reason,
                    "editor rejected starting-text edit for newly created file(s)"
                );
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(
                    %error,
                    "workspace/applyEdit for newly created file(s) failed"
                );
            }
        }
        let _ = client.emit(SeedFinished(seeded));
    });
}

/// One moved workspace file: its id, the package its new directory implies
/// where the directory changes, and its new name where the name does.
pub(super) type Moved = (vlie_common::FileId, Option<String>, Option<String>);

/// The moves `willRenameFiles` asks about, as the workspace files they
/// move: each file at or under an old path, with the package its new
/// directory implies where the directory changes and its new name where
/// the name does. `None` when a moved file's new directory implies no
/// package, so no edit can follow the move.
pub(super) fn file_moves(state: &ServerState, params: &RenameFilesParams) -> Option<Vec<Moved>> {
    let mut moves = Vec::new();
    for file in &params.files {
        let (Some(old), Some(new)) = (uri::to_path(&file.old_uri), uri::to_path(&file.new_uri))
        else {
            continue;
        };
        // The VFS keeps canonical paths, which a client's URI may not spell.
        let canonical_old = Vfs::canonical_path(&old);
        let moved: Vec<PathBuf> = state
            .workspace
            .vfs
            .all_files()
            .map(|id| state.workspace.vfs.file_path(id).to_path_buf())
            .filter(|p| p.starts_with(&canonical_old))
            .collect();
        for path in moved {
            let Some(id) = state.workspace.vfs.lookup(&path) else {
                continue;
            };
            let (source, target) = match path.strip_prefix(&canonical_old) {
                Ok(rest) if !rest.as_os_str().is_empty() => (old.join(rest), new.join(rest)),
                _ => (old.clone(), new.clone()),
            };
            let package = if source.parent() == target.parent() {
                None
            } else {
                Some(package_of(&state.workspace.source_roots, &target)?)
            };
            let stem = (source.file_stem() != target.file_stem())
                .then(|| target.file_stem()?.to_str().map(str::to_owned))
                .flatten();
            if package.is_some() || stem.is_some() {
                moves.push((id, package, stem));
            }
        }
    }
    Some(moves)
}

/// Build the edit that renames each type and moves each package, if the
/// requested moves can be made whole (REQ-9865, REQ-9866).
pub(super) fn moved_files_edit(
    db: &vlie_salsa::VlieDatabase,
    moves: &[Moved],
    cx: &crate::edits::EditContext,
    configs: &crate::formatting::WorkspaceFormats,
) -> Option<WorkspaceEdit> {
    let moves: Vec<vlie_service::file_moves::FileMove> = moves
        .iter()
        .filter_map(|(id, package, stem)| {
            Some(vlie_service::file_moves::FileMove {
                file: db.lookup_file(*id)?,
                package: package.as_deref().map(Into::into),
                stem: stem.as_deref().map(Into::into),
            })
        })
        .collect();
    if moves.is_empty() {
        return None;
    }
    let transaction = vlie_service::file_moves::moved_files(db, &moves, &|file| {
        db.lookup_file(file)
            .map_or_else(ImportLayout::default, |source| {
                let path = vlie_common::path_from_logical(source.path(db).as_str());
                crate::formatting::import_layout(configs, &path, source.language(db))
            })
    })
    .ok()?;
    crate::edits::to_workspace_edit(db, &transaction, cx).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_guard_preserves_pending_paths_and_generations() {
        let path = PathBuf::from("src/New.java");
        let mut guard = FileOpsGuard::default();
        let first = guard.begin_did_create(path.clone()).unwrap();
        guard.clear_deleted(Path::new("src"));
        let second = guard.begin_did_create(path.clone()).unwrap();
        guard.finish_did_create(&[(path.clone(), first)]);
        assert!(guard.begin_did_create(path.clone()).is_none());
        guard.finish_did_create(&[(path.clone(), second)]);
        assert!(guard.begin_did_create(path.clone()).is_some());

        assert!(guard.begin_will_create(path.clone()));
        for index in 1..MAX_IN_FLIGHT {
            let other = PathBuf::from(format!("New{index}.kt"));
            assert!(guard.begin_will_create(other.clone()));
            assert!(guard.begin_did_create(other).is_some());
        }
        let overflow = PathBuf::from("Overflow.kt");
        assert!(!guard.begin_will_create(overflow.clone()));
        assert!(guard.begin_did_create(overflow).is_none());
        assert!(!guard.begin_will_create(path.clone()));
        assert!(guard.begin_did_create(path).is_none());
    }

    /// REQ-9867: a new file starts with the package its directory implies,
    /// and a Java file with a class named after it.
    #[test]
    fn a_new_file_starts_with_its_package_and_class() {
        let roots = [
            PathBuf::from("/w/src/main/java"),
            PathBuf::from("/w/src/main/kotlin"),
        ];
        assert_eq!(
            new_file_text(&roots, Path::new("/w/src/main/java/com/acme/Foo.java")).as_deref(),
            Some("package com.acme;\n\npublic class Foo {\n}\n")
        );
        assert_eq!(
            new_file_text(&roots, Path::new("/w/src/main/java/Top.java")).as_deref(),
            Some("public class Top {\n}\n")
        );
        assert_eq!(
            new_file_text(&roots, Path::new("/w/src/main/kotlin/com/acme/Util.kt")).as_deref(),
            Some("package com.acme\n")
        );
        assert_eq!(
            package_of(&roots, Path::new("/w/src/main/java/1bad/X.java")),
            None
        );
        // A file whose name is no class name gets its package alone, so the
        // new file parses.
        for stem in ["bad-name", "class"] {
            assert_eq!(
                new_file_text(
                    &roots,
                    &PathBuf::from(format!("/w/src/main/java/com/acme/{stem}.java"))
                )
                .as_deref(),
                Some("package com.acme;\n"),
                "{stem}"
            );
        }
    }

    /// REQ-9867: `package_of` resolves symlinked workspace paths through their
    /// canonical source root.
    #[cfg(unix)]
    #[test]
    fn package_of_falls_back_to_canonical_path_for_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let real_root = dir.path().join("real/src/main/java");
        let pkg_dir = real_root.join("com/acme");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(dir.path().join("real"), &link).unwrap();

        let canonical_root = Vfs::canonical_path(&real_root);
        let aliased_file = link.join("src/main/java/com/acme/Foo.java");
        assert_eq!(
            package_of(std::slice::from_ref(&canonical_root), &aliased_file).as_deref(),
            Some("com.acme")
        );
        assert_eq!(
            new_file_text(&[canonical_root], &aliased_file).as_deref(),
            Some("package com.acme;\n\npublic class Foo {\n}\n")
        );
    }

    /// REQ-9867: `package_of` canonicalizes candidate source roots too, so a
    /// deeper non-canonical source root wins over a shallower canonical
    /// workspace catch-all root.
    #[cfg(unix)]
    #[test]
    fn package_of_canonicalizes_non_canonical_source_roots() {
        let dir = tempfile::tempdir().unwrap();
        let real_workspace = dir.path().join("real");
        let real_root = real_workspace.join("src/main/java");
        let pkg_dir = real_root.join("com/acme");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&real_workspace, &link).unwrap();

        let roots = [
            link.join("src/main/java"),
            Vfs::canonical_path(&real_workspace),
        ];
        let canonical_file = Vfs::canonical_path(&real_root).join("com/acme/Foo.java");
        assert_eq!(
            package_of(&roots, &canonical_file).as_deref(),
            Some("com.acme")
        );
    }

    /// REQ-9867: `package_of` matches Windows short-name, ordinary, verbatim,
    /// and differently cased drive-letter paths against non-canonical roots.
    #[cfg(windows)]
    #[test]
    fn package_of_matches_windows_short_ordinary_verbatim_and_drive_cases() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("Long Workspace Dir");
        let java_root = workspace.join("src").join("main").join("java");
        std::fs::create_dir_all(java_root.join("com").join("acme")).unwrap();

        let verbatim_ws = workspace.canonicalize().unwrap();
        let strip_verbatim = |path: &Path| -> PathBuf {
            let text = path.to_string_lossy();
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
        };
        let ordinary_root = strip_verbatim(&java_root.canonicalize().unwrap());
        let flipped_drive = |path: &Path| -> PathBuf {
            let text = path.to_string_lossy();
            let mut chars = text.chars();
            let first = chars.next().unwrap();
            let toggled = if first.is_ascii_uppercase() {
                first.to_ascii_lowercase()
            } else {
                first.to_ascii_uppercase()
            };
            PathBuf::from(format!("{toggled}{}", chars.as_str()))
        };

        let roots = [ordinary_root.clone(), verbatim_ws.clone()];
        let verbatim_file = java_root
            .canonicalize()
            .unwrap()
            .join("com")
            .join("acme")
            .join("New.java");
        let flipped_file = flipped_drive(&ordinary_root)
            .join("com")
            .join("acme")
            .join("New.java");
        assert_eq!(
            package_of(&roots, &verbatim_file).as_deref(),
            Some("com.acme")
        );
        assert_eq!(
            package_of(&roots, &flipped_file).as_deref(),
            Some("com.acme")
        );
    }
}
