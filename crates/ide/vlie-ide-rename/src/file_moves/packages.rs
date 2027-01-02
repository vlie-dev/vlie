// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect package-move actions in compilation contexts and render each
//! physical source's package and import edits together.

use std::borrow::Cow;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};
use vlie_source_index::word_filter::{filter_word, words};

use crate::formatting::{ImportLayout, line_ending};
use crate::imports::{ImportBlock, ImportGroup};
use crate::references::Reference;
use crate::rename::RenameError;
use crate::transaction::TransactionError;

use super::package_name::package_edit;
use super::uses::{is_callable, is_kotlin_use, package_qualifier, top_level};
use super::{
    FileMove, PackageName, PhysicalEdits, RewrittenImports, file_stem, package_of, physical_file,
    shared_validator,
};
type Destinations<'a> = FxHashMap<FileId, &'a PackageName>;

/// A top-level name a moved file declares.
pub(super) struct Moved<'db> {
    pub(super) old: SmolStr,
    pub(super) new: SmolStr,
    pub(super) old_package: SmolStr,
    pub(super) new_package: SmolStr,
    pub(super) symbol: Option<DefKind<'db>>,
    /// The uses of the symbol, in file order, each file's together.
    references: Vec<Reference>,
}

/// Build the physical package and import edits and the rewritten import
/// ranges that cover any semantic rename edits.
pub(super) fn package_edits(
    db: &VlieDatabase,
    moves: &[FileMove],
    layout_of: &dyn Fn(FileId) -> ImportLayout,
) -> Result<(PhysicalEdits, RewrittenImports), RenameError> {
    let mut edits = PhysicalEdits::default();
    let mut old_packages: FxHashMap<FileId, SmolStr> = FxHashMap::default();
    let mut names: Vec<Moved<'_>> = Vec::new();
    let mut claimed = Claimed::default();
    let destinations: Destinations<'_> = moves
        .iter()
        .filter_map(|each| {
            let id = physical_file(db, each.file.file_id(db));
            Some((id, each.package.as_ref()?))
        })
        .collect();
    for each in moves {
        db.unwind_if_revision_cancelled();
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
        old_packages.insert(id, old_package.clone());
        let primary = physical_file(db, id);
        if id == primary
            && let Some(edit) = package_edit(db, file, package)
        {
            edits.entry(primary).or_default().push(edit);
        }
        names.extend(moved_names(
            db,
            each,
            &old_package,
            package,
            &destinations,
            &mut claimed,
        )?);
    }
    if old_packages.is_empty() {
        return Ok((edits, RewrittenImports::default()));
    }
    let stayed_stems: FxHashMap<FileId, SmolStr> = moves
        .iter()
        .filter_map(|m| {
            let id = m.file.file_id(db);
            (!old_packages.contains_key(&id)).then(|| m.stem.clone().map(|stem| (id, stem)))?
        })
        .collect();
    let plan = Plan {
        db,
        stayed_stems,
        files: db
            .workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default(),
        destinations,
        old_packages,
        names,
    };
    plan.check_access()?;
    plan.check_joined()?;
    let mut added = Added::default();
    plan.import_moved(&mut added)?;
    plan.import_left(&mut added)?;
    let links = plan.moved_links(&added);
    let mut rewritten = plan.rewrite_imports(&mut edits, added, layout_of)?;
    plan.rewrite_qualifiers(&mut edits, &rewritten)?;
    plan.move_module_packages(&mut edits)?;
    for (file, range, text) in links {
        // The link has the declaration's new name already.
        rewritten.entry(file).or_default().push(range);
        edits.entry(file).or_default().push((range, text));
    }
    Ok((edits, rewritten))
}

/// The files that bring a class into a package, by the package and the name.
type Claimed = FxHashMap<(SmolStr, SmolStr), Vec<FileId>>;

/// The imports each physical file gains.
pub(super) type Added = FxHashMap<FileId, Vec<SmolStr>>;

