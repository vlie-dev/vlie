// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter;
use smol_str::SmolStr;
use vlie_core::Language;

use vlie_salsa::{Compilation, FqName, TestDb, TypeId};
use vlie_salsa::{
    CompilationId, Db, DeclOrigin, FileCompilations, FileId, declaring_file, same_declaring_file,
};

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
        owner: vlie_salsa::BodyOwner::Member(0),
        inner: Box::new([]),
        anon_index: 1,
    };
    assert_eq!(
        anon.in_declaring_file(db),
        DeclOrigin::Anonymous {
            file: common,
            top_level: Some(0),
            nesting: Box::new([]),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::new([]),
            anon_index: 1,
        }
    );

    let local = DeclOrigin::Local {
        file: jvm,
        top_level: None,
        nesting: Box::new([]),
        owner: vlie_salsa::BodyOwner::Script,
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
                owner: vlie_salsa::BodyOwner::Script,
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
        location: vlie_salsa::SchemaLocation {
            file,
            top_level: Some(0),
            nesting: Box::new([1]),
            owner: vlie_salsa::BodyOwner::Member(0),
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
