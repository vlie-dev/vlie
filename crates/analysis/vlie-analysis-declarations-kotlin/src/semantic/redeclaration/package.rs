// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Package-scoped Salsa queries for Kotlin top-level redeclarations (`K05001`
//! and `K05002`).
//!
//! Reads only `ItemTree` and file headers (never `full_cst`), so body-only
//! edits leave `file_top_level_summary` equal and Salsa backdates
//! [`package_top_level_redeclarations`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_declaration_index::decl_provider::kotlin_api::{self, KotlinApiAvailability};
use vlie_item_tree::{Annotation, CompilationScope, FileAstId, Item, Modifiers, Visibility};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, SourceFile};

/// One Kotlin package within one compilation scope (a module's compilation).
#[salsa::interned]
pub struct KotlinPackageScope {
    #[returns(ref)]
    scope: CompilationScope,
    #[returns(ref)]
    package: SmolStr,
}

/// One colliding top-level declaration in a file, identified by its `FileAstId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLevelCollision {
    pub ast_id: FileAstId,
    pub name: SmolStr,
}

/// All top-level redeclaration collisions within one `(compilation scope, package)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageRedeclarations {
    /// The properties that collide with a property or a classifier, and the
    /// classifiers that collide with a property alone.
    pub properties: FxHashMap<FileId, Arc<[TopLevelCollision]>>,
    /// The classifiers that collide with another one.
    pub classifiers: FxHashMap<FileId, Arc<[TopLevelCollision]>>,
}

/// Package scope key for `source`, if it is a `.kt` file.
pub fn package_scope_of<'db>(
    db: &'db dyn Db,
    source: SourceFile,
) -> Option<KotlinPackageScope<'db>> {
    if source.language(db) != Language::Kotlin {
        return None;
    }
    let file_id = source.file_id(db);
    if vlie_salsa::is_source_path_file(db, file_id) {
        return None;
    }
    Some(KotlinPackageScope::new(
        db,
        CompilationScope::of(db, file_id),
        file_package(db, source),
    ))
}

/// The dotted package name of `source`, read from its file header (empty for
/// the unnamed package).
fn file_package(db: &dyn Db, source: SourceFile) -> SmolStr {
    let header = vlie_item_tree::queries::file_header(db, source);
    match header.package.as_ref() {
        Some(pkg) => pkg
            .segments()
            .iter()
            .map(vlie_item_tree::Name::as_str)
            .collect::<Vec<_>>()
            .join(".")
            .into(),
        None => SmolStr::default(),
    }
}

/// Files grouped by `(compilation scope, dotted package)`.
type PackageFilePartition = FxHashMap<(CompilationScope, SmolStr), Arc<[FileId]>>;

/// All Kotlin (`.kt`) source files in the workspace grouped by
/// `(compilation scope, package)`. Scripts (`.kts`) are excluded because each
/// script is compiled independently.
#[salsa::tracked(returns(clone))]
fn kotlin_package_partition(db: &dyn Db) -> Arc<PackageFilePartition> {
    let mut grouped: FxHashMap<(CompilationScope, SmolStr), Vec<FileId>> = FxHashMap::default();
    if let Some(workspace) = db.workspace() {
        for &file_id in workspace.files(db).iter() {
            if vlie_salsa::is_source_path_file(db, file_id) {
                continue;
            }
            let Some(source) = db.lookup_file(file_id) else {
                continue;
            };
            if source.language(db) != Language::Kotlin {
                continue;
            }
            let key = (CompilationScope::of(db, file_id), file_package(db, source));
            grouped.entry(key).or_default().push(file_id);
        }
    }
    Arc::new(
        grouped
            .into_iter()
            .map(|(k, v)| (k, Arc::from(v)))
            .collect(),
    )
}

/// The Kotlin source files belonging to `pkg`. Backdates when files in other
/// packages or compilations change.
#[salsa::tracked(returns(clone))]
fn kotlin_package_files<'db>(db: &'db dyn Db, pkg: KotlinPackageScope<'db>) -> Arc<[FileId]> {
    let key = (pkg.scope(db).clone(), pkg.package(db).clone());
    kotlin_package_partition(db)
        .get(&key)
        .cloned()
        .unwrap_or_else(|| Arc::from([]))
}

