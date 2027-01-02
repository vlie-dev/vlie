// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter;
use smol_str::SmolStr;
use vlie_core::Language;

use vlie_salsa::{Compilation, FqName, TypeId};
use vlie_salsa::{
    CompilationId, Db, DeclOrigin, FileCompilations, FileId, Workspace, declaring_file,
    physical_views, same_declaring_file,
};
use vlie_test_mocks::TestDb;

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

/// Source sets that refine each other in a circle have no least refined one,
/// so each view of their file declares what it holds.
#[test]
fn views_that_refine_each_other_in_a_circle_each_declare_the_file() {
    let (fixture, files, _) = views(
        &["a", "b", "common"],
        &[("a", &["b"]), ("b", &["a"]), ("common", &[])],
    );
    for &file in &files {
        assert_eq!(declaring_file(fixture.db(), file), file, "{file:?}");
    }
}

/// A view that refines several unrelated ones is declared by the first of
/// them in workspace order.
#[test]
fn a_view_of_two_unrelated_sets_is_declared_by_the_first() {
    let edges: &[(&str, &[&str])] = &[("left", &[]), ("right", &[]), ("both", &["left", "right"])];
    for order in [["both", "left", "right"], ["both", "right", "left"]] {
        let (fixture, files, _) = views(&order, edges);
        assert_eq!(declaring_file(fixture.db(), files[0]), files[1]);
    }
}

/// The views of a file are those the workspace lists: none is shared before
/// the workspace is known, and a listed file the database doesn't hold is
/// nobody's view.
#[test]
fn a_file_is_shared_only_among_the_files_of_the_workspace() {
    let mut fixture = TestDb::new();
    let mut add = |path: &str| fixture.add_file_at(path, "class A", Language::Kotlin).1;
    let [first, other, second, unlisted] = ["A.kt", "B.kt", "A.kt", "A.kt"].map(&mut add);
    let nameless = ["", ""].map(&mut add);
    let unheld = FileId::new(99);
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(first, id("common")), (second, id("jvm"))]),
        sets(DIAMOND),
    );
    fixture.db_mut().set_file_compilations(table);
    let of = |fixture: &TestDb, file| physical_views(fixture.db(), file).to_vec();
    assert_eq!(of(&fixture, first), [first]);
    assert_eq!(declaring_file(fixture.db(), second), second);

    let listed = [second, other, unheld, first, nameless[0], nameless[1]];
    let workspace = Workspace::new(fixture.db(), Arc::from(listed));
    fixture.db_mut().set_workspace_handle(workspace);
    for (file, expected) in [
        (first, &[second, first][..]),
        (second, &[second, first]),
        // A file outside the workspace still sees the views of its path.
        (unlisted, &[second, first]),
        (other, &[other]),
        (unheld, &[unheld]),
        (nameless[0], &[nameless[0]]),
    ] {
        assert_eq!(of(&fixture, file), expected, "{file:?}");
    }
    assert_eq!(declaring_file(fixture.db(), second), first);
}

/// An edit of a shared file's text leaves the index of views and the
/// declaring files as they are, and a move of one view builds both again.
#[test]
fn only_a_move_of_a_file_changes_what_views_it_has() {
    let logs = Arc::new(Mutex::new(None));
    let mut fixture = TestDb::with_logs(Arc::clone(&logs));
    let files = ["A.kt", "A.kt"].map(|path| fixture.add_file_at(path, "", Language::Kotlin));
    let ids = files.map(|(_, id)| id);
    fixture.seal_workspace();
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(ids[0], id("common")), (ids[1], id("jvm"))]),
        sets(DIAMOND),
    );
    fixture.db_mut().set_file_compilations(table);
    // The declaring file of each view, and which shared queries ran for it.
    let read = |fixture: &TestDb| {
        *logs.lock() = Some(Vec::new());
        let declared = ids.map(|file| declaring_file(fixture.db(), file));
        let ran: Vec<String> = logs.lock().take().unwrap();
        let count = |query| ran.iter().filter(|event| event.contains(query)).count();
        (
            declared,
            [count("shared_sources"), count("declaring_files")],
        )
    };
    assert_eq!(read(&fixture), ([ids[0], ids[0]], [1, 1]));
    fixture.set_file_text(files[1].0, "class Edited");
    assert_eq!(read(&fixture), ([ids[0], ids[0]], [0, 0]));
    files[1].0.set_path(fixture.db_mut()).to("B.kt".into());
    assert_eq!(read(&fixture), (ids, [1, 1]));
}
