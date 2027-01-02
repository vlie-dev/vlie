// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for per-declaration hashing and memo invalidation.

use vlie_salsa::{Language, TestDb};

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

#[test]
fn header_slots_correspond_to_types_and_aliases_only() {
    let (db, file) = TestDb::single_kotlin(
        "typealias Alias = Int\nclass Owner { val property = 0; fun method() {} }\nfun top() {}",
    );
    let declarations = declaration_hashes(db.db(), file);
    let names: Vec<_> = declarations
        .hashes
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Alias", "Owner", "property", "method", "top", FILE_SCOPE]
    );
    assert_eq!(declarations.headers.len(), declarations.hashes.len() - 1);
    assert_eq!(declarations.headers[0], Some(declarations.hashes[0].1));
    assert!(declarations.headers[1].is_some());
    assert!(declarations.headers[2..].iter().all(Option::is_none));
}

#[test]
fn changing_a_field_initializer_does_not_change_the_enclosing_type_header() {
    let (mut db, file) = TestDb::single_java("class A { int left = 1, right = 2; }");
    let before = declaration_hashes(db.db(), file);
    assert_eq!(before.hashes[1].0.as_str(), "left");
    assert_eq!(before.hashes[2].0.as_str(), "right");
    assert_eq!(before.hashes[1].1, before.hashes[2].1);
    db.set_file_text(file, "class A { int left = 3, right = 2; }");
    let after = declaration_hashes(db.db(), file);
    assert_eq!(before.headers, after.headers);
    assert_ne!(before.hashes[0], after.hashes[0]);
    assert_ne!(before.hashes[1], after.hashes[1]);
    assert_ne!(before.hashes[2], after.hashes[2]);
    assert_eq!(after.hashes[1].1, after.hashes[2].1);
    assert_eq!(before.hashes[3], after.hashes[3]);
}

#[test]
fn alias_headers_change_with_the_alias_target_and_file_context() {
    let (mut db, file) =
        TestDb::single_kotlin("package p\ntypealias Alias = Int\nval unrelated = 0");
    let before = declaration_hashes(db.db(), file);
    db.set_file_text(file, "package p\ntypealias Alias = Long\nval unrelated = 0");
    let target = declaration_hashes(db.db(), file);
    assert_ne!(before.headers[0], target.headers[0]);
    assert_eq!(target.headers[0], Some(target.hashes[0].1));
    assert_eq!(before.hashes[1], target.hashes[1]);
    db.set_file_text(file, "package q\ntypealias Alias = Long\nval unrelated = 0");
    let package = declaration_hashes(db.db(), file);
    assert_ne!(package.headers[0], target.headers[0]);
    assert_ne!(package.hashes[1], target.hashes[1]);
}

#[test]
fn generated_data_class_and_record_members_have_no_declaration_hash_of_their_own() {
    let (kotlin, file) = TestDb::single_kotlin("data class Data(val value: Int)");
    let hashes = declaration_hashes(kotlin.db(), file);
    let names: Vec<_> = hashes
        .hashes
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    // The written primary constructor has the class name; synthesized
    // copy/component methods have no declaration of their own.
    assert_eq!(names, ["Data", "Data", "value", FILE_SCOPE]);
    let (java, file) = TestDb::single_java("record Value(int value) {}");
    let hashes = declaration_hashes(java.db(), file);
    let names: Vec<_> = hashes
        .hashes
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["Value", FILE_SCOPE]);
}

#[test]
fn named_static_imports_and_aliases_affect_only_declarations_that_use_them() {
    for (path, old, new, expected) in [
        (
            JAVA,
            "import static p.Util.CONSTANT; class A { int a = CONSTANT; int b = 0; }",
            "import static q.Util.CONSTANT; class A { int a = CONSTANT; int b = 0; }",
            &[FILE_SCOPE, "A", "a"][..],
        ),
        (
            KOTLIN,
            "import p.Target as Bound\nfun a(x: Bound) = x\nfun b() = 0",
            "import q.Target as Bound\nfun a(x: Bound) = x\nfun b() = 0",
            &[FILE_SCOPE, "a"][..],
        ),
    ] {
        assert_eq!(changed(path, old, new), expected, "{old}");
    }
}

#[test]
fn restoring_memo_capacity_retains_more_than_one_file_again() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (a, _) = db.add_java("class A {}");
    let (b, _) = db.add_java("class B {}");
    let (c, _) = db.add_java("class C {}");
    vlie_ide_invalidation::set_memo_capacity(db.db_mut(), vlie_core::MemoBudget::Flush);
    declaration_hashes(db.db(), a);
    declaration_hashes(db.db(), b);
    db.set_file_text(c, "class C { int x; }");
    *logs.lock() = Some(Vec::new());
    declaration_hashes(db.db(), a);
    assert!(
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("declaration_hashes("))
    );
    vlie_ide_invalidation::set_memo_capacity(
        db.db_mut(),
        vlie_core::MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );
    declaration_hashes(db.db(), a);
    declaration_hashes(db.db(), b);
    db.set_file_text(c, "class C { long x; }");
    *logs.lock() = Some(Vec::new());
    declaration_hashes(db.db(), a);
    declaration_hashes(db.db(), b);
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("declaration_hashes("))
    );
}