/// Classifier declaration in one package file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TopLevelClassifier {
    name: SmolStr,
    ast_id: FileAstId,
    is_expect: bool,
    is_actual: bool,
}

/// Property declaration in one package file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TopLevelProperty {
    name: SmolStr,
    signature_key: SmolStr,
    ast_id: FileAstId,
    /// Whether it extends a type, which no classifier does.
    is_extension: bool,
    /// Whether it is deprecated at the hidden level, and leaves its name free
    /// for another property.
    is_hidden: bool,
    is_private: bool,
    is_expect: bool,
    is_actual: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FileTopLevelSummary {
    classifiers: Arc<[TopLevelClassifier]>,
    properties: Arc<[TopLevelProperty]>,
}

/// Whether `annotations`, written in the Kotlin file `file`, hide their
/// callable from the code that names it, as `@Deprecated` at the hidden level
/// does.
pub(super) fn are_hiding(db: &dyn Db, file: FileId, annotations: &[Annotation]) -> bool {
    let hidden_since = kotlin_api::source_hidden_since(db, file, annotations);
    kotlin_api::gives_way(db, file, KotlinApiAvailability::ALWAYS, hidden_since)
}

/// Top-level classifiers and properties declared by `source`, extracted from
/// its `ItemTree` so body edits leave this summary equal and Salsa backdates
/// the enclosing package query.
#[salsa::tracked(returns(clone))]
fn file_top_level_summary(db: &dyn Db, source: SourceFile) -> Arc<FileTopLevelSummary> {
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let mut imports: Option<Arc<FileImportMap<'_>>> = None;
    let mut classifiers = Vec::new();
    let mut properties = Vec::new();

    for item in tree.items.iter() {
        match item {
            Item::Class(c) => {
                if let Some(name) = &c.name {
                    classifiers.push(TopLevelClassifier {
                        name: SmolStr::new(name.as_str()),
                        ast_id: c.ast_id,
                        is_expect: c.modifiers.contains(Modifiers::EXPECT),
                        is_actual: c.modifiers.contains(Modifiers::ACTUAL),
                    });
                }
            }
            Item::TypeAlias(a) => {
                classifiers.push(TopLevelClassifier {
                    name: SmolStr::new(a.name.as_str()),
                    ast_id: a.ast_id,
                    is_expect: a.modifiers.contains(Modifiers::EXPECT),
                    is_actual: a.modifiers.contains(Modifiers::ACTUAL),
                });
            }
            Item::Property(p) => {
                let signature_key = if p.context_params.is_empty() && p.receiver_type.is_none() {
                    Some(SmolStr::default())
                } else {
                    let import_map = imports
                        .get_or_insert_with(|| vlie_name_resolution::file_import_map(db, source));
                    top_level_receiver_and_context_key(db, import_map, p).map(SmolStr::from)
                };
                if let Some(signature_key) = signature_key {
                    properties.push(TopLevelProperty {
                        name: SmolStr::new(p.name.as_str()),
                        signature_key,
                        ast_id: p.ast_id,
                        is_extension: p.receiver_type.is_some(),
                        is_hidden: are_hiding(db, source.file_id(db), &p.annotations),
                        is_private: p.visibility == Visibility::Private,
                        is_expect: p.modifiers.contains(Modifiers::EXPECT),
                        is_actual: p.modifiers.contains(Modifiers::ACTUAL),
                    });
                }
            }
            _ => {}
        }
    }

    Arc::new(FileTopLevelSummary {
        classifiers: Arc::from(classifiers),
        properties: Arc::from(properties),
    })
}

/// Counts of declarations grouped by their `expect` and `actual` modifiers.
/// Keep both flags separate because a recovered declaration can have both.
#[derive(Default)]
struct DeclarationCounts {
    ordinary: usize,
    expect_only: usize,
    actual_only: usize,
    expect_and_actual: usize,
}

