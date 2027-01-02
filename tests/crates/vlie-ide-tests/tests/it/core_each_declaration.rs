// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for per-declaration hashing and memo invalidation.

use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

use std::sync::Arc;
use vlie_ide_invalidation::declarations::each::{FILE_SCOPE, hash_each_with_headers};
use vlie_ide_invalidation::declarations::{
    DeclarationHash, declaration_hashes, file_declaration_hash,
};
use vlie_item_tree::Name;

const JAVA: &str = "p/A.java";
const KOTLIN: &str = "p/A.kt";

fn hashes(path: &str, text: &str) -> (Arc<[(Name, DeclarationHash)]>, DeclarationHash) {
    let extension = path.rsplit_once('.').unwrap().1;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(path, text, Language::from_extension(extension));
    db.seal_workspace();
    let full = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let each = declaration_hashes(db.db(), file).hashes;
    assert_eq!(
        each,
        hash_each_with_headers(&full, tree, file.language(db.db())).hashes,
        "the diet tree hashes as the full tree: {text}"
    );
    (each, file_declaration_hash(db.db(), file))
}

/// The names whose hash the edit from `before` to `after` changes, after
/// a check that the list changes exactly when the file's hash does.
fn changed(path: &str, before: &str, after: &str) -> Vec<String> {
    let (old, old_file) = hashes(path, before);
    let (new, new_file) = hashes(path, after);
    assert_eq!(old == new, old_file == new_file, "{before} -> {after}");
    let mut names: Vec<String> = old
        .iter()
        .filter(|entry| !new.contains(entry))
        .chain(new.iter().filter(|entry| !old.contains(entry)))
        .map(|(name, _)| name.to_string())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// REQ-0734: the per-declaration hashes change exactly when the file's
/// hash does, and name the declaration that changed and the types
/// around it.
#[test]
fn an_edit_changes_the_hashes_of_what_it_declares() {
    let cases: &[(&str, &str, &str, &[&str])] = &[
        // Bodies, comments and white space.
        (
            JAVA,
            "class A { A() {} { f(); } int f() { return 1; } }",
            "class A { A() { f(); } { } /* c */ int  f() { return 2 + 3; } }",
            &[],
        ),
        (
            KOTLIN,
            "class A { init { f() }\n constructor() { f() }\n fun f() { g() } }",
            "class A { init { }\n constructor() { }\n fun f() { h() } }",
            &[],
        ),
        (
            KOTLIN,
            "val l = object : L { override fun on() { f() } }",
            "val l = object : L { override fun on() { g() } }",
            &[],
        ),
        // Signatures.
        (
            JAVA,
            "class A { class B { int f() { return 1; } int g() { return 1; } } int h; }",
            "class A { class B { long f() { return 1; } int g() { return 1; } } int h; }",
            &["A", "B", "f"],
        ),
        (
            JAVA,
            "class A { A() {} int f; } class C {}",
            "class A { A(int x) {} int f; } class C {}",
            &["A"],
        ),
        (
            JAVA,
            "class A { int a = 1, b; int c; }",
            "class A { int a = 2, b; int c; }",
            &["A", "a", "b"],
        ),
        (
            JAVA,
            "interface I { void f(); }",
            "interface I { void f(); void g(); }",
            &["I", "g"],
        ),
        (
            KOTLIN,
            "fun f() = 1\nval x = 1\ntypealias T = Int",
            "fun f() = 2\nval x = 1\ntypealias T = Long",
            &["T", "f"],
        ),
        (
            KOTLIN,
            "class A(val a: Int) { companion object { fun f() {} }\n fun g() {} }",
            "class A(val a: Int) { companion object { fun f(x: Int) {} }\n fun g() {} }",
            &["A", "Companion", "f"],
        ),
        (
            KOTLIN,
            "class A(val a: Int, val b: Int) { val c = 1 }",
            "class A(val a: Long, val b: Int) { val c = 1 }",
            &["A", "a"],
        ),
        // The header of a type counts for its members.
        (
            JAVA,
            "public class A { int f() { return 1; } int g; }",
            "class A { int f() { return 1; } int g; }",
            &["A", "f", "g"],
        ),
        (
            KOTLIN,
            "class A(x: Int) : B { fun f() {} }",
            "class A(x: Int) : C { fun f() {} }",
            &["A", "f"],
        ),
        (
            KOTLIN,
            "class A(val a: Int) : B",
            "class A(val a: Int) : C",
            &["A", "a"],
        ),
        // A constructor parameter or a record component doesn't.
        (
            JAVA,
            "record R(int a) { int f() { return 1; } }",
            "record R(long a) { int f() { return 1; } }",
            &["R"],
        ),
        // A `@deprecated` doc tag.
        (
            JAVA,
            "class A { /** Old. */ void f() {} void g() {} }",
            "class A { /** @deprecated */ void f() {} void g() {} }",
            &["A", "f"],
        ),
        // The order of two declarations changes neither.
        (
            KOTLIN,
            "fun f() {}\nfun g() {}",
            "fun g() {}\nfun f() {}",
            &[],
        ),
    ];
    for (path, before, after, names) in cases {
        assert_eq!(changed(path, before, after), *names, "{before} -> {after}");
    }
}

/// REQ-0734: moving a declaration changes the order of the list, as it
/// changes the file's hash, and the hash of nothing at the top level.
#[test]
fn declarations_are_listed_in_source_order() {
    let declarations = [
        ("class A { fun a() {} }", "A"),
        ("fun f() {}", "f"),
        ("interface B", "B"),
        ("val p = 1", "p"),
        ("typealias T = Int", "T"),
    ];
    for (first, first_name) in declarations {
        for (second, second_name) in declarations {
            if first_name == second_name {
                continue;
            }
            let forward = format!("{first}\n{second}");
            let backward = format!("{second}\n{first}");
            assert!(changed(KOTLIN, &forward, &backward).is_empty(), "{forward}");
            let (list, _) = hashes(KOTLIN, &forward);
            let at = |wanted: &str| list.iter().position(|(name, _)| name.as_str() == wanted);
            assert!(at(first_name) < at(second_name), "{forward}");
        }
    }
    let text = "class A { int a; class B { int b; } int c; } interface D {}";
    let (list, _) = hashes(JAVA, text);
    let names: Vec<&str> = list.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["A", "a", "B", "b", "c", "D", FILE_SCOPE]);
}

