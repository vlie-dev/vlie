// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-operation edit builders for `didCreateFiles`, `willCreateFiles`, and
//! `willRenameFiles`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gen_lsp_types::{
    ApplyWorkspaceEditParams, ApplyWorkspaceEditRequest, CreateFilesParams, DeleteFilesParams,
    DidCreateFilesNotification, DidDeleteFilesNotification, DidRenameFilesNotification,
    RenameFilesParams, Uri, WillCreateFilesRequest, WillDeleteFilesRequest, WillRenameFilesRequest,
    WorkspaceEdit,
};
use rustc_hash::FxHashMap;
use serde_json::json;
use vlie_core::{JavaVersion, Language};
use vlie_service::file_moves::{PackageName, java_class_name};
use vlie_service::formatting::ImportLayout;
use vlie_vfs::{ChangeKind, FileLanguage, Vfs};

use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
pub use vlie_lsp_proto::file_ops_guard::SeedFinished;

/// Registers `willCreateFiles`, `didCreateFiles`, `willRenameFiles`,
/// `didRenameFiles`, `willDeleteFiles`, and `didDeleteFiles`.
pub fn register(router: &mut Router<ServerState>) {
    router
        .event::<SeedFinished>(|state, SeedFinished(paths)| {
            state.file_ops.finish_did_create(&paths);
            ControlFlow::Continue(())
        })
        .notification::<DidCreateFilesNotification>(|state, params| {
            let uris: Vec<Uri> = params.files.into_iter().map(|file| file.uri).collect();
            crate::workspace::file_operations_changed(
                state,
                uris.iter()
                    .filter_map(|uri| uri::to_path(uri).map(|path| (path, ChangeKind::Created))),
            );
            seed_created_files(state, &uris);
            ControlFlow::Continue(())
        })
        .notification::<DidDeleteFilesNotification>(|state, params: DeleteFilesParams| {
            let paths: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| uri::to_path(&file.uri))
                .collect();
            for path in &paths {
                state.file_ops.clear_deleted(&Vfs::canonical_path(path));
            }
            crate::workspace::file_operations_changed(
                state,
                paths.into_iter().map(|path| (path, ChangeKind::Deleted)),
            );
            ControlFlow::Continue(())
        })
        .notification::<DidRenameFilesNotification>(|state, params: RenameFilesParams| {
            let changes: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| {
                    Some([
                        (uri::to_path(&file.old_uri)?, ChangeKind::Deleted),
                        (uri::to_path(&file.new_uri)?, ChangeKind::Created),
                    ])
                })
                .flatten()
                .collect();
            for (path, kind) in &changes {
                if *kind == ChangeKind::Deleted {
                    state.file_ops.clear_deleted(&Vfs::canonical_path(path));
                }
            }
            crate::workspace::file_operations_changed(state, changes);
            ControlFlow::Continue(())
        })
        .request::<WillCreateFilesRequest, _>(|state, params| {
            std::future::ready(Ok(will_create(state, params)))
        })
        .request::<WillRenameFilesRequest, _>(|state, params| {
            let client = state.client.clone();
            let answer = crate::executor::on_snapshot_to_completion::<
                WillRenameFilesRequest,
                _,
                _,
                _,
            >(state, move |state: &ServerState| {
                let moves = file_moves(state, &params).unwrap_or_default();
                let cx = crate::server::edit_context(state);
                let configs = state.format_configs.clone();
                move |db: &vlie_salsa::VlieDatabase| moved_files_edit(db, &moves, &cx, &configs)
            });
            async move {
                Ok(answer.await?.unwrap_or_else(|reason| {
                    tell_refused_move(&client, &reason);
                    None
                }))
            }
        })
        .request::<WillDeleteFilesRequest, _>(|_, _| std::future::ready(Ok(None)));
}

/// The package a source file at `path` belongs to, from the deepest source
/// root that holds it, using pre-canonicalized candidate roots alongside
/// canonicalized `path` so symlinked workspace folders, Windows 8.3 short
/// paths, verbatim prefixes, and differing drive-letter cases all resolve
/// consistently.
fn checked_package_of(
    source_roots: &[PathBuf],
    canonical_roots: &[PathBuf],
    path: &Path,
    release: JavaVersion,
) -> Option<PackageName> {
    let canonical_path = Vfs::canonical_path(path);
    let language = source_language(path)?;
    if let Some((_, root)) = canonical_roots
        .iter()
        .filter(|canonical_root| canonical_path.starts_with(canonical_root))
        .map(|canonical_root| (canonical_root.components().count(), canonical_root))
        .max_by_key(|(depth, _)| *depth)
    {
        return package_under(root, &canonical_path, language, release);
    }
    let root = source_roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())?;
    package_under(root, path, language, release)
}

