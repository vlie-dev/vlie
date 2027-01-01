// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Symbol, location and type queries over a loaded workspace.

use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use serde::Serialize;
use vlie::cli::{KindFilter, NavigationOperation, SymbolScope};
use vlie_ide_navigation_targets::target::{
    TargetError, canonical_target, resolve_target, target_path,
};
use vlie_parse_queries::LineIndex;
use vlie_salsa::VlieDatabase;
use {
    vlie_hir_queries::DefKind,
    vlie_ide_declaration_rendering::library,
    vlie_ide_symbol_queries::{hierarchy, implementation, references},
};
use {
    vlie_ide_declaration_rendering::library::destination,
    vlie_ide_symbol_queries::navigation::{Destination, declaration_for_target, symbol_at},
};

mod inspection;

pub use inspection::Declaration;

/// What to ask the workspace.
pub enum Query {
    /// Locations related to a declaration.
    Navigate {
        /// The relation to follow.
        operation: NavigationOperation,
        /// The declaration target.
        target: String,
    },
    /// Declarations whose names match.
    Symbols {
        /// The name to search for.
        query: String,
        /// What to search.
        scope: SymbolScope,
        /// The directory of the source-root scope.
        source_root: Option<PathBuf>,
        /// The only kind to list.
        kind: Option<KindFilter>,
    },
    /// The declarations of one file.
    Outline {
        /// The file, relative to the workspace or absolute.
        path: PathBuf,
    },
    /// The hover content of a declaration or a position.
    Hover {
        /// The declaration target.
        target: String,
    },
    /// The type at a position or of a declaration.
    TypeAt {
        /// The declaration target.
        target: String,
    },
}

/// A query and the most results it may answer with.
pub struct Request {
    /// What to ask.
    pub query: Query,
    /// The result limit, or `None` for every result. Candidates of an
    /// ambiguous target are never cut.
    pub limit: Option<NonZeroUsize>,
}

/// One result of a query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Row {
    /// A location.
    Location(Location),
    /// A declaration of a symbol search or an outline.
    Declaration(Declaration),
    /// Hover content.
    Hover {
        /// The content as CommonMark.
        markdown: String,
        /// The content without Markdown syntax.
        #[serde(skip)]
        text: String,
    },
    /// A type.
    Type {
        /// The type as source writes it.
        #[serde(rename = "type")]
        ty: String,
    },
}

/// The results a limit left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Omitted {
    /// How many results.
    pub results: usize,
    /// How many files or library classes they are in.
    pub files: usize,
}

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

/// The owned result of a query.
#[derive(Default)]
pub struct Answer {
    /// Results in deterministic order.
    pub rows: Vec<Row>,
    /// What the limit left out.
    pub omitted: Omitted,
    /// Optional target resolution failure.
    pub error: Option<String>,
    /// The command's exit code.
    pub code: i32,
    /// Saved text diverging from attached editor buffers.
    pub disk_sources: Vec<PathBuf>,
}

