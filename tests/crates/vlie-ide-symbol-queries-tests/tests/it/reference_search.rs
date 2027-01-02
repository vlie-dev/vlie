// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_ide_symbol_queries::references::*;
use vlie_ide_symbol_queries::symbol_at;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

pub(super) fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// The references to the symbol at the `nth` match of `needle`, as
/// `(file, start, kind)`.
pub(super) fn refs(
    db: &TestDb,
    file: SourceFile,
    text: &str,
    needle: &str,
    nth: usize,
    declaration: bool,
) -> Vec<(FileId, TextSize, ReferenceKind)> {
    let symbol = symbol_at(db.db(), file, at(text, needle, nth)).unwrap();
    find_references(db.db(), &symbol, declaration)
        .into_iter()
        .map(|r| (r.file, r.range.start(), r.kind))
        .collect()
}

#[test]
fn a_method_is_found_at_its_calls_across_files() {
    let lib = "package p;\npublic class Lib { public static int twice(int v) { return v * 2; } }";
    let user =
        "package q;\nimport p.Lib;\nclass User { int f() { return Lib.twice(Lib.twice(1)); } }";
    let mut db = TestDb::new();
    let (lib_file, lib_id) = db.add_java(lib);
    let (_, user_id) = db.add_java(user);
    db.seal_workspace();
    assert_eq!(
        refs(&db, lib_file, lib, "twice", 0, true),
        [
            (lib_id, at(lib, "twice", 0), ReferenceKind::Declaration),
            (user_id, at(user, "twice", 0), ReferenceKind::Read),
            (user_id, at(user, "twice", 1), ReferenceKind::Read),
        ]
    );
}

/// The label and the annotation of a trailing lambda don't hide the name
/// of the function that takes it.
#[test]
fn a_call_with_a_labeled_trailing_lambda_is_found() {
    let source = "fun f(a: Int, b: () -> Unit) {}\n\
                      fun g() { f(1) label@{ } }\n\
                      fun h() { f(2) @Suppress(\"x\") { } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(source);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, source, "f(", 0, false),
        [
            (id, at(source, "f(1)", 0), ReferenceKind::Read),
            (id, at(source, "f(2)", 0), ReferenceKind::Read),
        ]
    );
}

