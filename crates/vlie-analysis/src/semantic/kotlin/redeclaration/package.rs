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
use vlie_common::{FileId, Language};
use vlie_def::{FileAstId, Item, Modifiers, TypeParam, TypeRef, Visibility};
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, SourceFile};

use crate::compilation_scope::CompilationScope;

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
    let header = vlie_def::queries::file_header(db, source);
    match header.package.as_ref() {
        Some(pkg) => pkg
            .segments()
            .iter()
            .map(vlie_def::Name::as_str)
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
fn item_is_hidden_by_deprecation(annotations: &[vlie_def::Annotation]) -> bool {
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
    let tree = vlie_def::queries::item_tree(db, source);
    let file_id = source.file_id(db);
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
                    let import_map =
                        imports.get_or_insert_with(|| vlie_resolve::file_import_map(db, source));
                    top_level_receiver_and_context_key(db, file_id, import_map, p)
                        .map(SmolStr::from)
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

/// Whether two declarations form an `expect`/`actual` pair (owned by the
/// multiplatform expect/actual checker rather than redeclaration).
fn is_expect_actual_pair(a_expect: bool, a_actual: bool, b_expect: bool, b_actual: bool) -> bool {
    (a_expect && b_actual) || (a_actual && b_expect)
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
        for (i, (file, decl)) in entries.iter().enumerate() {
            let collides = entries.iter().enumerate().any(|(j, (_, other))| {
                j != i
                    && !is_expect_actual_pair(
                        decl.is_expect,
                        decl.is_actual,
                        other.is_expect,
                        other.is_actual,
                    )
            });
            if collides {
                classifiers
                    .entry(*file)
                    .or_default()
                    .push(TopLevelCollision {
                        ast_id: decl.ast_id,
                        name: decl.name.clone(),
                    });
            }
        }
    }

    let mut properties: FxHashMap<FileId, Vec<TopLevelCollision>> = FxHashMap::default();
    for entries in property_buckets.values() {
        if entries.len() < 2 {
            continue;
        }
        for (i, (file, decl)) in entries.iter().enumerate() {
            // A `private` top-level property is visible only in its own file,
            // so it never collides with a property in another file unless that
            // other property is visible here (non-private).
            let collides = entries.iter().enumerate().any(|(j, (other_file, other))| {
                j != i
                    && (*other_file == *file || !other.is_private)
                    && !is_expect_actual_pair(
                        decl.is_expect,
                        decl.is_actual,
                        other.is_expect,
                        other.is_actual,
                    )
            });
            if collides {
                properties
                    .entry(*file)
                    .or_default()
                    .push(TopLevelCollision {
                        ast_id: decl.ast_id,
                        name: decl.name.clone(),
                    });
            }
        }
    }

    Arc::new(PackageRedeclarations {
        properties: properties
            .into_iter()
            .map(|(f, v)| (f, Arc::from(v)))
            .collect(),
        classifiers: classifiers
            .into_iter()
            .map(|(f, v)| (f, Arc::from(v)))
            .collect(),
    })
}

/// Build the receiver-and-context canonical key for a top-level `PropertyItem`,
/// expanding typealiases so aliased receiver/context types compare equal to
/// their targets.
fn top_level_receiver_and_context_key<'db>(
    db: &'db dyn Db,
    file: FileId,
    imports: &FileImportMap<'db>,
    prop: &vlie_def::PropertyItem,
) -> Option<String> {
    let mut key = String::new();
    for param in prop.context_params.iter() {
        key.push_str("context:");
        key.push_str(&canon_top_level_type_ref(
            db,
            file,
            imports,
            &param.type_ref,
            &prop.type_params,
            0,
        )?);
        key.push('|');
    }
    if let Some(recv) = prop.receiver_type.as_ref() {
        key.push_str("recv:");
        key.push_str(&canon_top_level_type_ref(
            db,
            file,
            imports,
            recv,
            &prop.type_params,
            0,
        )?);
        key.push('|');
    }
    Some(key)
}

/// Canonicalize a top-level `TypeRef` with typealias expansion, returning
/// `None` if any named head is a type parameter, unresolved, or unsupported.
/// `alias_depth` bounds only typealias expansion recursion so deeply nested
/// non-aliased signatures remain comparable.
fn canon_top_level_type_ref<'db>(
    db: &'db dyn Db,
    file: FileId,
    imports: &FileImportMap<'db>,
    tr: &TypeRef,
    type_params: &[TypeParam],
    alias_depth: u8,
) -> Option<String> {
    use vlie_types::Nullability;
    match tr {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            if qualifier.is_empty() && type_params.iter().any(|tp| tp.name == *name) {
                return None;
            }
            if alias_depth > 8 {
                return None;
            }
            if let Some(expanded) = vlie_def::expand_type_alias(db, file, tr) {
                return canon_top_level_type_ref(
                    db,
                    file,
                    imports,
                    &expanded,
                    type_params,
                    alias_depth + 1,
                );
            }
            let tid = vlie_resolve::resolve_type_ref_to_id(db, imports, tr)?;
            let base = format!("{:?}", tid.fqn(db));
            let mut args = Vec::with_capacity(type_args.len());
            for a in type_args.iter() {
                args.push(canon_top_level_type_ref(
                    db,
                    file,
                    imports,
                    a,
                    type_params,
                    alias_depth,
                )?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            Some(format!("{base}<{}>{nul}", args.join(",")))
        }
        TypeRef::Array { element, .. } => Some(format!(
            "[{}]",
            canon_top_level_type_ref(db, file, imports, element, type_params, alias_depth)?
        )),
        TypeRef::Primitive(p) => Some(format!("p:{p:?}")),
        TypeRef::Annotated { inner, .. } => {
            canon_top_level_type_ref(db, file, imports, inner, type_params, alias_depth)
        }
        TypeRef::DefinitelyNonNull(inner) => Some(format!(
            "{} & Any",
            canon_top_level_type_ref(db, file, imports, inner, type_params, alias_depth)?
        )),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => {
            let recv = match receiver {
                Some(r) => format!(
                    "{}.",
                    canon_top_level_type_ref(db, file, imports, r, type_params, alias_depth)?
                ),
                None => String::new(),
            };
            let mut ps = Vec::with_capacity(context.len() + params.len());
            for p in context.iter().chain(params.iter()) {
                ps.push(canon_top_level_type_ref(
                    db,
                    file,
                    imports,
                    p,
                    type_params,
                    alias_depth,
                )?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            let s = if *suspend { "suspend " } else { "" };
            Some(format!(
                "{s}fn {recv}({})->{}{nul}",
                ps.join(","),
                canon_top_level_type_ref(db, file, imports, ret, type_params, alias_depth)?
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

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
