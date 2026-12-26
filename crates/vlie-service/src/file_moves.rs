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

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{FileId, Language, SyntaxKind};
use vlie_hir::DefKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};

use crate::formatting::ImportLayout;
use crate::imports::{ImportBlock, ImportGroup};
use crate::references::{Reference, ReferenceKind};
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
        let language = file.language(db);
        if !new_package.is_empty()
            && !new_package.split('.').all(|part| {
                crate::rename::is_identifier(part, language)
                    || (language.is_kotlin() && crate::rename::kotlin_quoted(part).is_some())
            })
        {
            return Err(RenameError::InvalidName(new_package.clone()));
        }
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
            // A package move must not introduce a top-level class with a
            // name already declared in the destination's compilation view.
            if matches!(symbol, Some(DefKind::Type(_)))
                && !vlie_def::ScopedTypeIndex::new(db, id)
                    .lookup(new_package, &new_name)
                    .is_empty()
            {
                return Err(RenameError::Conflict {
                    conflicting_with: qualified(file.language(db), new_package, &new_name),
                });
            }
            names.push(Moved {
                old: qualified(file.language(db), &old_package, &name),
                new: qualified(file.language(db), new_package, &new_name),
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
        let Some(symbol) = &name.symbol else {
            continue;
        };
        let old_package = &old_packages[&name.file];
        let callable = is_callable(symbol);
        let references = crate::references::find_references(db, symbol, false);
        for uses in references.chunk_by(|a, b| a.file == b.file) {
            let user = uses[0].file;
            let Some(source) = db.lookup_file(user) else {
                continue;
            };
            let user_package = package_of(db, source);
            let lands = new_package_of(user).unwrap_or_else(|| user_package.clone());
            if lands == name.new_package {
                continue;
            }
            let shared = user_package == *old_package
                || ImportBlock::of(db, source).imports().iter().any(|i| {
                    i.path == format!("{}.*", package_spelling(source.language(db), old_package))
                });
            if (!callable && shared)
                || (callable
                    && uses
                        .iter()
                        .filter(|r| is_kotlin_use(db, source, r))
                        .any(|r| {
                            if package_qualifier(db, source, r, old_package, true).is_some() {
                                name.new_package.is_empty()
                            } else {
                                shared
                            }
                        }))
            {
                added.entry(user).or_default().push(name.new.clone());
            }
        }
    }
    // A moved file used the declarations left in its old package unimported.
    for (&id, old_package) in &old_packages {
        let Some(moved_file) = db.lookup_file(id) else {
            continue;
        };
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
                let Some(symbol) = symbol else {
                    continue;
                };
                let used = crate::references::find_references(db, &symbol, false)
                    .iter()
                    .filter(|r| r.file == id)
                    .any(|r| {
                        !is_callable(&symbol)
                            || (is_kotlin_use(db, moved_file, r)
                                && package_qualifier(db, moved_file, r, old_package, true)
                                    .is_none())
                    });
                if used {
                    added.entry(id).or_default().push(qualified(
                        moved_file.language(db),
                        old_package,
                        &name,
                    ));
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
            let file_edits = edits.entry(id).or_default();
            // At this stage the only planned edit in this file is its
            // package declaration. Put it before imports at a shared anchor.
            if let Some((package_range, package)) = file_edits.first_mut()
                && package_range.is_empty()
                && package_range.start() == range.start()
            {
                if !new_text.is_empty() {
                    *package = format!(
                        "{}\n\n{}",
                        package.trim_end_matches('\n'),
                        new_text.trim_start_matches('\n')
                    );
                }
                *package_range = range;
            } else {
                file_edits.push((range, new_text));
            }
        }
    }
    // A use that names a declaration's old package now names its new one.
    // The import edit already handles any such uses inside imports.
    for name in &names {
        let Some(symbol) = &name.symbol else {
            continue;
        };
        let old_package = &old_packages[&name.file];
        if old_package.is_empty() {
            continue;
        }
        let callable = is_callable(symbol);
        for reference in crate::references::find_references(db, symbol, false) {
            let Some(source) = db.lookup_file(reference.file) else {
                continue;
            };
            if callable && !is_kotlin_use(db, source, &reference) {
                continue;
            }
            let Some(qualifier) = package_qualifier(db, source, &reference, old_package, callable)
            else {
                continue;
            };
            let (range, replacement) = if name.new_package.is_empty() {
                (
                    TextRange::new(qualifier.path.start(), qualifier.dot_end),
                    String::new(),
                )
            } else {
                (
                    qualifier.path,
                    package_spelling(source.language(db), &name.new_package),
                )
            };
            let inside = rewritten
                .get(&reference.file)
                .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)));
            if !inside {
                edits
                    .entry(reference.file)
                    .or_default()
                    .push((range, replacement));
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

fn is_callable(symbol: &DefKind<'_>) -> bool {
    matches!(symbol, DefKind::Function(_) | DefKind::Property(_))
}

fn is_kotlin_use(db: &dyn Db, source: SourceFile, reference: &Reference) -> bool {
    source.language(db).is_kotlin()
        && matches!(
            reference.kind,
            ReferenceKind::Read | ReferenceKind::Write | ReferenceKind::Operator
        )
}

struct PackageQualifier {
    path: TextRange,
    dot_end: TextSize,
}

fn previous_significant(token: &SyntaxToken) -> Option<SyntaxToken> {
    std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .find(|token| !token.kind().is_trivia())
}

/// The package tokens before the reference, with a separate end for the
/// dot that disappears when a declaration moves into the default package.
/// An extension receiver can have the same spelling as the package.
fn package_qualifier(
    db: &dyn Db,
    source: SourceFile,
    reference: &Reference,
    package: &str,
    callable: bool,
) -> Option<PackageQualifier> {
    if package.is_empty() {
        return None;
    }
    let root = SyntaxNode::new_root(vlie_parser::queries::full_cst(db, source).green().clone());
    let member = crate::navigation::identifier_at(&root, reference.range.start())?;
    if member.text_range() != reference.range {
        return None;
    }
    let dot = previous_significant(&member).filter(|token| token.kind() == SyntaxKind::DOT)?;
    let mut segments = package.rsplit('.').peekable();
    let mut head = previous_significant(&dot)?;
    let end = head.text_range().end();
    while let Some(expected) = segments.next() {
        if head.kind() != SyntaxKind::IDENT || !crate::navigation::names(&head, expected) {
            return None;
        }
        let before = previous_significant(&head);
        if segments.peek().is_some() {
            let separator = before.filter(|token| token.kind() == SyntaxKind::DOT)?;
            head = previous_significant(&separator)?;
        } else if before
            .is_some_and(|token| matches!(token.kind(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT))
        {
            return None;
        }
    }
    let start = head.text_range().start();
    if callable
        && crate::navigation::symbol_at(db, source, start)
            .is_some_and(|symbol| !matches!(symbol, DefKind::Package(_)))
    {
        return None;
    }
    Some(PackageQualifier {
        path: TextRange::new(start, end),
        dot_end: dot.text_range().end(),
    })
}

/// The top-level declarations of `file`, including every overload, and
/// its Kotlin facade class, which Java names.
fn top_level(db: &dyn Db, file: SourceFile) -> Vec<(SmolStr, Option<DefKind<'_>>)> {
    let package = package_of(db, file);
    let mut names: Vec<(SmolStr, Option<DefKind<'_>>)> =
        crate::workspace_symbols::file_symbols(db, file)
            .iter()
            .filter(|s| s.container == package)
            .map(|s| {
                let symbol = crate::navigation::symbol_at(db, file, s.selection_range.start())
                    .filter(|s| matches!(s, DefKind::Type(_)) || is_callable(s));
                (s.name.clone(), symbol)
            })
            .collect();
    if let Some(facade) = vlie_def::source_facade(db, file)
        && let Some(name) = facade.fqn(db).class_path.last().cloned()
        && !names
            .iter()
            .any(|(declared, symbol)| *declared == name && matches!(symbol, Some(DefKind::Type(_))))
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

fn qualified(language: Language, package: &str, name: &str) -> SmolStr {
    let quoted = language
        .is_kotlin()
        .then(|| crate::rename::kotlin_quoted(name))
        .flatten();
    let name = quoted.as_deref().unwrap_or(name);
    if package.is_empty() {
        name.into()
    } else {
        format!("{}.{name}", package_spelling(language, package)).into()
    }
}

fn package_spelling(language: Language, package: &str) -> String {
    if !language.is_kotlin() {
        return package.to_owned();
    }
    package
        .split('.')
        .map(|part| crate::rename::kotlin_quoted(part).unwrap_or_else(|| part.to_owned()))
        .collect::<Vec<_>>()
        .join(".")
}

/// The edit that makes `file` declare `package`: the name of its package
/// declaration replaced, keeping the annotations before its keyword; one
/// inserted after the file's header; or the declaration removed for the
/// default package.
fn package_edit(db: &dyn Db, file: SourceFile, package: &str) -> Option<(TextRange, String)> {
    let package = package_spelling(file.language(db), package);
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
        package,
    ))
}

#[cfg(test)]
mod tests;
