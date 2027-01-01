// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Package-scoped Salsa queries for Kotlin top-level redeclarations (`K05001`
//! and `K05002`).
//!
//! Reads only `ItemTree` and file headers (never `full_cst`), so body-only
//! edits leave [`file_top_level_summary`] equal and Salsa backdates
//! [`package_top_level_redeclarations`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_item_tree::{CompilationScope, FileAstId, Item, Modifiers, Visibility};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, SourceFile};

/// One Kotlin package within one compilation scope (a module's compilation).
#[salsa::interned]
pub(super) struct KotlinPackageScope {
    #[returns(ref)]
    scope: CompilationScope,
    #[returns(ref)]
    package: SmolStr,
}

/// One colliding top-level declaration in a file, identified by its `FileAstId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TopLevelCollision {
    pub(super) ast_id: FileAstId,
    pub(super) name: SmolStr,
}

/// All top-level redeclaration collisions within one `(compilation scope, package)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PackageRedeclarations {
    pub(super) properties: FxHashMap<FileId, Arc<[TopLevelCollision]>>,
    pub(super) classifiers: FxHashMap<FileId, Arc<[TopLevelCollision]>>,
}

/// Package scope key for `source`, if it is a `.kt` file.
pub(super) fn package_scope_of<'db>(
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopLevelClassifier {
    name: SmolStr,
    ast_id: FileAstId,
    is_expect: bool,
    is_actual: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopLevelProperty {
    name: SmolStr,
    signature_key: SmolStr,
    ast_id: FileAstId,
    is_private: bool,
    is_expect: bool,
    is_actual: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FileTopLevelSummary {
    classifiers: Arc<[TopLevelClassifier]>,
    properties: Arc<[TopLevelProperty]>,
}

/// Whether `annotations` includes `@Deprecated(..., level = DeprecationLevel.HIDDEN)`.
fn item_is_hidden_by_deprecation(annotations: &[vlie_item_tree::Annotation]) -> bool {
    annotations.iter().any(|ann| {
        ann.simple_name_is("Deprecated")
            && ann.arguments.iter().any(|arg| {
                arg.enum_constant
                    .as_ref()
                    .is_some_and(|c| c.as_str() == "HIDDEN")
            })
    })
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
            Item::Class(c) if !c.modifiers.contains(Modifiers::SYNTHETIC) => {
                if let Some(name) = &c.name {
                    classifiers.push(TopLevelClassifier {
                        name: SmolStr::new(name.as_str()),
                        ast_id: c.ast_id,
                        is_expect: c.modifiers.contains(Modifiers::EXPECT),
                        is_actual: c.modifiers.contains(Modifiers::ACTUAL),
                    });
                }
            }
            Item::TypeAlias(a) if !a.modifiers.contains(Modifiers::SYNTHETIC) => {
                classifiers.push(TopLevelClassifier {
                    name: SmolStr::new(a.name.as_str()),
                    ast_id: a.ast_id,
                    is_expect: a.modifiers.contains(Modifiers::EXPECT),
                    is_actual: a.modifiers.contains(Modifiers::ACTUAL),
                });
            }
            Item::Property(p)
                if !p.modifiers.contains(Modifiers::SYNTHETIC)
                    && !item_is_hidden_by_deprecation(&p.annotations) =>
            {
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

/// Reports each property that has another visible, compatible declaration
/// in its bucket. Non-private properties are visible throughout the package;
/// private properties are visible only in their declaring file.
fn colliding_properties(
    entries: &[(FileId, TopLevelProperty)],
) -> impl Iterator<Item = &(FileId, TopLevelProperty)> {
    let mut shared = DeclarationCounts::default();
    let mut private_by_file: FxHashMap<FileId, DeclarationCounts> = FxHashMap::default();
    for (file, decl) in entries {
        let counts = if decl.is_private {
            private_by_file.entry(*file).or_default()
        } else {
            &mut shared
        };
        counts.record(decl.is_expect, decl.is_actual);
    }
    entries.iter().filter(move |(file, decl)| {
        let compatible =
            |counts: &DeclarationCounts| counts.compatible(decl.is_expect, decl.is_actual);
        let visible = compatible(&shared) + private_by_file.get(file).map_or(0, compatible);
        let self_count = usize::from(!(decl.is_expect && decl.is_actual));
        visible > self_count
    })
}

/// Groups a module's top-level Kotlin classifiers and properties in one package
/// and records every colliding declaration under its declaring file.
#[salsa::tracked(returns(clone))]
pub(super) fn package_top_level_redeclarations<'db>(
    db: &'db dyn Db,
    pkg: KotlinPackageScope<'db>,
) -> Arc<PackageRedeclarations> {
    let files = kotlin_package_files(db, pkg);
    let mut classifier_buckets: FxHashMap<SmolStr, Vec<(FileId, TopLevelClassifier)>> =
        FxHashMap::default();
    let mut property_buckets: FxHashMap<(SmolStr, SmolStr), Vec<(FileId, TopLevelProperty)>> =
        FxHashMap::default();

    for &file_id in files.iter() {
        let Some(source) = db.lookup_file(file_id) else {
            continue;
        };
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

    let mut classifiers: FxHashMap<FileId, Vec<TopLevelCollision>> = FxHashMap::default();
    for entries in classifier_buckets.values() {
        if entries.len() < 2 {
            continue;
        }
        for (file, decl) in colliding_classifiers(entries) {
            classifiers
                .entry(*file)
                .or_default()
                .push(TopLevelCollision {
                    ast_id: decl.ast_id,
                    name: decl.name.clone(),
                });
        }
    }

    let mut properties: FxHashMap<FileId, Vec<TopLevelCollision>> = FxHashMap::default();
    for entries in property_buckets.values() {
        if entries.len() < 2 {
            continue;
        }
        for (file, decl) in colliding_properties(entries) {
            properties
                .entry(*file)
                .or_default()
                .push(TopLevelCollision {
                    ast_id: decl.ast_id,
                    name: decl.name.clone(),
                });
        }
    }

    Arc::new(PackageRedeclarations {
        properties: ordered_collisions(properties),
        classifiers: ordered_collisions(classifiers),
    })
}

/// Keep query equality independent of the order in which name buckets
/// were visited, including after an unrelated declaration changes.
fn ordered_collisions(
    collisions: FxHashMap<FileId, Vec<TopLevelCollision>>,
) -> FxHashMap<FileId, Arc<[TopLevelCollision]>> {
    collisions
        .into_iter()
        .map(|(file, mut entries)| {
            entries.sort_unstable_by(|a, b| (a.ast_id.0, &a.name).cmp(&(b.ast_id.0, &b.name)));
            (file, Arc::from(entries))
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn package_collision_counts_match_pairwise_visibility_and_modifiers() {
        // Generate triples, including malformed expect-actual combinations,
        // both visibilities and same-file versus cross-file declarations.
        for a in 0..16u32 {
            for b in 0..16u32 {
                for c in 0..16u32 {
                    let entries: Vec<_> = [a, b, c]
                        .into_iter()
                        .enumerate()
                        .map(|(index, bits)| {
                            (
                                FileId::new(bits & 1),
                                TopLevelProperty {
                                    name: SmolStr::new_static("p"),
                                    signature_key: SmolStr::default(),
                                    ast_id: FileAstId(u32::try_from(index).expect("three entries")),
                                    is_private: bits & 2 != 0,
                                    is_expect: bits & 4 != 0,
                                    is_actual: bits & 8 != 0,
                                },
                            )
                        })
                        .collect();
                    let expected: Vec<_> = entries
                        .iter()
                        .enumerate()
                        .filter(|(i, (file, decl))| {
                            entries.iter().enumerate().any(|(j, (other_file, other))| {
                                j != *i
                                    && (other_file == file || !other.is_private)
                                    && !(decl.is_expect && other.is_actual
                                        || decl.is_actual && other.is_expect)
                            })
                        })
                        .map(|(_, (_, decl))| decl.ast_id)
                        .collect();
                    let actual: Vec<_> = colliding_properties(&entries)
                        .map(|(_, decl)| decl.ast_id)
                        .collect();
                    assert_eq!(actual, expected);

                    let classifiers: Vec<_> = entries
                        .iter()
                        .map(|(file, decl)| {
                            (
                                *file,
                                TopLevelClassifier {
                                    name: decl.name.clone(),
                                    ast_id: decl.ast_id,
                                    is_expect: decl.is_expect,
                                    is_actual: decl.is_actual,
                                },
                            )
                        })
                        .collect();
                    let expected: Vec<_> = classifiers
                        .iter()
                        .enumerate()
                        .filter(|(i, (_, decl))| {
                            classifiers.iter().enumerate().any(|(j, (_, other))| {
                                j != *i
                                    && !(decl.is_expect && other.is_actual
                                        || decl.is_actual && other.is_expect)
                            })
                        })
                        .map(|(_, (_, decl))| decl.ast_id)
                        .collect();
                    let actual: Vec<_> = colliding_classifiers(&classifiers)
                        .map(|(_, decl)| decl.ast_id)
                        .collect();
                    assert_eq!(actual, expected);
                }
            }
        }
    }

    #[test]
    fn package_collision_order_is_independent_of_bucket_iteration() {
        let file = FileId::new(1);
        let collision = |ast_id, name: &str| TopLevelCollision {
            ast_id: FileAstId(ast_id),
            name: SmolStr::new(name),
        };
        let entries = vec![collision(4, "Z"), collision(1, "A"), collision(2, "B")];
        let reversed = entries.iter().rev().cloned().collect();
        let first = ordered_collisions(FxHashMap::from_iter([(file, entries)]));
        let second = ordered_collisions(FxHashMap::from_iter([(file, reversed)]));
        assert_eq!(first, second);
        assert!(
            first[&file]
                .windows(2)
                .all(|pair| pair[0].ast_id.0 < pair[1].ast_id.0)
        );
    }

    /// Package-level redeclarations recompute when a top-level declaration in
    /// the package changes, backdate without re-executing on body-only edits,
    /// and invalidate emitted diagnostics in both colliding files.
    #[test]
    fn package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit() {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (a, a_id) = db.add_file_at(
            "p/A.kt",
            "package p\nclass Config { fun f() = 1 }\n",
            Language::Kotlin,
        );
        let (b, b_id) = db.add_file_at("p/B.kt", "package p\nclass Other\n", Language::Kotlin);
        db.seal_workspace();

        let query = |db: &dyn Db| {
            let pkg =
                KotlinPackageScope::new(db, CompilationScope::of(db, a_id), SmolStr::new("p"));
            package_top_level_redeclarations(db, pkg)
        };
        let take_exec_count = || {
            logs.lock()
                .take()
                .unwrap_or_default()
                .iter()
                .filter(|line| line.contains("package_top_level_redeclarations("))
                .count()
        };

        *logs.lock() = Some(Vec::new());
        assert!(query(db.db()).classifiers.is_empty());
        assert_eq!(take_exec_count(), 1, "initial query must execute once");
        assert!(crate::all_diagnostics(db.db(), a).is_empty());
        assert!(crate::all_diagnostics(db.db(), b).is_empty());

        // Introduce a cross-file collision in B.kt: package query re-executes
        // and both A.kt and B.kt report K05002 through all_diagnostics.
        db.set_file_text(b, "package p\nclass Config\n");
        *logs.lock() = Some(Vec::new());
        let redecl = query(db.db());
        assert_eq!(
            take_exec_count(),
            1,
            "top-level edit must re-execute package query"
        );
        assert_eq!(redecl.classifiers.get(&a_id).map(|v| v.len()), Some(1));
        assert_eq!(redecl.classifiers.get(&b_id).map(|v| v.len()), Some(1));
        assert!(
            crate::all_diagnostics(db.db(), a)
                .iter()
                .any(|d| d.kind == DiagnosticKind::KClassifierRedeclaration)
        );
        assert!(
            crate::all_diagnostics(db.db(), b)
                .iter()
                .any(|d| d.kind == DiagnosticKind::KClassifierRedeclaration)
        );

        // Body-only edit in A.kt leaves file_top_level_summary equal, so Salsa
        // backdates package_top_level_redeclarations without re-executing it.
        db.set_file_text(a, "package p\nclass Config { fun f() = 42 }\n");
        *logs.lock() = Some(Vec::new());
        let redecl_after_body = query(db.db());
        assert_eq!(
            take_exec_count(),
            0,
            "body-only edit must backdate package_top_level_redeclarations"
        );
        assert_eq!(redecl_after_body, redecl);

        // Rename B.kt's class back: package query re-executes and both files clear.
        db.set_file_text(b, "package p\nclass Renamed\n");
        *logs.lock() = Some(Vec::new());
        assert!(query(db.db()).classifiers.is_empty());
        assert_eq!(
            take_exec_count(),
            1,
            "top-level rename must re-execute package query"
        );
        assert!(crate::all_diagnostics(db.db(), a).is_empty());
        assert!(crate::all_diagnostics(db.db(), b).is_empty());
    }
}