/// The top-level names the file of `each` declares, moved from `old_package`
/// to `package`, with their uses. A class can't take a name the destination
/// package has, unless its class leaves for one of the `destinations`, or that another moved file
/// brings there, in the file's compilation view.
fn moved_names<'db>(
    db: &'db VlieDatabase,
    each: &FileMove,
    old_package: &SmolStr,
    package: &PackageName,
    destinations: &Destinations<'_>,
    claimed: &mut Claimed,
) -> Result<Vec<Moved<'db>>, RenameError> {
    let file = each.file;
    let id = file.file_id(db);
    let new_package = SmolStr::from(package.raw());
    let facade = vlie_declaration_index::source_facade_name(db, file);
    let mut names = Vec::new();
    for (name, symbol) in top_level(db, file) {
        let is_facade = facade.as_ref() == Some(&name);
        let new_name = match (&each.stem, symbol.as_ref()) {
            (Some(stem), Some(DefKind::Type(_))) if is_facade => {
                crate::rename::renamed_facade(db, file, &format!("{stem}.kt"))
                    .map_or_else(|| name.clone(), |(_, renamed)| renamed)
            }
            (Some(stem), Some(DefKind::Type(_))) if name == file_stem(db, file) => stem.clone(),
            _ => name.clone(),
        };
        if matches!(symbol, Some(DefKind::Type(_))) {
            // Several files can share one facade class.
            let claims = claimed
                .entry((new_package.clone(), new_name.clone()))
                .or_default();
            let twice = !is_facade
                && claims.iter().any(|&other| {
                    physical_file(db, other) != physical_file(db, id)
                        && (vlie_declaration_index::compilation_sees(db, id, other)
                            || vlie_declaration_index::compilation_sees(db, other, id))
                });
            let taken = vlie_declaration_index::ScopedTypeIndex::new(db, id)
                .lookup(&new_package, &new_name)
                .iter()
                .any(|&class| !leaves(db, destinations, class));
            if twice || taken {
                return Err(RenameError::Conflict {
                    conflicting_with: qualified(file.language(db), &new_package, &new_name),
                });
            }
            if !is_facade {
                claims.push(id);
            }
        }
        let references = symbol
            .as_ref()
            .map(|symbol| crate::references::find_references_in_views(db, symbol))
            .unwrap_or_default();
        names.push(Moved {
            old: name,
            new: new_name,
            old_package: old_package.clone(),
            new_package: new_package.clone(),
            symbol,
            references,
        });
    }
    Ok(names)
}

/// Whether the file of `class` goes to another package, which frees the name.
fn leaves(db: &dyn Db, destinations: &Destinations<'_>, class: TypeId<'_>) -> bool {
    let DeclOrigin::Source(id) = class.origin(db) else {
        return false;
    };
    #[cfg(feature = "test-utils")]
    LOOKED_UP.set(LOOKED_UP.get() + 1);
    destinations
        .get(&physical_file(db, id))
        .is_some_and(|package| *package.raw() != *class.fqn(db).package)
}

