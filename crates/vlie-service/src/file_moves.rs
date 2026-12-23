// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits that follow a file or directory the editor renames or moves
//! (SPC-0266, ADR-0445), in Java and Kotlin.
//!
//! A file renamed in its directory renames the top-level type the file is
//! named after, through rename (REQ-9865). A file moved to another
//! directory changes package (REQ-9866): its package declaration changes,
//! every import of a top-level name it declares follows it, and a file left
//! in the old package that uses a moved type, or a moved file that uses a
//! type left behind, gains the import the shared package used to make
//! unnecessary. The editor moves the file itself, so the edit moves none.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{FileId, Language, SyntaxKind};
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

use crate::formatting::ImportLayout;
use crate::imports::{ImportBlock, ImportGroup};
use crate::rename::{RenameError, rename};
use crate::structure::SymbolKind;
use crate::transaction::RefactoringTransaction;

/// One file the editor renames or moves.
#[derive(Clone, PartialEq, Eq)]
pub struct FileMove {
    /// The file.
    pub file: SourceFile,
    /// The package its new directory implies, or `None` when the directory
    /// stays the same.
    pub package: Option<SmolStr>,
    /// Its new file name without the extension, or `None` when the name
    /// stays the same.
    pub stem: Option<SmolStr>,
}

/// A top-level name a moved file declares.
struct Moved<'db> {
    old: SmolStr,
    new: SmolStr,
    new_package: SmolStr,
    file: FileId,
    symbol: Option<DefKind<'db>>,
}

