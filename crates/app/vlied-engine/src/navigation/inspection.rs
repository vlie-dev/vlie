// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What is this, what type does it have, and what is in this file.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::Path;

use rustc_hash::FxHashSet;
use serde::Serialize;
use vlie::cli::{KindFilter, SymbolScope};
use vlie_ide_navigation_targets::target::{
    TargetError, canonical_target, declaration_at_position, indexed_declarations, resolve_position,
    source_file, top_level_class,
};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use {
    vlie_hir_queries::DefKind,
    vlie_ide_symbol_queries::{SearchScope, Symbol, SymbolKind},
    vlie_ide_symbol_search::workspace_symbols::{FoundSymbol, LibrarySymbol},
};
use {
    vlie_ide_declaration_rendering::library::destination,
    vlie_ide_symbol_queries::navigation::Destination,
};

use super::{Answer, Location, Omitted, Row, Workspace, position_of, shown_path};

/// A declaration a symbol search or an outline lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Declaration {
    /// Source path or library document path.
    pub path: String,
    /// One-based line.
    pub line: usize,
    /// One-based Unicode scalar column.
    pub column: usize,
    /// What it declares.
    pub kind: &'static str,
    /// Its simple name.
    pub name: String,
    /// Canonical declaration target, unless no target can name it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// How deep an outline nests it, zero at the top level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<usize>,
}

impl Declaration {
    fn new(location: Location, kind: SymbolKind, name: &str) -> Self {
        Declaration {
            path: location.path,
            line: location.line,
            column: location.column,
            kind: kind_name(kind),
            name: name.to_owned(),
            target: Some(location.target),
            depth: None,
        }
    }
}

fn kind_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Class => "class",
        SymbolKind::Interface => "interface",
        SymbolKind::Enum => "enum",
        SymbolKind::Record => "record",
        SymbolKind::Annotation => "annotation",
        SymbolKind::Object => "object",
        SymbolKind::Method => "method",
        SymbolKind::Constructor => "constructor",
        SymbolKind::Field => "field",
        SymbolKind::Property => "property",
        SymbolKind::EnumConstant => "enum-constant",
        SymbolKind::Function => "function",
        SymbolKind::TypeAlias => "type-alias",
        SymbolKind::Module => "module",
    }
}

fn symbol_kind(kind: KindFilter) -> SymbolKind {
    match kind {
        KindFilter::Class => SymbolKind::Class,
        KindFilter::Interface => SymbolKind::Interface,
        KindFilter::Enum => SymbolKind::Enum,
        KindFilter::Record => SymbolKind::Record,
        KindFilter::Annotation => SymbolKind::Annotation,
        KindFilter::Object => SymbolKind::Object,
        KindFilter::Method => SymbolKind::Method,
        KindFilter::Field => SymbolKind::Field,
        KindFilter::Property => SymbolKind::Property,
        KindFilter::EnumConstant => SymbolKind::EnumConstant,
        KindFilter::Function => SymbolKind::Function,
        KindFilter::TypeAlias => SymbolKind::TypeAlias,
        KindFilter::Module => SymbolKind::Module,
    }
}

