// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Location queries over a loaded workspace.

use std::path::{Path, PathBuf};

use serde::Serialize;
use vlie::cli::NavigationOperation;
use vlie_salsa::Db;
use vlie_service::navigation::{Destination, declaration_for_target, destination, symbol_at};
use vlie_service::target::{TargetError, canonical_target, resolve_target, target_path};
use vlie_service::{DefKind, hierarchy, implementation, library, references};

/// A location and a target that resolves to its declaration.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Location {
    /// Source path or library document path.
    pub path: String,
    /// One-based line.
    pub line: usize,
    /// One-based Unicode scalar column.
    pub column: usize,
    /// Canonical declaration target.
    pub target: String,
}

/// The owned result of a navigation query.
pub struct Answer {
    /// Locations in deterministic order.
    pub locations: Vec<Location>,
    /// Optional target resolution failure.
    pub error: Option<String>,
    /// The command's exit code.
    pub code: i32,
    /// Saved text diverging from attached editor buffers.
    pub disk_sources: Vec<PathBuf>,
}

impl crate::WorkspaceSession {
    /// Answer a semantic navigation query on the current saved workspace.
    ///
    /// # Errors
    /// Returns configuration or editor snapshot errors.
    pub fn navigate(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        operation: NavigationOperation,
        target: &str,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, crate::QueryError> {
        use crate::QueryError;
        use crate::workspace_session::editor::snapshot_result;
        if let Some(editor) = &self.editor {
            let root = vlie_vfs::Vfs::canonical_path(root);
            let stop = self.cancellation.clone().unwrap_or_default();
            let settings = match config {
                Some(path) => vlie_project::load(path)?,
                None => vlie_project::load_from(&root)?,
            };
            let result = loop {
                let result = snapshot_result(Some(&stop), || {
                    use vlie_lsp::session::{Isolation, TextSource};
                    let refresh = editor
                        .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
                        .read();
                    let request_root = root.clone();
                    let config = settings.clone();
                    let mut snapshot = editor.call(root.clone(), &stop, move |state| {
                        state.apply_command_refresh(refresh)?;
                        let report = state.validate_command_config(&request_root, &config)?;
                        let snapshot =
                            state.command_snapshot(TextSource::Disk, None, Isolation::Shared)?;
                        if !snapshot.single_root {
                            return Err(vlie_lsp::session::SessionError::OtherFolders.into());
                        }
                        Ok::<_, QueryError>((snapshot, report))
                    })??;
                    crate::record_extension_report(snapshot.1, &mut Vec::new(), warning);
                    for message in &snapshot.0.warnings {
                        warning(message);
                    }
                    snapshot.0.db.set_call(Some(stop.clone()));
                    let mut answer =
                        stop.scoped(|| answer(&snapshot.0.db, &root, operation, target));
                    answer.disk_sources = snapshot
                        .0
                        .unsaved
                        .iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| crate::relativize(path, &root))
                        .collect();
                    Ok::<_, QueryError>(answer)
                });
                match result {
                    Err(QueryError::Editor(error)) if error.can_retry() => {}
                    result => break result,
                }
            };
            match result {
                Err(QueryError::Editor(error)) if error.can_fallback() => {
                    let disk_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| crate::relativize(&path, &root))
                        .collect();
                    // A fallback for an attached root is temporary; the
                    // editor continues to own the retained workspace.
                    let mut temporary = crate::WorkspaceSession::default();
                    temporary.set_cancellation(Some(stop));
                    let mut answer =
                        temporary.navigate_disk(&root, config, operation, target, warning)?;
                    answer.disk_sources = disk_sources;
                    return Ok(answer);
                }
                result => return result,
            }
        }
        Ok(self.navigate_disk(root, config, operation, target, warning)?)
    }

    fn navigate_disk(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        operation: NavigationOperation,
        target: &str,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, vlie_project::ConfigError> {
        let prepared = self.prepare(root, config, None, None, crate::Sources::Project, warning)?;
        Ok(answer(
            &prepared.loaded.db,
            &prepared.loaded.project_root,
            operation,
            target,
        ))
    }
}

fn answer(db: &dyn Db, root: &Path, operation: NavigationOperation, target: &str) -> Answer {
    let logical_root = vlie_common::logical_path(root);
    let absolute = map_target_path(target, |path| {
        if path
            .strip_prefix(logical_root.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
        {
            path.to_owned()
        } else if Path::new(path).is_absolute() {
            vlie_common::logical_path(&vlie_vfs::Vfs::canonical_path(Path::new(path))).to_string()
        } else {
            format!(
                "{}/{}",
                logical_root.trim_end_matches('/'),
                vlie_common::logical_path(Path::new(path))
            )
        }
    });
    let resolved = resolve_target(db, target).or_else(|error| {
        if matches!(error, TargetError::NotFound) && absolute != target {
            resolve_target(db, &absolute)
        } else {
            Err(error)
        }
    });
    let (mut locations, error, code) = match resolved {
        Ok(symbol) => (navigate(db, operation, symbol), None, 0),
        Err(TargetError::Ambiguous(candidates)) => (
            candidates
                .into_iter()
                .filter_map(|candidate| located_symbol(db, candidate.declaration, candidate.target))
                .collect(),
            Some("ambiguous declaration target".to_owned()),
            2,
        ),
        Err(error) => {
            let code = if matches!(error, TargetError::NotFound) {
                3
            } else {
                2
            };
            (Vec::new(), Some(error.to_string()), code)
        }
    };
    for location in &mut locations {
        location.path = shown_path(&location.path, &logical_root).to_owned();
        location.target = map_target_path(&location.target, |path| {
            shown_path(path, &logical_root).to_owned()
        });
    }
    locations.sort();
    locations.dedup();
    Answer {
        locations,
        error,
        code,
        disk_sources: Vec::new(),
    }
}

fn shown_path<'a>(path: &'a str, root: &str) -> &'a str {
    path.strip_prefix(root.trim_end_matches('/'))
        .and_then(|below| below.strip_prefix('/'))
        .unwrap_or(path)
}