fn source_language(path: &Path) -> Option<Language> {
    match FileLanguage::from_path(path) {
        FileLanguage::Java => Some(Language::Java),
        FileLanguage::Kotlin => Some(Language::Kotlin),
        FileLanguage::KotlinScript => Some(Language::KotlinScript),
        _ => None,
    }
}

fn package_under(
    root: &Path,
    path: &Path,
    language: Language,
    release: JavaVersion,
) -> Option<PackageName> {
    let relative = path.parent()?.strip_prefix(root).ok()?;
    let segments = relative
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;
    PackageName::from_segments(&segments, language, release)
}

/// The package and language levels of each owning compilation must agree
/// on one physical source spelling. An unclaimed path uses the deepest
/// indexed root and current workspace default.
fn destination_package(
    state: &ServerState,
    path: &Path,
) -> Option<(PackageName, Vec<JavaVersion>)> {
    destination_package_with_roots(state, path, &mut None)
}

fn destination_package_with_roots(
    state: &ServerState,
    path: &Path,
    canonical_roots: &mut Option<Vec<PathBuf>>,
) -> Option<(PackageName, Vec<JavaVersion>)> {
    let db = &state.workspace.db;
    let default = db
        .language_versions()
        .map(|v| v.default(db))
        .unwrap_or_default();
    let targets =
        state
            .workspace
            .layout
            .source_targets_at(path, FileLanguage::from_path(path), default);
    let language = source_language(path)?;
    if targets.is_empty() {
        let canonical = canonical_roots.get_or_insert_with(|| {
            state
                .workspace
                .source_roots
                .iter()
                .map(|root| Vfs::canonical_path(root))
                .collect()
        });
        let package =
            checked_package_of(&state.workspace.source_roots, canonical, path, default.java)?;
        return Some((package, vec![default.java]));
    }
    let mut packages = targets.into_iter().map(|(root, versions)| {
        let package = package_under(root, path, language, versions.java)?;
        Some((package, versions.java))
    });
    let (mut package, release) = packages.next()??;
    let mut releases = vec![release];
    for next in packages {
        let (other, release) = next?;
        if !package.merge(&other) {
            return None;
        }
        releases.push(release);
    }
    Some((package, releases))
}