/// Two compilation views of one source file report an aliased use once.
#[test]
fn an_aliased_use_two_views_report_is_found_once() {
    let lib = "package p\nfun pad(a: Int) = a";
    let user = "package q\nimport p.pad as fill\nfun g() = fill(1)";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(lib);
    let (_, main) = db.add_file_at("/w/src/q/User.kt", user, vlie_salsa::Language::Kotlin);
    db.add_file_at("/w/src/q/User.kt", user, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let symbol = symbol_at(db.db(), file, at(lib, "pad", 0)).unwrap();
    let found = aliased_references(db.db(), &symbol);
    let start = at(user, "fill", 1);
    assert_eq!(found, [(main, TextRange::at(start, 4.into()))]);
}

/// The import spells the name, so it is a reference. The uses of the
/// alias aren't.
#[test]
fn a_use_by_an_import_alias_is_found_apart() {
    let lib = "package p\nfun pad(a: Int) = a";
    let user = "package q\nimport p.pad as fill\nfun g() = fill(fill(1))\nval h = ::fill";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(lib);
    let (_, user_id) = db.add_kotlin(user);
    db.seal_workspace();
    let symbol = symbol_at(db.db(), file, at(lib, "pad", 0)).unwrap();
    assert_eq!(
        refs(&db, file, lib, "pad", 0, false),
        [(user_id, at(user, "pad", 0), ReferenceKind::Import)]
    );
    let starts: Vec<_> = aliased_references(db.db(), &symbol)
        .into_iter()
        .map(|(file, range)| (file, range.start()))
        .collect();
    assert_eq!(
        starts,
        [1, 2, 3].map(|nth| (user_id, at(user, "fill", nth)))
    );
}

#[test]
fn a_class_is_found_in_types_imports_and_qualifiers() {
    let lib = "package p;\npublic class Box { public static Box make() { return new Box(); } }";
    let user = "package q;\nimport p.Box;\nclass User { Box field; Object f() { Box b = Box.make(); return b; } }";
    let mut db = TestDb::new();
    let (lib_file, lib_id) = db.add_java(lib);
    let (_, user_id) = db.add_java(user);
    db.seal_workspace();
    let found = refs(&db, lib_file, lib, "Box", 0, false);
    let in_user: Vec<_> = found
        .iter()
        .filter(|(f, _, _)| *f == user_id)
        .map(|&(_, start, kind)| (start, kind))
        .collect();
    assert_eq!(
        in_user,
        [
            (at(user, "Box", 0), ReferenceKind::Import),
            (at(user, "Box", 1), ReferenceKind::TypeRef),
            (at(user, "Box", 2), ReferenceKind::TypeRef),
            (at(user, "Box", 3), ReferenceKind::Read),
        ]
    );
    // `Box make()` and `new Box()` in the declaring file.
    assert_eq!(found.iter().filter(|(f, _, _)| *f == lib_id).count(), 2);
}

/// A module declaration names the services it uses and the classes that
/// provide them.
#[test]
fn a_class_is_found_in_module_directives() {
    let mut db = TestDb::new();
    let text = "package p;\npublic class A {}\n";
    let (class, _) = db.add_file_at("p/A.java", text, vlie_salsa::Language::Java);
    let module = "module m {\n    uses p.A;\n    provides p.A with p.A;\n}\n";
    let (_, id) = db.add_file_at("module-info.java", module, vlie_salsa::Language::Java);
    db.seal_workspace();
    let symbol =
        vlie_ide_symbol_queries::navigation::symbol_at(db.db(), class, at(text, "A", 0)).unwrap();
    let found = find_references(db.db(), &symbol, false);
    assert_eq!(
        found
            .iter()
            .map(|r| (r.file, &module[..usize::from(r.range.start())], r.kind))
            .collect::<Vec<_>>(),
        [
            "module m {\n    uses p.",
            "module m {\n    uses p.A;\n    provides p.",
            "module m {\n    uses p.A;\n    provides p.A with p.",
        ]
        .map(|before| (id, before, ReferenceKind::TypeRef))
    );
}

/// SPC-0290: an import that names an inherited static through a subclass is
/// a use of it (JLS 7.5.3).
#[test]
fn a_static_is_found_at_the_import_of_a_subclass() {
    let above = "package p; public class A { public static void bar() {} }";
    let java = "import static p.B.bar; class C { void f() { bar(); } }";
    let kotlin = "import p.B.bar\nfun f() = bar()";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(above);
    db.add_java("package p; public class B extends A {}");
    let (_, java_id) = db.add_java(java);
    let (_, kotlin_id) = db.add_kotlin(kotlin);
    db.seal_workspace();
    let symbol = symbol_at(db.db(), file, at(above, "bar", 0)).unwrap();
    let found: Vec<_> = find_references(db.db(), &symbol, false)
        .into_iter()
        .map(|r| (r.file, r.range.start()))
        .collect();
    assert_eq!(
        found,
        [
            (java_id, at(java, "bar", 0)),
            (java_id, at(java, "bar", 1)),
            (kotlin_id, at(kotlin, "bar", 0)),
            (kotlin_id, at(kotlin, "bar", 1)),
        ]
    );
}

#[test]
fn a_private_member_is_searched_in_its_file_only() {
    let a = "class A { private int secret; int get() { return secret; } }";
    let b = "class B { int secret; int get() { return secret; } }";
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_java(a);
    db.add_java(b);
    db.seal_workspace();
    let symbol = symbol_at(db.db(), a_file, at(a, "secret", 0)).unwrap();
    assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
    assert_eq!(
        refs(&db, a_file, a, "secret", 1, false),
        [(a_id, at(a, "secret", 1), ReferenceKind::Read)]
    );
}

#[test]
fn members_of_anonymous_and_local_classes_search_only_their_own_file() {
    let java = "class A { void use() { var obj = new Object() { public void marker() {} }; obj.marker(); class Local { public void marker() {} } new Local().marker(); } }";
    let kotlin = "fun use() { val obj = object { fun marker() {} }; obj.marker(); class Local { fun marker() {} }; Local().marker() }";
    for (text, kotlin_file) in [(java, false), (kotlin, true)] {
        let mut db = TestDb::new();
        let (file, id) = if kotlin_file {
            db.add_kotlin(text)
        } else {
            db.add_java(text)
        };
        db.add_java("class Other { public void marker() {} void use() { marker(); } }");
        db.seal_workspace();
        for call in [1, 3] {
            let symbol = symbol_at(db.db(), file, at(text, "marker", call))
                .unwrap_or_else(|| panic!("unresolved call {call}: {text}"));
            assert_eq!(candidate_files(db.db(), &symbol), [id], "{text}");
            assert_eq!(
                refs(&db, file, text, "marker", call, false),
                [(id, at(text, "marker", call), ReferenceKind::Read)],
                "{text}"
            );
        }
    }
}

/// REQ-6047: a file outside the workspace, as an editor opens one with
/// no workspace root, still names its own members, so a rename of one
/// edits every use, in Java and Kotlin.
#[test]
fn a_file_outside_the_workspace_is_searched_for_its_own_members() {
    let java = "class Solo { void f() { g(); } void g() {} }";
    let kotlin = "class Solo { fun f() { g() }\n fun g() {} }";
    for (text, kotlin_file) in [(java, false), (kotlin, true)] {
        let mut db = TestDb::new();
        let (file, id) = if kotlin_file {
            db.add_kotlin(text)
        } else {
            db.add_java(text)
        };
        assert!(db.db().workspace().is_none());
        assert_eq!(
            refs(&db, file, text, "g", 1, true),
            [
                (id, at(text, "g", 0), ReferenceKind::Read),
                (id, at(text, "g", 1), ReferenceKind::Declaration),
            ],
            "{text}"
        );
    }
}

/// REQ-9930: `a[i] += v` and `a[i]++` read by `get` and write by `set`,
/// so the bracket is a use of both, and a compound assignment that
/// changes the element in place calls no `set`.
#[test]
fn an_indexed_update_references_get_and_set() {
    let text = "class V { operator fun plus(o: V) = o\n operator fun inc() = this\n operator fun minusAssign(o: V) {} }\n\
                    class C { operator fun get(i: Int): V = V()\n operator fun set(i: Int, v: V) {}\n }\n\
                    fun f(c: C, v: V) { c[1] += v\n c[2]++\n c[3] -= v }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(text);
    db.seal_workspace();
    let brackets = |needles: &[&str]| -> Vec<_> {
        needles
            .iter()
            .map(|needle| (id, at(text, needle, 0), ReferenceKind::Operator))
            .collect()
    };
    assert_eq!(
        refs(&db, file, text, "get", 0, false),
        brackets(&["[1]", "[2]", "[3]"])
    );
    assert_eq!(
        refs(&db, file, text, "set", 0, false),
        brackets(&["[1]", "[2]"])
    );
}

/// REQ-1315: a file that calls a function only by its operator spells
/// the function nowhere, and a search still reads it.
#[test]
fn a_file_that_only_writes_the_operator_is_searched() {
    let library = "package p\nclass V\noperator fun V.plus(o: V): V = o\n";
    let user = "package q\nimport p.*\nfun f(a: V, b: V) = a + b\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("/w/p/V.kt", library, vlie_salsa::Language::Kotlin);
    let (_, id) = db.add_file_at("/w/q/U.kt", user, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, library, "plus", 0, false),
        [(id, at(user, "+", 0), ReferenceKind::Operator)]
    );
}

