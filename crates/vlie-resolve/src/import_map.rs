// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! FileImportMap — per-file import resolution (Layer 1).
//!
//! Resolves all explicit and star imports in a source file into a `FileImportMap`
//! that is invalidated only when the file's `item_tree` changes (i.e., only when
//! the import list or package declaration changes, not on body edits).

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::queries::item_tree;
use vlie_def::{ImportItem, Name, PackageName, Visibility};
use vlie_salsa::{Db, SourceFile, TypeId};

use crate::types::{ImportTarget, StarImport, StarImportSource};

/// Per-file import resolution result (Layer 1 of name resolution).
///
/// Holds resolved explicit imports and unresolved star import sources.
/// Returned from the `file_import_map` Salsa query and stored in an `Arc`.
///
/// `PartialEq` is the comparison Salsa backdates on, so it must be structural.
/// This type previously carried a count-based proxy equality plus a
/// `salsa::Update` impl that unconditionally reported "changed" to neutralize
/// it — the comment there spelled out the failure the proxy would otherwise
/// cause, an explicit import flipping from `Unresolved` to `Type` without
/// changing `explicit.len()`. Salsa 0.28 removed `Update` and backdates on
/// `PartialEq` directly, so that proxy would have become live. A real derived
/// comparison both fixes it and restores backdating, which the always-changed
/// impl gave up.
///
/// `SalsaValue` marks the map safe to retain across revisions: its
/// database-lifetime data is the interned `TypeId<'db>` its import targets
/// and star imports hold, and every other field is `'static` owned data.
#[derive(PartialEq, salsa::SalsaValue)]
pub struct FileImportMap<'db> {
    /// Explicit imports keyed by simple name (or alias). Multiple targets are
    /// possible when both a type and a static member share the same alias.
    // SAFETY: the derive's structural check cannot clear this map because its
    // key `SmolStr` is a foreign type Salsa does not implement `SalsaValue`
    // for, which the orphan rule keeps this crate from doing. A `SmolStr` is
    // `'static` and owns its bytes inline or behind its own refcount, so a key
    // from an older revision stays valid, `PartialEq::eq` included, in a newer
    // one. The proof below makes the compiler check the map's values, the only
    // database-lifetime data in it.
    #[salsa_value(unsafe(prove(SmallVec<[ImportTarget<'db>; 1]>: salsa::SalsaValue)))]
    pub explicit: FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    /// Star imports (on-demand), in resolution order.  Implicit imports are
    /// appended last (see `append_implicit_imports`).
    pub on_demand: Vec<StarImport<'db>>,
    /// The index in `on_demand` of the first implicit import, which every
    /// written one before it outranks in Kotlin.
    pub first_implicit: usize,
    /// The packages `import module` declarations bring in (JLS 7.5.5), the
    /// implicit `import module java.base;` of a compact source file among
    /// them. A tier of its own, searched after `on_demand`, because a
    /// type-import-on-demand shadows a module import.
    pub module_on_demand: Vec<StarImport<'db>>,
    /// Package of this file, if any.
    pub package: Option<PackageName>,
    /// Source language of this file.
    pub language: Language,
    /// The file this map belongs to, whose module decides which workspace
    /// types a name in it can reach (ADR-0387).
    pub file: vlie_salsa::FileId,
    /// Diagnostics produced while resolving imports (E3001).
    pub diagnostics: Vec<Diagnostic>,
}

impl FileImportMap<'_> {
    /// K06008 for the Kotlin classifier name `name` at `range`, which denotes
    /// several classes or typealiases there. `None` where the file's explicit
    /// imports of the name conflict: K03005 reports that at the import, once
    /// for every use.
    pub fn ambiguous_classifier(&self, name: &str, range: rowan::TextRange) -> Option<Diagnostic> {
        let conflicts = self.explicit.get(name).is_some_and(|bound| {
            (1..bound.len()).any(|at| names_another_classifier(&bound[..at], &bound[at]))
        });
        (!conflicts).then(|| {
            Diagnostic::with_args(
                DiagnosticKind::KOverloadResolutionAmbiguity,
                range,
                [SmolStr::new(name)],
            )
        })
    }
}

/// Build a `FileImportMap` for the given source file.
///
/// Reads the file's `item_tree` for the import list and `workspace_type_index`
/// for explicit import resolution. Invalidated only by `item_tree` changes.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_import_map<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<FileImportMap<'db>> {
    let _stage = vlie_common::stage_spans::stage_span("resolution", "file_import_map", || {
        (file.trace_path(db), None)
    });
    use vlie_common::counters::AnalysisPhase;
    vlie_common::phase_spans::phase_span(AnalysisPhase::Resolution, || {
        crate::counters::IMPORT_MAPS.incr();
        Arc::new(build_file_import_map(db, file))
    })
}

/// File-level name-resolution diagnostics, surfaced as a standalone query for
/// aggregation by `all_diagnostics`.
///
/// Currently these are the import-resolution diagnostics (`E3001`) recorded in
/// [`FileImportMap::diagnostics`]; as resolve-then-flag checks land they are
/// recorded here too. Separated from `file_import_map` so a body-only edit that
/// leaves the import map unchanged does not re-run downstream consumers of the
/// diagnostic stream.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn resolution_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    Arc::from(file_import_map(db, file).diagnostics.clone())
}

/// The Java diagnostics import resolution reports. Each one's check inspects
/// one import declaration, so the import map counts it once per import
/// (REQ-3916).
const JAVA_IMPORT_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::DuplicateSingleTypeImport,
    DiagnosticKind::ImportClashesWithTypeInFile,
    DiagnosticKind::ImportRequiresCanonical,
    DiagnosticKind::InaccessibleType,
    DiagnosticKind::PackageDoesNotExist,
    DiagnosticKind::StaticImportNotFromClassOrInterface,
    DiagnosticKind::UnresolvedImport,
];

/// The Kotlin diagnostics import resolution reports, counted as
/// [`JAVA_IMPORT_CODES`] are. `KOperatorRenamedOnImport` is configurable and
/// counts itself.
const KOTLIN_IMPORT_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::KAmbiguousImport,
    DiagnosticKind::KCannotAllUnderImportFromSingleton,
    DiagnosticKind::KCannotBeImported,
    DiagnosticKind::KConflictingImport,
    DiagnosticKind::KDeserializationError,
    DiagnosticKind::KMissingDependencyClass,
    DiagnosticKind::KPackageCannotBeImported,
    DiagnosticKind::KUnresolvedImport,
];

/// The import at `position` of a file's item tree, where a diagnostic about
/// it reports. Its span is read from the file's parse only when one does.
#[derive(Copy, Clone)]
struct ImportAt<'a, 'db> {
    /// `None` for a hypothetical import list, which has no syntax to point at
    /// and whose diagnostics nobody reads.
    spans: Option<&'a vlie_def::LazyImportSpans<'db>>,
    position: usize,
}

impl ImportAt<'_, '_> {
    /// The whole import declaration.
    fn span(self) -> TextRange {
        self.spans
            .map_or_else(TextRange::default, |spans| spans.get(self.position).span)
    }

    /// Where javac reports about the class a single-type import names.
    fn selected_at(self) -> TextSize {
        self.spans.map_or_else(TextSize::default, |spans| {
            spans.get(self.position).selected_at
        })
    }

    /// Where javac reports about the class the name at `index` of the
    /// import's path selects.
    fn segment(self, index: usize) -> TextSize {
        self.spans.map_or_else(TextSize::default, |spans| {
            let import = spans.get(self.position);
            index
                .checked_sub(1)
                .and_then(|dot| import.selectors.get(dot).copied())
                .unwrap_or(import.span.start())
        })
    }
}

/// An import whose path goes through a class the importing file can't use.
struct HiddenImport {
    /// J04006 at that class.
    diagnostic: Diagnostic,
    /// Whether a single-type import binds the class it names all the same, so
    /// that each use of the name reports on its own: javac recovers the class
    /// it can't use where the import names it, and finds nothing in a member
    /// class it can't use.
    binds: bool,
}

/// The first class of the import path `path` that the importing file can't
/// use, where the path names `class` (JLS 6.6.1, 7.5). javac reads an import
/// from outside every class, so a `private` member class is out of reach even
/// in its own file, and a `protected` one in another package.
///
/// A top-level class that isn't `public` is no class to an import that isn't
/// static: javac reads its name as a package and reports the class selected
/// from it. `None` as well when the path reaches the class through a type
/// that only inherits it, which J03005 reports.
fn inaccessible_import<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    path: &[Name],
    class: TypeId<'db>,
    is_static: bool,
    at: ImportAt<'_, '_>,
) -> Option<HiddenImport> {
    let importing = file.file_id(db);
    let from_package = package_name(db, file);
    let fqn = class.fqn(db);
    let same_package = fqn.package.as_str() == from_package;
    let class_path = &fqn.class_path;
    let canonical = path.len() >= class_path.len()
        && path[path.len() - class_path.len()..]
            .iter()
            .map(Name::as_str)
            .eq(class_path.iter().map(SmolStr::as_str));
    if !canonical || same_package && class_path.len() == 1 {
        return None;
    }
    let view = vlie_def::ClassViewKey::of_file(db, importing);
    let mut enclosing = None;
    for (depth, name) in class_path.iter().enumerate() {
        let current = if depth + 1 == class_path.len() {
            class
        } else {
            match enclosing {
                None => vlie_def::resolve_type_id_from(db, importing, &fqn.package, name.as_str()),
                Some(outer) => vlie_def::declared_nested_type_id_in(db, view, outer, name.as_str()),
            }?
        };
        enclosing = Some(current);
        let access = match vlie_def::type_decl_from(db, importing, current).visibility(db) {
            // kotlinc gives a private top-level class package access.
            Visibility::Private if depth > 0 => "private",
            Visibility::Private | Visibility::PackagePrivate if !same_package => "package-private",
            Visibility::Protected if !same_package => "protected",
            _ => continue,
        };
        let reported = if depth == 0 && !is_static { 1 } else { depth };
        let segment = path.len() - class_path.len() + reported.min(class_path.len() - 1);
        return Some(HiddenImport {
            diagnostic: Diagnostic::with_args(
                DiagnosticKind::InaccessibleType,
                at.span(),
                [name.clone(), SmolStr::new_static(access)],
            )
            .with_reported_at(at.segment(segment)),
            binds: depth == 0 || depth + 1 == class_path.len(),
        });
    }
    None
}

/// Whether the file declares a top-level type named `name`.
fn declares_top_level_type(tree: &vlie_def::ItemTree, name: &str) -> bool {
    tree.items.iter().any(|item| {
        matches!(item, vlie_def::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name))
    })
}

/// Whether `tid` is the file's own top-level type `name`, which the file may
/// import without a clash.
fn is_own_top_level_type(
    db: &dyn Db,
    tree: &vlie_def::ItemTree,
    tid: TypeId<'_>,
    name: &str,
) -> bool {
    let fqn = tid.fqn(db);
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    fqn.package.as_str() == package && fqn.class_path.len() == 1 && fqn.class_path[0] == name
}

/// The import map `file` would have if its import declarations were
/// `imports`, which a rewrite of the import block compares with the current
/// one before it changes what a name means. The map's
/// [`FileImportMap::diagnostics`] are empty and building it counts no import
/// checks.
pub fn import_map_with<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    imports: &[ImportItem],
) -> FileImportMap<'db> {
    let tree = item_tree(db, file);
    let mut map = build_import_map(db, file, tree, imports, None);
    // They would describe declarations no source holds.
    map.diagnostics.clear();
    map
}

fn build_file_import_map<'db>(db: &'db dyn Db, file: SourceFile) -> FileImportMap<'db> {
    let tree = item_tree(db, file);
    // Read from the parse only when an import reports, so a stored tree
    // whose imports resolve leaves the file unparsed (REQ-9895).
    let spans = vlie_def::LazyImportSpans::new(db, file);
    build_import_map(db, file, tree, &tree.imports, Some(&spans))
}

