// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! FileImportMap — per-file import resolution (Layer 1).
//!
//! Resolves all explicit and star imports in a source file into a `FileImportMap`
//! that is invalidated only when the file's `item_tree` changes (i.e., only when
//! the import list or package declaration changes, not on body edits).

mod java;
mod kotlin;

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{ImportItem, Name, PackageName};
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::types::{ImportTarget, StarImport, StarImportSource};

pub use self::java::uncompletable_prefix;
pub(crate) use self::java::{resolve_java_import_owner, resolve_nested_type_path};
pub use self::kotlin::declaring_file_name;
pub use self::kotlin::{members_through_class, resolve_kotlin_named_import};

#[cfg(feature = "test-utils")]
pub use self::java::OWNER_SCAN_STEPS;

use self::java::{
    declares_top_level_type, inaccessible_import, is_own_top_level_type, java_static_members,
    prefix_names_type, push_requires_canonical, report_uncompletable_owner, resolve_import_path,
    resolve_static_member,
};
use self::kotlin::{
    is_object_decl, names_another_classifier, operator_renamed_on_import,
};

/// Per-file import resolution result (Layer 1 of name resolution).
///
/// Holds resolved explicit imports and unresolved star import sources.
/// Returned from the `file_import_map` Salsa query and stored in an `Arc`.
///
/// `PartialEq` is the comparison Salsa backdates on, so it must be structural.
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
    /// Positions in the import list of Java single-type and single-static
    /// imports that each bind at least one target (JLS 7.5.1, 7.5.3).
    /// The targets under one simple name can come from several imports.
    pub resolved_java_singles: Vec<usize>,
    /// Star imports (on-demand), in resolution order. Implicit imports are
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
    pub file: FileId,
    /// When built hypothetically via [`import_map_with`], the override import
    /// list to evaluate Kotlin classifiers against instead of the file's live
    /// header; `None` for the file's own tracked [`file_import_map`].
    pub(crate) custom_imports: Option<Box<[ImportItem]>>,
    /// Diagnostics produced while resolving imports (E3001).
    pub diagnostics: Vec<Diagnostic>,
}