impl crate::WorkspaceSession {
    /// Answer a query on the current saved workspace.
    ///
    /// # Errors
    /// Returns configuration or editor snapshot errors.
    pub fn inspect(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        request: &Request,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, crate::QueryError> {
        use crate::QueryError;
        use crate::workspace_session::editor::{Restarts, snapshot_result};
        if let Some(editor) = &self.editor {
            // The search for a configuration goes upward from the path the
            // caller names the root by.
            let config_dir = root;
            let root = vlie_vfs::Vfs::canonical_path(root);
            let stop = self.cancellation.clone().unwrap_or_default();
            let settings = match config {
                Some(path) => vlie_sync_dispatch::load(path)?,
                None => vlie_sync_dispatch::load_from(config_dir)?,
            };
            let mut restarts = Restarts::default();
            let result = loop {
                let result = snapshot_result(Some(&stop), |reads| {
                    use vlie_lsp::session::{Isolation, TextSource};
                    let refresh = editor
                        .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
                        .read();
                    let request_root = config_dir.to_path_buf();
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
                    reads.snapshot(snapshot.0.gate.clone());
                    snapshot.0.db.set_call(Some(stop.clone()));
                    let mut answer = stop.scoped(|| answer(&snapshot.0.db, &root, request));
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
                    Err(QueryError::Editor(error)) if restarts.allow(&error) => {}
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
                        temporary.inspect_disk(config_dir, config, request, warning)?;
                    answer.disk_sources = disk_sources;
                    return Ok(answer);
                }
                result => return result,
            }
        }
        Ok(self.inspect_disk(root, config, request, warning)?)
    }

    fn inspect_disk(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        request: &Request,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, vlie_sync_dispatch::ConfigError> {
        let prepared = self.prepare(root, config, None, None, crate::Sources::Project, warning)?;
        Ok(answer(
            &prepared.loaded.db,
            &prepared.loaded.project_root,
            request,
        ))
    }
}

fn answer(db: &VlieDatabase, root: &Path, request: &Request) -> Answer {
    let logical_root = vlie_core::logical_path(root);
    let workspace = Workspace {
        db,
        directory: root,
        root: &logical_root,
        positions: RefCell::new(FxHashMap::default()),
    };
    match &request.query {
        Query::Navigate { operation, target } => match workspace.resolve(target) {
            Ok(symbol) => {
                let mut locations = navigate(&workspace, *operation, symbol);
                locations.iter_mut().for_each(|found| workspace.show(found));
                locations.sort();
                locations.dedup();
                let omitted = omit(&mut locations, request.limit);
                Answer {
                    omitted,
                    rows: locations.into_iter().map(Row::Location).collect(),
                    ..Answer::default()
                }
            }
            Err(answer) => answer,
        },
        Query::Symbols {
            query,
            scope,
            source_root,
            kind,
        } => inspection::symbols(
            &workspace,
            query,
            *scope,
            source_root.as_deref(),
            *kind,
            request.limit,
        ),
        Query::Outline { path } => inspection::outline(&workspace, path, request.limit),
        Query::Hover { target } => inspection::hover(&workspace, target),
        Query::TypeAt { target } => inspection::type_at(&workspace, target),
    }
}

/// Cut the sorted `locations` to `limit`, counting what goes.
fn omit(locations: &mut Vec<Location>, limit: Option<NonZeroUsize>) -> Omitted {
    let shown = limit.map_or(locations.len(), |limit| limit.get().min(locations.len()));
    let left = &locations[shown..];
    let omitted = Omitted {
        results: left.len(),
        files: left.chunk_by(|a, b| a.path == b.path).count(),
    };
    locations.truncate(shown);
    omitted
}

/// The loaded workspace a query reads, and how it names paths.
struct Workspace<'a> {
    db: &'a VlieDatabase,
    /// Its root on disk.
    directory: &'a Path,
    /// The logical path of its root.
    root: &'a str,
    /// Line indices for documents encountered in this database revision.
    positions: RefCell<FxHashMap<String, LineIndex>>,
}

impl<'a> Workspace<'a> {
    /// The logical path the database records for `path`, which may be
    /// relative to the root.
    fn logical(&self, path: &Path) -> String {
        let root = self.root.trim_end_matches('/');
        // A logical path drops `..` where the file system follows it, so
        // the file system resolves it first.
        let up = path
            .components()
            .any(|part| part == std::path::Component::ParentDir);
        let under = path
            .to_str()
            .and_then(|path| path.strip_prefix(root))
            .is_some_and(|rest| rest.starts_with('/'));
        if up || path.is_absolute() && !under {
            let canonical = vlie_vfs::Vfs::canonical_path(&self.directory.join(path));
            vlie_core::logical_path(&canonical).to_string()
        } else if under {
            path.to_string_lossy().into_owned()
        } else {
            format!("{root}/{}", vlie_core::logical_path(path))
        }
    }

    /// `target` with the file it names spelled as the database records it.
    fn absolute(&self, target: &str) -> String {
        map_target_path(target, |path| self.logical(Path::new(path)))
    }

    /// The declaration `target` names, or the answer that says why none.
    fn resolve(&self, target: &str) -> Result<DefKind<'a>, Answer> {
        let db = self.db;
        let absolute = self.absolute(target);
        resolve_target(db, target)
            .or_else(|error| {
                if matches!(error, TargetError::NotFound) && absolute != target {
                    resolve_target(db, &absolute)
                } else {
                    Err(error)
                }
            })
            .map_err(|error| self.failure(error))
    }

    fn position(
        &self,
        path: String,
        text: &str,
        offset: rowan::TextSize,
        target: String,
    ) -> Option<Location> {
        position(&mut self.positions.borrow_mut(), path, text, offset, target)
    }

    fn failure(&self, error: TargetError<'a>) -> Answer {
        match error {
            TargetError::Ambiguous(candidates) => {
                let mut locations: Vec<Location> = candidates
                    .into_iter()
                    .filter_map(|candidate| {
                        located_symbol(self, candidate.declaration, candidate.target)
                    })
                    .collect();
                locations.iter_mut().for_each(|found| self.show(found));
                locations.sort();
                locations.dedup();
                Answer {
                    rows: locations.into_iter().map(Row::Location).collect(),
                    error: Some("ambiguous declaration target".to_owned()),
                    code: 2,
                    ..Answer::default()
                }
            }
            error => Answer {
                code: if matches!(error, TargetError::NotFound) {
                    3
                } else {
                    2
                },
                error: Some(error.to_string()),
                ..Answer::default()
            },
        }
    }

    /// Spell a location's paths as the command prints them.
    fn show(&self, location: &mut Location) {
        location.path = shown_path(&location.path, self.root).to_owned();
        location.target = self.show_target(&location.target);
    }

    fn show_target(&self, target: &str) -> String {
        map_target_path(target, |path| shown_path(path, self.root).to_owned())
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
    workspace: &Workspace<'db>,
    operation: NavigationOperation,
    symbol: DefKind<'db>,
) -> Vec<Location> {
    use NavigationOperation::*;
    let db = workspace.db;
    match operation {
        Definition => canonical_target(db, symbol)
            .ok()
            .and_then(|target| located_symbol(workspace, symbol, target))
            .into_iter()
            .collect(),
        TypeDefinition => {
            let Some(declaration) = destination(db, None, &symbol) else {
                return Vec::new();
            };
            match declaration {
                Destination::Workspace(nav) => {
                    db.lookup_file(nav.file).map_or_else(Vec::new, |file| {
                        vlie_ide_navigation_targets::navigation_ext::type_definition(
                            db,
                            file,
                            nav.focus_range.start(),
                        )
                    })
                }
                Destination::Library(nav) => {
                    library::library_type_definition(db, &nav.document, nav.focus_range.start())
                }
            }
            .into_iter()
            .filter_map(|nav| location(workspace, nav))
            .collect()
        }
        Implementations => {
            let symbol = expanded_type(db, symbol).map_or(symbol, DefKind::Type);
            implementation::implementations(db, vlie_declaration_index::ClassViewKey::POOL, &symbol)
                .into_iter()
                .filter_map(|nav| location(workspace, Destination::Workspace(nav)))
                .collect()
        }
        References => references::find_references(db, &symbol, false)
            .into_iter()
            .filter_map(|reference| {
                let file = db.lookup_file(reference.file)?;
                let target = symbol_at(db, file, reference.range.start())
                    .and_then(|found| canonical_target(db, found).ok())
                    .or_else(|| canonical_target(db, symbol).ok())?;
                workspace.position(
                    file.path(db).to_string(),
                    file.content(db),
                    reference.range.start(),
                    target,
                )
            })
            .collect(),
        IncomingCalls | OutgoingCalls => {
            let calls = if matches!(operation, IncomingCalls) {
                vlie_ide_navigation_targets::navigation_ext::incoming_calls(db, &symbol)
            } else {
                vlie_ide_navigation_targets::navigation_ext::outgoing_calls(db, &symbol)
            };
            calls
                .into_iter()
                .filter_map(|call| location(workspace, call.item.target))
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
                    located_symbol(workspace, symbol, canonical_target(db, symbol).ok()?)
                })
                .collect()
        }
    }
}