#[cfg(feature = "test-utils")]
thread_local! {
    /// The moves, packages and names read to place a class or a file.
    pub static LOOKED_UP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A move of files between packages.
pub(super) struct Plan<'a, 'db> {
    pub(super) db: &'db VlieDatabase,
    /// Files that stay in their package while renaming their file stem.
    stayed_stems: FxHashMap<FileId, SmolStr>,
    /// Every file of the workspace.
    pub(super) files: Vec<FileId>,
    pub(super) destinations: Destinations<'a>,
    /// The package each file that changes package leaves.
    pub(super) old_packages: FxHashMap<FileId, SmolStr>,
    pub(super) names: Vec<Moved<'db>>,
}

/// What a file that uses a name imports.
struct Imports {
    /// The paths imported on demand, each ending in `.*`.
    wildcards: FxHashSet<SmolStr>,
    statements: Vec<TextRange>,
}

impl Imports {
    fn of(db: &dyn Db, file: SourceFile) -> Self {
        let block = ImportBlock::of(db, file);
        Self {
            wildcards: block
                .imports()
                .iter()
                .filter(|import| import.path.ends_with(".*"))
                .map(|import| import.path.clone())
                .collect(),
            statements: block.imports().iter().map(|i| i.statement).collect(),
        }
    }

    fn holds(&self, reference: &Reference) -> bool {
        self.statements
            .iter()
            .any(|statement| statement.contains_range(reference.range))
    }
}

impl<'db> Plan<'_, 'db> {
    /// The package `file` is in after the move.
    pub(super) fn lands(&self, id: FileId, file: SourceFile) -> SmolStr {
        self.destinations
            .get(&physical_file(self.db, id))
            .map_or_else(|| package_of(self.db, file), |package| package.raw().into())
    }

    /// Whether the file of `class` goes to another package.
    pub(super) fn leaves(&self, class: TypeId<'db>) -> bool {
        leaves(self.db, &self.destinations, class)
    }

    /// Give each file an import of each moved name that its old package, or a
    /// wildcard import of it, brought into scope, and each Kotlin file one of
    /// a name whose qualifier goes with a move to the default package.
    fn import_moved(&self, added: &mut Added) -> Result<(), RenameError> {
        let db = self.db;
        let mut imports: FxHashMap<FileId, Imports> = FxHashMap::default();
        for name in &self.names {
            let Some(symbol) = &name.symbol else {
                continue;
            };
            db.unwind_if_revision_cancelled();
            let callable = is_callable(symbol);
            for uses in name.references.chunk_by(|a, b| a.file == b.file) {
                let user = uses[0].file;
                let Some(source) = db.lookup_file(user) else {
                    continue;
                };
                let lands = self.lands(user, source);
                if lands == name.new_package {
                    continue;
                }
                let imports = imports
                    .entry(user)
                    .or_insert_with(|| Imports::of(db, source));
                let shared = package_of(db, source) == name.old_package || {
                    let package = spelled(source.language(db), &name.old_package);
                    imports.wildcards.contains(format!("{package}.*").as_str())
                };
                let needed = uses
                    .iter()
                    .filter(|r| !callable || is_kotlin_use(db, source, r))
                    .filter(|r| !imports.holds(r))
                    .any(|r| {
                        if package_qualifier(db, source, r, &name.old_package, callable).is_some() {
                            name.new_package.is_empty()
                        } else {
                            shared
                        }
                    });
                if needed {
                    self.check_nameable(source, &lands, &name.new_package)?;
                    let primary = physical_file(db, user);
                    added.entry(primary).or_default().push(self.qualified(
                        primary,
                        &name.new_package,
                        &name.new,
                    )?);
                }
            }
        }
        Ok(())
    }

    /// Give each moved file an import of each declaration left in its old
    /// package that it uses unimported. Search each declaration once,
    /// retaining the actual compilation view for qualifier matching and
    /// collecting by physical destination. Refining views can report the
    /// same use as their owner.
    fn import_left(&self, added: &mut Added) -> Result<(), RenameError> {
        let db = self.db;
        // The words that the files which leave each package spell.
        let mut leaving: FxHashMap<&SmolStr, FxHashSet<&str>> = FxHashMap::default();
        for (&id, package) in &self.old_packages {
            db.unwind_if_revision_cancelled();
            #[cfg(feature = "test-utils")]
            LOOKED_UP.set(LOOKED_UP.get() + 1);
            if let Some(file) = db.lookup_file(id) {
                leaving
                    .entry(package)
                    .or_default()
                    .extend(words(file.content(db), file.language(db)));
            }
        }
        for &other in &self.files {
            if self.old_packages.contains_key(&other) {
                continue;
            }
            let Some(source) = db.lookup_file(other) else {
                continue;
            };
            let old_package = package_of(db, source);
            let Some(spelled) = leaving.get(&old_package) else {
                continue;
            };
            db.unwind_if_revision_cancelled();
            let stayed_stem = self.stayed_stems.get(&other);
            let facade =
                stayed_stem.and_then(|_| vlie_declaration_index::source_facade_name(db, source));
            let old_stem = stayed_stem.map(|_| file_stem(db, source));
            for (name, symbol) in top_level(db, source) {
                let Some(symbol) = symbol else {
                    continue;
                };
                #[cfg(feature = "test-utils")]
                LOOKED_UP.set(LOOKED_UP.get() + 1);
                if !spelled.contains(filter_word(&name)) {
                    continue;
                }
                let import_name = match (stayed_stem, &symbol) {
                    (Some(stem), DefKind::Type(_)) if facade.as_ref() == Some(&name) => {
                        crate::rename::renamed_facade(db, source, &format!("{stem}.kt"))
                            .map_or(name, |(_, renamed)| renamed)
                    }
                    (Some(stem), DefKind::Type(_)) if old_stem.as_ref() == Some(&name) => {
                        stem.clone()
                    }
                    _ => name,
                };
                self.import_left_name(&old_package, &import_name, &symbol, added)?;
            }
        }
        Ok(())
    }

    fn import_left_name(
        &self,
        old_package: &SmolStr,
        name: &SmolStr,
        symbol: &DefKind<'db>,
        added: &mut Added,
    ) -> Result<(), RenameError> {
        let db = self.db;
        let callable = is_callable(symbol);
        let references = crate::references::find_references_in_views(db, symbol);
        for uses in references.chunk_by(|a, b| a.file == b.file) {
            let id = uses[0].file;
            if self.old_packages.get(&id) != Some(old_package) {
                continue;
            }
            let Some(user) = db.lookup_file(id) else {
                continue;
            };
            let needed = uses
                .iter()
                .filter(|r| !callable || is_kotlin_use(db, user, r))
                .any(|r| package_qualifier(db, user, r, old_package, callable).is_none());
            if needed {
                self.check_nameable(user, &self.lands(id, user), old_package)?;
                let primary = physical_file(db, id);
                added.entry(primary).or_default().push(self.qualified(
                    primary,
                    old_package,
                    name,
                )?);
            }
        }
        Ok(())
    }

    /// Java can't name a class of the default package from another package
    /// (JLS 7.5).
    fn check_nameable(
        &self,
        user: SourceFile,
        lands: &str,
        package: &str,
    ) -> Result<(), RenameError> {
        if package.is_empty() && !lands.is_empty() && !user.language(self.db).is_kotlin() {
            return Err(IN_DEFAULT_PACKAGE);
        }
        Ok(())
    }

    /// The packages the move leaves without a declaration, in the workspace
    /// and on the classpath, in them or below them.
    fn emptied(&self) -> FxHashSet<SmolStr> {
        let db = self.db;
        let mut emptied: FxHashSet<SmolStr> = self
            .old_packages
            .values()
            .filter(|package| !package.is_empty())
            .filter(|package| {
                !db.classpath().is_some_and(|classpath| {
                    vlie_library_index::classpath_class_index(db, classpath).has_package(package)
                })
            })
            .cloned()
            .collect();
        for &id in &self.files {
            if emptied.is_empty() {
                break;
            }
            let Some(source) = db.lookup_file(id) else {
                continue;
            };
            let lands = self.lands(id, source);
            for package in std::iter::successors(Some(lands.as_str()), |package| {
                package.rsplit_once('.').map(|(outer, _)| outer)
            }) {
                #[cfg(feature = "test-utils")]
                LOOKED_UP.set(LOOKED_UP.get() + 1);
                emptied.remove(package);
            }
        }
        emptied
    }

    /// Every import of a moved name follows it, and a wildcard import of an
    /// emptied package goes, because neither compiler accepts one. All
    /// additions from all views join that physical source's single
    /// import-block rewrite.
    fn rewrite_imports(
        &self,
        edits: &mut PhysicalEdits,
        mut added: Added,
        layout_of: &dyn Fn(FileId) -> ImportLayout,
    ) -> Result<RewrittenImports, RenameError> {
        let db = self.db;
        // Index old spellings once per consuming language. An import can
        // name the declaration itself or a member path below it.
        let by_path = |language| {
            let mut index: FxHashMap<SmolStr, Vec<&Moved<'_>>> = FxHashMap::default();
            for name in &self.names {
                index
                    .entry(qualified(language, &name.old_package, &name.old))
                    .or_default()
                    .push(name);
            }
            index
        };
        let (java, kotlin) = (by_path(Language::Java), by_path(Language::Kotlin));
        let emptied = self.emptied();
        let wildcards = |language| -> FxHashSet<String> {
            let of = |package: &SmolStr| format!("{}.*", spelled(language, package));
            emptied.iter().map(of).collect()
        };
        let emptied_java = wildcards(Language::Java);
        let emptied_kotlin = wildcards(Language::Kotlin);
        // A file that spells none of these imports neither a moved name nor
        // an emptied package.
        let words: Vec<SmolStr> = self
            .names
            .iter()
            .map(|name| name.old.clone())
            .chain(emptied.iter().map(|package| {
                let last = package.rsplit('.').next().unwrap_or(package);
                SmolStr::from(last)
            }))
            .collect();
        let mut rewritten = RewrittenImports::default();
        for &id in &self.files {
            if physical_file(db, id) != id {
                continue;
            }
            let Some(source) = db.lookup_file(id) else {
                continue;
            };
            let add = added.remove(&id).unwrap_or_default();
            if add.is_empty() && !crate::may_spell(db, source, &words) {
                continue;
            }
            db.unwind_if_revision_cancelled();
            let block = ImportBlock::of(db, source);
            let kotlin_source = source.language(db).is_kotlin();
            let (names, emptied) = if kotlin_source {
                (&kotlin, &emptied_kotlin)
            } else {
                (&java, &emptied_java)
            };
            let changes = self.import_changes(id, source, &block, names, emptied)?;
            if changes.is_empty() && add.is_empty() {
                continue;
            }
            rewritten
                .entry(id)
                .or_default()
                .extend(changes.statements.iter().copied());
            shared_validator(db, id)?;
            // One edit carries the block's removals, additions and new paths,
            // so none of them overlaps another.
            if let Some((range, new_text)) = block.edit_repathing(
                source.content(db),
                &changes.remove,
                &add,
                &changes.repath,
                layout_of(id),
            ) {
                rewritten.entry(id).or_default().push(range);
                let ending = line_ending(source.content(db));
                push_import_edit(edits.entry(id).or_default(), range, new_text, ending);
            }
        }
        Ok(rewritten)
    }

    /// What the move changes of the imports in `block`, those of the file
    /// `id`. `names` holds the moved names by the path that imports each, and
    /// `emptied` the wildcard imports of the emptied packages.
    fn import_changes(
        &self,
        id: FileId,
        source: SourceFile,
        block: &ImportBlock,
        names: &FxHashMap<SmolStr, Vec<&Moved<'_>>>,
        emptied: &FxHashSet<String>,
    ) -> Result<ImportChanges, RenameError> {
        let db = self.db;
        let language = source.language(db);
        let lands = self.lands(id, source);
        let mut changes = ImportChanges::default();
        for (index, import) in block.imports().iter().enumerate() {
            if emptied.contains(import.path.as_str()) {
                changes.remove.push(index);
                changes.statements.push(import.statement);
                continue;
            }
            let Some((old, matching)) = std::iter::successors(Some(import.path.as_str()), |path| {
                path.rsplit_once('.').map(|(prefix, _)| prefix)
            })
            .find_map(|prefix| names.get(prefix).map(|matching| (prefix, matching))) else {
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
            let new = self.qualified(id, &name.new_package, &name.new)?;
            let new_path = smol_str::format_smolstr!("{new}{}", &import.path[old.len()..]);
            changes.statements.push(import.statement);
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
                changes.remove.push(index);
            } else if name.new_package.is_empty() && !language.is_kotlin() {
                return Err(IN_DEFAULT_PACKAGE);
            } else {
                changes.repath.push((index, new_path));
            }
        }
        Ok(changes)
    }

    /// A use that names a declaration's old package now names its new one.
    /// The import edit already handles any such uses inside imports.
    fn rewrite_qualifiers(
        &self,
        edits: &mut PhysicalEdits,
        rewritten: &RewrittenImports,
    ) -> Result<(), RenameError> {
        let db = self.db;
        for name in self.names.iter().filter(|n| !n.old_package.is_empty()) {
            db.unwind_if_revision_cancelled();
            let callable = name.symbol.as_ref().is_some_and(is_callable);
            for reference in &name.references {
                let Some(source) = db.lookup_file(reference.file) else {
                    continue;
                };
                if callable && !is_kotlin_use(db, source, reference) {
                    continue;
                }
                let Some(qualifier) =
                    package_qualifier(db, source, reference, &name.old_package, callable)
                else {
                    continue;
                };
                let primary = physical_file(db, reference.file);
                let (range, replacement) = if name.new_package.is_empty() {
                    (
                        TextRange::new(qualifier.path.start(), qualifier.dot_end),
                        String::new(),
                    )
                } else {
                    let package =
                        checked_package(db, primary, &self.destinations, &name.new_package)?;
                    (qualifier.path, package.spelling().to_owned())
                };
                let inside = rewritten
                    .get(&primary)
                    .is_some_and(|ranges| ranges.iter().any(|r| r.contains_range(range)));
                if !inside {
                    edits.entry(primary).or_default().push((range, replacement));
                }
            }
        }
        Ok(())
    }

    /// The import path of `name` of `package` as the file `primary` writes it.
    fn qualified(
        &self,
        primary: FileId,
        package: &str,
        name: &str,
    ) -> Result<SmolStr, RenameError> {
        checked_qualified(self.db, primary, &self.destinations, package, name)
    }
}

