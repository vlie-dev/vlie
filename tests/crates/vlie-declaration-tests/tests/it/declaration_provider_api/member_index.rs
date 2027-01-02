// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which members each language finds under a name.

use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;
use vlie_binary_declarations::{ClassKind, ClassStub, MemberKind, TypeRef as StubRef};
use vlie_core::Language;
use vlie_declaration_index::TypeDecl;
use vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX;
use vlie_item_tree::item_tree::Name;
use vlie_salsa::{Db, TestDb};

use super::{
    field, function_member, kotlin_function, kotlin_stub, method, show, source_decl, stub,
    stub_decl,
};

/// The numbers of the members `language` finds under `name`, with the
/// synthetic `entries` as -1.
fn found(db: &dyn Db, decl: &TypeDecl, language: Language, name: &str) -> Vec<i64> {
    decl.members_named_in(db, language, &Name::new(name))
        .iter()
        .map(|member| match member.member_index {
            SYNTHETIC_ENUM_ENTRIES_INDEX => -1,
            index => i64::from(index),
        })
        .collect()
}

fn both(decl: &TypeDecl, name: &str) -> (Vec<i64>, Vec<i64>) {
    let db = TestDb::new();
    let find = |language| found(db.db(), decl, language, name);
    (find(Language::Java), find(Language::Kotlin))
}

#[test]
fn a_renamed_function_has_one_name_in_each_language() {
    let mut renamed = function_member(kotlin_function("written"));
    renamed.name = "jvm".into();
    let mut class = kotlin_stub("p.C", |_| {});
    class.members = vec![
        renamed,
        function_member(kotlin_function("jvm")),
        function_member(kotlin_function("written")),
        function_member(kotlin_function("other")),
    ];
    let decl = stub_decl(class);
    assert_eq!(both(&decl, "jvm"), (vec![0, 1], vec![1]));
    assert_eq!(both(&decl, "written"), (vec![2], vec![0, 2]));
    assert_eq!(both(&decl, "other"), (vec![3], vec![3]));
    assert_eq!(both(&decl, "none"), (vec![], vec![]));
}

#[test]
fn a_java_field_of_a_kotlin_class_is_hidden_from_kotlin() {
    let int = || StubRef::Single("int".into());
    let members = || vec![field("x", int(), false), method("m")];
    let with = |mut class: ClassStub| {
        class.members = members();
        stub_decl(class)
    };
    // Kotlin reads a property, which the metadata states, not its field.
    assert_eq!(
        both(&with(kotlin_stub("p.C", |_| {})), "x"),
        (vec![0], vec![])
    );
    assert_eq!(both(&with(stub("p.C")), "x"), (vec![0], vec![0]));
    let undecoded = kotlin_stub("p.C", |info| info.metadata_undecoded = true);
    assert_eq!(both(&with(undecoded), "x"), (vec![0], vec![0]));
}

#[test]
fn a_method_the_metadata_leaves_out_is_hidden_from_kotlin() {
    let with = |facade: bool, is_static: bool, ambiguous: bool| {
        let mut class = kotlin_stub("p.C", |info| info.is_file_facade = facade);
        let mut member = method("m");
        member.kind = MemberKind::Method {
            is_static,
            is_default: false,
            is_vararg: false,
        };
        class.members = vec![member];
        if ambiguous {
            class.ambiguous_kotlin_function_members = vec![0];
        }
        both(&stub_decl(class), "m")
    };
    assert_eq!(with(false, false, false), (vec![0], vec![]));
    assert_eq!(
        with(false, true, false),
        (vec![0], vec![0]),
        "a static method"
    );
    assert_eq!(
        with(true, false, false),
        (vec![0], vec![0]),
        "a file facade"
    );
    assert_eq!(
        with(false, false, true),
        (vec![0], vec![0]),
        "two functions match"
    );
}

