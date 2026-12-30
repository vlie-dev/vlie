// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect package-move actions in compilation contexts and render each
//! physical source's package and import edits together.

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
use crate::rename::RenameError;
use crate::transaction::TransactionError;

use super::{
    FileMove, PackageName, PhysicalEdits, RewrittenImports, file_stem, package_of, physical_file,
    shared_validator,
};
type Destinations<'a> = FxHashMap<FileId, &'a PackageName>;

/// A top-level name a moved file declares.
struct Moved<'db> {
    old: SmolStr,
    new: SmolStr,
    new_package: SmolStr,
    file: FileId,
    symbol: Option<DefKind<'db>>,
}

/// Build the physical package and import edits and the rewritten import
/// ranges that cover any semantic rename edits.
pub(super) fn package_edits(
    db: &dyn Db,
    moves: &[FileMove],
    layout_of: &dyn Fn(FileId) -> ImportLayout,
) -> Result<(PhysicalEdits, RewrittenImports), RenameError> {
    let mut edits = PhysicalEdits::default();
    let moved_ids: FxHashSet<FileId> = moves.iter().map(|m| m.file.file_id(db)).collect();
    let mut names: Vec<Moved<'_>> = Vec::new();
    let mut old_packages: FxHashMap<FileId, SmolStr> = FxHashMap::default();
    for each in moves {
        let file = each.file;
        let id = file.file_id(db);
        let old_package = package_of(db, file);
        let Some(package) = each
            .package
            .as_ref()
            .filter(|p| p.raw() != old_package.as_str())
        else {
            continue;
        };
        let new_package = SmolStr::from(package.raw());
        old_packages.insert(id, old_package.clone());
        let primary = physical_file(db, id);
        if id == primary
            && let Some(edit) = package_edit(db, file, package)
        {
            edits.entry(primary).or_default().push(edit);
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
                    .lookup(&new_package, &new_name)
                    .is_empty()
            {
                return Err(RenameError::Conflict {
                    conflicting_with: qualified(file.language(db), &new_package, &new_name),
                });
            }
            names.push(Moved {
                old: name,
                new: new_name,
                new_package: new_package.clone(),
                file: id,
                symbol,
            });
        }
    }
    let files: Vec<FileId> = if old_packages.is_empty() {
        Vec::new()
    } else {
        db.workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default()
    };
    let destinations: Destinations<'_> = moves
        .iter()
        .filter_map(|each| {
            Some((
                physical_file(db, each.file.file_id(db)),
                each.package.as_ref()?,
            ))
        })
        .collect();
    let new_package_of = |id: FileId| {
        destinations
            .get(&physical_file(db, id))
            .map(|package| SmolStr::from(package.raw()))
    };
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
        let references = crate::references::find_references_in_views(db, symbol);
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
                let primary = physical_file(db, user);
                let path =
                    checked_qualified(db, primary, &destinations, &name.new_package, &name.new)?;
                added.entry(primary).or_default().push(path);
            }
        }
    }
    // A moved file used the declarations left in its old package
    // unimported. Search each declaration once, retaining the actual
    // compilation view for qualifier matching and collecting by physical
    // destination. Refining views can report the same use as their owner.
    let leaving_packages: FxHashSet<_> = old_packages.values().collect();
    for &other in &files {
        if moved_ids.contains(&other) {
            continue;
        }
        let Some(source) = db.lookup_file(other) else {
            continue;
        };
        let old_package = package_of(db, source);
        if !leaving_packages.contains(&old_package) {
            continue;
        }
        for (name, symbol) in top_level(db, source) {
            let Some(symbol) = symbol else {
                continue;
            };
            let references = crate::references::find_references_in_views(db, &symbol);
            for uses in references.chunk_by(|a, b| a.file == b.file) {
                let id = uses[0].file;
                if old_packages.get(&id) != Some(&old_package) {
                    continue;
                }
                let Some(user) = db.lookup_file(id) else {
                    continue;
                };
                if uses.iter().any(|r| {
                    !is_callable(&symbol)
                        || (is_kotlin_use(db, user, r)
                            && package_qualifier(db, user, r, &old_package, true).is_none())
                }) {
                    let primary = physical_file(db, id);
                    added.entry(primary).or_default().push(checked_qualified(
                        db,
                        primary,
                        &destinations,
                        &old_package,
                        &name,
                    )?);
                }
            }
        }
    }
    // Index old spellings once per consuming language. An import can
    // name the declaration itself or a member path below it.
    let mut java_names: FxHashMap<SmolStr, Vec<&Moved<'_>>> = FxHashMap::default();
    let mut kotlin_names: FxHashMap<SmolStr, Vec<&Moved<'_>>> = FxHashMap::default();
    for name in &names {
        let old_package = &old_packages[&name.file];
        java_names
            .entry(qualified(Language::Java, old_package, &name.old))
            .or_default()
            .push(name);
        kotlin_names
            .entry(qualified(Language::Kotlin, old_package, &name.old))
            .or_default()
            .push(name);
    }
    // Every import of a moved name follows it. All additions from all
    // views join that physical source's single import-block rewrite.
    let mut rewritten = RewrittenImports::default();
    for &id in &files {
        if physical_file(db, id) != id {
            continue;
        }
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
            let index_by_name = if source.language(db).is_kotlin() {
                &kotlin_names
            } else {
                &java_names
            };
            let Some((old, matching)) = std::iter::successors(Some(import.path.as_str()), |path| {
                path.rsplit_once('.').map(|(prefix, _)| prefix)
            })
            .find_map(|prefix| index_by_name.get(prefix).map(|matching| (prefix, matching))) else {
                continue;
            };
            let Some(name) = matching.first() else {
                continue;
            };
            // Different compilation views may propose different destinations
            // for the same textual import. There is no single safe rewrite.
            if matching
                .iter()
                .any(|other| other.new_package != name.new_package || other.new != name.new)
            {
                return Err(RenameError::Edit(TransactionError::InvalidTarget(
                    import.path.to_string(),
                )));
            }
            let new = checked_qualified(db, id, &destinations, &name.new_package, &name.new)?;
            let new_path = smol_str::format_smolstr!("{new}{}", &import.path[old.len()..]);
            rewritten.entry(id).or_default().push(import.statement);
            // An import of the moved type takes its place in the new order
            // under its new path, keeping its `static`, its alias and its
            // wildcard, and goes when the type moved into the file's own
            // package.
            let into_own_package = import.group == ImportGroup::Type
                && import.alias.is_none()
                && !import.path.ends_with(".*")
                && name.new_package == lands
                && new_path == new.as_str();
            if into_own_package {
                remove.push(index);
            } else {
                repath.push((index, new_path));
            }
        }
        if remove.is_empty() && add.is_empty() && repath.is_empty() {
            continue;
        }
        shared_validator(db, id)?;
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
        for reference in crate::references::find_references_in_views(db, symbol) {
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
                    checked_package(
                        db,
                        physical_file(db, reference.file),
                        &destinations,
                        &name.new_package,
                    )?
                    .spelling()
                    .to_owned(),
                )
            };
            let primary = physical_file(db, reference.file);
            let inside = rewritten
                .get(&primary)
                .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)));
            if !inside {
                edits.entry(primary).or_default().push((range, replacement));
            }
        }
    }
    Ok((edits, rewritten))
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

