// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_ide_symbol_queries::references::*;
use vlie_ide_symbol_queries::symbol_at;
use vlie_test_mocks::TestDb;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::of(&text[..text.match_indices(needle).nth(nth).unwrap().0])
}

/// REQ-1335: a public member of a private nested class is searched in
/// the nested class's file only, because no other file can name it.
#[test]
fn a_member_of_a_private_nested_class_is_searched_in_its_file() {
    let a = "class A { private static class Inner { public void go() {} } }";
    let b = "class B { void go() {} }";
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_java(a);
    db.add_java(b);
    db.seal_workspace();
    let symbol = symbol_at(db.db(), a_file, at(a, "go", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
}

/// A Kotlin `internal` declaration is searched in its own module's
/// files only.
#[test]
fn an_internal_declaration_is_searched_in_its_module() {
    use std::collections::BTreeMap;

    let a = "package p\ninternal fun helper() {}";
    let b = "package p\nfun user() { helper() }";
    let c = "package p\nfun other() {}";
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_kotlin(a);
    let (_, b_id) = db.add_kotlin(b);
    let (_, c_id) = db.add_kotlin(c);
    let (_, loose) = db.add_kotlin("package p\nfun loose() { helper() }");
    db.seal_workspace();
    let by_file = BTreeMap::from([
        (a_id, SmolStr::new("core")),
        (b_id, SmolStr::new("core")),
        (c_id, SmolStr::new("app")),
    ]);
    let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(modules);
    let symbol = symbol_at(db.db(), a_file, at(a, "helper", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &symbol), [a_id, b_id, loose]);
}

#[test]
fn private_and_internal_type_aliases_narrow_candidate_files() {
    use std::collections::BTreeMap;

    let a = "package p\nprivate typealias Hidden = Int\ninternal typealias Scoped = Int\n";
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_kotlin(a);
    let (_, b_id) = db.add_kotlin("package p\nval x = 1\n");
    let (_, c_id) = db.add_kotlin("package p\nval y = 2\n");
    let (_, loose) = db.add_kotlin("package p\nval z = 3\n");
    db.seal_workspace();
    let by_file = BTreeMap::from([
        (a_id, SmolStr::new("core")),
        (b_id, SmolStr::new("core")),
        (c_id, SmolStr::new("app")),
    ]);
    let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(modules);
    let private_alias = symbol_at(db.db(), a_file, at(a, "Hidden", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &private_alias), [a_id]);
    let internal_alias = symbol_at(db.db(), a_file, at(a, "Scoped", 0)).unwrap();
    assert_eq!(
        candidate_files(db.db(), &internal_alias),
        [a_id, b_id, loose]
    );
}

#[test]
fn nested_and_friend_type_alias_visibility_narrows_candidates() {
    use std::collections::BTreeMap;

    let a = "package p\n\
                 private class PrivHost { typealias InnerPriv = Int }\n\
                 internal class IntHost { typealias InnerInt = Int }\n";
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_kotlin(a);
    let (_, friend_id) = db.add_kotlin("package p\nval f = 1\n");
    let (_, other_id) = db.add_kotlin("package p\nval o = 2\n");
    db.seal_workspace();
    let core = vlie_salsa::CompilationId {
        module: SmolStr::new("core"),
        name: SmolStr::new("main"),
    };
    let core_test = vlie_salsa::CompilationId {
        module: SmolStr::new("core"),
        name: SmolStr::new("test"),
    };
    let app = vlie_salsa::CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let by_file = BTreeMap::from([
        (a_id, core.clone()),
        (friend_id, core_test.clone()),
        (other_id, app.clone()),
    ]);
    let compilations = BTreeMap::from([
        (core.clone(), vlie_salsa::Compilation::default()),
        (
            core_test,
            vlie_salsa::Compilation {
                friend_compilations: vec![core],
                ..Default::default()
            },
        ),
        (app, vlie_salsa::Compilation::default()),
    ]);
    let table = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(table);
    let by_module = BTreeMap::from([
        (a_id, SmolStr::new("core")),
        (friend_id, SmolStr::new("core-test")),
        (other_id, SmolStr::new("app")),
    ]);
    let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_module, BTreeMap::new());
    db.db_mut().set_module_assignments(modules);

    let inner_priv = symbol_at(db.db(), a_file, at(a, "InnerPriv", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &inner_priv), [a_id]);
    let inner_int = symbol_at(db.db(), a_file, at(a, "InnerInt", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &inner_int), [a_id, friend_id]);
}

#[test]
fn find_references_orders_same_start_ties_deterministically() {
    let kt = "class Counter { var n: Int = 0 }\nfun bump(c: Counter) { c.n += 1 }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(kt);
    db.seal_workspace();
    let sym = symbol_at(db.db(), file, at(kt, "n: Int", 0)).unwrap();
    let found = find_references(db.db(), &sym, true);
    let at_bump: Vec<_> = found
        .iter()
        .filter(|r| r.range.start() == at(kt, "n += 1", 0))
        .collect();
    assert!(!at_bump.is_empty());
    assert!(
        found.windows(2).all(|pair| {
            let key = |r: &Reference| (r.file, r.range.start(), r.range.end(), r.kind as u8);
            key(&pair[0]) <= key(&pair[1])
        }),
        "references not sorted by (file, start, end, kind): {found:?}"
    );
}