/// The map of `imports` in `file`, whose tree is `tree`. With `spans`, it
/// is the file's own map, which reports diagnostics and counts its checks.
fn build_import_map<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    tree: &vlie_def::ItemTree,
    imports: &[ImportItem],
    spans: Option<&vlie_def::LazyImportSpans<'db>>,
) -> FileImportMap<'db> {
    let language = file.language(db);
    let index = vlie_def::ScopedTypeIndex::new(db, file.file_id(db));

    let mut explicit: FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>> = FxHashMap::default();
    let mut on_demand: Vec<StarImport<'db>> = Vec::new();
    let mut module_on_demand: Vec<StarImport<'db>> = Vec::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    // The types each simple name's single-type imports bind, apart from the
    // member types single-static imports bring into `explicit`, because only
    // a single-type import makes a later static import of another type clash.
    let mut single_type_imports: FxHashMap<SmolStr, SmallVec<[TypeId<'db>; 1]>> =
        FxHashMap::default();

    let codes = if is_kotlin(language) {
        KOTLIN_IMPORT_CODES
    } else {
        JAVA_IMPORT_CODES
    };
    if spans.is_some() {
        vlie_common::counters::record_stage(codes, imports.len() as u64);
    }
    // K03006 mirrors a kotlinc warning, so configuration can turn its check
    // off, and then it inspects no import (REQ-3915).
    let operator_renames = spans.is_some()
        && is_kotlin(language)
        && vlie_salsa::check_enabled(
            db,
            file.file_id(db),
            DiagnosticKind::KOperatorRenamedOnImport,
        );

    for (position, import) in imports.iter().enumerate() {
        let at = ImportAt { spans, position };
        match import {
            ImportItem::Named { path, alias } => {
                let key = alias
                    .as_ref()
                    .map(|a| SmolStr::new(a.as_str()))
                    .unwrap_or_else(|| {
                        path.last()
                            .map(|n| SmolStr::new(n.as_str()))
                            .unwrap_or_default()
                    });
                if is_kotlin(language) {
                    if operator_renames {
                        vlie_common::counters::record_check(
                            DiagnosticKind::KOperatorRenamedOnImport,
                        );
                        diagnostics.extend(operator_renamed_on_import(path, alias.as_ref(), at));
                    }
                    resolve_kotlin_named_import(
                        db,
                        path,
                        &key,
                        at,
                        &index,
                        &mut explicit,
                        &mut diagnostics,
                    );
                    continue;
                }
                let mut target =
                    resolve_import_path(db, path, at, &index, file.file_id(db), &mut diagnostics);
                if let ImportTarget::Type(imported) = target
                    && let Some(hidden) = inaccessible_import(db, file, path, imported, false, at)
                {
                    diagnostics.push(hidden.diagnostic);
                    if !hidden.binds {
                        target = ImportTarget::Unresolved;
                    }
                }
                // JLS 7.5.1: a type the file declares at top level can't be
                // shadowed by a single-type import of another of its name.
                if let ImportTarget::Type(new_id) = target
                    && declares_top_level_type(tree, &key)
                    && !is_own_top_level_type(db, tree, new_id, &key)
                {
                    diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::ImportClashesWithTypeInFile,
                        at.span(),
                        [key.clone()],
                    ));
                }
                let slot = explicit.entry(key.clone()).or_default();
                if let ImportTarget::Type(new_id) = target {
                    let clash = slot.iter().any(|existing| {
                        matches!(existing, ImportTarget::Type(ex_id) if *ex_id != new_id)
                    });
                    if clash {
                        diagnostics.push(Diagnostic::with_args(
                            DiagnosticKind::DuplicateSingleTypeImport,
                            at.span(),
                            [key.clone()],
                        ));
                    }
                    single_type_imports
                        .entry(key.clone())
                        .or_default()
                        .push(new_id);
                }
                slot.push(target);
            }
            ImportItem::Star { path } => {
                let named = star_path(db, language, path, &index);
                if language == Language::Java {
                    report_uncompletable_owner(
                        db,
                        path,
                        path.len(),
                        at,
                        &index,
                        file.file_id(db),
                        &mut diagnostics,
                    );
                }
                let hidden = match named {
                    StarPath::Type {
                        owner,
                        noncanonical: false,
                    } if language == Language::Java => {
                        inaccessible_import(db, file, path, owner, false, at)
                            .map(|hidden| (owner, hidden.diagnostic))
                    }
                    _ => None,
                };
                if let Some((owner, hidden)) = hidden {
                    // J03002: javac finds no package of the name of a
                    // top-level class it can't use. Neither error leaves
                    // anything to import from.
                    diagnostics.push(if owner.fqn(db).class_path.len() == 1 {
                        Diagnostic::with_args(
                            DiagnosticKind::PackageDoesNotExist,
                            at.span(),
                            [SmolStr::new(dotted(path))],
                        )
                    } else {
                        hidden
                    });
                    continue;
                }
                match named {
                    // K03004: a singleton's members must be imported
                    // individually.
                    StarPath::Singleton => {
                        let name = path
                            .last()
                            .map(|n| SmolStr::new(n.as_str()))
                            .unwrap_or_default();
                        diagnostics.push(Diagnostic::with_args(
                            DiagnosticKind::KCannotAllUnderImportFromSingleton,
                            at.span(),
                            [name],
                        ));
                    }
                    StarPath::Type {
                        owner,
                        noncanonical: true,
                    } => push_requires_canonical(db, owner, at, &mut diagnostics),
                    StarPath::Missing if language == Language::Java => {
                        // J03001: a type javac finds no member type of the
                        // last name in (`cant.resolve.location`). J03002:
                        // neither a real package nor a resolvable type.
                        let kind = if prefix_names_type(db, path, &index, file.file_id(db)) {
                            DiagnosticKind::UnresolvedImport
                        } else {
                            DiagnosticKind::PackageDoesNotExist
                        };
                        diagnostics.push(Diagnostic::with_args(
                            kind,
                            at.span(),
                            [SmolStr::new(dotted(path))],
                        ));
                    }
                    StarPath::Package | StarPath::Type { .. } | StarPath::Missing => {}
                }
                on_demand.extend(named.import(path));
            }
            ImportItem::StaticNamed {
                path,
                member,
                alias,
            } => {
                let key = alias
                    .as_ref()
                    .map(|a| SmolStr::new(a.as_str()))
                    .unwrap_or_else(|| SmolStr::new(member.as_str()));
                let targets =
                    resolve_static_member(db, file, path, member, at, &index, &mut diagnostics);
                // JLS 7.5.1: a member type this import brings in clashes with
                // a different type a single-type import binds to the name.
                // Two single-static imports of one name never clash, whether
                // they import fields, methods or member types: both stay in
                // scope, and only a use of the name can be ambiguous (J06003),
                // which is why every target is kept.
                let clash = targets.iter().any(|target| {
                    matches!(target, ImportTarget::Type(new_id)
                        if single_type_imports
                            .get(&key)
                            .is_some_and(|bound| bound.iter().any(|id| id != new_id)))
                });
                if clash {
                    diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::DuplicateSingleTypeImport,
                        at.span(),
                        [key.clone()],
                    ));
                }
                let slot = explicit.entry(key).or_default();
                if targets.is_empty() {
                    slot.push(ImportTarget::Unresolved);
                } else {
                    slot.extend(targets);
                }
            }
            ImportItem::StaticStar { path } => {
                // `import static p.*;` on a class javac can't complete
                // imports nothing, which it reports once.
                if language == Language::Java
                    && report_uncompletable_owner(
                        db,
                        path,
                        path.len(),
                        at,
                        &index,
                        file.file_id(db),
                        &mut diagnostics,
                    )
                {
                    continue;
                }
                let resolved = static_star_owner(db, language, path, &index);
                if let Some((type_id, noncanonical)) = resolved {
                    if noncanonical && language == Language::Java {
                        push_requires_canonical(db, type_id, at, &mut diagnostics);
                    } else if language == Language::Java
                        && let Some(hidden) = inaccessible_import(db, file, path, type_id, true, at)
                    {
                        diagnostics.push(hidden.diagnostic);
                        continue;
                    }
                    on_demand.push(StarImport {
                        source: StarImportSource::Static(type_id),
                    });
                } else if language == Language::Java {
                    // J03006: `import static p.*` whose owner is not a type. If
                    // that owner path is a package, the static import is illegal;
                    // if it is nothing at all, it is a plain unresolved import.
                    let owner = dotted(path);
                    if !owner.is_empty() && vlie_def::package_exists(db, &owner) {
                        diagnostics.push(Diagnostic::with_args(
                            DiagnosticKind::StaticImportNotFromClassOrInterface,
                            at.span(),
                            [SmolStr::new(&owner)],
                        ));
                    }
                }
                // No diagnostic for unresolved static star imports — they are
                // often from classpath types not yet in the workspace index.
            }
            ImportItem::Module { name, .. } => {
                // `import module M;` (JEP 511) brings in every package M
                // exports to the importing module (including transitive
                // requirements) across workspace, classpath, and JDK modules.
                // Module existence and readability (`J25011`, `J25012`,
                // `J25045`) are reported by `module_diagnostics`.
                let module = dotted(name);
                push_module_packages(db, file.file_id(db), &module, &mut module_on_demand);
            }
        }
    }

    // JLS 7.3: a compact compilation unit imports `java.base` on demand.
    if language == Language::Java && is_compact_unit(tree) {
        push_module_packages(db, file.file_id(db), "java.base", &mut module_on_demand);
    }

    let first_implicit = on_demand.len();
    append_implicit_imports(
        language,
        vlie_salsa::target_platform_of(db, file.file_id(db)),
        &mut on_demand,
    );

    FileImportMap {
        explicit,
        on_demand,
        first_implicit,
        module_on_demand,
        package: tree.package.clone(),
        language,
        file: file.file_id(db),
        diagnostics,
    }
}

/// Whether `tree` is a compact compilation unit, whose class is implicit
/// (JLS 7.3).
pub(crate) fn is_compact_unit(tree: &vlie_def::ItemTree) -> bool {
    tree.items.iter().any(|item| {
        matches!(item, vlie_def::Item::Class(class)
            if class.modifiers.contains(vlie_def::Modifiers::IMPLICIT))
    })
}

/// What the path of an on-demand import names.
#[derive(Copy, Clone)]
pub(crate) enum StarPath<'db> {
    /// A package, whose top-level types it brings in.
    Package,
    /// A Kotlin object, from which it can bring in nothing.
    Singleton,
    /// A type, whose member types it brings in (JLS 7.5.2), and in Kotlin a
    /// Java class's static members too. `noncanonical` when the path reaches
    /// it through a type that only inherits it.
    Type {
        owner: TypeId<'db>,
        noncanonical: bool,
    },
    /// Nothing known, which stands for a package without declarations.
    Missing,
}

impl<'db> StarPath<'db> {
    /// The on-demand import of `path`, which names `self`.
    pub(crate) fn import(self, path: &[Name]) -> Option<StarImport<'db>> {
        let source = match self {
            Self::Singleton => return None,
            Self::Type { owner, .. } => StarImportSource::Type(owner),
            Self::Package | Self::Missing => {
                StarImportSource::Package(PackageName(path.iter().cloned().collect()))
            }
        };
        Some(StarImport { source })
    }
}

/// What the on-demand import of `path` names in the file `index` reads for.
/// A package comes before a type of the same dotted name, except that a
/// Kotlin object is refused first.
pub(crate) fn star_path<'db>(
    db: &'db dyn Db,
    language: Language,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> StarPath<'db> {
    let kotlin = is_kotlin(language);
    if kotlin
        && let Some(owner) = resolve_type_path(db, path, index)
        && is_object_decl(db, owner)
    {
        return StarPath::Singleton;
    }
    let package = dotted(path);
    if package.is_empty() || vlie_def::package_exists(db, &package) {
        return StarPath::Package;
    }
    static_star_owner(db, language, path, index).map_or(
        StarPath::Missing,
        |(owner, noncanonical)| StarPath::Type {
            owner,
            noncanonical: noncanonical && !kotlin,
        },
    )
}

/// The type `path` names in an on-demand import of its members, a nested one
/// included (`import static a.b.Outer.Inner.*`), with whether the path
/// reaches it through a type that only inherits it.
pub(crate) fn static_star_owner<'db>(
    db: &'db dyn Db,
    language: Language,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> Option<(TypeId<'db>, bool)> {
    if is_kotlin(language) {
        resolve_type_path(db, path, index)
            .map(|owner| (owner, false))
            .or_else(|| resolve_nested_type_path(db, path, index.from()))
    } else {
        resolve_java_import_owner(db, path, index, index.from())
    }
}

/// The class a Kotlin import of `path` brings in, as
/// [`resolve_kotlin_named_import`] finds it: one of the package before the
/// last name, or one nested in the class before it. A typealias of the
/// package takes the name first and is no class.
pub(crate) fn kotlin_import_class<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> Option<TypeId<'db>> {
    if let Some(class) = resolve_type_path(db, path, index) {
        return Some(class);
    }
    let (last, owner) = path.split_last()?;
    if vlie_def::package_type_alias(db, index.from(), &dotted(owner), last.as_str()).is_some() {
        return None;
    }
    let (owner, _) = static_star_owner(db, Language::Kotlin, owner, index)?;
    let view = vlie_def::ClassViewKey::of_file(db, index.from());
    vlie_def::declared_nested_type_id_in(db, view, owner, last.as_str())
}

/// Resolve a dotted import path like `["com", "example", "Foo"]` to an `ImportTarget`.
///
/// Treats `path[..n-1]` as the package and `path[n-1]` as the type name. Emits
/// `E3001` if no type is found in the workspace index.
/// Join an import path's segments into a dotted package/type string.
fn dotted(path: &[Name]) -> String {
    path.iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

fn resolve_import_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    index: &vlie_def::ScopedTypeIndex<'db>,
    importing: vlie_salsa::FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> ImportTarget<'db> {
    if path.is_empty() {
        return ImportTarget::Unresolved;
    }
    let name = path.last().expect("non-empty path").as_str();
    let package = path[..path.len() - 1]
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".");

    // A class that only encloses the imported one, which javac can't
    // complete, is the import's one fault.
    if report_uncompletable_owner(db, path, path.len() - 1, at, index, importing, diagnostics) {
        return resolve_java_import_owner(db, path, index, importing)
            .map_or(ImportTarget::Unresolved, |(tid, _)| ImportTarget::Type(tid));
    }

    let hits = index.lookup(&package, name);
    match hits.as_slice() {
        [] => {
            // Not a source type — try the classpath (JDK / dependency JARs).
            if let Some(tid) = vlie_def::classpath_type_id_from(db, index.from(), &package, name) {
                report_uncompletable_import(db, tid, path, at, importing, diagnostics);
                return ImportTarget::Type(tid);
            }
            // A nested-type import (`a.b.Outer.Inner`) — the last segment is not a
            // top-level type in `a.b.Outer`; re-interpret the tail as a nested
            // chain rooted at a top-level type. Also where J03005 is decided.
            if let Some(target) = resolve_nested_import(db, path, at, importing, diagnostics) {
                return target;
            }
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::UnresolvedImport,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
            ImportTarget::Unresolved
        }
        [single] => ImportTarget::Type(*single),
        // Multiple hits — ambiguous; store the first, caller can check
        [first, ..] => ImportTarget::Type(*first),
    }
}

/// Re-interpret a dotted import path as `package + top-level type + nested chain`
/// when the plain `package.Type` split failed to resolve.
///
/// Finds the shortest prefix that names a top-level type, then walks each
/// remaining segment as a nested type ([`crate::resolve_nested_type_in`]). If any
/// segment is reached through a subtype that merely *inherits* it — and that
/// subtype is a **source** type, where declared-vs-inherited is reliable — the
/// written name is non-canonical: emit `J03005` with the canonical FQN. The
/// import still binds to the (canonical) type so uses resolve. Returns `None`
/// when no nested interpretation resolves.
fn resolve_nested_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    importing: vlie_salsa::FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ImportTarget<'db>> {
    let (current, noncanonical) = walk_nested_type_path(db, path, importing, true)?;
    if noncanonical {
        push_requires_canonical(db, current, at, diagnostics);
    }
    report_uncompletable_import(db, current, path, at, importing, diagnostics);
    Some(ImportTarget::Type(current))
}

/// The first of the `len` prefixes of a qualified name that names a class
/// file type javac can't complete, as its length, where `resolve` names the
/// type a prefix of that length names, if any. javac reads a qualified name
/// left to right and reports `cant.access` at that class, and nothing else
/// about the name.
pub fn uncompletable_prefix<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    len: usize,
    mut resolve: impl FnMut(usize) -> Option<TypeId<'db>>,
) -> Option<usize> {
    (1..=len).find(|&end| {
        resolve(end).is_some_and(|tid| {
            matches!(tid.origin(db), vlie_salsa::DeclOrigin::Bytecode)
                && vlie_def::classpath_class_unloadable(db, from, tid)
        })
    })
}

/// J04005 for a Java import that names, within its first `len` names, a class
/// whose class file javac can't load: javac completes each while it reads the
/// import. Reported at the `.` that selects that class's name.
fn report_uncompletable_owner<'db>(
    db: &'db dyn Db,
    path: &[Name],
    len: usize,
    at: ImportAt<'_, '_>,
    index: &vlie_def::ScopedTypeIndex<'db>,
    importing: vlie_salsa::FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    // A top-level class of the unnamed package can't be imported.
    let found = uncompletable_prefix(db, importing, len, |end| {
        (end > 1)
            .then(|| resolve_java_import_owner(db, &path[..end], index, importing))
            .flatten()
            .map(|(tid, _)| tid)
    });
    let Some(end) = found else {
        return false;
    };
    diagnostics.push(
        Diagnostic::new(DiagnosticKind::CannotAccessClassFile, at.span())
            .with_reported_at(at.segment(end - 1)),
    );
    true
}