/// The text a new source file at the path starts with (REQ-9867): its package
/// declaration and, for Java, a class named after the file.
fn starting_text(path: &Path, package: &PackageName, releases: &[JavaVersion]) -> Option<String> {
    let package = package.spelling();
    let stem = path.file_stem()?.to_str()?;
    let mut text = String::new();
    match path.extension().and_then(|e| e.to_str()) {
        Some("java") => {
            let class = releases
                .iter()
                .all(|&release| java_class_name(stem, release));
            if !package.is_empty() {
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
            if package.is_empty() {
                return None;
            }
            let _ = writeln!(text, "package {package}");
        }
        _ => return None,
    }
    Some(text)
}

fn new_file_text_in_workspace(state: &ServerState, path: &Path) -> Option<String> {
    let (package, releases) = destination_package(state, &Vfs::canonical_path(path))?;
    starting_text(path, &package, &releases)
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
        let Some(text) = new_file_text_in_workspace(state, &path) else {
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
        let Some(text) = new_file_text_in_workspace(state, &path) else {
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
    vlie_runtime::context::spawn(async move {
        let request = client.request::<ApplyWorkspaceEditRequest>(ApplyWorkspaceEditParams {
            label: Some("Initialize new file".to_owned()),
            edit,
            metadata: None,
        });
        match tokio::time::timeout(Duration::from_secs(5), request).await {
            Ok(Ok(applied)) if !applied.applied => {
                let reason = applied
                    .failure_reason
                    .as_deref()
                    .unwrap_or("no reason given");
                tracing::warn!(
                    reason,
                    "editor rejected starting-text edit for newly created file(s)"
                );
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(
                    %error,
                    "workspace/applyEdit for newly created file(s) failed"
                );
            }
            Err(_) => {
                tracing::warn!("workspace/applyEdit for newly created file(s) timed out");
            }
        }
        let _ = client.emit(SeedFinished(seeded));
    });
}

/// One moved workspace file: its id, the package its new directory implies
/// where the directory changes, and its new name where the name does.
pub(super) type Moved = (vlie_core::FileId, Option<PackageName>, Option<String>);

/// Canonicalize a prospective destination's parent while retaining the
/// requested final name. In particular a case-only rename must retain the
/// new spelling on a case-insensitive filesystem.
fn prospective_path(path: &Path) -> Option<PathBuf> {
    Some(Vfs::canonical_path(path.parent()?).join(path.file_name()?))
}

/// The moves `willRenameFiles` asks about, as the workspace files they
/// move: each file at or under an old path, with the package its new
/// directory implies where the directory changes and its new name where
/// the name does. `None` when a moved file's new directory implies no
/// package, so no edit can follow the move.
pub(super) fn file_moves(state: &ServerState, params: &RenameFilesParams) -> Option<Vec<Moved>> {
    let vfs = &state.workspace.vfs;
    let mut requested = BTreeMap::new();
    for file in &params.files {
        let (Some(old), Some(new)) = (uri::to_path(&file.old_uri), uri::to_path(&file.new_uri))
        else {
            continue;
        };
        let old = Vfs::canonical_path(&old);
        let new = prospective_path(&new)?;
        if let Some(previous) = requested.insert(old, new.clone())
            && previous != new
        {
            return None;
        }
    }
    let mut targets = Vec::new();
    let mut sources = FxHashMap::default();
    let mut covered: Option<(&Path, &Path)> = None;
    for (old, new) in &requested {
        // Component ordering puts a directory immediately before the
        // requests inside it. One consistent ancestor covers them all.
        if let Some((ancestor, destination)) =
            covered.filter(|(ancestor, _)| old.starts_with(ancestor))
        {
            let expected = prospective_path(&destination.join(old.strip_prefix(ancestor).ok()?))?;
            if expected != *new && vfs.files_at_or_under(old).next().is_some() {
                return None;
            }
            continue;
        }
        covered = Some((old, new));
        for id in vfs.files_at_or_under(old) {
            let path = vfs.file_path(id);
            let rest = path.strip_prefix(old).ok()?;
            let target = if rest.as_os_str().is_empty() {
                new.clone()
            } else {
                new.join(rest)
            };
            if let Some(previous) = sources.insert(Vfs::canonical_path(&target), id)
                && previous != id
            {
                return None;
            }
            targets.push((id, target));
        }
    }
    targets.sort_by_key(|(id, _)| *id);
    let mut canonical_roots = None;
    let mut moves = Vec::new();
    for (id, target) in targets {
        let source = vfs.file_path(id);
        let Some(language) = source_language(source) else {
            continue;
        };
        if source_language(&target)? != language {
            return None;
        }
        let stem = if source.file_stem() != target.file_stem() {
            Some(target.file_stem()?.to_str()?.to_owned())
        } else {
            None
        };
        let package = if source.parent() != target.parent() {
            Some(destination_package_with_roots(state, &target, &mut canonical_roots)?.0)
        } else {
            None
        };
        if stem.is_some() || package.is_some() {
            moves.push((id, package, stem));
        }
    }
    Some(moves)
}

/// Tell the user why the files moved without an edit of the code: through
/// `window/showMessage` for a client that declares it, and in its log for one
/// that doesn't.
pub(super) fn tell_refused_move(client: &crate::bridge::Client, reason: &str) {
    let message = format!("The move updated no code: {reason}");
    if client.filter().negotiated().show_message {
        crate::window::show_warning(client, message);
    } else {
        crate::window::log_warning(client, message);
    }
}

/// Build the edit that renames each type and moves each package, `None` when
/// the moves change no code, or say why the requested moves can't be made
/// whole (REQ-9865, REQ-9866).
pub(super) fn moved_files_edit(
    db: &vlie_salsa::VlieDatabase,
    moves: &[Moved],
    cx: &crate::edits::EditContext,
    configs: &crate::formatting::WorkspaceFormats,
) -> Result<Option<WorkspaceEdit>, String> {
    let moves: Option<Vec<vlie_service::file_moves::FileMove>> = moves
        .iter()
        .map(|(id, package, stem)| {
            Some(vlie_service::file_moves::FileMove {
                file: db.lookup_file(*id)?,
                package: package.clone(),
                stem: stem.as_deref().map(Into::into),
            })
        })
        .collect();
    let Some(moves) = moves.filter(|moves| !moves.is_empty()) else {
        return Ok(None);
    };
    let transaction = vlie_service::file_moves::moved_files(db, &moves, &|file| {
        db.lookup_file(file)
            .map_or_else(ImportLayout::default, |source| {
                let path = vlie_core::path_from_logical(source.path(db).as_str());
                crate::formatting::import_layout(configs, &path, source.language(db))
            })
    })
    .map_err(|error| error.to_string())?;
    crate::edits::to_workspace_edit(db, &transaction, cx)
        .map(Some)
        .map_err(|error| error.message)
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

    /// REQ-9865, REQ-9866: batch planning visits the selected physical
    /// sources and coalesces nested exact requests with directory moves.
    #[test]
    fn file_ops_plan_overlaps_and_language_packages_large_batch() {
        let directory = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(directory.path());
        let mut state = ServerState::for_test();
        state.workspace.source_roots.push(root.clone());
        let mut files = Vec::new();
        let mut expected = Vec::new();
        for index in 0..64 {
            let old = root.join(format!("p{index}"));
            let new = root.join(format!("q{index}"));
            let name = format!("C{index}.java");
            let path = old.join(&name);
            let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
            state.workspace.vfs.add_view(id);
            expected.push((
                id,
                PackageName::parse(&format!("q{index}"), Language::Java, JavaVersion::LATEST),
                None,
            ));
            files.push(json!({"oldUri": uri::from_path(&old), "newUri": uri::from_path(&new)}));
            files.push(json!({"oldUri": uri::from_path(&path), "newUri": uri::from_path(&new.join(&name))}));
        }
        let case = root.join("Case.java");
        std::fs::write(&case, "class Case {}").unwrap();
        let id = state.workspace.vfs.intern_file(&case, FileLanguage::Java);
        files.push(json!({"oldUri": uri::from_path(&case), "newUri": uri::from_path(&root.join("case.java"))}));
        expected.push((id, None, Some("case".to_owned())));
        for index in 0..2048 {
            state.workspace.vfs.intern_file(
                root.join(format!("unrelated/C{index}.java")),
                FileLanguage::Java,
            );
        }
        let params = serde_json::from_value(json!({"files": files})).unwrap();
        assert_eq!(file_moves(&state, &params).unwrap(), expected);
    }

    /// REQ-9867: a new file starts with the package its directory implies,
    /// and a Java file with a class named after it.
    #[test]
    fn a_new_file_starts_with_its_package_and_class() {
        let mut state = ServerState::for_test();
        state.workspace.source_roots = vec![
            PathBuf::from("/w/src/main/java"),
            PathBuf::from("/w/src/main/kotlin"),
        ];
        assert_eq!(
            new_file_text_in_workspace(&state, Path::new("/w/src/main/java/com/acme/Foo.java"))
                .as_deref(),
            Some("package com.acme;\n\npublic class Foo {\n}\n")
        );
        assert_eq!(
            new_file_text_in_workspace(&state, Path::new("/w/src/main/java/Top.java")).as_deref(),
            Some("public class Top {\n}\n")
        );
        assert_eq!(
            new_file_text_in_workspace(&state, Path::new("/w/src/main/kotlin/com/acme/Util.kt"))
                .as_deref(),
            Some("package com.acme\n")
        );
        assert_eq!(
            new_file_text_in_workspace(&state, Path::new("/w/src/main/java/1bad/X.java")),
            None
        );
        // A file whose name is no class name gets its package alone, so the
        // new file parses.
        for stem in ["bad-name", "class"] {
            assert_eq!(
                new_file_text_in_workspace(
                    &state,
                    &PathBuf::from(format!("/w/src/main/java/com/acme/{stem}.java"))
                )
                .as_deref(),
                Some("package com.acme;\n"),
                "{stem}"
            );
        }
    }

    /// REQ-9867: package lookup resolves symlinked workspace paths through their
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
        let mut state = ServerState::for_test();
        state.workspace.source_roots = vec![canonical_root];
        assert_eq!(
            destination_package(&state, &aliased_file)
                .map(|(name, _)| name.raw().to_owned())
                .as_deref(),
            Some("com.acme")
        );
        assert_eq!(
            new_file_text_in_workspace(&state, &aliased_file).as_deref(),
            Some("package com.acme;\n\npublic class Foo {\n}\n")
        );
    }

    /// REQ-9867: package lookup canonicalizes candidate source roots too, so a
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

        let mut state = ServerState::for_test();
        state.workspace.source_roots = vec![
            link.join("src/main/java"),
            Vfs::canonical_path(&real_workspace),
        ];
        let canonical_file = Vfs::canonical_path(&real_root).join("com/acme/Foo.java");
        assert_eq!(
            destination_package(&state, &canonical_file)
                .map(|(name, _)| name.raw().to_owned())
                .as_deref(),
            Some("com.acme")
        );
    }

    /// REQ-9867: package lookup matches Windows short-name, ordinary, verbatim,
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

        let mut state = ServerState::for_test();
        state.workspace.source_roots = vec![ordinary_root.clone(), verbatim_ws];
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
            destination_package(&state, &verbatim_file)
                .map(|(name, _)| name.raw().to_owned())
                .as_deref(),
            Some("com.acme")
        );
        assert_eq!(
            destination_package(&state, &flipped_file)
                .map(|(name, _)| name.raw().to_owned())
                .as_deref(),
            Some("com.acme")
        );
    }
}
