// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration for each kind of type, and the members of a Kotlin class
//! as Java and Kotlin number them.

use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, DeclaredMember, auxiliary_class_file, class_copy_decl_of, class_copy_in,
    declarations_in, declared_member, declared_member_loc, source_facade, type_decl, type_decl_in,
};
use vlie_declaration_types::{DeclKind, ItemLoc};
use vlie_salsa::{ClasspathInput, Db, DeclOrigin, FileId, FqName, Language, TestDb, TypeId};

use super::{Archives, ClassFile, Log, PUBLIC, library_class, shown, source_class};

fn member_named(db: &dyn Db, key: ClassViewKey<'_>, tid: TypeId<'_>, name: &str) -> u32 {
    type_decl_in(db, key, tid)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == name)
        .unwrap_or_else(|| panic!("{} has no {name}", shown(db, tid)))
        .member_index
}

/// The declaration a JVM member stands for, as `owner.member` in Kotlin's
/// numbering or the class a field holds.
fn origin_of(db: &dyn Db, owner: TypeId<'_>, name: &str) -> String {
    let java = ClassViewKey::POOL.jvm();
    let index = member_named(db, java, owner, name);
    match declared_member(db, java, owner, index) {
        DeclaredMember::Type(tid) => format!("class {}", shown(db, tid)),
        DeclaredMember::Member { owner, index } => {
            let decl = type_decl_in(db, ClassViewKey::POOL, owner);
            let members = decl.members(db);
            let member = members
                .iter()
                .find(|member| member.member_index == index)
                .unwrap();
            format!("{}#{}", shown(db, owner), member.name)
        }
    }
}

/// kotlinc gives a class accessors, static copies and fields that no Kotlin
/// declaration names. Each stands for the declaration it comes from.
#[test]
fn a_jvm_member_stands_for_its_kotlin_declaration() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_file_at(
        "src/Shapes.kt",
        "package p\n\
         class Shape(var width: Int) {\n\
           fun area(): Int = width\n\
           companion object Maker { @JvmStatic fun make(): Shape = Shape(1); fun other() {} }\n\
           object Inner { fun run() {} }\n\
         }\n\
         object Single { fun run() {} }\n\
         val topValue: Int = 2\n",
        Language::Kotlin,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let class = |path: &[&str]| source_class(db, file, "p", path);
    for (path, name, expected) in [
        (&["Shape"][..], "area", "0:p.Shape#area"),
        (&["Shape"], "make", "0:p.Shape.Maker#make"),
        (&["Shape"], "Maker", "class 0:p.Shape.Maker"),
        (&["Shape", "Maker"], "other", "0:p.Shape.Maker#other"),
        (&["Shape", "Inner"], "INSTANCE", "class 0:p.Shape.Inner"),
        (&["Single"], "INSTANCE", "class 0:p.Single"),
        (&["Single"], "run", "0:p.Single#run"),
        (&["ShapesKt"], "getTopValue", "0:p.ShapesKt#topValue"),
    ] {
        assert_eq!(origin_of(db, class(path), name), expected, "{path:?}");
    }
}

