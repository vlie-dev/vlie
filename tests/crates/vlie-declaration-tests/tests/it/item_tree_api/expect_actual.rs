// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use vlie_test_mocks::TestDb;

use vlie_item_tree::expect_actual::{
    ExpectActualKind, expected_constructor_defaults, workspace_expect_actual_index,
};
use vlie_item_tree::{Item, queries::item_tree};
use vlie_salsa::CompilationId;

#[test]
fn intermediate_sets_refine_only_their_own_ancestors() {
    let mut db = TestDb::new();
    let (_, common) = db.add_kotlin("package p\nexpect class C { fun f(i: Int) }");
    let (_, apple) = db.add_kotlin("package p\nactual class C { actual fun f(i: Int) {} }");
    let (_, other) = db.add_kotlin("package p\nactual class C");
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let set = |parents: &[&str]| vlie_salsa::Compilation {
        kmp_depends_on: parents.iter().map(|name| id(name)).collect(),
        ..Default::default()
    };
    let table = vlie_salsa::FileCompilations::builder(
        BTreeMap::from([
            (common, id("common")),
            (apple, id("apple")),
            (other, id("other")),
        ]),
        BTreeMap::from([
            (id("common"), set(&[])),
            (id("native"), set(&["common"])),
            (id("apple"), set(&["native"])),
            (id("other"), set(&[])),
        ]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let index = workspace_expect_actual_index(db.db());
    assert_eq!(index.len(), 5);
    let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
    let apple_c = index
        .iter()
        .find(|d| !d.is_expect && d.file == apple && d.name == "C")
        .unwrap();
    let other_c = index
        .iter()
        .find(|d| !d.is_expect && d.file == other && d.name == "C")
        .unwrap();
    assert!(apple_c.fulfills(expect_c));
    assert!(!other_c.fulfills(expect_c));
}

#[test]
fn nested_and_aliased_members_and_enum_synthetics() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package p\nexpect class C { class N { fun f(i: Int) } }\n\
         expect enum class E { A }\nexpect class Alias { fun size(): Int }",
    );
    db.add_kotlin(
        "package p\nimport kotlin.Int as NumberAlias\n\
         actual class C { actual class N { actual fun f(i: NumberAlias) {} } }\n\
         actual enum class E { A }\nactual typealias Alias = Impl\n\
         class Impl { fun size() = 0 }",
    );
    db.seal_workspace();
    let index = workspace_expect_actual_index(db.db());
    let expect_f = index
        .iter()
        .find(|d| d.is_expect && d.name == "f" && d.owners == ["C", "N"])
        .unwrap();
    let actual_f = index
        .iter()
        .find(|d| !d.is_expect && d.name == "f" && d.owners == ["C", "N"])
        .unwrap();
    assert!(actual_f.fulfills(expect_f));
    assert!(!index.iter().any(|d| d.name == "values"));
    let expect_alias = index
        .iter()
        .find(|d| d.is_expect && d.name == "Alias")
        .unwrap();
    let actual_alias = index
        .iter()
        .find(|d| !d.is_expect && d.name == "Alias")
        .unwrap();
    assert!(actual_alias.fulfills(expect_alias));
}

#[test]
fn actual_alias_and_overloads_are_paired_by_signature() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nexpect class C\nexpect fun f(a: Int)\nexpect fun f(a: String)");
    db.add_kotlin("package p\nactual typealias C = String\nactual fun f(a: String)");
    db.seal_workspace();
    let index = workspace_expect_actual_index(db.db());
    let actual_f = index
        .iter()
        .find(|d| !d.is_expect && d.name == "f")
        .unwrap();
    let matched: Vec<_> = index
        .iter()
        .filter(|d| d.is_expect && actual_f.fulfills(d))
        .collect();
    assert_eq!(matched.len(), 1);
}

#[test]
fn index_collects_expect_and_actual_across_files() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nexpect class C\nexpect fun f()");
    db.add_kotlin("package p\nactual class C\nactual fun f()");
    db.seal_workspace();
    let index = workspace_expect_actual_index(db.db());
    assert_eq!(index.len(), 4, "two expects + two actuals: {index:?}");
    assert_eq!(index.iter().filter(|d| d.is_expect).count(), 2);
    assert_eq!(index.iter().filter(|d| !d.is_expect).count(), 2);

    let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
    let actual_c = index
        .iter()
        .find(|d| !d.is_expect && d.name == "C")
        .unwrap();
    assert_eq!(expect_c.match_key(), actual_c.match_key());
    assert_eq!(expect_c.kind, ExpectActualKind::Class);
    assert!(actual_c.fulfills(expect_c));
}

#[test]
fn orphan_actual_and_kind_mismatch_do_not_fulfill() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nexpect class C");
    db.add_kotlin("package p\nactual fun C()\nactual class Orphan");
    db.seal_workspace();
    let index = workspace_expect_actual_index(db.db());
    let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
    let actual_fn = index
        .iter()
        .find(|d| !d.is_expect && d.name == "C")
        .unwrap();
    let orphan = index.iter().find(|d| d.name == "Orphan").unwrap();
    assert!(!actual_fn.fulfills(expect_c));
    assert!(!orphan.fulfills(expect_c));
}

#[test]
fn plain_declarations_and_java_files_are_skipped() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class JavaClass { void m() {} }");
    db.add_kotlin("package p\nclass Plain { fun m() {} }\nfun g()");
    db.seal_workspace();
    let index = workspace_expect_actual_index(db.db());
    assert!(
        index.is_empty(),
        "plain/Java declarations excluded: {index:?}"
    );
}

#[test]
fn expected_constructor_defaults_follow_refining_expect_class() {
    let mut db = TestDb::new();
    let (_, common) =
        db.add_kotlin("package p\nexpect class Config(a: Int, b: String = \"x\", c: Int = 1)");
    let (jvm_file, jvm) = db
        .add_kotlin("package p\nactual class Config actual constructor(a: Int, b: String, c: Int)");
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let set = |parents: &[&str]| vlie_salsa::Compilation {
        kmp_depends_on: parents.iter().map(|name| id(name)).collect(),
        ..Default::default()
    };
    let table = vlie_salsa::FileCompilations::builder(
        BTreeMap::from([(common, id("common")), (jvm, id("jvm"))]),
        BTreeMap::from([(id("common"), set(&[])), (id("jvm"), set(&["common"]))]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let Item::Class(actual_class) = &item_tree(db.db(), jvm_file).items[0] else {
        panic!("expected class");
    };
    assert_eq!(
        expected_constructor_defaults(db.db(), jvm, actual_class.ast_id),
        Some(vec![false, true, true])
    );
}