/// javac's `TypeEnter` completes a single-type import's class, so a class
/// whose class file it can't load is J04005 at the import, and one it keeps
/// but rejects, such as a version it doesn't read, J06009 there as at each
/// use. javac reports either at the `.` that selects the class's name.
fn report_uncompletable_import<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    path: &[Name],
    at: ImportAt<'_, '_>,
    importing: vlie_salsa::FileId,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if vlie_def::classpath_class_unloadable(db, importing, tid) {
        diagnostics.push(
            Diagnostic::new(DiagnosticKind::CannotAccessClassFile, at.span())
                .with_reported_at(at.selected_at()),
        );
    } else if let Some(reason) = vlie_def::class_file_unreadable(db, tid, importing) {
        diagnostics.push(
            Diagnostic::with_args(
                DiagnosticKind::ClassFileUnreadable,
                at.span(),
                [SmolStr::new(dotted(path)), reason],
            )
            .with_reported_at(at.selected_at()),
        );
    }
}

/// J03006 for a static import of a name from `owner`.
fn static_import_not_from_class(owner: &[Name], at: ImportAt<'_, '_>) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::StaticImportNotFromClassOrInterface,
        at.span(),
        [SmolStr::new(dotted(owner))],
    )
}

/// J03005 for an import whose qualified name reaches `type_id` through a
/// type that only inherits it, naming the canonical name javac asks for
/// (`Check.checkCanonical`).
fn push_requires_canonical(
    db: &dyn Db,
    type_id: TypeId<'_>,
    at: ImportAt<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::ImportRequiresCanonical,
        at.span(),
        [SmolStr::new(canonical_fqn_string(db, type_id))],
    ));
}

/// Re-interpret a dotted path as `package + top-level type + nested chain`,
/// walking each remaining segment as a nested type
/// ([`crate::resolve_nested_type_in`]). Returns the resolved `TypeId` plus
/// whether the path reached it through an *inherited* (non-canonical) member
/// of a source supertype, mirroring [`resolve_nested_import`]'s own
/// canonical-name check — shared so [`resolve_static_member`] can resolve a
/// static import whose owner is itself a nested type
/// (`import static a.b.Outer.Inner.CONST`), not just a top-level one. Also
/// reused by [`super::receivers::resolve_type_ref_to_id`] for a qualified
/// `Outer.Inner` value-position type reference (`new Outer.Inner()`), which
/// otherwise only tries `Outer` as a *package* name.
/// The top-level type is the one `from`'s module and compilation see, so a
/// file of guava's `android/` reactor reaches its own copy of a class the
/// main reactor declares too (ADR-0387).
pub(crate) fn resolve_nested_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    from: vlie_salsa::FileId,
) -> Option<(TypeId<'db>, bool)> {
    walk_nested_type_path(db, path, from, false)
}

/// An import's owner path in a Java file: a package and a top-level type, or
/// a nested chain as [`walk_nested_type_path`] reads it from `importing`,
/// with whether the chain is non-canonical.
pub(crate) fn resolve_java_import_owner<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
    importing: vlie_salsa::FileId,
) -> Option<(TypeId<'db>, bool)> {
    resolve_type_path(db, path, index)
        .map(|type_id| (type_id, false))
        .or_else(|| walk_nested_type_path(db, path, importing, true))
}

/// Whether a proper prefix of `path` names a type, so a name after it that
/// resolves to nothing is a member javac can't find in that type
/// (`cant.resolve.location`) and not a package that doesn't exist.
fn prefix_names_type<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
    importing: vlie_salsa::FileId,
) -> bool {
    (1..path.len())
        .any(|len| resolve_java_import_owner(db, &path[..len], index, importing).is_some())
}

/// [`resolve_nested_type_path`] as the file `from` sees it, read for an
/// import of that file when `import` is set. javac resolves a file's imports while it completes the
/// first class the file declares, before any class of the file has its
/// supertypes (`TypeEnter.ImportsPhase` runs ahead of `HierarchyPhase`), so a
/// member type the import reaches only through the supertypes of a class
/// declared in that same file isn't found there. A class of another file
/// completes before the importing one when javac reads that file first, and
/// Vlie reads every other file as completed.
fn walk_nested_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    from: vlie_salsa::FileId,
    import: bool,
) -> Option<(TypeId<'db>, bool)> {
    // A class header resolves its imports through this walk, and a header
    // never reads a JVM projection, which reads headers itself.
    let view = vlie_def::ClassViewKey::of_file(db, from).declared();
    let importing = import.then_some(from);
    let first = usize::from(!import && !sees_unnamed_package(db, from));
    for split in first..path.len().saturating_sub(1) {
        let pkg = dotted(&path[..split]);
        let top_name = path[split].as_str();
        let Some(mut current) = vlie_def::resolve_type_id_from(db, from, &pkg, top_name) else {
            continue;
        };

        let mut noncanonical = false;
        let mut resolved = true;
        for seg in &path[split + 1..] {
            match crate::resolve_nested_type_in(db, view, current, seg.as_str()) {
                vlie_def::NestedLookup::Declared(child) => current = child,
                vlie_def::NestedLookup::Inherited { .. }
                    if importing.is_some_and(|file| {
                        current.origin(db) == vlie_salsa::DeclOrigin::Source(file)
                    }) =>
                {
                    resolved = false;
                    break;
                }
                vlie_def::NestedLookup::Inherited { type_id, .. } => {
                    // The path names the member type through a type that only
                    // inherits it when the type found isn't nested in that
                    // type, which its own name tells for a class file too.
                    let outer = current.fqn(db);
                    let found = type_id.fqn(db);
                    if found.package != outer.package
                        || found.class_path.split_last().map(|(_, o)| o)
                            != Some(&outer.class_path[..])
                    {
                        noncanonical = true;
                    }
                    current = type_id;
                }
                vlie_def::NestedLookup::Absent => {
                    resolved = false;
                    break;
                }
            }
        }
        if !resolved {
            continue;
        }
        return Some((current, noncanonical));
    }
    None
}

/// Whether a name in `file` can start with a top-level type of the unnamed
/// package: a Java file of a named package sees none of them (JLS 7.4.2),
/// and Kotlin code sees them from any package.
fn sees_unnamed_package(db: &dyn Db, file: vlie_salsa::FileId) -> bool {
    db.lookup_file(file).is_none_or(|source| {
        source.language(db) != Language::Java
            || vlie_def::queries::file_header(db, source).package.is_none()
    })
}

/// Render a resolved `TypeId`'s canonical dotted name (`pkg.Outer.Inner`).
fn canonical_fqn_string<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> String {
    let fqn = type_id.fqn(db);
    let path = fqn
        .class_path
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    if fqn.package.is_empty() {
        path
    } else {
        format!("{}.{}", fqn.package, path)
    }
}

/// Resolve the class part of a static import (`import static pkg.Cls.member`).
///
/// Returns one `ImportTarget::Member` per static member named `member` that the
/// resolved owner declares or inherits — a static single-import of an
/// overloaded method (`import static Foo.bar;` where `Foo` declares several
/// `bar` overloads) must bring every overload into scope as a call candidate,
/// not just whichever one happens to be declared first. Empty when
/// unresolved.
fn resolve_static_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class_path: &[Name],
    member: &Name,
    at: ImportAt<'_, '_>,
    index: &vlie_def::ScopedTypeIndex<'db>,
    diagnostics: &mut Vec<Diagnostic>,
) -> SmallVec<[ImportTarget<'db>; 1]> {
    let from_file = file.file_id(db);
    // A static import's owner may itself be a nested type
    // (`import static a.b.Outer.Inner.CONST`), which the plain
    // package+top-level-type split in `resolve_type_path` cannot see — fall
    // back to the same nested-chain walk `resolve_nested_import` uses for
    // ordinary type imports.
    // javac reports a static import whose owner it can't complete as it
    // reports one whose owner is no class.
    if report_uncompletable_owner(
        db,
        class_path,
        class_path.len(),
        at,
        index,
        from_file,
        diagnostics,
    ) {
        diagnostics.push(static_import_not_from_class(class_path, at));
        return SmallVec::new();
    }
    let owner = resolve_java_import_owner(db, class_path, index, from_file);
    let hidden = match owner {
        Some((tid, false)) => inaccessible_import(db, file, class_path, tid, true, at),
        _ => None,
    };
    let type_id = match owner {
        Some((tid, noncanonical)) if hidden.is_none() => {
            if noncanonical {
                push_requires_canonical(db, tid, at, diagnostics);
            }
            tid
        }
        _ => {
            // The owner names no class or interface the file can use, the
            // one a static import must name (JLS 7.5.3). javac reports that
            // beside the name it can't resolve or use, both for this one
            // fault.
            diagnostics.push(static_import_not_from_class(class_path, at));
            diagnostics.extend(hidden.map(|hidden| hidden.diagnostic));
            return SmallVec::new();
        }
    };

    // JLS §7.5.3: a single-static-import names *every* static member of the
    // type with that simple name — the whole overload set, inherited members
    // included, and a member is inherited unless one the type declares or
    // inherits nearer hides it by signature (JLS 8.4.8). That is the member
    // set a static-import-on-demand reads at its use site, so both come from
    // one closure. Access to a field or method is left to the use, which
    // reports an inaccessible member as such.
    let mut targets: SmallVec<[ImportTarget<'db>; 1]> =
        crate::resolve::members_over_type_closure_keyed(
            db,
            type_id,
            member.as_str(),
            from_file,
            false,
            crate::resolve::ParamKeys::Written,
        )
        .into_iter()
        .filter(|resolved| crate::resolve::is_static_imported_member(db, from_file, resolved))
        .filter_map(|resolved| match resolved {
            crate::ResolvedName::Member {
                owner,
                member_index,
            } => Some(ImportTarget::Member {
                owner,
                member_index,
            }),
            _ => None,
        })
        .collect();

    // A member type is a static member too (JLS 8.5.1), so the same import
    // brings a member type of the name into scope beside the fields and
    // methods: `import static io.vavr.API.Match;` imports both the method
    // `Match` and the class `API.Match`, as javac's
    // `TypeEnter.importNamedStatic` does. It imports one the whole package
    // can use alone, and finds no other (`Check.importAccessible`).
    let member_type = match crate::resolve_nested_type_in(
        db,
        vlie_def::ClassViewKey::of_file(db, from_file),
        type_id,
        member.as_str(),
    ) {
        vlie_def::NestedLookup::Declared(nested) => Some(nested),
        vlie_def::NestedLookup::Inherited { type_id, .. } => Some(type_id),
        vlie_def::NestedLookup::Absent => None,
    };
    targets.extend(
        member_type
            .filter(|&nested| {
                match vlie_def::type_decl_from(db, from_file, nested).visibility(db) {
                    Visibility::Private => false,
                    Visibility::PackagePrivate | Visibility::Protected => {
                        nested.fqn(db).package.as_str() == package_name(db, file)
                    }
                    Visibility::Public | Visibility::Internal => true,
                }
            })
            .map(ImportTarget::Type),
    );
    // No static member of the name: javac's `cant.resolve.location`, when the
    // owner's declaration could be read to know.
    if targets.is_empty()
        && vlie_def::type_decl_from(db, from_file, type_id).kind(db) != vlie_def::DeclKind::Error
    {
        let full_path = format!("{}.{}", dotted(class_path), member.as_str());
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::UnresolvedImport,
            at.span(),
            [SmolStr::new(full_path)],
        ));
    }
    targets
}

/// The dotted name of the package `file` declares, empty for none.
fn package_name(db: &dyn Db, file: SourceFile) -> String {
    item_tree(db, file)
        .package
        .as_ref()
        .map(|p| dotted(p.segments()))
        .unwrap_or_default()
}

/// Resolve `path` as a dotted class path and return its `TypeId` if found,
/// consulting workspace source types first and then the classpath lazily.
/// Returns true for the Kotlin source/script languages.
fn is_kotlin(language: Language) -> bool {
    matches!(language, Language::Kotlin | Language::KotlinScript)
}

/// Returns true when `type_id` is an `object` or `companion object` declaration.
fn is_object_decl<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> bool {
    matches!(
        vlie_def::type_decl(db, type_id).kind(db),
        vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
    )
}

/// Returns the member index of a member named `member` on `type_id`, if any.
/// Every member of `type_id` named `member`, in declaration order.
///
/// An overload set is one importable name, so a named import has to carry all
/// of them or overload resolution has nothing to choose between.
///
/// Returns each match's own `member_index` (its raw position among the owner's
/// declared members) rather than its position in `members()`'s returned list —
/// the two diverge whenever a nested type or type alias precedes the match,
/// since `members()` omits those kinds.
fn find_members<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    type_id: TypeId<'db>,
    member: &str,
) -> Vec<u32> {
    let language = db
        .lookup_file(from)
        .map_or(Language::Java, |file| file.language(db));
    vlie_def::type_decl_from(db, from, type_id)
        .members_named_in(db, language, &vlie_def::Name::new(member))
        .iter()
        .map(|m| m.member_index)
        .collect()
}

/// Kotlin operator-convention function names that participate in the
/// operator-renamed-on-import rule ([`DiagnosticKind::KOperatorRenamedOnImport`]).
fn is_operator_name(name: &str) -> bool {
    use crate::ConventionName as C;
    matches!(
        C::from_name(name),
        Some(
            C::Plus
                | C::Minus
                | C::Times
                | C::Div
                | C::Rem
                | C::Mod
                | C::RangeTo
                | C::RangeUntil
                | C::Contains
                | C::Get
                | C::Set
                | C::Invoke
                | C::PlusAssign
                | C::MinusAssign
                | C::TimesAssign
                | C::DivAssign
                | C::RemAssign
                | C::Inc
                | C::Dec
                | C::UnaryPlus
                | C::UnaryMinus
                | C::Not
                | C::CompareTo
                | C::Iterator
                | C::Next
                | C::HasNext
        )
    )
}

/// K03006: `import … op as op2` renames one operator convention to another.
/// This is a purely name-based check, independent of whether the target
/// resolves.
fn operator_renamed_on_import(
    path: &[Name],
    alias: Option<&Name>,
    at: ImportAt<'_, '_>,
) -> Option<Diagnostic> {
    let last = path.last().map(|n| n.as_str()).unwrap_or_default();
    let alias = alias?;
    (is_operator_name(last) && is_operator_name(alias.as_str()) && last != alias.as_str())
        .then(|| Diagnostic::new(DiagnosticKind::KOperatorRenamedOnImport, at.span()))
}