/// The edit that follows `moves`, with each edited file's imports ordered
/// by the layout `layout_of` gives it, which it asks for only the files whose
/// imports it edits, or why it can't be made whole. A file
/// whose new name doesn't name a type it declares renames nothing.
pub fn moved_files(
    db: &dyn Db,
    moves: &[FileMove],
    layout_of: &dyn Fn(FileId) -> ImportLayout,
) -> Result<RefactoringTransaction, RenameError> {
    if !crate::semantic(db) {
        return Err(crate::rename::UNANALYZED);
    }
    let mut transaction = RefactoringTransaction::new("Move files");
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Ok(transaction);
    }
    // Each file's edits, by range, before they join the transaction, so an
    // import rewritten whole drops the rename edit inside it.
    let mut edits: FxHashMap<FileId, Vec<(TextRange, String)>> = FxHashMap::default();
    let renamed = renamed_types(db, moves)?;
    let moved_ids: FxHashSet<FileId> = moves.iter().map(|m| m.file.file_id(db)).collect();
    let mut names: Vec<Moved<'_>> = Vec::new();
    let mut old_packages: FxHashMap<FileId, SmolStr> = FxHashMap::default();
    for each in moves {
        let file = each.file;
        let id = file.file_id(db);
        let old_package = package_of(db, file);
        let Some(new_package) = each.package.as_ref().filter(|p| **p != old_package) else {
            continue;
        };
        old_packages.insert(id, old_package.clone());
        if let Some(edit) = package_edit(db, file, new_package) {
            edits.entry(id).or_default().push(edit);
        }
        let facade = vlie_def::source_facade_name(db, file);
        for (name, symbol) in top_level(db, file) {
            let new_name = match (&each.stem, symbol.as_ref()) {
                (Some(stem), Some(DefKind::Type(_))) if facade.as_ref() == Some(&name) => {
                    crate::rename::renamed_facade(db, file, &format!("{stem}.kt"))
                        .map_or_else(|| name.clone(), |(_, renamed)| renamed)
                }
                (Some(stem), Some(DefKind::Type(_)))
                    if name == file_stem(db, file).unwrap_or_default() =>
                {
                    stem.clone()
                }
                _ => name.clone(),
            };
            names.push(Moved {
                old: qualified(&old_package, &name),
                new: qualified(new_package, &new_name),
                new_package: new_package.clone(),
                file: id,
                symbol,
            });
        }
    }
    let new_package_of = |id: FileId| {
        moves
            .iter()
            .find(|m| m.file.file_id(db) == id)
            .and_then(|m| m.package.clone())
    };
    let files: Vec<FileId> = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    // The imports each file gains, by file.
    let mut added: FxHashMap<FileId, Vec<SmolStr>> = FxHashMap::default();
    // A file of a moved name's old package used it unimported, and needs
    // an import wherever the file now is but the name's new package; so
    // does a file that imported the old package on demand.
    for name in &names {
        let Some(symbol) = name
            .symbol
            .as_ref()
            .filter(|s| matches!(s, DefKind::Type(_)))
        else {
            continue;
        };
        let old_package = &old_packages[&name.file];
        for user in crate::references::find_references(db, symbol, false)
            .into_iter()
            .map(|r| r.file)
            .collect::<FxHashSet<_>>()
        {
            let Some(source) = db.lookup_file(user) else {
                continue;
            };
            let user_package = package_of(db, source);
            let shared = user_package == *old_package;
            let imports_star = ImportBlock::of(db, source)
                .imports()
                .iter()
                .any(|i| i.path == format!("{old_package}.*"));
            let lands = new_package_of(user).unwrap_or(user_package);
            if (shared || imports_star) && lands != name.new_package {
                added.entry(user).or_default().push(name.new.clone());
            }
        }
    }
    // A moved file used the types left in its old package unimported.
    for (&id, old_package) in &old_packages {
        for &other in &files {
            if moved_ids.contains(&other) {
                continue;
            }
            let Some(source) = db.lookup_file(other) else {
                continue;
            };
            if package_of(db, source) != *old_package {
                continue;
            }
            for (name, symbol) in top_level(db, source) {
                let Some(symbol) = symbol.filter(|s| matches!(s, DefKind::Type(_))) else {
                    continue;
                };
                let used = crate::references::find_references(db, &symbol, false)
                    .iter()
                    .any(|r| r.file == id);
                if used {
                    added
                        .entry(id)
                        .or_default()
                        .push(qualified(old_package, &name));
                }
            }
        }
    }
    // Every import of a moved name follows it.
    let mut rewritten: FxHashMap<FileId, Vec<TextRange>> = FxHashMap::default();
    for &id in &files {
        let Some(source) = db.lookup_file(id) else {
            continue;
        };
        let block = ImportBlock::of(db, source);
        let text = source.content(db);
        let lands = new_package_of(id).unwrap_or_else(|| package_of(db, source));
        let mut remove = Vec::new();
        let add = added.remove(&id).unwrap_or_default();
        let mut repath = Vec::new();
        for (index, import) in block.imports().iter().enumerate() {
            let Some(name) = names
                .iter()
                .find(|n| import.path == n.old || import.path.starts_with(&format!("{}.", n.old)))
            else {
                continue;
            };
            let new_path = format!("{}{}", name.new, &import.path[name.old.len()..]);
            rewritten.entry(id).or_default().push(import.statement);
            // An import of the moved type takes its place in the new order
            // under its new path, keeping its `static`, its alias and its
            // wildcard, and goes when the type moved into the file's own
            // package.
            let into_own_package = import.group == ImportGroup::Type
                && import.alias.is_none()
                && !import.path.ends_with(".*")
                && name.new_package == lands
                && new_path == name.new.as_str();
            if into_own_package {
                remove.push(index);
            } else {
                repath.push((index, SmolStr::from(new_path)));
            }
        }
        if remove.is_empty() && add.is_empty() && repath.is_empty() {
            continue;
        }
        // One edit carries the block's removals, additions and new paths,
        // so none of them overlaps another.
        if let Some((range, new_text)) =
            block.edit_repathing(text, &remove, &add, &repath, layout_of(id))
        {
            rewritten.entry(id).or_default().push(range);
            edits.entry(id).or_default().push((range, new_text));
        }
    }
    // A use that spells the moved type's old package before its name names
    // the new one (BUG-0840); one inside a rewritten import moved with it.
    for name in &names {
        let Some(symbol) = name
            .symbol
            .as_ref()
            .filter(|s| matches!(s, DefKind::Type(_)))
        else {
            continue;
        };
        let old_package = &old_packages[&name.file];
        if old_package.is_empty() {
            continue;
        }
        let qualifier = format!("{old_package}.");
        for reference in crate::references::find_references(db, symbol, false) {
            let Some(source) = db.lookup_file(reference.file) else {
                continue;
            };
            let text = source.content(db);
            let end = usize::from(reference.range.start());
            let Some(start) = end.checked_sub(qualifier.len()) else {
                continue;
            };
            // The qualifier is matched before anything is sliced at
            // `start`, which may fall inside a character otherwise.
            if text.get(start..end) != Some(qualifier.as_str()) {
                continue;
            }
            let whole = text[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$' || c == '.'));
            if !whole {
                continue;
            }
            let range = TextRange::new(
                TextSize::try_from(start).unwrap_or_default(),
                reference.range.start(),
            );
            let inside = rewritten
                .get(&reference.file)
                .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)));
            if !inside {
                edits
                    .entry(reference.file)
                    .or_default()
                    // A type moved into the default package is named bare.
                    .push((
                        range,
                        if name.new_package.is_empty() {
                            String::new()
                        } else {
                            format!("{}.", name.new_package)
                        },
                    ));
            }
        }
    }
    // Rename's edits, but those inside an import already rewritten whole.
    for (file, range, text) in renamed {
        let inside = rewritten
            .get(&file)
            .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)));
        if !inside {
            edits
                .entry(file)
                .or_default()
                .push((range, text.to_string()));
        }
    }
    let mut ordered: Vec<(FileId, Vec<(TextRange, String)>)> = edits.into_iter().collect();
    ordered.sort_by_key(|(id, _)| *id);
    for (id, file_edits) in ordered {
        for (range, text) in file_edits {
            transaction
                .edit(db, id, range, text)
                .map_err(RenameError::Edit)?;
        }
    }
    transaction.validate(db).map_err(RenameError::Edit)
}

