// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::reference_search::{at, refs};
use rowan::TextSize;
use smol_str::SmolStr;
use vlie_ide_symbol_queries::references::*;
use vlie_ide_symbol_queries::spelling::Spellings;
use vlie_ide_symbol_queries::symbol_at;
use vlie_test_mocks::TestDb;

#[test]
fn a_method_is_found_through_its_overrides() {
    let text = "class Base { void run() {} }\nclass Sub extends Base { void run() {} }\n\
                    class User { void f(Base b, Sub s) { b.run(); s.run(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let calls = [
        (id, at(text, "run", 2), ReferenceKind::Read),
        (id, at(text, "run", 3), ReferenceKind::Read),
    ];
    // From the overridden method and from the override alike.
    assert_eq!(refs(&db, file, text, "run", 0, false), calls);
    assert_eq!(refs(&db, file, text, "run", 1, false), calls);
}

/// A call through the enum can run the method of any constant's body.
#[test]
fn a_method_is_found_through_the_bodies_of_enum_constants() {
    let java = "enum E { A { void run() {} }; abstract void run(); }\n\
                    class User { void f(E e) { e.run(); } }";
    let kotlin = "enum class E { A { override fun run() {} }; abstract fun run() }\n\
                      fun f(e: E) { e.run() }";
    for (text, language) in [
        (java, vlie_salsa::Language::Java),
        (kotlin, vlie_salsa::Language::Kotlin),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(text, language);
        db.seal_workspace();
        for declaration in [0, 1] {
            assert_eq!(
                refs(&db, file, text, "run", declaration, false),
                [(id, at(text, "run", 2), ReferenceKind::Read)],
                "{text} #{declaration}"
            );
        }
    }
}

/// REQ-9905: a Kotlin property is searched under the accessor names Java
/// calls it by.
#[test]
fn a_kotlin_property_is_searched_by_its_jvm_names() {
    let text = "package p\nclass Box { var size: Int = 0 }";
    let (db, file) = TestDb::single_kotlin(text);
    let symbol = symbol_at(db.db(), file, at(text, "size", 0)).unwrap();
    let names = Spellings::of(db.db(), &symbol).unwrap().names();
    assert_eq!(names, ["size", "getSize", "setSize"].map(SmolStr::new));
}

/// REQ-8604, REQ-1337: a call through a sibling override, one that
/// overrides the same method, can run the method, so it is found from
/// an override that isn't the root.
#[test]
fn a_method_is_found_through_its_sibling_overrides() {
    let text = "class Base { void run() {} }\nclass A extends Base { void run() {} }\n\
                    class B extends Base { void run() {} }\n\
                    class User { void f(B b) { b.run(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, text, "run", 1, false),
        [(id, at(text, "run", 3), ReferenceKind::Read)]
    );
}

#[test]
fn property_override_references_include_interface_and_child() {
    let kt = "interface Named { val name: String }\nclass User(override val name: String) : Named\nfun show(n: Named) = n.name\nfun showUser(u: User) = u.name";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    let expected = [2, 3].map(|n| (id, at(kt, "name", n), ReferenceKind::Read));
    for declaration in [0, 1] {
        assert_eq!(refs(&db, file, kt, "name", declaration, false), expected);
    }
}

#[test]
fn property_override_references_include_siblings_and_java_accessors() {
    let java = "package p; public interface Named { String getName(); }";
    let kt = "package p\ninterface Other { val name: String }\nclass User(override val name: String) : Named, Other\nclass Peer(override val name: String) : Other\nfun a(n: Named) = n.name\nfun b(n: Other) = n.name\nfun c(n: User) = n.name\nfun d(n: Peer) = n.name";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java);
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    let expected = [3, 4, 5, 6].map(|n| (id, at(kt, "name", n), ReferenceKind::Read));
    assert_eq!(refs(&db, file, kt, "name", 1, false), expected);
    assert_eq!(refs(&db, java_file, java, "getName", 0, false), expected);
}

#[test]
fn property_override_references_include_anonymous_members() {
    let kt = "package p\ninterface Named { val name: String }\nfun make() = object : Named { override val name = \"x\"; fun read() = name }";
    let java = "package p; class J { Named make() { return new Named() { public String getName() { return \"x\"; } String read() { return getName(); } }; } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    let expected = [
        (id, at(kt, "name", 2), ReferenceKind::Read),
        (java_id, at(java, "getName", 1), ReferenceKind::Read),
    ];
    assert_eq!(refs(&db, file, kt, "name", 0, false), expected);
    assert_eq!(refs(&db, file, kt, "name", 1, false), expected);
    assert_eq!(refs(&db, java_file, java, "getName", 0, false), expected);
}

/// REQ-9971: a Kotlin write through a Java setter is a write reference to
/// the setter, and one that reads the property first is a reference to
/// the getter too. A read isn't a reference to the setter.
#[test]
fn a_java_setter_is_found_in_its_kotlin_writes() {
    let java = "package p;\npublic class J { private int size; \
                    public int getSize() { return size; } \
                    public void setSize(int s) { size = s; } }";
    let kt = "package q\nimport p.J\nfun f(j: J): Int {\n j.size = 1\n j.size += 2\n \
                  j.size++\n return j.size\n}";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let starts = |method: &str| -> Vec<TextSize> {
        refs(&db, java_file, java, method, 0, false)
            .into_iter()
            .filter(|(file, ..)| *file == kt_id)
            .map(|(_, start, _)| start)
            .collect()
    };
    let uses: Vec<TextSize> = (0..4).map(|n| at(kt, "size", n)).collect();
    assert_eq!(starts("setSize"), uses[..3]);
    assert_eq!(starts("getSize"), uses[1..]);
    let write = refs(&db, java_file, java, "setSize", 0, false);
    assert!(
        write.contains(&(kt_id, uses[0], ReferenceKind::Write)),
        "{write:?}"
    );
}