#[test]
fn nested_java_type_parameter_visibility_stops_at_static_and_implicitly_static_types() {
    use vlie_ide_invalidation::declarations::each::sees_type_params_of;
    use vlie_item_tree::{Item, MemberItem};

    let source = "class Outer<T> { class Inner<U> {} static class Static<V> {} interface Contract<W> {} enum Kind { ONE } record Rec(int x) {} } interface Container<T> { class Implicit {} }";
    let (db, file) = TestDb::single_java(source);
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(outer) = &tree.items[0] else {
        panic!("expected Outer")
    };
    let Item::Class(container) = &tree.items[1] else {
        panic!("expected Container")
    };
    let mut tested = Vec::new();
    for member in &outer.members {
        let MemberItem::Nested(class) = member else {
            continue;
        };
        let name = class.name.as_ref().unwrap().as_str();
        let visible = sees_type_params_of(class, outer, Language::Java);
        assert_eq!(visible, name == "Inner", "{name}");
        tested.push(name);
    }
    assert_eq!(tested, ["Inner", "Static", "Contract", "Kind", "Rec"]);
    let MemberItem::Nested(implicit) = &container.members[0] else {
        panic!("expected nested class")
    };
    assert!(!sees_type_params_of(implicit, container, Language::Java));
}

#[test]
fn only_an_inner_kotlin_type_inherits_its_owners_type_parameters() {
    use vlie_ide_invalidation::declarations::each::sees_type_params_of;
    use vlie_item_tree::{Item, MemberItem};

    let source = "class Outer<T> { inner class Inner<U> {}\nclass Nested<V> {}\nobject Singleton {}\ninterface Contract<X> {} }";
    let (db, file) = TestDb::single_kotlin(source);
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(outer) = &tree.items[0] else {
        panic!("expected Outer")
    };
    let mut tested = Vec::new();
    for member in &outer.members {
        let MemberItem::Nested(class) = member else {
            continue;
        };
        let name = class.name.as_ref().unwrap().as_str();
        let visible = sees_type_params_of(class, outer, Language::Kotlin);
        assert_eq!(visible, name == "Inner", "{name}");
        tested.push(name);
    }
    assert_eq!(tested, ["Inner", "Nested", "Singleton", "Contract"]);
}

#[test]
fn kotlin_operator_and_delegate_imports_hash_only_the_declarations_using_them() {
    for (name, expression) in [
        ("plus", "fun value(a: A, b: A) = a + b"),
        ("get", "fun value(a: A) = a[0]"),
        ("invoke", "val value = a()"),
        ("getValue", "val value by delegate"),
        ("provideDelegate", "val value by delegate"),
    ] {
        let before = format!("import p.{name}\n{expression}\nval unrelated = 0");
        let after = format!("import q.{name}\n{expression}\nval unrelated = 0");
        assert_eq!(
            changed(KOTLIN, &before, &after),
            [FILE_SCOPE, "value"],
            "{name}"
        );
    }
}

#[test]
fn wildcard_imports_and_file_annotations_hash_every_declaration_even_without_a_spelling() {
    for (path, old, new, expected) in [
        (
            JAVA,
            "import p.*; class A { int field; void f() {} } class B {}",
            "import q.*; class A { int field; void f() {} } class B {}",
            &[FILE_SCOPE, "A", "B", "f", "field"][..],
        ),
        (
            JAVA,
            "import static p.Owner.*; class A { int field; void f() {} } class B {}",
            "import static q.Owner.*; class A { int field; void f() {} } class B {}",
            &[FILE_SCOPE, "A", "B", "f", "field"][..],
        ),
        (
            KOTLIN,
            "import p.*\nclass A { fun f() {} }; fun top() = 1",
            "import q.*\nclass A { fun f() {} }; fun top() = 1",
            &[FILE_SCOPE, "A", "f", "top"][..],
        ),
        (
            KOTLIN,
            "@file:JvmName(\"Old\")\nfun a() {}\nclass B",
            "@file:JvmName(\"New\")\nfun a() {}\nclass B",
            &[FILE_SCOPE, "B", "a"][..],
        ),
    ] {
        assert_eq!(changed(path, old, new), expected, "{old}");
    }
}

#[test]
fn class_header_context_reaches_nested_members_but_constructor_and_permits_edits_do_not() {
    for (path, old, new, expected) in [
        (
            JAVA,
            "class A<T> { class B { int field; void f() {} } }",
            "class A<T extends Number> { class B { int field; void f() {} } }",
            &["A", "B", "f", "field"][..],
        ),
        (
            JAVA,
            "sealed class A permits B { int f() { return 1; } } final class B extends A {}",
            "sealed class A permits B,C { int f() { return 1; } } final class B extends A {}",
            &["A"][..],
        ),
        (
            KOTLIN,
            "class A(val old: Int) { inner class B { fun f() {} } }",
            "class A(val old: Long) { inner class B { fun f() {} } }",
            &["A", "old"][..],
        ),
        (
            KOTLIN,
            "class A<T> { inner class B { fun f() {} } }",
            "class A<T : Number> { inner class B { fun f() {} } }",
            &["A", "B", "f"][..],
        ),
    ] {
        assert_eq!(changed(path, old, new), expected, "{old}");
    }
}

#[test]
fn declarations_recovered_after_a_missing_name_keep_source_order() {
    for (language, text) in [
        (Language::Java, "class { int field; } class Later {}"),
        (Language::Kotlin, "class { fun f() {} }\nclass Later"),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(text, language);
        db.seal_workspace();
        let declarations = declaration_hashes(db.db(), file);
        assert_eq!(declarations.hashes.last().unwrap().0.as_str(), FILE_SCOPE);
        let position = declarations
            .hashes
            .iter()
            .position(|(name, _)| name.as_str() == "Later")
            .unwrap();
        assert!(declarations.headers[position].is_some());
        assert!(declarations.hashes.iter().all(|(_, hash)| hash.0 != 0));
    }
}