/// A physical source must be able to write the package in all its views.
fn checked_package(
    db: &dyn Db,
    primary: FileId,
    destinations: &Destinations<'_>,
    package: &str,
) -> Result<PackageName, RenameError> {
    let mut checked: Option<PackageName> = None;
    for &view in vlie_salsa::physical_views(db, primary).iter() {
        let source = db
            .lookup_file(view)
            .ok_or(RenameError::Edit(TransactionError::MissingFile(view)))?;
        let release = destinations.get(&primary).map_or_else(
            || vlie_salsa::resolve_target_versions(db, view).java,
            |destination| destination.release(),
        );
        let spelling = PackageName::parse(package, source.language(db), release)
            .ok_or_else(|| RenameError::InvalidName(package.into()))?;
        if let Some(previous) = &mut checked {
            if !previous.merge(&spelling) {
                return Err(RenameError::InvalidName(package.into()));
            }
        } else {
            checked = Some(spelling);
        }
    }
    checked.ok_or_else(|| RenameError::InvalidName(package.into()))
}

fn checked_qualified(
    db: &dyn Db,
    primary: FileId,
    destinations: &Destinations<'_>,
    package: &str,
    name: &str,
) -> Result<SmolStr, RenameError> {
    let checked = checked_package(db, primary, destinations, package)?;
    // The merged package retains the strictest release across its views.
    let simple = PackageName::from_segments(&[name], checked.language(), checked.release())
        .ok_or_else(|| RenameError::InvalidName(name.into()))?;
    Ok(if checked.raw().is_empty() {
        simple.spelling().into()
    } else {
        smol_str::format_smolstr!("{}.{}", checked.spelling(), simple.spelling())
    })
}

fn qualified(language: Language, package: &str, name: &str) -> SmolStr {
    qualified_spelling(language, &package_spelling(language, package), name)
}

fn qualified_spelling(language: Language, package: &str, name: &str) -> SmolStr {
    let quoted = language
        .is_kotlin()
        .then(|| crate::rename::kotlin_quoted(name))
        .flatten();
    let name = quoted.as_deref().unwrap_or(name);
    if package.is_empty() {
        name.into()
    } else {
        smol_str::format_smolstr!("{package}.{name}")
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
fn package_edit(
    db: &dyn Db,
    file: SourceFile,
    package: &PackageName,
) -> Option<(TextRange, String)> {
    let package = package.spelling().to_owned();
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