/// REQ-0734: an import counts for the declarations that spell the name it
/// binds, so one that a body alone uses changes no declaration.
#[test]
fn an_import_counts_for_the_declarations_that_use_it() {
    let java =
        |imports: &str| format!("{imports} class A {{ Foo f() {{ return new Bar(); }} int g; }}");
    let kotlin =
        |imports: &str| format!("{imports}\nfun f(a: A) = a + 1\nval d = 2\nfun g() {{ Bar() }}\n");
    let cases: &[(&str, String, String, &[&str])] = &[
        (JAVA, java(""), java("import b.Bar;"), &[FILE_SCOPE]),
        (
            JAVA,
            java("import a.Foo;"),
            java("import b.Foo;"),
            &[FILE_SCOPE, "A", "f"],
        ),
        (
            JAVA,
            java(""),
            java("import b.*;"),
            &[FILE_SCOPE, "A", "f", "g"],
        ),
        (
            JAVA,
            java("package a;"),
            java("package b;"),
            &[FILE_SCOPE, "A", "f", "g"],
        ),
        (
            KOTLIN,
            kotlin(""),
            kotlin("import b.X as Bar"),
            &[FILE_SCOPE],
        ),
        (
            KOTLIN,
            kotlin("import b.plus"),
            kotlin("import c.plus"),
            &[FILE_SCOPE, "f"],
        ),
    ];
    for (path, before, after, names) in cases {
        assert_eq!(changed(path, before, after), *names, "{before} -> {after}");
    }
}

/// REQ-0734: an edit of a file's text gives the hashes of its new text,
/// and type header hashes change only on header edits, not member edits.
#[test]
fn an_edit_in_one_database_hashes_the_new_text() {
    let (mut db, file) = TestDb::single_java("class A extends X { int f() { return 1; } }");
    let before = declaration_hashes(db.db(), file);
    // Body-only edit preserves both declaration and header hashes.
    db.set_file_text(file, "class A extends X { int f() { return 2; } }");
    assert_eq!(declaration_hashes(db.db(), file), before);
    // Member-only edit changes declaration hashes while preserving the type header hash.
    db.set_file_text(file, "class A extends X { long f() { return 2; } }");
    let member_edited = declaration_hashes(db.db(), file);
    assert_ne!(member_edited.hashes, before.hashes);
    assert_eq!(member_edited.headers, before.headers);
    // Header edit invalidates the type header hash as well.
    db.set_file_text(file, "class A { long f() { return 2; } }");
    let header_edited = declaration_hashes(db.db(), file);
    assert_ne!(header_edited.headers, before.headers);
}

/// REQ-0734: an idle flush of the memo budget evicts the hashes of all
/// files but the last one used.
#[test]
fn a_memo_flush_evicts_the_hashes() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (first, _) = db.add_java("class A {}");
    let (last, _) = db.add_java("class B {}");
    let (edited, _) = db.add_java("class C {}");
    let mut hashed_again = |flush: bool| {
        if flush {
            vlie_ide_invalidation::set_memo_capacity(db.db_mut(), vlie_core::MemoBudget::Flush);
        }
        declaration_hashes(db.db(), first);
        declaration_hashes(db.db(), last);
        // Salsa evicts when a revision starts.
        db.set_file_text(edited, "class C { int x; }");
        *logs.lock() = Some(Vec::new());
        declaration_hashes(db.db(), first);
        let queries = logs.lock().take().unwrap().join("\n");
        queries.contains("declaration_hashes(")
    };
    assert!(!hashed_again(false));
    assert!(hashed_again(true));
}
