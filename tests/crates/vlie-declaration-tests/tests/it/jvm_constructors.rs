// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constructors Java finds in a Kotlin class of the workspace are those
//! its class file has, and Kotlin finds the ones its source writes. The
//! expected lists are what `javap -p` shows of the classes kotlinc 2.5.0
//! compiles, its synthetic constructors aside.

use vlie_declaration_index::{ClassViewKey, TypeDecl};
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::Visibility::{self, Private, Public};
use vlie_salsa::{Language, TestDb};

/// The access and the number of parameters of each constructor of `decl`.
fn constructors(db: &TestDb, decl: &TypeDecl) -> Vec<(Visibility, usize)> {
    decl.members(db.db())
        .iter()
        .filter_map(|member| match &member.kind {
            MemberDeclKind::Constructor { params } => Some((member.visibility, params.len())),
            _ => None,
        })
        .collect()
}

/// The constructors of the class at `path` of `source` that a Java file
/// reads, and those a Kotlin file reads.
fn read(source: &str, path: &[&str]) -> [Vec<(Visibility, usize)>; 2] {
    let mut db = TestDb::new();
    db.add_file_at("q/K.kt", &format!("package q\n{source}"), Language::Kotlin);
    let readers = [
        db.add_file_at("p/Use.java", "package p; class Use {}", Language::Java)
            .1,
        db.add_file_at("p/Use.kt", "package p", Language::Kotlin).1,
    ];
    db.seal_workspace();
    readers.map(|from| {
        let view = ClassViewKey::of_file(db.db(), from);
        let (top, nested) = path.split_first().unwrap();
        let top = vlie_declaration_index::resolve_type_id_from(db.db(), from, "q", top)
            .unwrap_or_else(|| panic!("no {top} in {source}"));
        let class = nested.iter().fold(top, |outer, name| {
            vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer, name)
                .unwrap_or_else(|| panic!("no {name} in {source}"))
        });
        constructors(
            &db,
            &vlie_declaration_index::type_decl_from(db.db(), from, class),
        )
    })
}

#[test]
fn an_object_has_one_private_constructor_for_java_alone() {
    for (source, path) in [
        ("object O", &["O"] as &[&str]),
        ("internal object O", &["O"]),
        ("private object O", &["O"]),
        ("data object O", &["O"]),
        ("object O : Runnable { override fun run() {} }", &["O"]),
        ("class C { object O }", &["C", "O"]),
        ("class C { companion object }", &["C", "Companion"]),
        ("class C { companion object Named }", &["C", "Named"]),
        ("interface I { companion object }", &["I", "Companion"]),
    ] {
        let [java, kotlin] = read(source, path);
        assert_eq!(java, [(Private, 0)], "{source}: Java");
        assert!(kotlin.is_empty(), "{source}: Kotlin: {kotlin:?}");
    }
}

#[test]
fn a_class_kotlinc_gives_a_private_constructor_has_it_for_java() {
    for (source, java_expected, kotlin_expected) in [
        (
            "enum class C { A }",
            &[(Private, 0_usize)] as &[_],
            &[] as &[_],
        ),
        ("sealed class C", &[(Private, 0)], &[]),
        (
            "class C private constructor()",
            &[(Private, 0)],
            &[(Private, 0)],
        ),
        (
            "class C private constructor(val x: Int = 1)",
            &[(Private, 1)],
            &[(Private, 1)],
        ),
    ] {
        let [java, kotlin] = read(source, &["C"]);
        assert_eq!(java, java_expected, "{source}: Java");
        assert_eq!(kotlin, kotlin_expected, "{source}: Kotlin");
    }
}

/// An interface and an annotation have no constructor, and a class that
/// writes none has the default one, which no declaration lists.
#[test]
fn a_class_without_a_private_constructor_gains_none() {
    for source in [
        "class C",
        "open class C",
        "abstract class C",
        "class C { object O; companion object }",
        "interface C",
        "annotation class C",
    ] {
        let [java, kotlin] = read(source, &["C"]);
        assert!(java.is_empty(), "{source}: Java: {java:?}");
        assert!(kotlin.is_empty(), "{source}: Kotlin: {kotlin:?}");
    }
    let [java, kotlin] = read("class C(val x: Int = 1)", &["C"]);
    assert_eq!(java, [(Public, 1), (Public, 0)]);
    assert_eq!(kotlin, [(Public, 1)]);
}