/// Resolve a Kotlin explicit import (`import a.b.C`, `import a.b.C as D`,
/// `import a.b.member`, `import a.b.op as op2`) and record its diagnostics.
///
/// A name brings in everything it names: the class and the functions of the
/// package that share it, as `kotlinx.coroutines.Job` is both an interface
/// and the function that makes one, or the nested class and the members of
/// the class the path goes through.
///
/// Emits a resolved type/member (with a [`DiagnosticKind::KConflictingImport`]
/// check), or one of [`DiagnosticKind::KCannotBeImported`],
/// [`DiagnosticKind::KPackageCannotBeImported`],
/// [`DiagnosticKind::KUnresolvedImport`].
fn resolve_kotlin_named_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    key: &SmolStr,
    at: ImportAt<'_, '_>,
    index: &vlie_def::ScopedTypeIndex<'db>,
    explicit: &mut FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some((last, owner_path)) = path.split_last() else {
        return;
    };
    let last = last.as_str();

    // 1. A whole type: `import a.b.C`.
    let owner_package = dotted(owner_path);
    let source_matches = index.lookup(&owner_package, last);
    if source_matches.len() >= 2 {
        // K03007: more than one source type shares this package and simple
        // name. Kotlin has no cross-file duplicate-classifier check (unlike
        // Java's `DuplicateClass`), so this is the only place the condition
        // is ever flagged. Still bind to the first match for recovery.
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAmbiguousImport,
            at.span(),
            [SmolStr::new(dotted(path))],
        ));
    }
    let type_id = source_matches.first().copied().or_else(|| {
        // Not a source type — try the classpath. K06013/K06014: the class
        // is indexed there but either its own bytes fail to load, or its
        // declared superclass/interface is itself missing. A named import
        // forces the load, so check here; still bind the type for recovery.
        let tid = vlie_def::classpath_type_id_from(db, index.from(), &owner_package, last)?;
        if vlie_def::classpath_class_unloadable(db, index.from(), tid) {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KDeserializationError,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
        } else if let Some(missing_dep) =
            vlie_def::classpath_class_missing_dependency(db, index.from(), tid)
        {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KMissingDependencyClass,
                at.span(),
                [missing_dep, SmolStr::new(dotted(path))],
            ));
        }
        Some(tid)
    });
    if let Some(type_id) = type_id {
        bind_kotlin_import(
            explicit,
            key,
            vec![ImportTarget::Type(type_id)],
            at,
            diagnostics,
        );
    }
    let alias = (type_id.is_none() && path.len() >= 2)
        .then(|| vlie_def::package_type_alias(db, index.from(), &owner_package, last))
        .flatten();
    if let Some(alias) = alias {
        bind_kotlin_import(
            explicit,
            key,
            vec![ImportTarget::TypeAlias(alias)],
            at,
            diagnostics,
        );
    }

    // 2. The top-level functions and properties of the package. A class file
    // holds them in a facade class Kotlin source never names, so they take a
    // lookup by package (`classpath_package_members`), as do the ones in
    // Kotlin source, members of their file's facade (ADR-0453). A file
    // imports only what its compilation sees: a common source set can't
    // import what only a source set refining it declares.
    let source = if path.len() >= 2 {
        vlie_def::source_package_members(db, index.from(), &owner_package, last)
    } else {
        Vec::new()
    };
    // K04002: every declaration the import names is private to another file
    // (REQ-2527) or internal to a module this one is no friend of. The import
    // still binds them, so each use reports the same access and navigation
    // keeps the declaration.
    let hidden_by = |visibility, file| match visibility {
        vlie_def::Visibility::Private => {
            (!vlie_salsa::same_declaring_file(db, file, index.from())).then_some("private")
        }
        vlie_def::Visibility::Internal => {
            (!vlie_salsa::can_read_internal(db, index.from(), file)).then_some("internal")
        }
        _ => None,
    };
    let hidden = match type_id.map(|class| (class, class.origin(db))) {
        Some((class, vlie_salsa::DeclOrigin::Source(file))) => {
            hidden_by(vlie_def::type_decl(db, class).visibility(db), file).map(|word| (word, file))
        }
        Some(_) => None,
        None if alias.is_some() => None,
        None => source
            .first()
            .and_then(|first| Some((hidden_by(first.visibility, first.file)?, first.file))),
    };
    if let Some((word, file)) = hidden
        && source
            .iter()
            .all(|member| hidden_by(member.visibility, member.file).is_some())
    {
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KInvisibleReference,
            at.span(),
            [
                SmolStr::new(last),
                SmolStr::new_static(word),
                declaring_file_name(db, file),
            ],
        ));
    }
    let mut callables: Vec<ImportTarget<'db>> = source
        .into_iter()
        .map(|member| ImportTarget::Member {
            owner: member.facade,
            member_index: member.item_index,
        })
        .collect();
    if path.len() >= 2 && callables.is_empty() {
        let view = vlie_def::ClassViewKey::of_file(db, index.from());
        callables.extend(
            vlie_def::classpath_package_members(db, view, &owner_package, last).map(
                |(owner, member_index)| ImportTarget::Member {
                    owner,
                    member_index,
                },
            ),
        );
    }
    let of_package = type_id.is_some() || alias.is_some() || !callables.is_empty();
    if !callables.is_empty() {
        explicit.entry(key.clone()).or_default().extend(callables);
    }
    if of_package {
        return;
    }

    // 3. A name in a class: `import a.b.C.name`.
    let owner = resolve_type_path(db, owner_path, index)
        .or_else(|| resolve_nested_type_path(db, owner_path, index.from()).map(|(owner, _)| owner));
    match owner.map(|owner| class_import(db, owner, index.from(), last)) {
        Some(ClassImport::Found(targets)) => {
            // K04002: the import still binds the members, as for a package's.
            if let Some((word, class)) = hidden_java_statics(db, index.from(), &targets) {
                diagnostics.push(Diagnostic::with_args(
                    DiagnosticKind::KInvisibleReference,
                    at.span(),
                    [SmolStr::new(last), SmolStr::new_static(word), class],
                ));
            }
            bind_kotlin_import(explicit, key, targets, at, diagnostics);
            return;
        }
        // K03003: a function or property of a class that is no object.
        Some(ClassImport::NeedsInstance) => {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KCannotBeImported,
                at.span(),
                [SmolStr::new(last)],
            ));
            return;
        }
        Some(ClassImport::Absent) | None => {}
    }

    // 4. A bare package: `import a.b.subpackage`.
    if package_exists_for(db, path) {
        diagnostics.push(Diagnostic::new(
            DiagnosticKind::KPackageCannotBeImported,
            at.span(),
        ));
        return;
    }

    // 5. Nothing resolved.
    diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KUnresolvedImport,
        at.span(),
        [SmolStr::new(dotted(path))],
    ));
}

/// Bind the name `key` to `targets`, one Kotlin import's, in addition to what
/// the imports before it bind to it. K03005 when it conflicts with one of
/// them ([`names_another_classifier`]).
fn bind_kotlin_import<'db>(
    explicit: &mut FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    key: &SmolStr,
    targets: Vec<ImportTarget<'db>>,
    at: ImportAt<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let bound = explicit.entry(key.clone()).or_default();
    if targets
        .iter()
        .any(|target| names_another_classifier(bound, target))
    {
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KConflictingImport,
            at.span(),
            [key.clone()],
        ));
    }
    bound.extend(targets);
}

/// Whether `target` is a class or typealias and `bound`, what other Kotlin
/// imports of its name bind, has a different one, so that the imports conflict.
fn names_another_classifier<'db>(
    bound: &[ImportTarget<'db>],
    target: &ImportTarget<'db>,
) -> bool {
    let is_classifier = |target: &ImportTarget<'db>| {
        matches!(target, ImportTarget::Type(_) | ImportTarget::TypeAlias(_))
    };
    is_classifier(target)
        && bound
            .iter()
            .any(|other| is_classifier(other) && other != target)
}

/// What `import a.b.C.name` finds in the class `C`.
enum ClassImport<'db> {
    /// The class declares nothing of the name.
    Absent,
    /// It declares only functions and properties of the name, which take an
    /// instance.
    NeedsInstance,
    Found(Vec<ImportTarget<'db>>),
}

/// What an import of `name` from the class `owner` brings into the file
/// `from`. A nested class and an enum entry come from any class, a static
/// member from a Java class, and a function or property only from an object,
/// which has the one instance it can be called on. An object and a Java class
/// also give what they inherit, which for a Java class leaves out an
/// interface's static methods (JLS 8.4.8). A Kotlin class gives only the
/// static members it declares.
///
/// Every overload is imported, since overload resolution chooses among them:
/// `org.mockito.Mockito.mock` has eight.
fn class_import<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    from: vlie_salsa::FileId,
    name: &str,
) -> ClassImport<'db> {
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let mut found = Vec::new();
    if let vlie_def::NestedLookup::Declared(nested) =
        crate::resolve_nested_type_in(db, view, owner, name)
    {
        found.push(ImportTarget::Type(nested));
    } else if let Some(alias) = vlie_def::declared_type_alias(db, view, owner, name) {
        found.push(ImportTarget::TypeAlias(alias));
    }
    let is_object = is_object_decl(db, owner);
    let inherits = is_object
        || vlie_def::declaring_language(db, view, owner) == Some(vlie_salsa::Language::Java);
    let members: Vec<(TypeId<'db>, u32)> = if inherits {
        // Reading each parameter through its file's import map would make
        // this query depend on itself when two files import from each other.
        crate::resolve::members_over_type_closure_keyed(
            db,
            owner,
            name,
            from,
            false,
            crate::resolve::ParamKeys::Written,
        )
        .into_iter()
        .filter_map(|member| match member {
            crate::types::ResolvedName::Member {
                owner,
                member_index,
            } => Some((owner, member_index)),
            _ => None,
        })
        .collect()
    } else {
        find_members(db, from, owner, name)
            .into_iter()
            .map(|member_index| (owner, member_index))
            .collect()
    };
    let has_member = !members.is_empty();
    found.extend(
        members
            .into_iter()
            .filter(|&(owner, member_index)| {
                // Kotlin named imports from classes bind the static members
                // only, unless the class is an object.
                is_object
                    || crate::resolve::is_static_imported_member(
                        db,
                        from,
                        &crate::ResolvedName::Member {
                            owner,
                            member_index,
                        },
                    )
            })
            .map(|(owner, member_index)| ImportTarget::Member {
                owner,
                member_index,
            }),
    );
    match (found.is_empty(), has_member) {
        (false, _) => ClassImport::Found(found),
        (true, true) => ClassImport::NeedsInstance,
        (true, false) => ClassImport::Absent,
    }
}

/// Why the Kotlin file `from` can import none of `targets`, with the name of
/// the class declaring the first: each is a member of a Java class that is
/// private, or package-private in another package. A protected one imports,
/// since a subclass may use it.
fn hidden_java_statics<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    targets: &[ImportTarget<'db>],
) -> Option<(&'static str, SmolStr)> {
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let package = db
        .lookup_file(from)
        .and_then(|file| {
            let header = vlie_def::queries::file_header(db, file);
            header.package.as_ref().map(|p| dotted(p.segments()))
        })
        .unwrap_or_default();
    let hidden = |target: &ImportTarget<'db>| {
        let &ImportTarget::Member {
            owner,
            member_index,
        } = target
        else {
            return None;
        };
        if vlie_def::declaring_language(db, view, owner) != Some(vlie_salsa::Language::Java) {
            return None;
        }
        let decl = vlie_def::type_decl_from(db, from, owner);
        let word = match decl.member(db, member_index)?.visibility {
            vlie_def::Visibility::Private => "private",
            // An interface's members are public where they aren't private.
            vlie_def::Visibility::PackagePrivate
                if !decl.kind(db).is_interface_like()
                    && owner.fqn(db).package.as_str() != package.as_str() =>
            {
                "package-private"
            }
            _ => return None,
        };
        let class = owner.fqn(db).class_path.last().cloned().unwrap_or_default();
        Some((word, class))
    };
    let first = hidden(targets.first()?)?;
    targets
        .iter()
        .all(|target| hidden(target).is_some())
        .then_some(first)
}

/// What `name` names after the class name `owner` in the Kotlin file `from`,
/// as an import of it finds it; empty when it takes an instance.
pub(crate) fn members_through_class<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    from: vlie_salsa::FileId,
    name: &str,
) -> Vec<ImportTarget<'db>> {
    match class_import(db, owner, from, name) {
        ClassImport::Found(targets) => targets,
        ClassImport::NeedsInstance | ClassImport::Absent => Vec::new(),
    }
}

/// The name of `file` as Kotlin's access diagnostics name a file, the last
/// segment of its path, such as `One.kt`.
pub fn declaring_file_name(db: &dyn Db, file: vlie_salsa::FileId) -> SmolStr {
    db.lookup_file(file)
        .map(|source| {
            let path = source.path(db);
            SmolStr::new(path.rsplit(['/', '\\']).next().unwrap_or(path.as_str()))
        })
        .unwrap_or_default()
}

/// True when the dotted import path names an existing package.
fn package_exists_for(db: &dyn Db, path: &[Name]) -> bool {
    let pkg = dotted(path);
    !pkg.is_empty() && vlie_def::package_exists(db, &pkg)
}

pub(crate) fn resolve_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> Option<TypeId<'db>> {
    if path.is_empty() {
        return None;
    }
    let name = path.last()?.as_str();
    let package = path[..path.len() - 1]
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".");
    index
        .lookup(&package, name)
        .first()
        .copied()
        .or_else(|| vlie_def::classpath_type_id_from(db, index.from(), &package, name))
}

/// Append language-specific implicit star imports to `on_demand`.
///
/// These are searched last, after explicit and user-written star imports.
pub(crate) fn append_implicit_imports(
    language: Language,
    platform: vlie_common::TargetPlatform,
    on_demand: &mut Vec<StarImport<'_>>,
) {
    match language {
        Language::Java => {
            on_demand.push(implicit_package(&["java", "lang"]));
        }
        Language::Kotlin | Language::KotlinScript => {
            for package in platform.kotlin_imports() {
                on_demand.push(StarImport {
                    source: StarImportSource::Package(PackageName(
                        package.split('.').map(Name::new).collect(),
                    )),
                });
            }
        }
        _ => {}
    }
}

/// Adds the packages `import module <module>;` brings in for `from` to `out`,
/// once each, across workspace, classpath, and JDK modules (JLS 7.5.5).
pub(crate) fn push_module_packages<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    module: &str,
    out: &mut Vec<StarImport<'db>>,
) {
    let Some(packages) = vlie_def::module_import_packages(db, from, module) else {
        return;
    };
    for package in packages.iter() {
        let import = StarImport {
            source: StarImportSource::Package(PackageName(
                package.split('.').map(Name::new).collect(),
            )),
        };
        if !out.contains(&import) {
            out.push(import);
        }
    }
}