impl FileImportMap<'_> {
    /// K06008 for the Kotlin classifier name `name` at `range`, which denotes
    /// several classes or typealiases there. `None` where the file's explicit
    /// imports of the name conflict: K03005 reports that at the import, once
    /// for every use.
    pub fn ambiguous_classifier(&self, name: &str, range: TextRange) -> Option<Diagnostic> {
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
    let _stage = vlie_runtime::stage_spans::stage_span("resolution", "file_import_map", || {
        (file.trace_path(db), None)
    });
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::phase_spans::phase_span(AnalysisPhase::Resolution, || {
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
    DiagnosticKind::CannotAccessClassFile,
    DiagnosticKind::ClassFileUnreadable,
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
    DiagnosticKind::KInvisibleReference,
    DiagnosticKind::KMissingDependencyClass,
    DiagnosticKind::KPackageCannotBeImported,
    DiagnosticKind::KUnresolvedImport,
];

/// The import at `position` of a file's item tree, where a diagnostic about
/// it reports. Its span is read from the file's parse only when one does.
#[derive(Copy, Clone)]
pub struct ImportAt<'a, 'db> {
    /// `None` for a hypothetical import list, which has no syntax to point at
    /// and whose diagnostics nobody reads.
    spans: Option<&'a vlie_item_tree::LazyImportSpans<'db>>,
    position: usize,
}

impl<'a, 'db> ImportAt<'a, 'db> {
    /// A position in the file's imports, with optional syntax spans.
    pub fn new(spans: Option<&'a vlie_item_tree::LazyImportSpans<'db>>, position: usize) -> Self {
        Self { spans, position }
    }

    /// The whole import declaration.
    ///
    /// A hypothetical import list (`spans == None`) has no source syntax and
    /// clears its diagnostics in [`import_map_with`]; use a non-empty synthetic
    /// range so debug assertions on diagnostic construction never fire while
    /// resolving hypothetical conflicting imports.
    pub(super) fn span(self) -> TextRange {
        self.spans.map_or_else(
            || TextRange::new(TextSize::from(0), TextSize::from(1)),
            |spans| spans.get(self.position).span,
        )
    }

    /// Where javac reports about the class a single-type import names.
    pub(super) fn selected_at(self) -> TextSize {
        self.spans.map_or_else(TextSize::default, |spans| {
            spans.get(self.position).selected_at
        })
    }

    /// Where javac reports about the class the name at `index` of the
    /// import's path selects.
    pub(super) fn segment(self, index: usize) -> TextSize {
        self.spans.map_or_else(TextSize::default, |spans| {
            let import = spans.get(self.position);
            index
                .checked_sub(1)
                .and_then(|dot| import.selectors.get(dot).copied())
                .unwrap_or(import.span.start())
        })
    }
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
    let spans = vlie_item_tree::LazyImportSpans::new(db, file);
    build_import_map(db, file, tree, &tree.imports, Some(&spans))
}

/// The map of `imports` in `file`, whose tree is `tree`. With `spans`, it
/// is the file's own map, which reports diagnostics and counts its checks.
fn build_import_map<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    tree: &vlie_item_tree::ItemTree,
    imports: &[ImportItem],
    spans: Option<&vlie_item_tree::LazyImportSpans<'db>>,
) -> FileImportMap<'db> {
    let language = file.language(db);
    let file_id = file.file_id(db);
    let index = vlie_declaration_index::ScopedTypeIndex::new(db, file_id);

    let mut explicit: FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>> = FxHashMap::default();
    let mut resolved_java_singles = Vec::new();
    let mut on_demand: Vec<StarImport<'db>> = Vec::new();
    let mut module_on_demand: Vec<StarImport<'db>> = Vec::new();
    let mut seen_module_packages: FxHashSet<SmolStr> = FxHashSet::default();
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
        vlie_runtime::counters::record_stage(codes, imports.len() as u64);
    }
    // K03006 mirrors a kotlinc warning, so configuration can turn its check
    // off, and then it inspects no import (REQ-3915).
    let operator_renames = spans.is_some()
        && is_kotlin(language)
        && vlie_salsa::check_enabled(db, file_id, DiagnosticKind::KOperatorRenamedOnImport);

    for (position, import) in imports.iter().enumerate() {
        let at = ImportAt::new(spans, position);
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
                        vlie_runtime::counters::record_check(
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
                    resolve_import_path(db, path, at, &index, file_id, &mut diagnostics);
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
                    resolved_java_singles.push(position);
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
                // `import p.*;` on a class javac can't complete imports
                // nothing, which it reports once without a follow-on J03001.
                if language == Language::Java
                    && report_uncompletable_owner(
                        db,
                        path,
                        path.len(),
                        at,
                        &index,
                        file_id,
                        &mut diagnostics,
                    )
                {
                    continue;
                }
                let named = star_path(db, language, path, &index);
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
                    StarPath::Missing if language == Language::Java && !path.is_empty() => {
                        // J03001: a type javac finds no member type of the
                        // last name in (`cant.resolve.location`). J03002:
                        // neither a real package nor a resolvable type.
                        let kind = if prefix_names_type(db, path, &index) {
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
                    resolved_java_singles.push(position);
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
                        file_id,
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
                    if !owner.is_empty()
                        && vlie_declaration_index::package_exists(db, language, &owner)
                    {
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
                push_module_packages_dedup(
                    db,
                    file_id,
                    &module,
                    &mut seen_module_packages,
                    &mut module_on_demand,
                );
            }
        }
    }

    // JLS 7.3: a compact compilation unit imports `java.base` on demand.
    if language == Language::Java && is_compact_unit(tree) {
        push_module_packages_dedup(
            db,
            file_id,
            "java.base",
            &mut seen_module_packages,
            &mut module_on_demand,
        );
    }

    let first_implicit = on_demand.len();
    append_implicit_imports(
        language,
        vlie_salsa::target_platform_of(db, file_id),
        &mut on_demand,
    );

    FileImportMap {
        explicit,
        resolved_java_singles,
        on_demand,
        first_implicit,
        module_on_demand,
        package: tree.package.clone(),
        language,
        file: file_id,
        custom_imports: spans.is_none().then(|| imports.into()),
        diagnostics,
    }
}

/// Whether `tree` is a compact compilation unit, whose class is implicit
/// (JLS 7.3).
pub(crate) fn is_compact_unit(tree: &vlie_item_tree::ItemTree) -> bool {
    tree.items.iter().any(|item| {
        matches!(
            item,
            vlie_item_tree::Item::Class(class)
                if class.modifiers.contains(vlie_item_tree::Modifiers::IMPLICIT)
        )
    })
}

/// What the path of an on-demand import names.
#[derive(Copy, Clone)]
pub enum StarPath<'db> {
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
    pub fn import(self, path: &[Name]) -> Option<StarImport<'db>> {
        let source = match self {
            Self::Singleton => return None,
            Self::Type { owner, .. } => StarImportSource::Type(owner),
            Self::Package | Self::Missing => {
                if path.is_empty() {
                    return None;
                }
                StarImportSource::Package(PackageName(path.iter().cloned().collect()))
            }
        };
        Some(StarImport { source })
    }
}

/// What the on-demand import of `path` names in the file `index` reads for.
/// A package comes before a type of the same dotted name, except that a
/// Kotlin object is refused first. An empty path (`import .*;`) names nothing.
pub fn star_path<'db>(
    db: &'db dyn Db,
    language: Language,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
) -> StarPath<'db> {
    if path.is_empty() {
        return StarPath::Missing;
    }
    let kotlin = is_kotlin(language);
    if kotlin
        && let Some(owner) = resolve_type_path(db, path, index)
        && is_object_decl(db, index.from(), owner)
    {
        return StarPath::Singleton;
    }
    let package = dotted(path);
    if vlie_declaration_index::package_exists(db, language, &package) {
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
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
) -> Option<(TypeId<'db>, bool)> {
    if is_kotlin(language) {
        resolve_type_path(db, path, index)
            .map(|owner| (owner, false))
            .or_else(|| resolve_nested_type_path(db, path, index.from()))
    } else {
        resolve_java_import_owner(db, path, index, index.from())
    }
}

