// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The file that declares what a Kotlin multiplatform view of a shared
//! source file holds.
//!
//! Bootstrap gives a file of a common source set one view (`FileId`) in the
//! source set that owns it and one in each compilation that refines that
//! source set through `kmp_depends_on`, so each platform compilation reads
//! the file in its own resolution context. kotlinc compiles a common source
//! set once and each platform compilation refines it with its `actual`
//! declarations, so the file's declarations have one identity: the view of
//! the least refined compilation is their declaring file, and every
//! refining view maps to it.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::FileId;

use crate::{CompilationId, Db, DeclOrigin, FileCompilations};

/// The declaring file of each refining view of a shared source file, keyed
/// by the view. A file that declares its own contents has no entry.
#[derive(Debug, Default, PartialEq, Eq)]
struct DeclaringFiles {
    by_view: FxHashMap<FileId, FileId>,
}

/// The file whose declarations `file` holds: the view of the least refined
/// compilation among the views of `file`'s path whose compilations `file`'s
/// compilation refines along `kmp_depends_on`, or `file` itself when no
/// such view exists. A view of a root two unrelated compilations compile,
/// such as a multi-release variant, keeps its own declarations, because
/// each compilation builds its own classes from it.
pub fn declaring_file(db: &dyn Db, file: FileId) -> FileId {
    let Some(table) = db.file_compilations() else {
        return file;
    };
    // Independent compilations declare their own files. Skip the shared
    // map on this hot path through source declaration interning.
    if table.refinement(db).is_empty() {
        return file;
    }
    declaring_files(db, table)
        .by_view
        .get(&file)
        .copied()
        .unwrap_or(file)
}

/// Whether `a` and `b` hold the same declarations: the same file, or two
/// views of one shared file whose [`declaring_file`] agrees.
pub fn same_declaring_file(db: &dyn Db, a: FileId, b: FileId) -> bool {
    a == b || declaring_file(db, a) == declaring_file(db, b)
}

/// The physical sources with multiple compilation views. Empty logical
/// paths are synthetic inputs and never identify a shared source.
#[salsa::tracked(returns(ref))]
fn shared_sources(db: &dyn Db, workspace: crate::Workspace) -> FxHashMap<SmolStr, Arc<[FileId]>> {
    let mut by_path: FxHashMap<SmolStr, Vec<FileId>> = FxHashMap::default();
    for &file in workspace.files(db).iter() {
        if let Some(source) = db.lookup_file(file)
            && !source.path(db).is_empty()
        {
            by_path
                .entry(source.path(db).clone())
                .or_default()
                .push(file);
        }
    }
    by_path
        .into_iter()
        .filter(|(_, views)| views.len() > 1)
        .map(|(path, views)| (path, Arc::from(views)))
        .collect()
}

/// The views of one physical source in workspace order, including unrelated
/// compilations of the same path. The path-only index is retained across text
/// edits. An unshared or synthetic input has just its own file ID.
pub fn physical_views(db: &dyn Db, file: FileId) -> Arc<[FileId]> {
    if let Some(workspace) = db.workspace()
        && let Some(source) = db.lookup_file(file)
        && let Some(views) = shared_sources(db, workspace).get(source.path(db))
    {
        return Arc::clone(views);
    }
    Arc::from([file])
}

/// Every refining view's declaring file, derived from the workspace's file
/// paths and the compilation table's refinement edges. Reads no file text,
/// so an edit leaves it valid.
#[salsa::tracked(returns(ref))]
fn declaring_files(db: &dyn Db, table: FileCompilations) -> DeclaringFiles {
    let Some(workspace) = db.workspace() else {
        return DeclaringFiles::default();
    };
    let refinement = table.refinement(db);
    let by_file = table.by_file(db);
    let mut by_view = FxHashMap::default();
    for shared in shared_sources(db, workspace).values() {
        let views: Vec<(FileId, &CompilationId)> = shared
            .iter()
            .filter_map(|&file| Some((file, by_file.get(&file)?)))
            .collect();
        // A view declares its contents when its compilation refines no other
        // view's.
        let (declaring, refining): (Vec<_>, Vec<_>) = views
            .iter()
            .copied()
            .partition(|(_, id)| !views.iter().any(|(_, other)| refinement.refines(id, other)));
        for (view, id) in refining {
            // The first in workspace order, where a view refines several.
            if let Some(&(file, _)) = declaring.iter().find(|(_, d)| refinement.refines(id, d)) {
                by_view.insert(view, file);
            }
        }
    }
    DeclaringFiles { by_view }
}