impl DeclarationCounts {
    fn record(&mut self, expect: bool, actual: bool) {
        match (expect, actual) {
            (false, false) => self.ordinary += 1,
            (true, false) => self.expect_only += 1,
            (false, true) => self.actual_only += 1,
            (true, true) => self.expect_and_actual += 1,
        }
    }

    /// Counts candidates that cannot form an expect/actual pair with the
    /// declaration, including the declaration itself when compatible.
    fn compatible(&self, expect: bool, actual: bool) -> usize {
        match (expect, actual) {
            (false, false) => {
                self.ordinary + self.expect_only + self.actual_only + self.expect_and_actual
            }
            (true, false) => self.ordinary + self.expect_only,
            (false, true) => self.ordinary + self.actual_only,
            (true, true) => self.ordinary,
        }
    }
}

/// Reports each classifier that has another declaration in its bucket
/// that is not an expect/actual partner, in linear time.
fn colliding_classifiers(
    entries: &[(FileId, TopLevelClassifier)],
) -> impl Iterator<Item = &(FileId, TopLevelClassifier)> {
    let mut counts = DeclarationCounts::default();
    for (_, decl) in entries {
        counts.record(decl.is_expect, decl.is_actual);
    }
    entries.iter().filter(move |(_, decl)| {
        let self_count = usize::from(!(decl.is_expect && decl.is_actual));
        counts.compatible(decl.is_expect, decl.is_actual) > self_count
    })
}

/// The properties that share a name, counted by where they are visible:
/// non-private ones throughout the package, and private ones in their
/// declaring file alone.
#[derive(Default)]
struct PropertyCounts {
    shared: DeclarationCounts,
    private_by_file: FxHashMap<FileId, DeclarationCounts>,
}

impl PropertyCounts {
    fn of<'a>(entries: impl IntoIterator<Item = &'a (FileId, TopLevelProperty)>) -> Self {
        let mut counts = Self::default();
        for (file, decl) in entries {
            let visible = if decl.is_private {
                counts.private_by_file.entry(*file).or_default()
            } else {
                &mut counts.shared
            };
            visible.record(decl.is_expect, decl.is_actual);
        }
        counts
    }

    /// [`DeclarationCounts::compatible`] among those visible in `file`.
    fn compatible(&self, file: FileId, expect: bool, actual: bool) -> usize {
        self.shared.compatible(expect, actual)
            + self
                .private_by_file
                .get(&file)
                .map_or(0, |counts| counts.compatible(expect, actual))
    }
}

/// Reports each property that has another visible, compatible declaration
/// in its bucket, hidden ones apart.
fn colliding_properties(
    entries: &[(FileId, TopLevelProperty)],
) -> impl Iterator<Item = &(FileId, TopLevelProperty)> {
    let counts = PropertyCounts::of(entries.iter().filter(|(_, decl)| !decl.is_hidden));
    entries.iter().filter(move |(file, decl)| {
        let self_count = usize::from(!(decl.is_expect && decl.is_actual));
        !decl.is_hidden && counts.compatible(*file, decl.is_expect, decl.is_actual) > self_count
    })
}