fn implicit_package(segments: &[&str]) -> StarImport<'static> {
    StarImport {
        source: StarImportSource::Package(PackageName(
            segments.iter().map(|s| Name::new(*s)).collect(),
        )),
    }
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    crate::resolve::set_memo_capacity(db, budget);
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    resolution_diagnostics::set_lru_capacity(db, cap);
    file_import_map::set_lru_capacity(db, cap);
    crate::constant::set_memo_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, TestDb};

    use super::*;

    #[test]
    fn named_import_empty_kotlin_path() {
        let mut db = TestDb::new();
        let (_, file) = db.add_kotlin("import\nfun f() = 1");
        db.seal_workspace();
        let index = vlie_def::ScopedTypeIndex::new(db.db(), file);
        let mut explicit = FxHashMap::default();
        let mut diagnostics = Vec::new();
        resolve_kotlin_named_import(
            db.db(),
            &[],
            &SmolStr::default(),
            ImportAt {
                spans: None,
                position: 0,
            },
            &index,
            &mut explicit,
            &mut diagnostics,
        );
        assert!(explicit.is_empty());
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn java_single_type_import_resolves() {
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.add_java("package com.other; import com.example.Foo; class Bar {}");
        db.seal_workspace();

        // Get the second file's source file handle
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        let targets = map
            .explicit
            .get("Foo")
            .expect("Foo should be in explicit map");
        assert!(!targets.is_empty());
        assert!(matches!(targets[0], ImportTarget::Type(_)));
    }

    /// REQ-9895, REQ-3001: an import map reads where an import is written
    /// only to report at it, so on a warm start a file whose imports all
    /// resolve builds its map from the stored item tree without parsing,
    /// and a file with an unresolved import parses once, to report it.
    #[test]
    fn a_warm_import_map_parses_only_to_report() {
        const TEXTS: [&str; 3] = [
            "package p; public class A {}",
            "package q; import p.A; class B { A a; }",
            "package r; import p.Gone; class C {}",
        ];
        fn open(db: &mut TestDb) -> Vec<SourceFile> {
            let files = TEXTS.iter().map(|text| db.add_java(text).0).collect();
            db.seal_workspace();
            files
        }
        fn parsed(ran: &[String]) -> bool {
            ran.iter().any(|event| {
                event.contains("diet_cst")
                    || event.contains("expanded_cst")
                    || event.contains("full_cst")
            })
        }

        let dir = tempfile::tempdir().unwrap();
        let indexes = [vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>()];
        let store = vlie_def::persist::open_workspace_store_in(
            dir.path(),
            &dir.path().join("cache"),
            &indexes,
        )
        .unwrap();
        let mut cold = TestDb::new();
        let files = open(&mut cold);
        vlie_def::persist::persist(cold.db(), &store, &files, &indexes).unwrap();

        let logs = Arc::default();
        let mut warm = TestDb::with_logs(Arc::clone(&logs));
        let files = open(&mut warm);
        assert_eq!(
            vlie_def::persist::load(warm.db_mut(), &store, &files, &indexes),
            3
        );

        *logs.lock() = Some(Vec::new());
        let map = file_import_map(warm.db(), files[1]);
        assert!(map.diagnostics.is_empty(), "{:?}", map.diagnostics);
        assert!(matches!(
            map.explicit.get("A").map(|targets| &targets[..]),
            Some([ImportTarget::Type(_)])
        ));
        drop(map);
        let ran = logs.lock().replace(Vec::new()).unwrap();
        assert!(
            ran.iter().any(|event| event.contains("file_import_map")),
            "the log captures executions: {ran:?}"
        );
        assert!(!parsed(&ran), "a resolving import map parsed: {ran:?}");

        let map = file_import_map(warm.db(), files[2]);
        let [unresolved] = &map.diagnostics[..] else {
            panic!("one unresolved import: {:?}", map.diagnostics);
        };
        assert_eq!(TEXTS[2][unresolved.range].trim_start(), "import p.Gone;");
        let ran = logs.lock().take().unwrap();
        assert!(
            parsed(&ran),
            "a reporting import map read no parse: {ran:?}"
        );

        // Moving the import leaves the declarations equal. The diagnostic
        // still needs to track the new location in this revision.
        let prefix = "/* header */\n";
        let edited = format!("{prefix}{}", TEXTS[2]);
        let expected = unresolved.range + rowan::TextSize::of(prefix);
        drop(map);
        warm.set_file_text(files[2], &edited);
        let map = file_import_map(warm.db(), files[2]);
        assert_eq!(map.diagnostics.len(), 1);
        assert_eq!(map.diagnostics[0].range, expected);
    }

    /// A named import of an overloaded Java static brings the *whole*
    /// overload set into scope. Importing only the first left overload
    /// resolution nothing to choose between: `import org.mockito.Mockito.mock`
    /// saw only `mock(T... reified)` — declared before `mock(Class<T>)` — so
    /// `mock(Foo::class.java)` resolved against the vararg one and typed as
    /// `Error`, taking every call on the mock with it.
    #[test]
    fn a_kotlin_named_import_of_an_overloaded_static_brings_every_overload() {
        let mut db = TestDb::new();
        db.add_java(
            "package m; public class Mockito { \
                 public static <T> T mock(T... reified) { return null; } \
                 public static <T> T mock(Class<T> c) { return null; } \
                 public Object mock() { return null; } \
             }",
        );
        db.add_kotlin("package u\nimport m.Mockito.mock\nfun f() { }\n");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);
        let targets = map.explicit.get("mock").expect("mock must be imported");
        assert_eq!(
            targets.len(),
            2,
            "both overloads must be in scope, got {targets:?}"
        );
        assert!(
            targets
                .iter()
                .all(|t| matches!(t, ImportTarget::Member { .. })),
            "each overload is a member target, got {targets:?}"
        );
    }

    #[test]
    fn java_star_import_goes_to_on_demand() {
        let mut db = TestDb::new();
        db.add_java("package bar; import foo.*; class X {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        // User star + java.lang.* implicit
        assert!(map.on_demand.len() >= 2);
    }

    #[test]
    fn java_implicit_import_appended() {
        let mut db = TestDb::new();
        db.add_java("package a; class B {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        // java.lang.* must be present
        let has_java_lang = map.on_demand.iter().any(|s| {
            if let StarImportSource::Package(pkg) = &s.source {
                let segs: Vec<_> = pkg.segments().iter().map(|n| n.as_str()).collect();
                segs == ["java", "lang"]
            } else {
                false
            }
        });
        assert!(
            has_java_lang,
            "java.lang.* must be an implicit import for Java"
        );
    }

    #[test]
    fn kotlin_implicit_imports_include_kotlin_collections() {
        let mut db = TestDb::new();
        db.add_kotlin("package a; class B");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        let has_kt_collections = map.on_demand.iter().any(|s| {
            if let StarImportSource::Package(pkg) = &s.source {
                let segs: Vec<_> = pkg.segments().iter().map(|n| n.as_str()).collect();
                segs == ["kotlin", "collections"]
            } else {
                false
            }
        });
        assert!(has_kt_collections);
        assert!(map.on_demand.iter().any(|star| {
            matches!(&star.source, StarImportSource::Package(pkg)
                if pkg.segments().iter().map(Name::as_str).eq(["kotlin", "annotation"]))
        }));
    }

    #[test]
    fn unresolved_import_emits_diagnostic() {
        let mut db = TestDb::new();
        db.add_java("package a; import does.not.Exist; class C {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            !map.diagnostics.is_empty(),
            "unresolved import should emit a diagnostic"
        );
        assert_eq!(map.diagnostics[0].kind, DiagnosticKind::UnresolvedImport);
    }

    #[test]
    fn kotlin_import_with_alias() {
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.add_kotlin("package other; import com.example.Foo as F; class G");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);
        // Aliased as "F"
        assert!(
            map.explicit.contains_key("F"),
            "alias F should be registered"
        );
        assert!(
            !map.explicit.contains_key("Foo"),
            "original name Foo should not be registered when aliased"
        );
    }

    /// Regression test: Kotlin's own rule that a function/property can only
    /// be imported from a package or an `object` (K03003) does not apply to
    /// a *static* member of a plain Java class — a Kotlin file may import
    /// one directly, exactly like an object's member (`import org.junit
    /// .Assert.assertEquals` is everyday, idiomatic Kotlin). A plain Kotlin
    /// class has no `static` members at all (only a `companion object`
    /// does, already handled separately), so a `static` modifier here can
    /// only ever mean the owner is a Java class. The check compared only
    /// `owner`'s `DeclKind`, blind to whether the class was Java or Kotlin
    /// or whether the imported member was static or an instance member, and
    /// flagged every Java-static single import as `KCannotBeImported` — the
    /// exact shape of mockito's own `import org.junit.Assert.assertEquals`.
    /// An *instance* member of that same Java class must still be rejected.
    #[test]
    fn kotlin_static_member_import_from_a_java_class_is_not_cannot_be_imported() {
        let mut db = TestDb::new();
        db.add_java(
            "package org.junit; public class Assert { \
             public static void assertEquals(Object a, Object b) {} \
             public String instanceMethod() { return null; } }",
        );
        db.add_kotlin(
            "package other; import org.junit.Assert.assertEquals; \
             import org.junit.Assert.instanceMethod; class G",
        );
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        assert!(
            map.explicit.contains_key("assertEquals"),
            "a static Java member must import successfully, got {:?}",
            map.diagnostics
        );
        assert!(
            !map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KCannotBeImported
                    && d.args.first().is_some_and(|a| a.as_str() == "assertEquals")),
            "a static Java member must not report KCannotBeImported, got {:?}",
            map.diagnostics
        );
        assert!(
            map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KCannotBeImported
                    && d.args
                        .first()
                        .is_some_and(|a| a.as_str() == "instanceMethod")),
            "an *instance* member of a Java class must still report KCannotBeImported, got {:?}",
            map.diagnostics
        );
    }

    /// Build a jar in a temp dir containing one entry `entry_name` with raw
    /// `bytes`, and return `(TempDir, PathBuf)`. The `TempDir` must be kept alive.
    fn jar_with_class(entry_name: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::io::{Cursor, Write};
        let cursor = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(cursor);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file(entry_name, opts).unwrap();
        zip.write_all(bytes).unwrap();
        let jar_bytes = zip.finish().unwrap().into_inner();

        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("dep.jar");
        std::fs::write(&path, &jar_bytes).unwrap();
        (tmp, path)
    }

    fn set_classpath(db: &mut TestDb, jar_path: &std::path::Path) {
        set_classpath_jars(db, &[jar_path]);
    }

    fn set_classpath_jars(db: &mut TestDb, jar_paths: &[&std::path::Path]) {
        // `vlie_stubs`'s on-disk stub cache is keyed only by `(jar_hash, fqn)`,
        // with no content check — a fixed hash shared across tests would let one
        // test's cached stub for a given FQN leak into another test that reuses
        // the same class path with different bytes (each test's jar lives in its
        // own `TempDir`, so hashing the path is enough to keep them distinct).
        let entries: Vec<vlie_salsa::JarEntry> = jar_paths
            .iter()
            .map(|jar_path| {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                jar_path.hash(&mut hasher);
                let mut hash = [0u8; 16];
                hash[..8].copy_from_slice(&hasher.finish().to_le_bytes());
                vlie_salsa::JarEntry::new(jar_path.to_path_buf(), hash)
            })
            .collect();
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(entries);
        let inner = db.db_mut();
        let cp = vlie_salsa::ClasspathInput::new(inner, jars);
        inner.set_classpath(cp);
    }

    /// A Kotlin import of a static method that a class file's class inherits
    /// binds every overload, as kotlinc does, and one of a name no class in
    /// the chain declares stays unresolved.
    #[test]
    fn kotlin_import_of_an_inherited_static_method_from_a_class_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let matchers = tmp.path().join("Matchers.java");
        let mock = tmp.path().join("Mock.java");
        std::fs::write(
            &matchers,
            "package p; public class Matchers { \
             public static String eq(String v) { return v; } \
             public static int eq(int v) { return v; } }",
        )
        .unwrap();
        std::fs::write(&mock, "package p; public class Mock extends Matchers {}").unwrap();
        let javac = std::process::Command::new("javac")
            .arg("-d")
            .arg(tmp.path())
            .args([&matchers, &mock])
            .status()
            .expect("javac compiles the class path classes");
        assert!(javac.success());
        let class = |name: &str| std::fs::read(tmp.path().join("p").join(name)).unwrap();
        let (_matchers_tmp, matchers_jar) =
            jar_with_class("p/Matchers.class", &class("Matchers.class"));
        let (_mock_tmp, mock_jar) = jar_with_class("p/Mock.class", &class("Mock.class"));

        let mut db = TestDb::new();
        set_classpath_jars(&mut db, &[&mock_jar, &matchers_jar]);
        db.add_kotlin("package q\nimport p.Mock.eq\nimport p.Mock.missing\n");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);

        let unresolved: Vec<&str> = map
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnresolvedImport)
            .filter_map(|d| d.args.first().map(|a| a.as_str()))
            .collect();
        assert_eq!(unresolved, ["p.Mock.missing"]);
        assert_eq!(map.explicit.get("eq").map(|targets| targets.len()), Some(2));
    }

    /// A Kotlin file's import map reads the members of the imported class's
    /// superclasses, so an edit to one of them updates it.
    #[test]
    fn a_kotlin_import_map_follows_an_edit_to_an_inherited_static() {
        let mut db = TestDb::new();
        let (base, _) = db.add_java("package p; public class Base {}");
        db.add_java("package p; public class Sub extends Base {}");
        let (_, kotlin) = db.add_kotlin("package q\nimport p.Sub.added\n");
        db.seal_workspace();
        let imported = |db: &TestDb| {
            let file = db.lookup_file(kotlin).unwrap();
            let map = file_import_map(db.db(), file);
            map.explicit.get("added").map_or(0, |targets| targets.len())
        };
        assert_eq!(imported(&db), 0);

        db.set_file_text(
            base,
            "package p; public class Base { public static void added() {} }",
        );
        assert_eq!(imported(&db), 1);

        db.set_file_text(base, "package p; public class Base {}");
        assert_eq!(imported(&db), 0);
    }

    // A truncated class file: the magic + version header, then nothing — the
    // bytecode parser rejects it as `Truncated`.
    const CORRUPT_CLASS: &[u8] = b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34";

    #[test]
    fn corrupt_classpath_class_imported_emits_ej0405() {
        let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        db.add_java("package p; import com.example.Bad; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::CannotAccessClassFile),
            "a corrupt classpath class must emit J04005, got {:?}",
            map.diagnostics
        );
        // Still binds to the type for recovery.
        assert!(map.explicit.contains_key("Bad"));
    }

    /// A well-formed class file whose major version javac 25 rejects, 71 for
    /// release 27, is a class file javac can't access, so its import reports
    /// `cant.access` (REQ-9774): J06009 with javac's reason, because the class
    /// is kept, where a class file that doesn't parse is J04005. javac's
    /// `ClassReader.readClassFile` reads 70, one above its own, with the
    /// warning `big.major.version`.
    #[test]
    fn too_new_classpath_class_imported_emits_j06009() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(fixtures).unwrap()).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut archive.by_name("com/example/Gate.class").unwrap(),
            &mut bytes,
        )
        .unwrap();
        bytes[6..8].copy_from_slice(&71u16.to_be_bytes());

        let (_tmp, jar) = jar_with_class("com/example/Gate.class", &bytes);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            Default::default(),
            vlie_common::TargetVersions {
                java: vlie_common::JavaVersion::V25,
                java_compiler: vlie_common::JavaVersion::V25,
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let src = "package p; import com.example.Gate; class Use {}";
        db.add_java(src);
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        // javac 25.0.5 reports it at the `.` before `Gate`.
        let dot = rowan::TextSize::from(src.find(".Gate").unwrap() as u32);
        assert!(
            map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::ClassFileUnreadable && d.reported_at() == dot),
            "a class file newer than javac reads must emit J06009 at the `.`, got {:?}",
            map.diagnostics
        );
    }

    #[test]
    fn absent_classpath_class_is_unresolved_not_ej0405() {
        let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        // Import a class that is NOT in the jar.
        db.add_java("package p; import com.example.Missing; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            !map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::CannotAccessClassFile),
            "an absent class is UnresolvedImport, not J04005"
        );
        assert!(
            map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::UnresolvedImport)
        );
    }

    /// ADR-0437: a jar only the `test` compilation lists is off `main`'s
    /// classpath, so importing its class from `main` is unresolved, while a
    /// `test` file resolves it and sees `main`'s own declarations.
    #[test]
    fn a_test_only_dependency_is_unresolved_from_main() {
        use std::collections::BTreeMap;
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(fixtures).unwrap()).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut archive.by_name("com/example/Gate.class").unwrap(),
            &mut bytes,
        )
        .unwrap();
        let (_tmp, jar) = jar_with_class("com/example/Gate.class", &bytes);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let (main_file, main_id) =
            db.add_java("package p; import com.example.Gate; public class Main {}");
        let (test_file, test_id) =
            db.add_java("package p; import com.example.Gate; import p.Main; class MainTest {}");
        let (main_use, main_use_id) = db.add_java("package q; import p.MainTest; class Use {}");
        db.seal_workspace();

        let compilation = |name: &str| vlie_salsa::CompilationId {
            module: ":app".into(),
            name: name.into(),
        };
        let by_file = BTreeMap::from([
            (main_id, compilation("main")),
            (test_id, compilation("test")),
            (main_use_id, compilation("main")),
        ]);
        let compilations = BTreeMap::from([
            (
                compilation("main"),
                vlie_salsa::Compilation {
                    archives: Some(std::sync::Arc::from(Vec::new())),
                    depends_on: Vec::new(),
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                },
            ),
            (
                compilation("test"),
                vlie_salsa::Compilation {
                    archives: Some(std::sync::Arc::from(vec![jar.clone()])),
                    depends_on: vec![compilation("main")],
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                },
            ),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);

        let unresolved = |file| {
            file_import_map(db.db(), file)
                .diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
                .count()
        };
        assert_eq!(unresolved(main_file), 1, "main doesn't see the test jar");
        assert_eq!(unresolved(test_file), 0, "test sees the jar and main");
        assert_eq!(unresolved(main_use), 1, "main doesn't see test sources");
    }

    /// REQ-5870, ADR-0702: a compilation whose model records its classpath
    /// reads no archive the list doesn't name, so a class only another
    /// module's compilation brings into the pool, as micronaut's `buildSrc`
    /// brings a Gradle archive that bundles jackson, is unresolved from the
    /// first module, as javac reports it.
    #[test]
    fn an_archive_only_another_module_lists_is_unresolved() {
        let (_tmp, jar) = jar_with_class("com/example/Gate.class", &gate_class());
        let (db, lists_nothing, lists_jar) =
            two_compilations(&[&jar], (Vec::new(), None), (vec![jar.clone()], None));
        let unresolved = |file| {
            file_import_map(db.db(), file)
                .diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
                .count()
        };
        assert_eq!(unresolved(lists_nothing), 1, "`:one` doesn't list the jar");
        assert_eq!(unresolved(lists_jar), 0, "`:two` lists the jar");
    }

    /// ADR-0702: a compilation whose model records no classpath, as a
    /// convention-detected module's, has no list to follow and reads every
    /// archive of the pool, while one that records an empty classpath reads
    /// none.
    #[test]
    fn only_a_compilation_with_no_recorded_classpath_reads_the_pool() {
        use std::collections::BTreeMap;
        let (_tmp, jar) = jar_with_class("com/example/Gate.class", &gate_class());
        let main_sees = |archives: Option<Vec<std::path::PathBuf>>| {
            let mut db = TestDb::new();
            set_classpath(&mut db, &jar);
            let (main_file, main_id) =
                db.add_java("package p; import com.example.Gate; public class Main {}");
            db.seal_workspace();
            let main = vlie_salsa::CompilationId {
                module: ":app".into(),
                name: "main".into(),
            };
            let compilations = BTreeMap::from([(
                main.clone(),
                vlie_salsa::Compilation {
                    archives: archives.map(std::sync::Arc::from),
                    depends_on: Vec::new(),
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                },
            )]);
            let by_file = BTreeMap::from([(main_id, main)]);
            let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
            db.db_mut().set_file_compilations(input);
            !file_import_map(db.db(), main_file)
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::UnresolvedImport)
        };
        assert!(main_sees(None), "no recorded classpath reads the pool");
        assert!(
            !main_sees(Some(Vec::new())),
            "an empty classpath reads none"
        );
        assert!(main_sees(Some(vec![jar.clone()])), "the classpath lists it");
    }

    /// The two compilations of `fixtures`, each in its own module, with the
    /// archives and the platform each lists, and the class `Gate` each file
    /// imports.
    fn two_compilations(
        jars: &[&std::path::Path],
        first: (Vec<std::path::PathBuf>, Option<std::path::PathBuf>),
        second: (Vec<std::path::PathBuf>, Option<std::path::PathBuf>),
    ) -> (TestDb, SourceFile, SourceFile) {
        use std::collections::BTreeMap;
        let mut db = TestDb::new();
        set_classpath_jars(&mut db, jars);
        let (one, one_id) = db.add_java("package p; import com.example.Gate; public class A {}");
        let (two, two_id) = db.add_java("package q; import com.example.Gate; public class B {}");
        db.seal_workspace();
        let id = |module: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let compilation =
            |(archives, platform): (Vec<std::path::PathBuf>, Option<std::path::PathBuf>)| {
                vlie_salsa::Compilation {
                    archives: Some(std::sync::Arc::from(archives)),
                    depends_on: Vec::new(),
                    platform: platform.map(|path| vlie_salsa::PlatformArchive {
                        path,
                        release: None,
                    }),
                    patches: Default::default(),
                    ..Default::default()
                }
            };
        let by_file = BTreeMap::from([(one_id, id(":one")), (two_id, id(":two"))]);
        let compilations = BTreeMap::from([
            (id(":one"), compilation(first)),
            (id(":two"), compilation(second)),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        (db, one, two)
    }

    /// `Gate`'s class file, from the stub tests' fixture jar.
    fn gate_class() -> Vec<u8> {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(fixtures).unwrap()).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut archive.by_name("com/example/Gate.class").unwrap(),
            &mut bytes,
        )
        .unwrap();
        bytes
    }

    /// The type a file's import of `Gate` names.
    fn imported_gate<'db>(db: &'db TestDb, file: SourceFile) -> TypeId<'db> {
        match file_import_map(db.db(), file)
            .explicit
            .get("Gate")
            .and_then(|t| t.first())
        {
            Some(ImportTarget::Type(tid)) => *tid,
            other => panic!("Gate didn't resolve: {other:?}"),
        }
    }

    /// REQ-7912, REQ-7913: a class two archives hold is one type in every
    /// compilation, and each compilation reads the copy its own classpath
    /// lists first, whichever comes first in the pool.
    #[test]
    fn a_class_two_archives_hold_is_one_type_read_from_each_compilations_copy() {
        let (_good_tmp, good) = jar_with_class("com/example/Gate.class", &gate_class());
        let (_bad_tmp, bad) = jar_with_class("com/example/Gate.class", CORRUPT_CLASS);
        let (db, one, two) = two_compilations(
            &[&bad, &good],
            (vec![good.clone(), bad.clone()], None),
            (vec![bad.clone()], None),
        );
        let tid_one = imported_gate(&db, one);
        let tid_two = imported_gate(&db, two);
        assert_eq!(tid_one, tid_two, "one class, one type");
        let copy = |file: SourceFile| {
            vlie_def::class_copy_from(db.db(), file.file_id(db.db()), tid_one)
                .map(|copy| copy.jar_index)
        };
        assert_eq!(copy(one), Some(1), "`:one` lists the good jar first");
        assert_eq!(copy(two), Some(0), "`:two` lists the corrupt jar alone");
        let kind = |file: SourceFile| {
            vlie_def::type_decl_from(db.db(), file.file_id(db.db()), tid_one).kind(db.db())
        };
        assert_ne!(kind(one), vlie_def::DeclKind::Error, "the good copy reads");
        assert_eq!(
            kind(two),
            vlie_def::DeclKind::Error,
            "the corrupt copy doesn't"
        );
    }

    /// REQ-9985, REQ-7913: a compilation reads its own platform alone, as
    /// javac reads the classes of the JDK the build compiles it with: a class
    /// only another compilation's platform holds is unresolved from it, even
    /// where that platform comes first in the pool.
    #[test]
    fn a_compilation_reads_only_its_own_platform() {
        let (_newer_tmp, newer) = jar_with_class("com/example/Gate.class", &gate_class());
        let (_older_tmp, older) = jar_with_class("x/Other.class", CORRUPT_CLASS);
        let (db, on_older, on_newer) = two_compilations(
            &[&newer, &older],
            (Vec::new(), Some(older.clone())),
            (Vec::new(), Some(newer.clone())),
        );
        let unresolved = |file| {
            file_import_map(db.db(), file)
                .diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
                .count()
        };
        assert_eq!(
            unresolved(on_older),
            1,
            "the older platform lacks the class"
        );
        assert_eq!(unresolved(on_newer), 0, "the newer platform has it");
    }

    /// ADR-0645: two compilations that name two releases of one `ct.sym`
    /// each read their own release's API, as `javac --release` does:
    /// `java.util.SequencedCollection`, new in Java 21, is unresolved from
    /// the compilation at release 17 alone, unless its `--patch-module`
    /// names an archive that holds it.
    #[test]
    fn each_compilation_reads_ct_sym_at_its_own_release() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let Some(ct_sym) = jdk
            .path
            .parent()
            .map(|lib| lib.join("ct.sym"))
            .filter(|ct_sym| ct_sym.is_file())
        else {
            vlie_common::testing::lacks("a JDK with a ct.sym", false);
            return;
        };
        let (_patch_tmp, patch) =
            jar_with_class("java/util/SequencedCollection.class", &gate_class());
        let mut db = TestDb::new();
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![
            vlie_salsa::JarEntry::at_release(ct_sym.clone(), jdk.hash, 21),
            vlie_salsa::JarEntry::at_release(ct_sym.clone(), jdk.hash, 17),
            vlie_salsa::JarEntry::new(patch.clone(), [42; 16]),
        ]);
        let cp = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(cp);
        let source = "package p; import java.util.SequencedCollection; class A {}";
        let (at_17, at_17_id) = db.add_java(source);
        let (at_21, at_21_id) = db.add_java(source);
        let (patched, patched_id) = db.add_java(source);
        let (patched_21, patched_21_id) = db.add_java(source);
        db.seal_workspace();
        let id = |module: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let compilation = |release, patches: Vec<std::path::PathBuf>| vlie_salsa::Compilation {
            archives: Some(std::sync::Arc::from(Vec::new())),
            depends_on: Vec::new(),
            platform: Some(vlie_salsa::PlatformArchive {
                path: ct_sym.clone(),
                release: Some(release),
            }),
            patches: patches
                .into_iter()
                .map(|path| vlie_salsa::PatchArchive {
                    module: "java.base".into(),
                    path,
                })
                .collect(),
            ..vlie_salsa::Compilation::default()
        };
        let by_file = std::collections::BTreeMap::from([
            (at_17_id, id(":seventeen")),
            (at_21_id, id(":twenty-one")),
            (patched_id, id(":patched")),
            (patched_21_id, id(":patched-21")),
        ]);
        let compilations = std::collections::BTreeMap::from([
            (id(":seventeen"), compilation(17, Vec::new())),
            (id(":twenty-one"), compilation(21, Vec::new())),
            (id(":patched"), compilation(17, vec![patch.clone()])),
            (id(":patched-21"), compilation(21, vec![patch])),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let unresolved = |file| {
            file_import_map(db.db(), file)
                .diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
                .count()
        };
        assert_eq!(unresolved(at_17), 1, "Java 17's API lacks the interface");
        assert_eq!(unresolved(at_21), 0, "Java 21's API has it");
        assert_eq!(
            unresolved(patched),
            0,
            "`--patch-module` puts it in Java 17's `java.base`"
        );
        let copy = |file: SourceFile| {
            let Some(ImportTarget::Type(tid)) = file_import_map(db.db(), file)
                .explicit
                .get("SequencedCollection")
                .and_then(|t| t.first())
                .cloned()
            else {
                panic!("SequencedCollection didn't resolve");
            };
            vlie_def::class_copy_from(db.db(), file.file_id(db.db()), tid).map(|c| c.jar_index)
        };
        assert_eq!(copy(at_21), Some(0), "Java 21's own copy");
        assert_eq!(
            copy(patched_21),
            Some(2),
            "the patch replaces the platform's copy"
        );
    }

    #[test]
    fn ej0405_span_points_at_the_import() {
        let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let src = "package p; import com.example.Bad; class Use {}";
        db.add_java(src);
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        let d = map
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::CannotAccessClassFile)
            .expect("J04005");
        let slice = &src[d.range.start().into()..d.range.end().into()];
        assert_eq!(
            slice.trim(),
            "import com.example.Bad;",
            "span covers the import decl"
        );
    }

    #[test]
    fn nested_type_import_canonical_resolves_without_diagnostic() {
        // `Inner` is declared directly in `Base`; `import p.Base.Inner` is canonical.
        let mut db = TestDb::new();
        db.add_java("package p; public class Base { public static class Inner {} }");
        db.add_java("package q; import p.Base.Inner; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            map.explicit.contains_key("Inner"),
            "nested type Inner should bind"
        );
        assert!(
            !map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::ImportRequiresCanonical),
            "a canonical nested import must not emit J03005"
        );
    }

    #[test]
    fn nested_type_import_noncanonical_emits_ej0305() {
        // `Inner` is declared in `Base` but imported through `Derived`, which only
        // inherits it — non-canonical; canonical name is `p.Base.Inner`.
        let mut db = TestDb::new();
        db.add_java("package p; public class Base { public static class Inner {} }");
        db.add_java("package p; public class Derived extends Base {}");
        db.add_java("package q; import p.Derived.Inner; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        let ej0305 = map
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::ImportRequiresCanonical);
        assert!(
            ej0305.is_some(),
            "an inherited nested import must emit J03005, got {:?}",
            map.diagnostics
        );
        // The import still binds (to the canonical type) so uses resolve.
        assert!(map.explicit.contains_key("Inner"));
    }

    #[test]
    fn static_named_import_of_nested_type_member_resolves() {
        // `import static a.b.Outer.Inner.CONST` — the static import's owner
        // (`Inner`) is itself a nested type, which the plain
        // package+top-level-type split in `resolve_static_member` cannot see
        // on its own. Regression test for the bug where every such import
        // silently reported `J03001` (and every unqualified use of `CONST`
        // then reported `J06004`), the exact shape of HikariCP's
        // `import static ConcurrentBag.IConcurrentBagEntry.STATE_IN_USE`.
        let mut db = TestDb::new();
        db.add_java("package p; public class Outer { public interface Inner { int CONST = 1; } }");
        db.add_java("package q; import static p.Outer.Inner.CONST; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        let targets = map
            .explicit
            .get("CONST")
            .expect("CONST should be in explicit map");
        assert!(matches!(targets[0], ImportTarget::Member { .. }));
        assert!(
            !map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::UnresolvedImport),
            "must not report an unresolved import, got {:?}",
            map.diagnostics
        );
    }

    #[test]
    fn static_named_import_of_nested_type_resolves_as_type() {
        // `import static Outer.Inner;` — a nested class/interface/enum is an
        // implicitly static member of its enclosing type, so this is legal
        // Java (e.g. `import static java.util.Map.Entry;`) and must bring
        // `Inner` into scope as a *type*, usable unqualified as
        // `Inner.someEnumConstant` — `decl.members` only lists fields and
        // methods, so a nested-type import previously fell through to
        // unresolved.
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Outer { public enum Inner { A, B } }");
        db.add_java("package com.other; import static com.example.Outer.Inner; class Bar {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        let targets = map
            .explicit
            .get("Inner")
            .expect("Inner should be in explicit map");
        assert!(!targets.is_empty());
        assert!(matches!(targets[0], ImportTarget::Type(_)));
    }

    #[test]
    fn static_named_import_of_overloaded_member_resolves_every_overload() {
        // `import static Foo.bar;` where `Foo` declares two `bar` overloads —
        // both must land in `explicit`, not just the first-declared one.
        // Regression: `resolve_static_member` used to `return` on the first
        // name match, so a call site whose arguments only fit the *second*
        // overload had no matching candidate at all and was reported as
        // structurally inapplicable (disruptor's `RingBufferEventMatcher`
        // static import, LMAX-Exchange/disruptor#… — the exact shape of its
        // own `ringBufferWithEvents(Matcher<?>...)` /
        // `ringBufferWithEvents(Object...)` pair).
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Foo { public static void bar(String s) {} public static void bar(int i) {} public void bar() {} }",
        );
        db.add_java("package q; import static p.Foo.bar; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        let targets = map
            .explicit
            .get("bar")
            .expect("bar should be in explicit map");
        let member_indices: Vec<u32> = targets
            .iter()
            .filter_map(|t| match t {
                ImportTarget::Member { member_index, .. } => Some(*member_index),
                _ => None,
            })
            .collect();
        assert_eq!(
            member_indices.len(),
            2,
            "both bar overloads must be imported, got {targets:?}"
        );
        assert!(
            map.diagnostics.is_empty(),
            "importing a name's own overloads together must report nothing, got {:?}",
            map.diagnostics
        );
    }

    /// The `(owner simple name, parameter count)` of every member target a
    /// name resolves to in `map`'s explicit imports, sorted for comparison.
    fn imported_member_shapes(
        db: &dyn Db,
        map: &FileImportMap<'_>,
        name: &str,
    ) -> Vec<(String, Option<usize>)> {
        let mut shapes: Vec<(String, Option<usize>)> = map
            .explicit
            .get(name)
            .map(|targets| {
                targets
                    .iter()
                    .filter_map(|t| match t {
                        ImportTarget::Member {
                            owner,
                            member_index,
                        } => {
                            let decl = vlie_def::type_decl(db, *owner);
                            let simple = owner
                                .fqn(db)
                                .class_path
                                .last()
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            Some((simple, decl.member_param_count(db, *member_index)))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        shapes.sort();
        shapes
    }

    #[test]
    fn single_static_import_brings_in_inherited_overloads() {
        // JLS §7.5.3: a single-static-import names *every* accessible static
        // member of the type with that simple name. `Util` declares a
        // three-parameter `verifyException` and inherits a two-parameter
        // vararg one from `Base`; both must be imported. Stopping at the
        // owner's own declarations left every two-argument call reporting an
        // arity mismatch against the three-parameter overload (jackson's
        // `DatabindTestUtil.verifyException` shape).
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Base { \
             public static void verifyException(Throwable e, String... m) {} }",
        );
        db.add_java(
            "package p; public class Util extends Base { \
             public static void verifyException(Exception e, Class<?> t, String m) {} }",
        );
        db.add_java("import static p.Util.verifyException; class T {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert_eq!(
            imported_member_shapes(db.db(), &map, "verifyException"),
            vec![("Base".to_string(), Some(2)), ("Util".to_string(), Some(3)),],
            "a single static import must bring in the owner's own overload \
             and the one it inherits"
        );
    }

    #[test]
    fn single_static_import_keeps_an_override_once() {
        // An override has the arity of the method it overrides, so the
        // shallower declaration shadows it — importing both would make every
        // call ambiguous against itself.
        let mut db = TestDb::new();
        db.add_java("package p; public class Base { public static void go(int x) {} }");
        db.add_java(
            "package p; public class Util extends Base { public static void go(int x) {} }",
        );
        db.add_java("import static p.Util.go; class T {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert_eq!(
            imported_member_shapes(db.db(), &map, "go"),
            vec![("Util".to_string(), Some(1))],
            "a same-arity supertype declaration is the overridden method, not \
             a second overload"
        );
    }

    #[test]
    fn single_static_import_keeps_a_same_arity_overload_of_another_signature() {
        // JLS 8.4.8: only a method of the same signature hides an inherited
        // one, so `Util.check(CharSequence)` leaves `Base.check(String)` in
        // the imported set (AssertJ's `AssertionsForInterfaceTypes` and the
        // `assertThat(String)` it inherits).
        let mut db = TestDb::new();
        db.add_java("package p; public class Base { public static void check(String s) {} }");
        db.add_java(
            "package p; public class Util extends Base { \
             public static void check(CharSequence s) {} }",
        );
        db.add_java("import static p.Util.check; class T {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert_eq!(
            imported_member_shapes(db.db(), &map, "check"),
            vec![("Base".to_string(), Some(1)), ("Util".to_string(), Some(1))],
            "an inherited overload of another signature must be imported beside \
             the owner's own"
        );
    }

    #[test]
    fn single_static_import_resolves_a_purely_inherited_member() {
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Base { public static String q(String s) { return s; } }",
        );
        db.add_java("package p; public class Util extends Base {}");
        db.add_java("import static p.Util.q; class T {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert_eq!(
            imported_member_shapes(db.db(), &map, "q"),
            vec![("Base".to_string(), Some(1))],
            "a static import of a member the named type only inherits must resolve"
        );
    }

    #[test]
    fn static_import_member_index_survives_preceding_nested_type() {
        // `Foo` declares a nested type before the statically-imported method —
        // `member_index` must still be the method's raw position in `Foo`'s
        // own `cls.members` (Nested, Field, then Method: index 2), not its
        // position among the non-nested/type-alias members `members()`
        // returns (index 1, since the nested type is omitted from that list).
        // Every consumer that re-navigates the item tree directly (overload
        // resolution's candidate-parameter lookup) indexes into the raw
        // array, so the two must agree.
        let mut db = TestDb::new();
        db.add_java(
            "package a; public class Foo { static class Nested {} \
             static int flag; public static int target(int x) { return x; } }",
        );
        db.add_java("package a; import static a.Foo.target; class B {}");
        db.seal_workspace();

        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);
        let targets = map
            .explicit
            .get("target")
            .expect("target should be in explicit map");
        let ImportTarget::Member {
            owner,
            member_index,
        } = targets[0]
        else {
            panic!("expected ImportTarget::Member, got {:?}", targets[0]);
        };

        let DeclOrigin::Source(file) = owner.origin(db.db()) else {
            panic!("expected a source-origin owner");
        };
        let owner_sf = db.lookup_file(file).unwrap();
        let tree = item_tree(db.db(), owner_sf);
        let vlie_def::Item::Class(cls) = tree
            .items
            .iter()
            .find(
                |i| matches!(i, vlie_def::Item::Class(c) if c.name.as_ref().map(|n| n.as_str()) == Some("Foo")),
            )
            .expect("Foo class item")
        else {
            unreachable!()
        };
        let member = &cls.members[member_index as usize];
        assert!(
            matches!(member, vlie_def::MemberItem::Method(m) if m.name.as_str() == "target"),
            "member_index {member_index} should resolve to `target`, got {member:?}"
        );
    }

    #[test]
    fn static_star_import_of_nested_type_resolves() {
        // `import static a.b.Outer.Inner.*` — same nested-owner gap as
        // `static_named_import_of_nested_type_member_resolves`, for the
        // wildcard form.
        let mut db = TestDb::new();
        db.add_java("package p; public class Outer { public interface Inner { int CONST = 1; } }");
        db.add_java("package q; import static p.Outer.Inner.*; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        assert!(
            map.on_demand
                .iter()
                .any(|si| matches!(si.source, StarImportSource::Static(_))),
            "static star import of a nested type should resolve to a type-scoped star import"
        );
    }

    /// Regression test: JLS §7.5.2 type-import-on-demand — a *plain*
    /// (non-`static`) `import a.b.Owner.*;` whose path names a real class,
    /// not a package (vavr's own `import
    /// io.vavr.collection.StreamModule.*;`), brings `Owner`'s accessible
    /// member *types* into scope unqualified, exactly like the `static`
    /// form already does for nested types + static members. Before this
    /// fix, every plain star import defaulted unconditionally to
    /// `StarImportSource::Package` — so `Owner.*` both spuriously reported
    /// `PackageDoesNotExist` (J03002, the path is a class, never a real
    /// package) and silently failed to bring `Owner`'s nested types into
    /// scope at all (`UnresolvedQualifierSegment`, J06001, on every bare
    /// use of one).
    #[test]
    fn plain_star_import_of_a_type_resolves_as_a_type_import_on_demand() {
        let mut db = TestDb::new();
        db.add_java("package p; public class Owner { public interface Inner {} }");
        db.add_java("package q; import p.Owner.*; class Use {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        assert!(
            map.on_demand
                .iter()
                .any(|si| matches!(si.source, StarImportSource::Type(_))),
            "a plain star import whose path names a class must resolve to a \
             type-scoped star import, not fall back to Package, got {:?}",
            map.on_demand
                .iter()
                .map(|si| match &si.source {
                    StarImportSource::Package(p) => format!("Package({p:?})"),
                    StarImportSource::Type(t) => format!("Type({t:?})"),
                    StarImportSource::Static(t) => format!("Static({t:?})"),
                })
                .collect::<Vec<_>>()
        );
    }

    /// Regression test: Kotlin's plain `import a.b.Owner.*` (there is no
    /// `import static` in Kotlin) whose path names a real, non-`object`
    /// class must resolve as a type-scoped star import — bringing that
    /// class's `static` members into scope exactly like the single-import
    /// form already does (`kotlin_static_member_import_from_a_java_class_
    /// is_not_cannot_be_imported`) — not fall back to treating the class's
    /// own dotted name as a package. Before this fix every Kotlin star
    /// import unconditionally became `StarImportSource::Package` unless the
    /// target was a Kotlin `object`, so real Mockito's own `import org
    /// .mockito.Mockito.*` found no such package and brought none of
    /// `mock`/`` `when` ``/`verify` into scope (K06004).
    #[test]
    fn kotlin_plain_star_import_of_a_non_object_class_resolves_as_a_type_import() {
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Owner { \
             public static int m() { return 1; } }",
        );
        db.add_kotlin("package q; import p.Owner.*; class Use");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);

        assert!(
            map.on_demand
                .iter()
                .any(|si| matches!(si.source, StarImportSource::Type(_))),
            "a Kotlin star import of a non-object class must resolve to a \
             type-scoped star import, not fall back to Package, got {:?}",
            map.on_demand
                .iter()
                .map(|si| match &si.source {
                    StarImportSource::Package(p) => format!("Package({p:?})"),
                    StarImportSource::Type(t) => format!("Type({t:?})"),
                    StarImportSource::Static(t) => format!("Static({t:?})"),
                })
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn ambiguous_explicit_import_resolves_to_first_match_without_panicking() {
        // Two distinct files declaring the same (package, name) — not legal Java/Kotlin,
        // but the index doesn't enforce that, and resolve_import_path must not panic on
        // the multi-hit case (see types.rs ImportTarget and the [first, ..] match arm).
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.add_java("package com.example; public class Foo {}");
        db.add_java("package other; import com.example.Foo; class Bar {}");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        let targets = map
            .explicit
            .get("Foo")
            .expect("Foo should be in explicit map");
        assert!(matches!(targets[0], ImportTarget::Type(_)));
        assert!(
            map.diagnostics.is_empty(),
            "ambiguous explicit import should not emit a diagnostic yet (see Gaps)"
        );
    }

    #[test]
    fn kotlin_ambiguous_explicit_import_emits_kambiguousimport() {
        // Kotlin has no cross-file duplicate-classifier check (unlike Java's
        // DuplicateClass), so a named import that hits two distinct source
        // types under the same package and simple name must be flagged here.
        let mut db = TestDb::new();
        db.add_kotlin("package com.example\nclass Foo");
        db.add_kotlin("package com.example\nclass Foo");
        db.add_kotlin("package other\nimport com.example.Foo\nclass Bar");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(2)).unwrap();
        let map = file_import_map(db.db(), sf);
        let targets = map
            .explicit
            .get("Foo")
            .expect("Foo should be in explicit map");
        assert!(matches!(targets[0], ImportTarget::Type(_)));
        assert_eq!(map.diagnostics.len(), 1);
        assert_eq!(map.diagnostics[0].kind, DiagnosticKind::KAmbiguousImport);
    }

    #[test]
    fn kotlin_unambiguous_explicit_import_does_not_emit_kambiguousimport() {
        let mut db = TestDb::new();
        db.add_kotlin("package com.example\nclass Foo");
        db.add_kotlin("package other\nimport com.example.Foo\nclass Bar");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(1)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            map.diagnostics.is_empty(),
            "a single-match import should not be flagged as ambiguous"
        );
    }

    /// Build a jar in a temp dir containing several class entries, and return
    /// `(TempDir, PathBuf)`. The `TempDir` must be kept alive.
    fn jar_with_classes(entries: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::io::{Cursor, Write};
        let cursor = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(cursor);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (entry_name, bytes) in entries {
            zip.start_file(*entry_name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        let jar_bytes = zip.finish().unwrap().into_inner();

        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("dep.jar");
        std::fs::write(&path, &jar_bytes).unwrap();
        (tmp, path)
    }

    fn push_utf8(buf: &mut Vec<u8>, s: &str) {
        buf.push(1); // CONSTANT_Utf8
        buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    fn push_class(buf: &mut Vec<u8>, name_index: u16) {
        buf.push(7); // CONSTANT_Class
        buf.extend_from_slice(&name_index.to_be_bytes());
    }

    /// Hand-encode a minimal valid `.class` file (JVM Spec §4.1): `this_name`
    /// (internal form, e.g. `com/example/Sub`) with a superclass `super_name`
    /// (also internal form) and no fields, methods, interfaces, or attributes.
    fn minimal_class_bytes(this_name: &str, super_name: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // minor_version
        buf.extend_from_slice(&52u16.to_be_bytes()); // major_version (Java 8)

        // #1 Utf8(this_name), #2 Class(#1), #3 Utf8(super_name), #4 Class(#3)
        buf.extend_from_slice(&5u16.to_be_bytes()); // constant_pool_count
        push_utf8(&mut buf, this_name);
        push_class(&mut buf, 1);
        push_utf8(&mut buf, super_name);
        push_class(&mut buf, 3);

        buf.extend_from_slice(&0x0021u16.to_be_bytes()); // ACC_PUBLIC | ACC_SUPER
        buf.extend_from_slice(&2u16.to_be_bytes()); // this_class
        buf.extend_from_slice(&4u16.to_be_bytes()); // super_class
        buf.extend_from_slice(&0u16.to_be_bytes()); // interfaces_count
        buf.extend_from_slice(&0u16.to_be_bytes()); // fields_count
        buf.extend_from_slice(&0u16.to_be_bytes()); // methods_count
        buf.extend_from_slice(&0u16.to_be_bytes()); // attributes_count
        buf
    }

    #[test]
    fn hierarchy_queries_read_bytecode_superclass_and_member_types() {
        let (_tmp, jar) = jar_with_classes(&[
            (
                "hierarchy/Base.class",
                minimal_class_bytes("hierarchy/Base", "java/lang/Object"),
            ),
            (
                "hierarchy/Base$Member.class",
                minimal_class_bytes("hierarchy/Base$Member", "java/lang/Object"),
            ),
            (
                "hierarchy/Sub.class",
                minimal_class_bytes("hierarchy/Sub", "hierarchy/Base"),
            ),
        ]);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        db.add_java("import hierarchy.Sub; class Use extends Sub {}");
        db.seal_workspace();
        let db = db.db();
        let base = vlie_def::resolve_type_id(db, "hierarchy", "Base").unwrap();
        let sub = vlie_def::resolve_type_id(db, "hierarchy", "Sub").unwrap();
        let owner = vlie_def::resolve_type_id(db, "", "Use").unwrap();
        assert_eq!(crate::resolved_superclass(db, owner), Some(sub));
        assert_eq!(crate::resolved_superclass(db, sub), Some(base));
        assert!(crate::resolved_interfaces(db, sub).is_empty());
        let name = vlie_salsa::Name::new(db, SmolStr::new_static("Member"));
        let member = crate::resolved_nested_type(db, base, name).unwrap();
        assert_eq!(crate::resolved_nested_type(db, owner, name), Some(member));
    }

    #[test]
    fn corrupt_classpath_class_imported_from_kotlin_emits_ek0613() {
        let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        db.add_kotlin("package p\nimport com.example.Bad\nclass Use");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KDeserializationError),
            "a corrupt classpath class imported from Kotlin must emit K06013, got {:?}",
            map.diagnostics
        );
        // Still binds to the type for recovery.
        assert!(map.explicit.contains_key("Bad"));
    }

    #[test]
    fn missing_dependency_class_on_unresolvable_superclass() {
        let sub = minimal_class_bytes("com/example/Sub", "com/example/MissingSuper");
        let (_tmp, jar) = jar_with_classes(&[("com/example/Sub.class", sub)]);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let src = "package p\nimport com.example.Sub\nclass Use";
        db.add_kotlin(src);
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        let d = map
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::KMissingDependencyClass)
            .unwrap_or_else(|| {
                panic!(
                    "an unresolvable superclass must emit K06014, got {:?}",
                    map.diagnostics
                )
            });
        let args: Vec<&str> = d.args.iter().map(|s| s.as_str()).collect();
        assert_eq!(args, ["com.example.MissingSuper", "com.example.Sub"]);
        let slice = &src[d.range.start().into()..d.range.end().into()];
        assert_eq!(
            slice.trim(),
            "import com.example.Sub",
            "span covers the import decl"
        );
        // Still binds to the type for recovery.
        assert!(map.explicit.contains_key("Sub"));
    }

    #[test]
    fn missing_dependency_class_not_flagged_when_superclass_resolves() {
        // `Sub` extends `Base`, and `Base` is also indexed on the classpath —
        // the dependency resolves, so K06014 must not fire.
        let sub = minimal_class_bytes("com/example/Sub", "com/example/Base");
        let base = minimal_class_bytes("com/example/Base", "com/example/Absent");
        let (_tmp, jar) = jar_with_classes(&[
            ("com/example/Sub.class", sub),
            ("com/example/Base.class", base),
        ]);
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        db.add_kotlin("package p\nimport com.example.Sub\nclass Use");
        db.seal_workspace();
        let sf = db.lookup_file(vlie_common::FileId::new(0)).unwrap();
        let map = file_import_map(db.db(), sf);
        assert!(
            !map.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KMissingDependencyClass),
            "Sub's own superclass Base resolves, so K06014 must not fire on Sub's import, got {:?}",
            map.diagnostics
        );
        assert!(map.explicit.contains_key("Sub"));
    }

    #[test]
    fn nested_type_lookup_and_inheritance_respect_compilation_class_view() {
        let (_tmp_old, jar_old) = jar_with_classes(&[
            (
                "lib/Outer.class",
                minimal_class_bytes("lib/Outer", "java/lang/Object"),
            ),
            (
                "lib/Outer$Removed.class",
                minimal_class_bytes("lib/Outer$Removed", "java/lang/Object"),
            ),
            (
                "lib/AbstractBase.class",
                minimal_class_bytes("lib/AbstractBase", "java/lang/Object"),
            ),
        ]);
        let (_tmp_new, jar_new) = jar_with_classes(&[
            (
                "lib/Outer.class",
                minimal_class_bytes("lib/Outer", "java/lang/Object"),
            ),
            (
                "lib/GeoCommands.class",
                minimal_class_bytes("lib/GeoCommands", "java/lang/Object"),
            ),
            (
                "lib/GeoCommands$GeoLocation.class",
                minimal_class_bytes("lib/GeoCommands$GeoLocation", "java/lang/Object"),
            ),
            (
                "lib/AbstractBase.class",
                minimal_class_bytes("lib/AbstractBase", "lib/GeoCommands"),
            ),
        ]);

        let mut db = TestDb::new();
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(
            [
                vlie_salsa::JarEntry::new(
                    jar_old.clone(),
                    *vlie_common::ContentHash::of_archive(&jar_old)
                        .unwrap()
                        .as_bytes(),
                ),
                vlie_salsa::JarEntry::new(
                    jar_new.clone(),
                    *vlie_common::ContentHash::of_archive(&jar_new)
                        .unwrap()
                        .as_bytes(),
                ),
            ]
            .as_slice(),
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);

        let (sf, file_id) = db.add_file_at(
            "/w/new-mod/app/Use.java",
            "package app;\n\
             import lib.Outer.Removed;\n\
             import lib.AbstractBase.GeoLocation;\n\
             class Use extends lib.AbstractBase {}\n\
             class UseOuter extends lib.Outer {}\n",
            vlie_salsa::Language::Java,
        );
        let (sf_old, old_file_id) = db.add_file_at(
            "/w/old-mod/app/OldUse.java",
            "package app;\n\
             import lib.Outer.Removed;\n\
             import lib.AbstractBase.GeoLocation;\n\
             class OldUse extends lib.Outer {}\n",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let new_comp = vlie_salsa::CompilationId {
            module: smol_str::SmolStr::new("new-mod"),
            name: smol_str::SmolStr::new("main"),
        };
        let old_comp = vlie_salsa::CompilationId {
            module: smol_str::SmolStr::new("old-mod"),
            name: smol_str::SmolStr::new("main"),
        };
        let mut by_file = std::collections::BTreeMap::new();
        by_file.insert(file_id, new_comp.clone());
        by_file.insert(old_file_id, old_comp.clone());
        let mut comps = std::collections::BTreeMap::new();
        comps.insert(
            new_comp,
            vlie_salsa::Compilation {
                archives: Some(vec![jar_new].into()),
                depends_on: Vec::new(),
                platform: None,
                patches: std::sync::Arc::default(),
                ..Default::default()
            },
        );
        comps.insert(
            old_comp,
            vlie_salsa::Compilation {
                archives: Some(vec![jar_old].into()),
                depends_on: Vec::new(),
                platform: None,
                patches: std::sync::Arc::default(),
                ..Default::default()
            },
        );
        let file_comps = vlie_salsa::FileCompilations::new(db.db(), by_file, comps);
        db.db_mut().set_file_compilations(file_comps);

        let map = file_import_map(db.db(), sf);
        assert!(
            matches!(
                map.explicit.get("Removed").map(|v| v.as_slice()),
                Some([ImportTarget::Unresolved])
            ),
            "Outer.Removed exists only in hidden jar_old and must not resolve in new-mod, got {:?}",
            map.explicit.get("Removed")
        );
        assert!(
            matches!(
                map.explicit.get("GeoLocation").map(|v| v.as_slice()),
                Some([ImportTarget::Type(_)])
            ),
            "AbstractBase.GeoLocation is inherited in jar_new and must resolve in new-mod, got {:?}, diagnostics: {:?}",
            map.explicit.get("GeoLocation"),
            map.diagnostics
        );

        let old_map = file_import_map(db.db(), sf_old);
        assert!(
            matches!(
                old_map.explicit.get("Removed").map(|v| v.as_slice()),
                Some([ImportTarget::Type(_)])
            ),
            "Outer.Removed exists in jar_old and must resolve in old-mod, got {:?}",
            old_map.explicit.get("Removed")
        );
        assert!(
            matches!(
                old_map.explicit.get("GeoLocation").map(|v| v.as_slice()),
                Some([ImportTarget::Unresolved])
            ),
            "AbstractBase in jar_old does not extend GeoCommands, got {:?}",
            old_map.explicit.get("GeoLocation")
        );

        let removed_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("Removed"));
        assert_eq!(
            crate::resolve_type_ref_to_id_in_class_scope(
                db.db(),
                &map,
                &removed_ref,
                &[smol_str::SmolStr::new("UseOuter")],
            ),
            None,
            "UseOuter extends lib.Outer from jar_new, which has no Removed member type"
        );

        let geo_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("GeoLocation"));
        let resolved_geo = crate::resolve_type_ref_to_id_in_class_scope(
            db.db(),
            &map,
            &geo_ref,
            &[smol_str::SmolStr::new("Use")],
        )
        .expect("Use extends lib.AbstractBase from jar_new and must inherit GeoLocation");
        assert_eq!(
            resolved_geo.fqn(db.db()).display(),
            "lib.GeoCommands.GeoLocation"
        );
    }

    #[test]
    fn java_import_module_resolves_project_transitive_and_visible_names() {
        let mut db = TestDb::new();
        db.add_file_at(
            "/w/mod_core/module-info.java",
            "module com.acme.core { exports com.acme.core.api; exports com.acme.core.secret to com.acme.app; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_core/com/acme/core/api/CoreType.java",
            "package com.acme.core.api; public class CoreType {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_core/com/acme/core/secret/SecretType.java",
            "package com.acme.core.secret; public class SecretType {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_core/com/acme/core/api/PackagePrivate.java",
            "package com.acme.core.api; class PackagePrivate {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_mid/module-info.java",
            "module com.acme.mid { requires transitive com.acme.core; exports com.acme.mid.api; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_mid/com/acme/mid/api/MidType.java",
            "package com.acme.mid.api; public class MidType {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_app/module-info.java",
            "module com.acme.app { requires com.acme.mid; }",
            Language::Java,
        );
        let (app_sf, _) = db.add_file_at(
            "/w/mod_app/com/acme/app/App.java",
            "package com.acme.app;\nimport module com.acme.mid;\nclass App { void f() { } }",
            Language::Java,
        );
        db.seal_workspace();

        let map = file_import_map(db.db(), app_sf);
        let core_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("CoreType"));
        let mid_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("MidType"));
        let secret_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("SecretType"));
        let priv_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("PackagePrivate"));

        assert_eq!(
            crate::resolve_type_ref_to_id(db.db(), &map, &mid_ref)
                .map(|id| id.fqn(db.db()).display()),
            Some("com.acme.mid.api.MidType".to_string())
        );
        assert_eq!(
            crate::resolve_type_ref_to_id(db.db(), &map, &core_ref)
                .map(|id| id.fqn(db.db()).display()),
            Some("com.acme.core.api.CoreType".to_string())
        );
        assert_eq!(
            crate::resolve_type_ref_to_id(db.db(), &map, &secret_ref)
                .map(|id| id.fqn(db.db()).display()),
            Some("com.acme.core.secret.SecretType".to_string())
        );
        assert_eq!(
            crate::resolve_type_ref_to_id(db.db(), &map, &priv_ref),
            None,
            "package-private types in exported packages must not be imported via import module"
        );

        let funcs = vlie_hir::file_functions(db.db(), app_sf);
        let bws = vlie_hir::function_body(db.db(), funcs[0]);
        let visible = crate::visible_names_at(
            db.db(),
            funcs[0],
            bws.scopes.root,
            crate::Namespace::Type,
            None,
            &crate::WrittenFacts,
        );
        let names: Vec<&str> = visible.iter().map(|c| c.name.as_str()).collect();
        assert!(!names.contains(&"PackagePrivate"), "{names:?}");
        assert!(
            names.contains(&"MidType") && names.contains(&"CoreType"),
            "visible_names_at must include module-imported types, got {names:?}"
        );
    }

    #[test]
    fn java_star_import_shadows_module_import() {
        let mut db = TestDb::new();
        db.add_file_at(
            "/w/mod_a/module-info.java",
            "module com.acme.a { exports com.acme.a.pkg; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/mod_a/com/acme/a/pkg/Widget.java",
            "package com.acme.a.pkg; public class Widget {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/other/com/other/Widget.java",
            "package com.other; public class Widget {}",
            Language::Java,
        );
        let (use_sf, _) = db.add_file_at(
            "/w/use/Use.java",
            "import com.other.*;\nimport module com.acme.a;\nclass Use {}",
            Language::Java,
        );
        db.seal_workspace();

        let map = file_import_map(db.db(), use_sf);
        let widget_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("Widget"));
        assert_eq!(
            crate::resolve_type_ref_to_id(db.db(), &map, &widget_ref)
                .map(|id| id.fqn(db.db()).display()),
            Some("com.other.Widget".to_string()),
            "type-import-on-demand must shadow module-import-on-demand (JLS 6.4.1)"
        );
    }
}