/// The matches in rank order. Only the shown ones are given targets.
pub(super) fn symbols(
    workspace: &Workspace<'_>,
    query: &str,
    scope: SymbolScope,
    source_root: Option<&Path>,
    kind: Option<KindFilter>,
    limit: Option<NonZeroUsize>,
) -> Answer {
    let db = workspace.db;
    let scope = match (scope, source_root) {
        (SymbolScope::Workspace, None) => SearchScope::Workspace,
        (SymbolScope::Deps, None) => SearchScope::WorkspaceAndDeps,
        (SymbolScope::SourceRoot, Some(directory)) => {
            let directory = workspace.logical(directory);
            let native = vlie_core::path_from_logical(&directory);
            if !native.is_dir() {
                return usage(format!(
                    "source root {} is not a directory",
                    native.display()
                ));
            }
            SearchScope::SourceRoot(directory.into())
        }
        _ => return usage("--source-root goes with --scope source-root".to_owned()),
    };
    let mut found = vlie_ide_symbol_search::workspace_symbols::all_symbol_matches(
        db,
        query,
        &scope,
        kind.map(symbol_kind),
    )
    .into_iter()
    .peekable();
    let mut listing = Listing {
        limit: limit.map_or(usize::MAX, NonZeroUsize::get),
        rows: Vec::new(),
        omitted: 0,
        files: BTreeSet::new(),
        #[cfg(test)]
        omitted_file_lookups: 0,
    };
    // A file several compilations compile is found once in each, and one
    // library declaration under more than one entry.
    let mut sources = BTreeSet::new();
    let mut libraries = FxHashSet::default();
    while let Some(symbol) = found.next() {
        match symbol {
            FoundSymbol::Workspace(symbol) => {
                let Some(file) = db.lookup_file(symbol.file) else {
                    continue;
                };
                let path = shown_path(file.path(db), workspace.root);
                let start = u32::from(symbol.selection_range.start());
                let key = (
                    path.to_owned(),
                    start,
                    kind_name(symbol.kind),
                    symbol.name.clone(),
                );
                if !sources.insert(key) {
                    continue;
                }
                if listing.is_full() {
                    listing.omit_many(path, 1);
                } else if let Some(declaration) = workspace_declaration(workspace, &symbol) {
                    listing.rows.push(declaration);
                }
            }
            FoundSymbol::Library(first) => {
                // Entries that differ only in kind rank side by side and
                // share a class, whose declarations are listed by position.
                let mut group = vec![first];
                while let Some(FoundSymbol::Library(next)) = found.next_if(|next| {
                    matches!(next, FoundSymbol::Library(next)
                        if next.name == group[0].name && next.container == group[0].container)
                }) {
                    group.push(next);
                }
                let declarations = group
                    .iter()
                    .flat_map(|entry| {
                        indexed_declarations(db, entry)
                            .into_iter()
                            .map(move |found| (entry, found))
                    })
                    .filter(|&(_, found)| libraries.insert(found));
                let owner =
                    top_level_class(db, &group[0].fqn).unwrap_or_else(|| group[0].fqn.to_string());
                if listing.is_full() {
                    listing.omit_many(&owner, declarations.count());
                    continue;
                }
                let mut located: Vec<_> = declarations
                    .filter_map(|(entry, found)| library_declaration(workspace, entry, found))
                    .collect();
                located.sort_by(|a, b| {
                    (&a.path, a.line, a.column, &a.target)
                        .cmp(&(&b.path, b.line, b.column, &b.target))
                });
                let shown = located.len().min(listing.limit - listing.rows.len());
                listing.omit_many(&owner, located.len() - shown);
                listing.rows.extend(located.into_iter().take(shown));
            }
        }
    }
    Answer {
        rows: listing.rows.into_iter().map(Row::Declaration).collect(),
        omitted: Omitted {
            results: listing.omitted,
            files: listing.files.len(),
        },
        ..Answer::default()
    }
}

/// The declarations a search shows and what it leaves out.
struct Listing {
    limit: usize,
    rows: Vec<Declaration>,
    omitted: usize,
    /// The files and library classes of the omitted ones.
    files: BTreeSet<String>,
    #[cfg(test)]
    omitted_file_lookups: usize,
}

impl Listing {
    fn is_full(&self) -> bool {
        self.rows.len() >= self.limit
    }

    fn omit_many(&mut self, file: &str, count: usize) {
        if count == 0 {
            return;
        }
        self.omitted += count;
        #[cfg(test)]
        {
            self.omitted_file_lookups += 1;
        }
        if !self.files.contains(file) {
            self.files.insert(file.to_owned());
        }
    }
}

fn usage(error: String) -> Answer {
    Answer {
        error: Some(error),
        code: 2,
        ..Answer::default()
    }
}

fn workspace_declaration(
    workspace: &Workspace<'_>,
    symbol: &vlie_ide_symbol_search::workspace_symbols::FileSymbol,
) -> Option<Declaration> {
    let db = workspace.db;
    let file = db.lookup_file(symbol.file)?;
    let offset = symbol.selection_range.start();
    let target = declaration_at_position(db, file, offset)
        .and_then(|found| canonical_target(db, found).ok());
    let named = target.is_some();
    let mut location = workspace.position(
        file.path(db).to_string(),
        file.content(db),
        offset,
        target.unwrap_or_default(),
    )?;
    workspace.show(&mut location);
    let mut declaration = Declaration::new(location, symbol.kind, &symbol.name);
    declaration.target = declaration.target.filter(|_| named);
    Some(declaration)
}

fn library_declaration(
    workspace: &Workspace<'_>,
    symbol: &LibrarySymbol,
    found: DefKind<'_>,
) -> Option<Declaration> {
    let db = workspace.db;
    let target = canonical_target(db, found).ok();
    let named = target.is_some();
    let nav = destination(db, None, &found)?;
    let mut location = position_of(workspace, nav, target.unwrap_or_default())?;
    workspace.show(&mut location);
    let mut declaration = Declaration::new(location, symbol.kind, &symbol.name);
    declaration.target = declaration.target.filter(|_| named);
    Some(declaration)
}