/// Groups a module's top-level Kotlin classifiers and properties in one package
/// and records every colliding declaration under its declaring file.
#[salsa::tracked(returns(clone))]
pub fn package_top_level_redeclarations<'db>(
    db: &'db dyn Db,
    pkg: KotlinPackageScope<'db>,
) -> Arc<PackageRedeclarations> {
    let files = kotlin_package_files(db, pkg);
    let mut classifier_buckets: FxHashMap<SmolStr, Vec<(FileId, TopLevelClassifier)>> =
        FxHashMap::default();
    let mut property_buckets: FxHashMap<(SmolStr, SmolStr), Vec<(FileId, TopLevelProperty)>> =
        FxHashMap::default();

    let sources = files
        .iter()
        .filter_map(|&file_id| Some((file_id, db.lookup_file(file_id)?)));
    for (file_id, source) in sources {
        let summary = file_top_level_summary(db, source);
        for c in summary.classifiers.iter() {
            classifier_buckets
                .entry(c.name.clone())
                .or_default()
                .push((file_id, c.clone()));
        }
        for p in summary.properties.iter() {
            property_buckets
                .entry((p.name.clone(), p.signature_key.clone()))
                .or_default()
                .push((file_id, p.clone()));
        }
    }

    let mut classifiers = Collisions::default();
    for entries in classifier_buckets.values() {
        for (file, decl) in colliding_classifiers(entries) {
            classifiers.add(*file, decl.ast_id, &decl.name);
        }
    }

    let mut properties = Collisions::default();
    for entries in property_buckets.values() {
        for (file, decl) in colliding_properties(entries) {
            properties.add(*file, decl.ast_id, &decl.name);
        }
    }

    // A property that extends nothing collides with a classifier of its name
    // whatever its context parameters are.
    let mut plain: FxHashMap<&SmolStr, Vec<&(FileId, TopLevelProperty)>> = FxHashMap::default();
    for entry in property_buckets.values().flatten() {
        if !entry.1.is_extension && classifier_buckets.contains_key(&entry.1.name) {
            plain.entry(&entry.1.name).or_default().push(entry);
        }
    }
    for (name, namesakes) in plain {
        let declared = &classifier_buckets[name];
        let mut counts = DeclarationCounts::default();
        for (_, decl) in declared {
            counts.record(decl.is_expect, decl.is_actual);
        }
        for (file, decl) in &namesakes {
            if counts.compatible(decl.is_expect, decl.is_actual) > 0 {
                properties.add(*file, decl.ast_id, name);
            }
        }
        let counts = PropertyCounts::of(namesakes);
        for (file, decl) in declared {
            if !classifiers.contains(*file, decl.ast_id)
                && counts.compatible(*file, decl.is_expect, decl.is_actual) > 0
            {
                properties.add(*file, decl.ast_id, name);
            }
        }
    }

    Arc::new(PackageRedeclarations {
        properties: properties.ordered(),
        classifiers: classifiers.ordered(),
    })
}

/// The colliding declarations of each file, each once.
#[derive(Default)]
struct Collisions(FxHashMap<FileId, FxHashMap<FileAstId, SmolStr>>);

impl Collisions {
    fn add(&mut self, file: FileId, ast_id: FileAstId, name: &SmolStr) {
        self.0.entry(file).or_default().insert(ast_id, name.clone());
    }

    fn contains(&self, file: FileId, ast_id: FileAstId) -> bool {
        self.0
            .get(&file)
            .is_some_and(|found| found.contains_key(&ast_id))
    }

    /// Keep query equality independent of the order in which name buckets
    /// were visited, including after an unrelated declaration changes.
    fn ordered(self) -> FxHashMap<FileId, Arc<[TopLevelCollision]>> {
        self.0
            .into_iter()
            .map(|(file, found)| {
                let mut entries: Vec<_> = found
                    .into_iter()
                    .map(|(ast_id, name)| TopLevelCollision { ast_id, name })
                    .collect();
                entries.sort_unstable_by_key(|collision| collision.ast_id.0);
                (file, Arc::from(entries))
            })
            .collect()
    }
}

/// Build the receiver-and-context canonical key for a top-level `PropertyItem`,
/// expanding typealiases so aliased receiver/context types compare equal to
/// their targets.
fn top_level_receiver_and_context_key<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    prop: &vlie_item_tree::PropertyItem,
) -> Option<String> {
    let scope = super::SignatureScope::File {
        db,
        imports,
        type_params: &prop.type_params,
    };
    let mut key = String::new();
    for param in prop.context_params.iter() {
        key.push_str("context:");
        key.push_str(&super::canon_type_ref(&param.type_ref, &scope, None, 0)?);
        key.push('|');
    }
    if let Some(recv) = prop.receiver_type.as_ref() {
        key.push_str("recv:");
        key.push_str(&super::canon_type_ref(recv, &scope, None, 0)?);
        key.push('|');
    }
    Some(key)
}