#[test]
fn java_finds_no_member_that_kotlin_alone_can_call() {
    let mut class = kotlin_stub("p.C", |_| {});
    class.members = vec![
        function_member(kotlin_function("m")),
        function_member(kotlin_function("m")),
        function_member(kotlin_function("only")),
    ];
    class.members[1].kotlin_only = true;
    class.members[2].kotlin_only = true;
    let decl = stub_decl(class);
    assert_eq!(both(&decl, "m"), (vec![0], vec![0, 1]));
    assert_eq!(both(&decl, "only"), (vec![], vec![2]));
}

#[test]
fn kotlin_adds_entries_to_a_java_enum_that_has_no_member_of_the_name() {
    let java_enum = |edit: fn(&mut ClassStub)| {
        let mut class = stub("p.E");
        class.kind = ClassKind::Enum;
        edit(&mut class);
        both(&stub_decl(class), "entries")
    };
    let none = Vec::new;
    assert_eq!(java_enum(|_| {}), (none(), vec![-1]));
    assert_eq!(
        java_enum(|class| class.members = vec![method("entries")]),
        (vec![0], vec![-1, 0]),
        "a method leaves the property its name"
    );
    let declared = |class: &mut ClassStub| {
        class.members = vec![field("entries", StubRef::Single("int".into()), true)];
    };
    assert_eq!(java_enum(declared), (vec![0], vec![0]), "a field takes it");
    assert_eq!(
        java_enum(|class| class.member_classes = vec!["entries".into()]),
        (none(), none()),
        "a nested class takes it"
    );
    assert_eq!(
        java_enum(|class| class.member_classes = vec!["Entries".into()]),
        (none(), vec![-1])
    );
    assert_eq!(
        java_enum(|class| class.kind = ClassKind::Class),
        (none(), none())
    );
    assert_eq!(
        java_enum(|class| class.kotlin_info = kotlin_stub("p.E", |_| {}).kotlin_info),
        (none(), none()),
        "a Kotlin enum class declares its own"
    );
}

#[test]
fn a_nested_class_named_entries_shadows_the_property_in_source_too() {
    for (text, kotlin) in [
        ("enum E { A; class Other {} }", vec![-1]),
        ("enum E { A; class entries {} }", vec![]),
        ("enum E { entries }", vec![0]),
        ("enum E { A; static int entries; }", vec![1]),
        (
            "enum E { A; static int entries() { return 1; } }",
            vec![-1, 1],
        ),
        ("class E { }", vec![]),
    ] {
        let mut db = TestDb::new();
        db.add_java(text);
        db.seal_workspace();
        let db = db.db();
        let decl = source_decl(db, "", "E");
        assert_eq!(
            found(db, &decl, Language::Kotlin, "entries"),
            kotlin,
            "{text}"
        );
        let synthetic = decl.member(db, SYNTHETIC_ENUM_ENTRIES_INDEX);
        assert_eq!(synthetic.is_some(), kotlin.contains(&-1), "{text}");
    }
    let mut db = TestDb::new();
    db.add_kotlin("enum class E { A }");
    db.seal_workspace();
    let decl = source_decl(db.db(), "", "E");
    let entries = found(db.db(), &decl, Language::Kotlin, "entries");
    assert!(
        matches!(entries[..], [0..=9]),
        "a member of its own: {entries:?}"
    );
    assert!(decl.member(db.db(), SYNTHETIC_ENUM_ENTRIES_INDEX).is_none());
}

#[test]
fn the_synthetic_entries_are_a_list_of_the_enum() {
    let mut db = TestDb::new();
    db.add_java("package p; enum E { A }");
    db.seal_workspace();
    let db = db.db();
    let ty = source_decl(db, "p", "E")
        .member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX)
        .expect("its type");
    assert_eq!(show(&ty), "kotlin.enums.EnumEntries<p.E!>!");
}

#[test]
fn a_property_is_found_by_its_kotlin_name() {
    let mut member = method("getSize");
    member.kotlin_info = Some(KotlinMemberInfo::Property(Box::new(
        super::kotlin_property("size", super::kt("kotlin.Int")),
    )));
    let mut class = kotlin_stub("p.C", |_| {});
    class.members = vec![member];
    let decl = stub_decl(class);
    assert_eq!(both(&decl, "getSize"), (vec![0], vec![]));
    assert_eq!(both(&decl, "size"), (vec![], vec![0]));
}
