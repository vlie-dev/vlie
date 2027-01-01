// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The file's imports, and what an import directive can name (SPC-0300).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::ImportItem;
use vlie_salsa::{Db, SourceFile};

use super::types::workspace_type_item;
use super::{CompletionItem, CompletionKind, simple_item};
use crate::importable::{
    cancellable, classpath_types, package_is_importable, workspace_type_is_importable,
};
use crate::navigation::{file_package, symbol_view};
use crate::symbol::SymbolId;

/// The packages and types right under `qualifier` that `file` can name and
/// `keep` accepts, as an import and a qualified name write them.
pub(super) fn imports(
    db: &dyn Db,
    file: SourceFile,
    qualifier: &str,
    keep: &dyn Fn(&str) -> bool,
) -> Vec<CompletionItem> {
    let language = file.language(db);
    let mut out = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    if let Some(classpath) = db.classpath() {
        let index = vlie_library_index::classpath_class_index(db, classpath);
        for package in cancellable(db, index.packages()) {
            if let Some((next, _)) = next_segment(package, qualifier)
                && keep(next)
                && seen.insert(next.into())
            {
                out.push(simple_item(next.to_owned(), CompletionKind::Module));
            }
        }
        let view = symbol_view(db, file);
        let mut add = |package: &str, fqn: &str| {
            if let Some((next, true)) = next_segment(fqn, qualifier)
                && keep(next)
                && package_is_importable(language, package)
                && seen.insert(next.into())
            {
                // The qualified name lets the ranking drop a class the file
                // can't name.
                out.push(CompletionItem {
                    detail: Some(fqn.to_owned()),
                    symbol: SymbolId::of_classpath_name_in(db, view, fqn),
                    ..simple_item(next.to_owned(), CompletionKind::Class)
                });
            }
        };
        for fqn in cancellable(db, index.classes()).filter(|fqn| !fqn.contains('$')) {
            add(fqn.rsplit_once('.').map_or("", |(package, _)| package), fqn);
        }
        for ty in cancellable(db, classpath_types(db).iter()).filter(|ty| !ty.is_top_level()) {
            add(&ty.package, &ty.fqn);
        }
    }
    for symbol in crate::workspace_symbols::workspace_types(db) {
        let direct = symbol.container == qualifier;
        let next = if direct {
            symbol.name.as_str()
        } else if let Some((next, _)) = next_segment(&symbol.container, qualifier) {
            next
        } else {
            continue;
        };
        if !keep(next) || seen.contains(next) {
            continue;
        }
        db.unwind_if_revision_cancelled();
        let Some(declaring) = db.lookup_file(symbol.file) else {
            continue;
        };
        let package = file_package(db, declaring);
        let item = if direct {
            if !workspace_type_is_importable(db, file, symbol, &package) {
                continue;
            }
            workspace_type_item(symbol, next, &package, (0, None, None))
        } else if next_segment(&package, qualifier).is_some() {
            simple_item(next.to_owned(), CompletionKind::Module)
        } else {
            // The class around a member type is a candidate of its own.
            continue;
        };
        seen.insert(next.into());
        out.push(item);
    }
    out
}

/// The segment of the qualified name `name` that follows `qualifier`, and
/// whether it is the last, or `None` where `name` isn't under `qualifier`.
fn next_segment<'a>(name: &'a str, qualifier: &str) -> Option<(&'a str, bool)> {
    let rest = if qualifier.is_empty() {
        name
    } else {
        name.strip_prefix(qualifier)?.strip_prefix('.')?
    };
    let (next, last) = rest
        .split_once('.')
        .map_or((rest, true), |(next, _)| (next, false));
    (!next.is_empty()).then_some((next, last))
}

/// The score, import and inserted text of an item.
pub(super) type Offer = (i32, Option<SmolStr>, Option<String>);

/// The file's imports, to tell an imported type from one to import and
/// from a clash.
pub(super) struct Imports {
    /// The qualified names imported, by the simple name each import binds,
    /// so asking about each type of a classpath doesn't walk them all.
    named: FxHashMap<SmolStr, Vec<String>>,
    stars: Vec<String>,
    /// The names imports give under an alias, with the alias.
    pub(super) aliases: Vec<(String, SmolStr)>,
    language: Language,
    /// Whether the file itself is in the unnamed package.
    unnamed: bool,
}