impl DeclOrigin {
    /// The same origin, with the file of a source declaration named by its
    /// [`declaring_file`].
    pub fn in_declaring_file(self, db: &dyn Db) -> Self {
        match self {
            DeclOrigin::Source(file) => DeclOrigin::Source(declaring_file(db, file)),
            DeclOrigin::Anonymous {
                file,
                top_level,
                nesting,
                owner,
                inner,
                anon_index,
            } => DeclOrigin::Anonymous {
                file: declaring_file(db, file),
                top_level,
                nesting,
                owner,
                inner,
                anon_index,
            },
            DeclOrigin::Local {
                file,
                top_level,
                nesting,
                owner,
                inner,
                local_index,
            } => DeclOrigin::Local {
                file: declaring_file(db, file),
                top_level,
                nesting,
                owner,
                inner,
                local_index,
            },
            DeclOrigin::MethodTypeParams {
                file,
                top_level,
                nesting,
                member_index,
            } => DeclOrigin::MethodTypeParams {
                file: declaring_file(db, file),
                top_level,
                nesting,
                member_index,
            },
            DeclOrigin::InnerMethodTypeParams {
                class_origin,
                member_index,
            } => DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(class_origin.in_declaring_file(db)),
                member_index,
            },
            DeclOrigin::Schema {
                mut location,
                columns,
            } => {
                location.file = declaring_file(db, location.file);
                DeclOrigin::Schema { location, columns }
            }
            origin @ (DeclOrigin::Bytecode
            | DeclOrigin::BytecodeMethodTypeParams { .. }
            | DeclOrigin::Error) => origin,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use parking_lot::Mutex;
    use salsa::Setter;
    use vlie_common::Language;

    use super::*;
    use crate::{Compilation, FqName, TestDb, TypeId};

    fn id(name: &str) -> CompilationId {
        CompilationId {
            module: "app".into(),
            name: name.into(),
        }
    }

    fn sets(edges: &[(&str, &[&str])]) -> BTreeMap<CompilationId, Compilation> {
        edges
            .iter()
            .map(|(name, parents)| {
                let compilation = Compilation {
                    kmp_depends_on: parents.iter().map(|parent| id(parent)).collect(),
                    ..Compilation::default()
                };
                (id(name), compilation)
            })
            .collect()
    }

    /// One view of `A.kt` in each compilation of `views`, in that order.
    fn views(views: &[&str], edges: &[(&str, &[&str])]) -> (TestDb, Vec<FileId>, FileCompilations) {
        let mut fixture = TestDb::new();
        let files: Vec<FileId> = views
            .iter()
            .map(|_| fixture.add_file_at("A.kt", "class A", Language::Kotlin).1)
            .collect();
        fixture.seal_workspace();
        let by_file = files.iter().copied().zip(views.iter().map(|v| id(v)));
        let table = FileCompilations::new(fixture.db(), by_file.collect(), sets(edges));
        fixture.db_mut().set_file_compilations(table);
        (fixture, files, table)
    }

    const DIAMOND: &[(&str, &[&str])] = &[
        ("common", &[]),
        ("native", &["common"]),
        ("jvm", &["common"]),
        ("apple", &["native", "common"]),
    ];

    #[test]
    fn skips_declaring_files_until_a_compilation_refines_another() {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut fixture = TestDb::with_logs(Arc::clone(&logs));
        let (_, java) = fixture.add_java("class J {}");
        let (_, common) = fixture.add_file_at("A.kt", "class A", Language::Kotlin);
        let (_, platform) = fixture.add_file_at("A.kt", "class A", Language::Kotlin);
        fixture.seal_workspace();
        let table = FileCompilations::new(
            fixture.db(),
            BTreeMap::from([
                (java, id("java")),
                (common, id("common")),
                (platform, id("jvm")),
            ]),
            sets(&[("java", &[]), ("common", &[]), ("jvm", &[])]),
        );
        fixture.db_mut().set_file_compilations(table);

        assert_eq!(declaring_file(fixture.db(), java), java);
        assert_eq!(declaring_file(fixture.db(), platform), platform);
        assert!(
            logs.lock()
                .as_ref()
                .unwrap()
                .iter()
                .all(|event| !event.contains("declaring_files")),
            "independent compilations must bypass the shared declaring-file query"
        );

        table.set_compilations(fixture.db_mut()).to(sets(&[
            ("java", &[]),
            ("common", &[]),
            ("jvm", &["common"]),
        ]));
        assert_eq!(declaring_file(fixture.db(), java), java);
        assert_eq!(declaring_file(fixture.db(), platform), common);
    }

    #[test]
    fn every_view_is_declared_in_the_least_refined_source_set() {
        let (fixture, files, _) = views(&["apple", "native", "common", "jvm"], DIAMOND);
        for &file in &files {
            assert_eq!(declaring_file(fixture.db(), file), files[2], "{file:?}");
        }
    }

    /// Without a common view, `apple` maps to the `native` it refines, and
    /// `jvm`, which refines neither, compiles classes of its own.
    #[test]
    fn unrelated_compilations_of_one_file_each_declare_it() {
        let (fixture, files, _) = views(&["apple", "native", "jvm"], DIAMOND);
        let db = fixture.db();
        assert_eq!(declaring_file(db, files[0]), files[1]);
        assert_eq!(declaring_file(db, files[1]), files[1]);
        assert_eq!(declaring_file(db, files[2]), files[2]);
        assert!(same_declaring_file(db, files[0], files[1]));
        assert!(!same_declaring_file(db, files[0], files[2]));
    }

    #[test]
    fn a_type_has_one_identity_until_its_views_stop_refining_the_common_set() {
        let (mut fixture, files, table) = views(&["common", "jvm"], DIAMOND);
        let same = |db: &dyn Db| {
            let of = |file| {
                let name = FqName::from_segments("", &["A"]);
                TypeId::new(db, DeclOrigin::Source(file), name)
            };
            of(files[0]) == of(files[1])
        };
        assert!(same(fixture.db()));
        table
            .set_compilations(fixture.db_mut())
            .to(sets(&[("common", &[]), ("jvm", &[])]));
        assert!(!same(fixture.db()));
    }

    #[test]
    fn decl_origin_in_declaring_file_rewrites_every_source_variant() {
        let (fixture, files, _) = views(&["common", "jvm"], DIAMOND);
        let db = fixture.db();
        let common = files[0];
        let jvm = files[1];

        let anon = DeclOrigin::Anonymous {
            file: jvm,
            top_level: Some(0),
            nesting: Box::new([]),
            owner: crate::BodyOwner::Member(0),
            inner: Box::new([]),
            anon_index: 1,
        };
        assert_eq!(
            anon.in_declaring_file(db),
            DeclOrigin::Anonymous {
                file: common,
                top_level: Some(0),
                nesting: Box::new([]),
                owner: crate::BodyOwner::Member(0),
                inner: Box::new([]),
                anon_index: 1,
            }
        );

        let local = DeclOrigin::Local {
            file: jvm,
            top_level: None,
            nesting: Box::new([]),
            owner: crate::BodyOwner::Script,
            inner: Box::new([]),
            local_index: 0,
        };
        let inner_tp = DeclOrigin::InnerMethodTypeParams {
            class_origin: Box::new(local),
            member_index: 2,
        };
        assert_eq!(
            inner_tp.in_declaring_file(db),
            DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(DeclOrigin::Local {
                    file: common,
                    top_level: None,
                    nesting: Box::new([]),
                    owner: crate::BodyOwner::Script,
                    inner: Box::new([]),
                    local_index: 0,
                }),
                member_index: 2,
            }
        );

        let mtp = DeclOrigin::MethodTypeParams {
            file: jvm,
            top_level: 0,
            nesting: Box::new([]),
            member_index: 3,
        };
        assert_eq!(
            mtp.in_declaring_file(db),
            DeclOrigin::MethodTypeParams {
                file: common,
                top_level: 0,
                nesting: Box::new([]),
                member_index: 3,
            }
        );

        let schema = |file| DeclOrigin::Schema {
            location: crate::SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::new([1]),
                owner: crate::BodyOwner::Member(0),
                inner: Box::new([]),
                call: 4,
            },
            columns: Arc::from([SmolStr::new("name")]),
        };
        assert_eq!(schema(jvm).in_declaring_file(db), schema(common));
        assert_eq!(
            DeclOrigin::Source(jvm).in_declaring_file(db),
            DeclOrigin::Source(common)
        );

        assert_eq!(
            DeclOrigin::Bytecode.in_declaring_file(db),
            DeclOrigin::Bytecode
        );
        assert_eq!(DeclOrigin::Error.in_declaring_file(db), DeclOrigin::Error);
    }
}