/// The declarations of one file in source order, parents first.
pub(super) fn outline(
    workspace: &Workspace<'_>,
    path: &Path,
    limit: Option<NonZeroUsize>,
) -> Answer {
    let db = workspace.db;
    let logical = workspace.logical(path);
    let file = source_file(db, &logical).or_else(|| {
        let canonical = vlie_vfs::Vfs::canonical_path(&vlie_core::path_from_logical(&logical));
        source_file(db, &vlie_core::logical_path(&canonical))
    });
    let Some(file) = file else {
        return Answer {
            error: Some("no source file of the workspace at this path".to_owned()),
            code: 3,
            ..Answer::default()
        };
    };
    let symbols = vlie_ide_symbol_queries::document_symbols(db, &SyntaxDocument::File(file));
    let mut pending: Vec<(&Symbol, usize)> = symbols.iter().rev().map(|s| (s, 0)).collect();
    let limit = limit.map_or(usize::MAX, NonZeroUsize::get);
    let mut rows = Vec::new();
    let mut omitted = 0;
    while let Some((symbol, depth)) = pending.pop() {
        pending.extend(symbol.children.iter().rev().map(|s| (s, depth + 1)));
        if rows.len() >= limit {
            omitted += 1;
            continue;
        }
        let found = vlie_ide_symbol_search::workspace_symbols::FileSymbol {
            name: symbol.name.clone(),
            container: Default::default(),
            kind: symbol.kind,
            file: file.file_id(db),
            range: symbol.range,
            selection_range: symbol.selection_range,
            deprecated: symbol.deprecated,
        };
        if let Some(mut declaration) = workspace_declaration(workspace, &found) {
            declaration.depth = Some(depth);
            rows.push(Row::Declaration(declaration));
        }
    }
    Answer {
        rows,
        omitted: Omitted {
            results: omitted,
            files: usize::from(omitted > 0),
        },
        ..Answer::default()
    }
}

fn not_found() -> Answer {
    Answer {
        error: Some(TargetError::NotFound.to_string()),
        code: 3,
        ..Answer::default()
    }
}

fn one(row: Row) -> Answer {
    Answer {
        rows: vec![row],
        ..Answer::default()
    }
}

/// The hover of the name at a position, or of the declaration a name target
/// selects, shown where it is declared.
pub(super) fn hover(workspace: &Workspace<'_>, target: &str) -> Answer {
    let db = workspace.db;
    let found = match resolve_position(db, &workspace.absolute(target)) {
        Err(error) => return workspace.failure(error),
        Ok(Some((file, offset))) => match vlie_ide_declaration_rendering::hover(db, file, offset) {
            Some(found) => Some(found),
            // A declaration keyword, such as an unnamed companion's, is no
            // name hover reads.
            None => match declaration_at_position(db, file, offset) {
                Some(symbol) => vlie_ide_declaration_rendering::symbol_hover(db, &symbol),
                None => return not_found(),
            },
        },
        Ok(None) => {
            let symbol = match workspace.resolve(target) {
                Ok(symbol) => symbol,
                Err(answer) => return answer,
            };
            vlie_ide_declaration_rendering::symbol_hover(db, &symbol)
        }
    };
    found.map_or_else(Answer::default, |found| {
        one(Row::Hover {
            text: found.plain_text(),
            markdown: found.markdown,
        })
    })
}

/// The type of the expression or name at a position, or of the declaration
/// a name target selects.
pub(super) fn type_at(workspace: &Workspace<'_>, target: &str) -> Answer {
    let db = workspace.db;
    let kotlin = |language: vlie_core::Language| language != vlie_core::Language::Java;
    let (ty, kotlin) = match resolve_position(db, &workspace.absolute(target)) {
        Err(error) => return workspace.failure(error),
        Ok(Some((file, offset))) => {
            let ty =
                match vlie_ide_declaration_rendering::api_types::type_at_offset(db, file, offset) {
                    Some(ty) => Some(ty),
                    None => match declaration_at_position(db, file, offset) {
                        Some(symbol) => {
                            vlie_ide_declaration_rendering::api_types::declaration_type(db, &symbol)
                        }
                        None => return not_found(),
                    },
                };
            (ty, kotlin(file.language(db)))
        }
        Ok(None) => {
            let symbol = match workspace.resolve(target) {
                Ok(symbol) => symbol,
                Err(answer) => return answer,
            };
            let language = match destination(db, None, &symbol) {
                Some(Destination::Workspace(nav)) => {
                    db.lookup_file(nav.file).map(|file| file.language(db))
                }
                Some(Destination::Library(nav)) => Some(nav.document.language),
                None => None,
            };
            (
                vlie_ide_declaration_rendering::api_types::declaration_type(db, &symbol),
                language.is_some_and(kotlin),
            )
        }
    };
    ty.map_or_else(Answer::default, |ty| {
        one(Row::Type {
            ty: vlie_ide_declaration_rendering::api_types::type_text(&ty, kotlin),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_overloads_count_each_class_once_per_group() {
        let mut listing = Listing {
            limit: 1,
            rows: Vec::new(),
            omitted: 0,
            files: BTreeSet::new(),
            omitted_file_lookups: 0,
        };
        listing.omit_many("A.java", 1);
        listing.omit_many("library.Overloads", 128);
        listing.omit_many("library.Overloads", 64);
        listing.omit_many("library.Empty", 0);
        listing.omit_many("library.Other", 2);
        assert_eq!(listing.omitted, 195);
        assert_eq!(listing.files.len(), 3);
        assert_eq!(listing.omitted_file_lookups, 4);
    }
}