fn map_target_path(target: &str, map: impl FnOnce(&str) -> String) -> String {
    target_path(target).map_or_else(
        || target.to_owned(),
        |(path, suffix)| format!("{}{suffix}", map(path)),
    )
}

fn navigate<'db>(
    db: &'db dyn Db,
    operation: NavigationOperation,
    symbol: DefKind<'db>,
) -> Vec<Location> {
    use NavigationOperation::*;
    match operation {
        Definition => canonical_target(db, symbol)
            .ok()
            .and_then(|target| located_symbol(db, symbol, target))
            .into_iter()
            .collect(),
        TypeDefinition => {
            let Some(declaration) = destination(db, None, &symbol) else {
                return Vec::new();
            };
            match declaration {
                Destination::Workspace(nav) => {
                    db.lookup_file(nav.file).map_or_else(Vec::new, |file| {
                        implementation::type_definition(db, file, nav.focus_range.start())
                    })
                }
                Destination::Library(nav) => {
                    library::library_type_definition(db, &nav.document, nav.focus_range.start())
                }
            }
            .into_iter()
            .filter_map(|nav| location(db, nav))
            .collect()
        }
        Implementations => {
            let symbol = expanded_type(db, symbol).map_or(symbol, DefKind::Type);
            implementation::implementations(db, vlie_def::ClassViewKey::POOL, &symbol)
                .into_iter()
                .filter_map(|nav| location(db, Destination::Workspace(nav)))
                .collect()
        }
        References => references::find_references(db, &symbol, false)
            .into_iter()
            .filter_map(|reference| {
                let file = db.lookup_file(reference.file)?;
                let target = symbol_at(db, file, reference.range.start())
                    .and_then(|found| canonical_target(db, found).ok())
                    .or_else(|| canonical_target(db, symbol).ok())?;
                position(
                    file.path(db).to_string(),
                    file.content(db),
                    reference.range.start(),
                    target,
                )
            })
            .collect(),
        IncomingCalls | OutgoingCalls => {
            let calls = if matches!(operation, IncomingCalls) {
                hierarchy::incoming_calls(db, &symbol)
            } else {
                hierarchy::outgoing_calls(db, &symbol)
            };
            calls
                .into_iter()
                .filter_map(|call| location(db, call.item.target))
                .collect()
        }
        Subtypes | Supertypes => {
            let Some(ty) = expanded_type(db, symbol) else {
                return Vec::new();
            };
            let types = if matches!(operation, Subtypes) {
                hierarchy::subtypes(db, ty)
            } else {
                hierarchy::supertypes(db, ty)
            };
            types
                .into_iter()
                .filter_map(|ty| {
                    let symbol = DefKind::Type(ty);
                    located_symbol(db, symbol, canonical_target(db, symbol).ok()?)
                })
                .collect()
        }
    }
}

fn expanded_type<'db>(db: &'db dyn Db, symbol: DefKind<'db>) -> Option<vlie_salsa::TypeId<'db>> {
    match symbol {
        DefKind::Type(ty) => Some(ty),
        DefKind::TypeAlias(_) => match destination(db, None, &symbol)? {
            Destination::Workspace(nav) => {
                hierarchy::type_at(db, db.lookup_file(nav.file)?, nav.focus_range.start())
            }
            Destination::Library(_) => None,
        },
        _ => None,
    }
}

fn located_symbol(db: &dyn Db, symbol: DefKind<'_>, target: String) -> Option<Location> {
    destination(db, None, &symbol).and_then(|nav| position_of(db, nav, target))
}

fn location(db: &dyn Db, nav: Destination) -> Option<Location> {
    let symbol = match &nav {
        Destination::Workspace(nav) => declaration_for_target(db, nav)?,
        Destination::Library(nav) => nav.symbol.as_ref()?.resolve(db)?,
    };
    let target = canonical_target(db, symbol).ok()?;
    position_of(db, nav, target)
}

fn position_of(db: &dyn Db, nav: Destination, target: String) -> Option<Location> {
    match nav {
        Destination::Workspace(nav) => {
            let file = db.lookup_file(nav.file)?;
            position(
                file.path(db).to_string(),
                file.content(db),
                nav.focus_range.start(),
                target,
            )
        }
        Destination::Library(nav) => position(
            nav.document.path(),
            &nav.document.text,
            nav.focus_range.start(),
            target,
        ),
    }
}

fn position(path: String, text: &str, offset: rowan::TextSize, target: String) -> Option<Location> {
    let prefix = text.get(..usize::from(offset))?;
    let line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next()?.chars().count() + 1;
    Some(Location {
        path,
        line,
        column,
        target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_windows_logical_paths_are_relative() {
        let root = r"\\?\C:/work/project";
        let path = r"\\?\C:/work/project/src/A.java";
        assert_eq!(shown_path(path, root), "src/A.java");
        assert_eq!(
            map_target_path(&format!("{path}:1:2"), |path| shown_path(path, root)
                .to_owned()),
            "src/A.java:1:2"
        );
        let sibling = r"\\?\C:/work/project-other/A.java";
        assert_eq!(shown_path(sibling, root), sibling);
    }
}