/// Join an import path's segments into a dotted package/type string.
pub(super) fn dotted(path: &[Name]) -> String {
    path.iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

/// The members `name` that an import from the class `owner` binds in `file`,
/// a static import of a Java file or a named one of a Kotlin file, those the
/// class inherits included.
pub fn members_imported_from<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<vlie_hir_queries::MemberId<'db>> {
    let targets = if is_kotlin(file.language(db)) {
        members_through_class(db, owner, file.file_id(db), name)
    } else {
        java_static_members(db, file, owner, name).into_vec()
    };
    targets
        .into_iter()
        .filter_map(|target| match target {
            ImportTarget::Member {
                owner,
                member_index,
            } => Some(vlie_hir_queries::MemberId::new(owner, member_index)),
            _ => None,
        })
        .collect()
}

/// An import of a class's static members, as Java's `import static` and
/// Kotlin's import of a Java class's member or members.
pub struct StaticImport<'db> {
    /// The class that has or inherits the members.
    pub class: TypeId<'db>,
    /// The members' name with the one that the file gives it; `None` for an
    /// import of all members.
    pub names: Option<(Name, Name)>,
}

/// The imports of static members that `file` writes, in their order.
pub fn static_imports<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<StaticImport<'db>> {
    let language = file.language(db);
    let index = vlie_declaration_index::ScopedTypeIndex::new(db, file.file_id(db));
    let import = |import: &ImportItem| {
        let (path, names) = match import {
            ImportItem::StaticNamed {
                path,
                member,
                alias,
            } => (&path[..], Some((member, alias.as_ref()))),
            ImportItem::StaticStar { path } => (&path[..], None),
            ImportItem::Named { path, alias } if is_kotlin(language) => {
                let (member, path) = path.split_last()?;
                (path, Some((member, alias.as_ref())))
            }
            ImportItem::Star { path } if is_kotlin(language) => (&path[..], None),
            _ => return None,
        };
        let (class, _) = static_star_owner(db, language, path, &index)?;
        Some(StaticImport {
            class,
            names: names.map(|(member, alias)| (member.clone(), alias.unwrap_or(member).clone())),
        })
    };
    item_tree(db, file)
        .imports
        .iter()
        .filter_map(import)
        .collect()
}

/// The dotted name of the package `file` declares, empty for none.
pub(super) fn package_name(db: &dyn Db, file: SourceFile) -> String {
    item_tree(db, file)
        .package
        .as_ref()
        .map(|p| dotted(p.segments()))
        .unwrap_or_default()
}

/// Returns true for the Kotlin source/script languages.
fn is_kotlin(language: Language) -> bool {
    matches!(language, Language::Kotlin | Language::KotlinScript)
}

/// Resolve `path` as a dotted class path and return its `TypeId` if found,
/// consulting workspace source types first and then the classpath lazily.
pub(crate) fn resolve_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
) -> Option<TypeId<'db>> {
    let (last, owner) = path.split_last()?;
    let name = last.as_str();
    let package = dotted(owner);
    index.lookup(&package, name).first().copied().or_else(|| {
        vlie_declaration_index::classpath_type_id_from(db, index.from(), &package, name)
    })
}

/// Append language-specific implicit star imports to `on_demand`.
///
/// These are searched last, after explicit and user-written star imports.
pub(crate) fn append_implicit_imports(
    language: Language,
    platform: vlie_core::TargetPlatform,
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
    from: FileId,
    module: &str,
    out: &mut Vec<StarImport<'db>>,
) {
    let mut seen: FxHashSet<SmolStr> = out
        .iter()
        .filter_map(|star| match &star.source {
            StarImportSource::Package(pkg) => Some(SmolStr::new(dotted(pkg.segments()))),
            _ => None,
        })
        .collect();
    push_module_packages_dedup(db, from, module, &mut seen, out);
}

fn push_module_packages_dedup<'db>(
    db: &'db dyn Db,
    from: FileId,
    module: &str,
    seen: &mut FxHashSet<SmolStr>,
    out: &mut Vec<StarImport<'db>>,
) {
    let Some(packages) = vlie_declaration_index::module_import_packages(db, from, module) else {
        return;
    };
    out.reserve(packages.len());
    for package in packages.iter() {
        if seen.insert(package.clone()) {
            out.push(StarImport {
                source: StarImportSource::Package(PackageName(
                    package.split('.').map(Name::new).collect(),
                )),
            });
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
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    crate::resolve::set_memo_capacity(db, budget);
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    resolution_diagnostics::set_lru_capacity(db, cap);
    file_import_map::set_lru_capacity(db, cap);
}