/// The edits a file's new name asks for: the rename of the type its file
/// is named after, which renames a Kotlin file's facade class with it, or
/// else the facade's rename alone. The editor moves the files, so rename's
/// moves are dropped.
fn renamed_types(
    db: &dyn Db,
    moves: &[FileMove],
) -> Result<Vec<(FileId, TextRange, SmolStr)>, RenameError> {
    let mut edits = Vec::new();
    for each in moves {
        let Some(stem) = &each.stem else {
            continue;
        };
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

/// The top-level names `file` declares, each with its symbol where one
/// resolves, and a Kotlin file's facade class, which Java names.
fn top_level(db: &dyn Db, file: SourceFile) -> Vec<(SmolStr, Option<DefKind<'_>>)> {
    let mut seen = FxHashSet::default();
    let package = package_of(db, file);
    let mut names: Vec<(SmolStr, Option<DefKind<'_>>)> =
        crate::workspace_symbols::file_symbols(db, file)
            .iter()
            .filter(|s| s.container == package)
            .filter(|s| seen.insert(s.name.clone()))
            .map(|s| {
                let symbol = crate::navigation::symbol_at(db, file, s.selection_range.start());
                (s.name.clone(), symbol)
            })
            .collect();
    if let Some(facade) = vlie_def::source_facade(db, file)
        && let Some(name) = facade.fqn(db).class_path.last().cloned()
        && seen.insert(name.clone())
    {
        names.push((name, Some(DefKind::Type(facade))));
    }
    names
}

/// The package `file` declares, empty for the default package.
pub fn package_of(db: &dyn Db, file: SourceFile) -> SmolStr {
    vlie_def::queries::item_tree(db, file)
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

fn qualified(package: &str, name: &str) -> SmolStr {
    if package.is_empty() {
        name.into()
    } else {
        format!("{package}.{name}").into()
    }
}

/// The edit that makes `file` declare `package`: the name of its package
/// declaration replaced, keeping the annotations before its keyword; one
/// inserted after the file's header; or the declaration removed for the
/// default package.
fn package_edit(db: &dyn Db, file: SourceFile, package: &str) -> Option<(TextRange, String)> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let terminator = if file.language(db) == Language::Java {
        ";"
    } else {
        ""
    };
    let declaration = root.descendants().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
        )
    });
    let Some(declaration) = declaration else {
        if package.is_empty() {
            return None;
        }
        let declared = format!("package {package}{terminator}");
        return Some(match crate::imports::header_end(&root, file.content(db)) {
            Some(end) => (TextRange::empty(end), format!("\n\n{declared}")),
            None => (TextRange::empty(0.into()), format!("{declared}\n\n")),
        });
    };
    if package.is_empty() {
        return Some((declaration.text_range(), String::new()));
    }
    // The name is what follows the keyword, which annotations can precede.
    let names: Vec<_> = declaration
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .skip_while(|t| !matches!(t.kind(), SyntaxKind::PACKAGE_KW | SyntaxKind::KT_PACKAGE_KW))
        .skip(1)
        .filter(|t| t.kind() != SyntaxKind::SEMICOLON)
        .collect();
    let (first, last) = (names.first()?, names.last()?);
    Some((
        TextRange::new(first.text_range().start(), last.text_range().end()),
        package.to_owned(),
    ))
}

#[cfg(test)]
mod tests;
