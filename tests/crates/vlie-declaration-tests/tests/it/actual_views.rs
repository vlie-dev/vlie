// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use salsa::Setter;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};

use vlie_declaration_index::{
    ClassViewKey, ScopedTypeIndex, canonical_in_view, workspace_type_index,
};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

fn sets(jvm_refines: &[&str]) -> BTreeMap<CompilationId, Compilation> {
    let refining = |parents: &[&str]| Compilation {
        kmp_depends_on: parents.iter().map(|parent| id(parent)).collect(),
        ..Compilation::default()
    };
    BTreeMap::from([
        (id("common"), refining(&[])),
        (id("jvm"), refining(jvm_refines)),
        (id("native"), refining(&["common"])),
    ])
}

/// Each compilation's lookups and its reading of the `expect` class
/// follow the refinement edges, before and after they change.
#[test]
fn a_compilation_reads_its_own_actual_while_it_refines_the_expect() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin("package p\nexpect class C { class N }");
    let (_, jvm) = fixture.add_kotlin("package p\nactual class C { actual class N }");
    let (_, native) = fixture.add_kotlin("package p\nactual class C { actual class N }");
    fixture.seal_workspace();
    let by_file = [
        (common, id("common")),
        (jvm, id("jvm")),
        (native, id("native")),
    ];
    let table = FileCompilations::new(fixture.db(), by_file.into(), sets(&["common"]));
    fixture.db_mut().set_file_compilations(table);
    let read = |db: &dyn Db, from: FileId| {
        let source = |tid: TypeId<'_>| match tid.origin(db) {
            DeclOrigin::Source(file) => file,
            origin => panic!("{origin:?}"),
        };
        let expect = workspace_type_index(db)
            .lookup("p", "C")
            .iter()
            .copied()
            .find(|&tid| source(tid) == common)
            .unwrap();
        let nested = vlie_declaration_index::declared_nested_type_id(db, expect, "N").unwrap();
        let view = ClassViewKey::of_file(db, from);
        let visible = ScopedTypeIndex::new(db, from).lookup("p", "C");
        (
            visible.iter().map(|&tid| source(tid)).collect::<Vec<_>>(),
            source(canonical_in_view(db, view, expect)),
            source(canonical_in_view(db, view, nested)),
        )
    };
    assert_eq!(read(fixture.db(), common), (vec![common], common, common));
    assert_eq!(read(fixture.db(), jvm), (vec![jvm], jvm, jvm));
    assert_eq!(read(fixture.db(), native), (vec![native], native, native));

    table.set_compilations(fixture.db_mut()).to(sets(&[]));
    assert_eq!(read(fixture.db(), jvm), (vec![jvm], common, common));
    assert_eq!(read(fixture.db(), native), (vec![native], native, native));
}

/// Actual aliases substitute the class in the refining target only, including
/// nested classes. Removing the refinement changes the identity back.
#[test]
fn actual_typealias_class_identity_follows_refinement() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin("package p\nexpect class C<T> { class N }");
    let (_, jvm) =
        fixture.add_kotlin("package p\nclass Jvm<T> { class N }\nactual typealias C<T> = Jvm<T>");
    let (_, native) = fixture
        .add_kotlin("package p\nclass Native<T> { class N }\nactual typealias C<T> = Native<T>");
    fixture.seal_workspace();
    let table = FileCompilations::new(
        fixture.db(),
        [
            (common, id("common")),
            (jvm, id("jvm")),
            (native, id("native")),
        ]
        .into(),
        sets(&["common"]),
    );
    fixture.db_mut().set_file_compilations(table);
    let read = |db: &dyn Db, from: FileId, name: &str| {
        let index = workspace_type_index(db);
        let expect = index.lookup("p", "C")[0];
        let target = index.lookup("p", name)[0];
        let nested = vlie_declaration_index::declared_nested_type_id(db, expect, "N").unwrap();
        let target_nested =
            vlie_declaration_index::declared_nested_type_id(db, target, "N").unwrap();
        let view = ClassViewKey::of_file(db, from);
        assert_eq!(canonical_in_view(db, view, expect), target);
        assert_eq!(canonical_in_view(db, view, nested), target_nested);
    };
    read(fixture.db(), common, "C");
    read(fixture.db(), jvm, "Jvm");
    read(fixture.db(), native, "Native");
    table.set_compilations(fixture.db_mut()).to(sets(&[]));
    read(fixture.db(), jvm, "C");
    read(fixture.db(), native, "Native");
}