fn expanded_type<'db>(
    db: &'db VlieDatabase,
    symbol: DefKind<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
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

fn located_symbol(
    workspace: &Workspace<'_>,
    symbol: DefKind<'_>,
    target: String,
) -> Option<Location> {
    destination(workspace.db, None, &symbol).and_then(|nav| position_of(workspace, nav, target))
}

fn location(workspace: &Workspace<'_>, nav: Destination) -> Option<Location> {
    let db = workspace.db;
    let symbol = match &nav {
        Destination::Workspace(nav) => declaration_for_target(db, nav)?,
        Destination::Library(nav) => nav.symbol.as_ref()?.resolve(db)?,
    };
    let target = canonical_target(db, symbol).ok()?;
    position_of(workspace, nav, target)
}

fn position_of(workspace: &Workspace<'_>, nav: Destination, target: String) -> Option<Location> {
    let db = workspace.db;
    match nav {
        Destination::Workspace(nav) => {
            let file = db.lookup_file(nav.file)?;
            workspace.position(
                file.path(db).to_string(),
                file.content(db),
                nav.focus_range.start(),
                target,
            )
        }
        Destination::Library(nav) => workspace.position(
            nav.document.path(),
            &nav.document.text,
            nav.focus_range.start(),
            target,
        ),
    }
}