/// The declared view, a Java class, a library class and a class nothing
/// declares number their members one way.
#[test]
fn a_member_stands_for_itself_where_no_projection_is_read() {
    let mut fixture = TestDb::new();
    let (_, kotlin) = fixture.add_kotlin("class K { val size = 1 }");
    let (_, java) = fixture.add_java("class J { int size; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let jvm = ClassViewKey::POOL.jvm();
    for (view, owner) in [
        (ClassViewKey::POOL, source_class(db, kotlin, "", &["K"])),
        (jvm, source_class(db, java, "", &["J"])),
        (jvm, source_class(db, kotlin, "", &["Gone"])),
        (jvm, source_class(db, FileId::new(9), "", &["K"])),
        (jvm, library_class(db, "p", &["L"])),
    ] {
        assert_eq!(
            declared_member(db, view, owner, 3),
            DeclaredMember::Member { owner, index: 3 },
            "{}",
            shown(db, owner)
        );
    }
}

/// A Kotlin file has a second item tree for Java, and a Java file and a
/// script's declared view have only the written one.
#[test]
fn java_reads_the_projection_of_a_kotlin_file_alone() {
    let mut fixture = TestDb::new();
    let (kotlin, _) = fixture.add_kotlin("class K { val size = 1 }\nfun top() {}");
    let (java, _) = fixture.add_java("class J { int size; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let (declared, jvm) = (ClassViewKey::POOL, ClassViewKey::POOL.jvm());
    for (file, same) in [(kotlin, false), (java, true)] {
        assert_eq!(
            Arc::ptr_eq(
                declarations_in(db, declared, file),
                declarations_in(db, jvm, file)
            ),
            same
        );
    }
    // The getter is a member of its own, at the property's place in Kotlin.
    let owner = source_class(db, kotlin.file_id(db), "", &["K"]);
    let getter = member_named(db, jvm, owner, "getSize");
    let size = member_named(db, declared, owner, "size");
    let class =
        vlie_declaration_index::locate_class_path(declarations_in(db, jvm, kotlin), &["K".into()])
            .unwrap();
    assert_eq!(
        declared_member_loc(db, jvm, kotlin, &class, getter),
        (ItemLoc::top_level(0), size)
    );
    assert_eq!(
        declared_member_loc(db, declared, kotlin, &class, size),
        (class.clone(), size)
    );
    assert_eq!(
        declared_member_loc(db, jvm, java, &ItemLoc::top_level(0), 0),
        (ItemLoc::top_level(0), 0)
    );
    // A top-level function is member 0 of its own item.
    let facade = source_facade(db, kotlin).unwrap();
    let projected = vlie_declaration_index::locate_class_path(
        declarations_in(db, jvm, kotlin),
        &facade.fqn(db).class_path,
    )
    .unwrap();
    let top = member_named(db, jvm, facade, "top");
    assert_eq!(
        declared_member_loc(db, jvm, kotlin, &projected, top),
        (ItemLoc::top_level(1), 0)
    );
}

/// What each origin declares, and an error where its file, class or archive
/// is missing.
#[test]
fn a_type_without_a_declaration_is_an_error() {
    let mut archives = Archives::new();
    archives.add(
        "library.jar",
        &[ClassFile {
            methods: &[(PUBLIC, "run", "()V")],
            ..ClassFile::new("p/L")
        }],
    );
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_file_at(
        "src/Use.kt",
        "package p\ninterface I { fun <T> m() }\nfun <T> f() {}",
        Language::Kotlin,
    );
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let named = |origin, package: &str, name: &str| {
        TypeId::new(db, origin, FqName::from_segments(package, &[name]))
    };
    let parameters = |file, top_level| DeclOrigin::MethodTypeParams {
        file,
        top_level,
        nesting: Box::default(),
        member_index: 0,
    };
    let library_parameters = |jar_index| DeclOrigin::BytecodeMethodTypeParams {
        jar_index,
        class_path: "p/L.class".into(),
        member_index: 0,
    };
    let missing = FileId::new(9);
    for (tid, is_error) in [
        (source_class(db, file, "p", &["I"]), false),
        (source_class(db, file, "p", &["UseKt"]), false),
        (source_class(db, file, "p", &["OtherKt"]), true),
        (source_class(db, file, "p", &["UseKt", "I"]), true),
        (source_class(db, file, "p", &["Gone"]), true),
        (source_class(db, missing, "p", &["I"]), true),
        (library_class(db, "p", &["L"]), false),
        (library_class(db, "p", &["Gone"]), true),
        (named(DeclOrigin::Error, "kotlin", "Int"), false),
        (named(DeclOrigin::Error, "kotlin", "Gone"), true),
        (named(DeclOrigin::Error, "p", "Int"), true),
        (named(parameters(missing, 0), "", "m"), true),
        (named(library_parameters(5), "", "run"), true),
    ] {
        assert_eq!(
            type_decl(db, tid).kind(db) == DeclKind::Error,
            is_error,
            "{}",
            shown(db, tid)
        );
    }
    let params = |tid: TypeId<'_>| type_decl(db, tid).type_params(db).len();
    assert_eq!(params(named(parameters(file, 0), "", "m")), 1);
    assert_eq!(params(named(parameters(file, 1), "", "f")), 1);
    assert_eq!(params(named(library_parameters(0), "", "run")), 0);
}

/// A copy of a class that its archive no longer holds, or whose archive left
/// the classpath, declares nothing.
#[test]
fn a_stale_copy_declares_nothing() {
    let mut archives = Archives::new();
    archives.add("library.jar", &[ClassFile::new("p/L")]);
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let tid = library_class(db, "p", &["L"]);
    let copy = class_copy_in(db, ClassViewKey::POOL, tid).unwrap();
    let kind = |db: &dyn Db, copy: &_| {
        class_copy_decl_of(db, library_class(db, "p", &["L"]), copy).kind(db)
    };
    assert_eq!(kind(db, &copy), DeclKind::Class);
    let elsewhere = vlie_declaration_index::ClassCopy {
        class_path: "p/Gone.class".into(),
        ..copy
    };
    assert_eq!(kind(db, &elsewhere), DeclKind::Error);
    let past_the_end = vlie_declaration_index::ClassCopy {
        jar_index: 7,
        ..copy.clone()
    };
    assert_eq!(kind(db, &past_the_end), DeclKind::Error);

    let empty = ClasspathInput::new(fixture.db(), Arc::from([]));
    fixture.db_mut().set_classpath(empty);
    assert_eq!(kind(fixture.db(), &copy), DeclKind::Error);

    let unset = TestDb::new();
    assert_eq!(kind(unset.db(), &copy), DeclKind::Error);
}

/// javac finds a class by the name of its file, so a top-level Java class
/// named otherwise is an auxiliary one.
#[test]
fn an_auxiliary_class_has_another_name_than_its_file() {
    let mut fixture = TestDb::new();
    let text = "class Main { class Nested {} } class Side {}";
    let (_, slashes) = fixture.add_file_at("src/p/Main.java", text, Language::Java);
    let (_, backslashes) = fixture.add_file_at("src\\p\\Main.java", text, Language::Java);
    let (_, bare) = fixture.add_file_at("Main.java", text, Language::Java);
    let (_, kotlin) = fixture.add_file_at("src/Main.kt", "class Side", Language::Kotlin);
    fixture.seal_workspace();
    let db = fixture.db();
    for file in [slashes, backslashes, bare] {
        let auxiliary = |path: &[&str]| auxiliary_class_file(db, source_class(db, file, "", path));
        assert_eq!(auxiliary(&["Main"]), None);
        assert_eq!(auxiliary(&["Side"]), Some(file));
        assert_eq!(auxiliary(&["Main", "Nested"]), None);
    }
    for tid in [
        source_class(db, kotlin, "", &["Side"]),
        source_class(db, FileId::new(9), "", &["Side"]),
        library_class(db, "", &["Side"]),
    ] {
        assert_eq!(auxiliary_class_file(db, tid), None, "{}", shown(db, tid));
    }
}

/// An edit of a body makes no declaration again. One of a member makes those
/// of its file again, and gives what a new database does.
#[test]
fn an_edit_recomputes_the_declarations_of_its_own_file() {
    let (mut fixture, log) = Log::of_new_db();
    let (edited, edited_id) = fixture.add_java("class A { int a; void m() {} } class B {}");
    let (_, other) = fixture.add_java("class C extends A {}");
    fixture.seal_workspace();
    let members = |fixture: &TestDb| {
        let db = fixture.db();
        [(edited_id, "A"), (edited_id, "B"), (other, "C")].map(|(file, name)| {
            type_decl(db, source_class(db, file, "", &[name]))
                .members(db)
                .iter()
                .map(|member| member.name.to_string())
                .collect::<Vec<_>>()
        })
    };
    let declared = members(&fixture);
    let before = type_decl(
        fixture.db(),
        source_class(fixture.db(), edited_id, "", &["B"]),
    );
    fixture.set_file_text(edited, "class A { int a; void m() { int b; } } class B {}");
    let runs = log.runs("type_decl", || assert_eq!(members(&fixture), declared));
    assert_eq!(runs, 0, "a method body is no declaration");
    let after = type_decl(
        fixture.db(),
        source_class(fixture.db(), edited_id, "", &["B"]),
    );
    assert_eq!(before, after);
    let text = "class A { int a; void m() {} int added; } class B {}";
    fixture.set_file_text(edited, text);
    let mut warm = None;
    assert_eq!(
        log.runs("type_decl", || warm = Some(members(&fixture))),
        2,
        "both classes of the edited file"
    );
    let mut fresh = TestDb::new();
    fresh.add_java(text);
    fresh.add_java("class C extends A {}");
    fresh.seal_workspace();
    assert_eq!(warm.unwrap(), members(&fresh));
}