const IN_DEFAULT_PACKAGE: RenameError = RenameError::NotRenamable {
    reason: "a class of the default package that Java code in another package would use",
};

/// The changes of one import block, each import by its index.
#[derive(Default)]
struct ImportChanges {
    remove: Vec<usize>,
    repath: Vec<(usize, SmolStr)>,
    /// The statements the changes rewrite.
    statements: Vec<TextRange>,
}

impl ImportChanges {
    fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.repath.is_empty()
    }
}

/// Add the import edit of `range` to a file's `edits`, which so far hold its
/// package declaration at most. At a shared anchor, one edit writes the
/// declaration before the imports, with a blank line of the file's `ending`
/// between them.
fn push_import_edit(
    edits: &mut Vec<(TextRange, String)>,
    range: TextRange,
    imports: String,
    ending: &str,
) {
    let Some((package_range, package)) = edits.first_mut().filter(|(package_range, _)| {
        package_range.is_empty() && package_range.start() == range.start()
    }) else {
        edits.push((range, imports));
        return;
    };
    if !imports.is_empty() {
        *package = format!(
            "{}{ending}{ending}{}",
            package.trim_end_matches(['\r', '\n']),
            imports.trim_start_matches(['\r', '\n'])
        );
    }
    *package_range = range;
}

/// A physical source must be able to write the package in all its views.
pub(super) fn checked_package(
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

/// The path of `name` of `package` as `language` writes it.
pub(super) fn qualified(language: Language, package: &str, name: &str) -> SmolStr {
    if package.is_empty() {
        return spelled(language, name).into();
    }
    spelled(language, &format!("{package}.{name}")).into()
}

/// The dotted `path` as `language` writes it.
pub(super) fn spelled(language: Language, path: &str) -> Cow<'_, str> {
    if language.is_kotlin() {
        crate::rename::kotlin_path(path)
    } else {
        Cow::Borrowed(path)
    }
}