fn position(
    indices: &mut FxHashMap<String, LineIndex>,
    path: String,
    text: &str,
    offset: rowan::TextSize,
    target: String,
) -> Option<Location> {
    let index = indices
        .entry(path.clone())
        .or_insert_with(|| LineIndex::new(text));
    let (line, column) = index.scalar_line_col(text, offset.into())?;
    Some(Location {
        path,
        line: line as usize + 1,
        column: column as usize + 1,
        target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_limit_preserves_prefix_and_counts_distinct_omitted_paths() {
        let all: Vec<_> = (0..128)
            .map(|index| Location {
                path: format!("source{:03}.java", index / 8),
                line: index + 1,
                column: 1,
                target: format!("target{index}"),
            })
            .collect();
        for (limit, shown, omitted_files) in [
            (None, 128, 0),
            (NonZeroUsize::new(200), 128, 0),
            (NonZeroUsize::new(128), 128, 0),
            (NonZeroUsize::new(1), 1, 16),
            (NonZeroUsize::new(8), 8, 15),
            (NonZeroUsize::new(127), 127, 1),
        ] {
            let mut locations = all.clone();
            assert_eq!(
                omit(&mut locations, limit),
                Omitted {
                    results: all.len() - shown,
                    files: omitted_files,
                }
            );
            assert_eq!(locations, all[..shown]);
        }
        assert_eq!(
            omit(&mut Vec::new(), NonZeroUsize::new(1)),
            Omitted::default()
        );
    }

    #[test]
    fn scalar_locations_recognize_cr_crlf_and_lf() {
        let text = "α\r😀b\r\nç\nx";
        let mut indices = FxHashMap::default();
        for (needle, line, column) in [("😀", 2, 1), ("b", 2, 2), ("ç", 3, 1), ("x", 4, 1)] {
            let offset = rowan::TextSize::from(text.find(needle).unwrap() as u32);
            let location = position(
                &mut indices,
                "source.kt".into(),
                text,
                offset,
                "target".into(),
            )
            .unwrap();
            assert_eq!((location.line, location.column), (line, column), "{needle}");
        }
        assert_eq!(indices.len(), 1);
    }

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