impl Imports {
    pub(super) fn of(db: &dyn Db, file: SourceFile) -> Imports {
        let tree = vlie_item_tree::queries::item_tree(db, file);
        let dotted = |path: &[vlie_item_tree::Name]| {
            path.iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join(".")
        };
        let mut named: FxHashMap<SmolStr, Vec<String>> = FxHashMap::default();
        let mut stars = Vec::new();
        let mut aliases = Vec::new();
        for import in tree.imports.iter() {
            match import {
                ImportItem::Named { path, alias, .. } => {
                    let fqn = dotted(path);
                    let bound = match alias {
                        Some(alias) => {
                            aliases.push((fqn.clone(), alias.as_str().into()));
                            SmolStr::new(alias.as_str())
                        }
                        None => SmolStr::new(simple_name(&fqn)),
                    };
                    named.entry(bound).or_default().push(fqn);
                }
                ImportItem::Star { path, .. } => stars.push(dotted(path)),
                _ => {}
            }
        }
        Imports {
            named,
            stars,
            aliases,
            language: file.language(db),
            unnamed: file_package(db, file).is_empty(),
        }
    }

    /// The alias an import gives `fqn`, which the file then calls it by.
    pub(super) fn alias(&self, fqn: &str) -> Option<&SmolStr> {
        self.aliases
            .iter()
            .find_map(|(name, alias)| (name == fqn).then_some(alias))
    }

    /// [`Imports::alias`] of the type `name` in `container`, which joins no
    /// string where the file has no alias.
    pub(super) fn alias_in(&self, container: &str, name: &str) -> Option<&SmolStr> {
        self.aliases.iter().find_map(|(path, alias)| {
            let (qualifier, simple) = path.rsplit_once('.').unwrap_or(("", path));
            (simple == name && qualifier == container).then_some(alias)
        })
    }

    /// The packages the imports name something of.
    pub(super) fn packages(&self) -> impl Iterator<Item = SmolStr> + '_ {
        let named = self
            .named
            .values()
            .flatten()
            .map(|name| name.rsplit_once('.').map_or("", |(package, _)| package));
        named
            .chain(self.stars.iter().map(String::as_str))
            .map(SmolStr::new)
    }

    /// Whether an import already brings `fqn` into scope under its own name.
    pub(super) fn names(&self, fqn: &str) -> bool {
        self.named
            .get(simple_name(fqn))
            .is_some_and(|named| named.iter().any(|n| n == fqn))
            || fqn
                .rsplit_once('.')
                .is_some_and(|(package, _)| self.stars.iter().any(|s| s == package))
    }

    /// Whether another import already holds the simple name of `fqn`, which
    /// the file then can't use for `fqn`.
    pub(super) fn clashes(&self, simple: &str, fqn: &str) -> bool {
        self.named
            .get(simple)
            .is_some_and(|named| named.iter().any(|n| n != fqn))
    }

    /// The score, import and inserted text for the declaration `fqn` of
    /// `package` that needs an import: the import, or the qualified name when
    /// another import already holds the simple name (REQ-1349). Kotlin writes
    /// a segment that is no identifier in backticks. Only the unnamed package
    /// reads the names of its declarations without an import, so where none
    /// can name one there is no offer.
    pub(super) fn offer(&self, package: &str, simple: &str, fqn: &str) -> Option<Offer> {
        let written = if self.language.is_kotlin() {
            SmolStr::from(crate::rename::kotlin_path(fqn))
        } else {
            fqn.into()
        };
        if package_is_importable(self.language, package) && !self.clashes(simple, fqn) {
            Some((5, Some(written), None))
        } else if fqn != simple && (self.unnamed || !package.is_empty()) {
            Some((5, None, Some(written.to_string())))
        } else {
            None
        }
    }
}

/// The last segment of the qualified name `fqn`.
pub(super) fn simple_name(fqn: &str) -> &str {
    fqn.rsplit_once('.').map_or(fqn, |(_, simple)| simple)
}