/// REQ-7431: a search reads only the files whose word filter accepts
/// the name, so a file that never spells it resolves nothing.
#[test]
fn a_search_skips_files_whose_filter_rejects_the_name() {
    let lib = "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
    let user = "package q;\nclass User { int f() { return p.Lib.twice(1); } }";
    let other = "package q;\nclass Other { int g() { return 1; } }";
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_java(lib);
    let (user_file, _) = db.add_java(user);
    let (other_file, _) = db.add_java(other);
    db.seal_workspace();
    let names = [SmolStr::new("twice")];
    assert!(may_spell(db.db(), user_file, &names));
    assert!(!may_spell(db.db(), other_file, &names));
    assert_eq!(refs(&db, lib_file, lib, "twice", 0, false).len(), 1);
}

/// REQ-9905, ADR-0439, #759: a Kotlin top-level function is a member of
/// its file's facade, found at a Kotlin call and at a Java call through
/// `BoxKt`, and a top-level property at its Java accessor call.
#[test]
fn a_kotlin_top_level_declaration_is_found_through_its_facade() {
    let kt = "package p\nfun top(): Int = 1\nvar version: String = \"1\"\nfun other(): Int = top()";
    let java = "package q;\nimport p.BoxKt;\nclass User { int f() { BoxKt.setVersion(\"2\"); return BoxKt.top(); } }";
    let mut db = TestDb::new();
    let use_kt = "package p\nfun again(): Int = top() + version.length";
    let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
    let (_, use_id) = db.add_file_at("/w/p/Use.kt", use_kt, vlie_salsa::Language::Kotlin);
    let (_, java_id) = db.add_java(java);
    db.seal_workspace();
    let top = refs(&db, kt_file, kt, "top", 0, false);
    let at_top: Vec<_> = top.iter().map(|&(file, start, _)| (file, start)).collect();
    assert!(at_top.contains(&(kt_id, at(kt, "top", 1))), "{top:?}");
    assert!(at_top.contains(&(use_id, at(use_kt, "top", 0))), "{top:?}");
    assert!(at_top.contains(&(java_id, at(java, "top", 0))), "{top:?}");
    let version = refs(&db, kt_file, kt, "version", 0, false);
    assert_eq!(
        version
            .iter()
            .map(|&(file, start, _)| (file, start))
            .collect::<Vec<_>>(),
        [
            (use_id, at(use_kt, "version", 0)),
            (java_id, at(java, "setVersion", 0))
        ]
    );
}

/// Two compilation views of one source file report a reference once.
#[test]
fn a_reference_two_views_report_is_found_once() {
    let lib = "package p;\npublic class Lib { public static void go() {} }";
    let user = "package q;\nclass User { void f() { p.Lib.go(); } }";
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_file_at("/w/src/p/Lib.java", lib, vlie_salsa::Language::Java);
    let (_, main) = db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
    let (_, secondary) = db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
    db.seal_workspace();
    let found = refs(&db, lib_file, lib, "go", 0, false);
    assert_eq!(found, [(main, at(user, "go", 0), ReferenceKind::Read)]);
    let symbol = symbol_at(db.db(), lib_file, at(lib, "go", 0)).unwrap();
    let per_view: Vec<_> = find_references_in_views(db.db(), &symbol)
        .into_iter()
        .map(|hit| (hit.file, hit.range.start(), hit.kind))
        .collect();
    assert_eq!(
        per_view,
        [
            (main, at(user, "go", 0), ReferenceKind::Read),
            (secondary, at(user, "go", 0), ReferenceKind::Read),
        ]
    );
}
