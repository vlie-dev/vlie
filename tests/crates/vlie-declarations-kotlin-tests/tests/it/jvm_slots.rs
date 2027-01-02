// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a projected member leads back to the Kotlin declaration it comes
//! from: the slots a projection keeps, the members it appends, and the names
//! it records.

use vlie_declaration_types::ItemLoc;
use vlie_declarations_kotlin::jvm_projection::{KotlinDecl, jvm_projection};
use vlie_item_tree::item_tree::{FileAstId, Item, MemberItem};
use vlie_item_tree::jvm_names::JvmNameKind;
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Language, TestDb};

use crate::jvm_view::View;

/// The index of the one member of the class at `path` that `javap` prints as
/// `line`.
#[track_caller]
fn index_of(view: &View, path: &str, line: &str) -> u32 {
    let members = view.members(path);
    let found: Vec<usize> = (0..members.len())
        .filter(|&index| members[index] == line)
        .collect();
    match found[..] {
        [index] => index as u32,
        _ => panic!("{} members are `{line}` among {members:#?}", found.len()),
    }
}

/// The Kotlin declaration of the member at `path` that prints as `line`.
#[track_caller]
fn origin(view: &View, path: &str, line: &str) -> KotlinDecl {
    let index = index_of(view, path, line);
    view.projection().kotlin_decl(&view.loc(path), index)
}

fn decl(loc: ItemLoc, member_index: u32) -> KotlinDecl {
    KotlinDecl {
        loc,
        member_index: Some(member_index),
    }
}

/// Every member of a source class keeps its index, hidden or not, so an index
/// into the projected tree and one into the Kotlin tree name one declaration.
#[test]
fn a_projection_keeps_the_slots_of_its_source() {
    let view = View::of(
        "package p\n\
         class A(val a: Int) {\n\
             @JvmSynthetic fun hidden() {}\n\
             fun shown() {}\n\
             typealias Inside = Int\n\
             init { shown() }\n\
             private val own: Int get() = 1\n\
             class Nested\n\
             fun last() {}\n\
         }",
    );
    let source = vlie_declaration_index::source_declarations(view.db.db(), view.file);
    let Item::Class(written) = &source.items[0] else {
        panic!("a class comes first");
    };
    let projected = view.class("A");
    assert!(projected.members.len() > written.members.len());
    for (index, (theirs, ours)) in written.members.iter().zip(&projected.members).enumerate() {
        let id = |member: &MemberItem| match member {
            MemberItem::Method(f) => Some(f.ast_id),
            MemberItem::Field(f) => Some(f.ast_id),
            MemberItem::Property(p) => Some(p.ast_id),
            MemberItem::Constructor(c) => Some(c.ast_id),
            MemberItem::Nested(c) => Some(c.ast_id),
            MemberItem::Initializer(i) => Some(i.ast_id),
            MemberItem::TypeAlias(a) => Some(a.ast_id),
            _ => None,
        };
        assert_eq!(id(ours), id(theirs), "slot {index}");
        assert_eq!(
            view.projection().kotlin_decl(&view.loc("A"), index as u32),
            decl(ItemLoc::top_level(0), index as u32)
        );
    }
}

/// A name or an index finds nothing at the slot of a member Java can't name.
#[test]
fn a_hidden_member_leaves_an_unnamed_slot() {
    let view = View::of(
        "package p\n\
         class A {\n\
             fun before() {}\n\
             @JvmSynthetic fun hidden() {}\n\
             inline fun <reified T> reified() {}\n\
             @get:JvmSynthetic val computed: Int get() = 1\n\
             fun after() {}\n\
         }",
    );
    assert_eq!(
        view.members("A"),
        [
            "public final void before()",
            "-",
            "-",
            "-",
            "public final void after()",
        ]
    );
}

#[test]
fn an_appended_member_leads_to_the_member_it_is_made_of() {
    let view = View::of(
        "package p\n\
         class A(val first: Int = 1) {\n\
             var second: Int = 2\n\
             @JvmOverloads fun f(a: Int, b: Int = 1, c: Int = 2) {}\n\
         }",
    );
    let top = || ItemLoc::top_level(0);
    let constructor = index_of(&view, "A", "public A(int)");
    let first = index_of(&view, "A", "public final int getFirst()");
    let second = index_of(&view, "A", "public final int getSecond()");
    let f = index_of(&view, "A", "public final void f(int, int, int)");
    for (line, slot) in [
        ("public A()", constructor),
        ("private final int first", first),
        ("private int second", second),
        ("public final void setSecond(int)", second),
        ("public final void f(int, int)", f),
        ("public final void f(int)", f),
    ] {
        assert_eq!(origin(&view, "A", line), decl(top(), slot), "{line}");
    }
}

/// A `static` copy on the outer class is the companion's declaration.
#[test]
fn a_static_copy_leads_to_the_companions_member() {
    let view = View::of(
        "package p\n\
         class Before\n\
         class A {\n\
             companion object {\n\
                 const val LIMIT: Int = 1\n\
                 @JvmStatic fun f(a: Int) {}\n\
                 @JvmStatic var v: Int = 1\n\
             }\n\
         }",
    );
    let companion = view.loc("A.Companion");
    let f = index_of(&view, "A.Companion", "public final void f(int)");
    let v = index_of(&view, "A.Companion", "public final int getV()");
    for (line, slot) in [
        ("public static final void f(int)", f),
        ("public static final int getV()", v),
        ("public static final void setV(int)", v),
        ("private static int v", v),
    ] {
        assert_eq!(
            origin(&view, "A", line),
            decl(companion.clone(), slot),
            "{line}"
        );
    }
    let KotlinDecl { loc, member_index } = origin(&view, "A", "public static final int LIMIT");
    assert_eq!(loc, companion);
    let source = vlie_declaration_index::source_declarations(view.db.db(), view.file);
    let class = vlie_declaration_index::navigate_class_item(source, &loc).expect("the companion");
    let member = &class.members[member_index.expect("a member") as usize];
    assert!(matches!(member, MemberItem::Property(p) if p.name.as_str() == "LIMIT"));
}

/// The field a class has for an object is the object: the class itself, or
/// the member of the outer class that declares it.
#[test]
fn an_instance_field_leads_to_its_object() {
    let view = View::of(
        "package p\n\
         object Single { object Inner }\n\
         class A { companion object }\n\
         class B { fun f() {}; companion object Named }",
    );
    for (path, line, loc, member_index) in [
        ("Single", "public static final Single INSTANCE", 0, None),
        ("A", "public static final A.Companion Companion", 1, Some(0)),
        ("B", "public static final B.Named Named", 2, Some(1)),
    ] {
        let expected = KotlinDecl {
            loc: ItemLoc::top_level(loc),
            member_index,
        };
        assert_eq!(origin(&view, path, line), expected, "{line}");
    }
    assert_eq!(
        origin(
            &view,
            "Single.Inner",
            "public static final Single.Inner INSTANCE"
        ),
        KotlinDecl {
            loc: view.loc("Single.Inner"),
            member_index: None,
        }
    );
}

/// The facade's members are the file's top-level declarations, each at the
/// place it has in the file.
#[test]
fn a_facades_member_leads_to_its_top_level_declaration() {
    let view = View::of(
        "package p\n\
         fun first() {}\n\
         class Between\n\
         var second: Int = 1\n\
         @JvmOverloads fun third(a: Int = 1) {}",
    );
    for (line, item) in [
        ("public static final void first()", 0),
        ("public static final int getSecond()", 2),
        ("public static final void setSecond(int)", 2),
        ("private static int second", 2),
        ("public static final void third(int)", 3),
        ("public static final void third()", 3),
    ] {
        assert_eq!(
            origin(&view, "SampleKt", line),
            KotlinDecl {
                loc: ItemLoc::top_level(item),
                member_index: None,
            },
            "{line}"
        );
    }
}

/// A nested class's appended members are its own, whatever its siblings and
/// the class around it append.
#[test]
fn nested_classes_keep_their_appended_members_apart() {
    let view = View::of(
        "package p\n\
         class A {\n\
             var v: Int = 1\n\
             class First { var v: Int = 1; var w: Int = 1 }\n\
             class Second { fun before() {}; var v: Int = 1 }\n\
         }",
    );
    for path in ["A", "A.First", "A.Second"] {
        let getter = index_of(&view, path, "public final int getV()");
        for line in ["public final void setV(int)", "private int v"] {
            assert_eq!(
                origin(&view, path, line),
                decl(view.loc(path), getter),
                "{path}: {line}"
            );
        }
    }
}

/// An index past the last member names no appended one.
#[test]
fn an_index_nothing_sits_at_leads_to_itself() {
    let view = View::of("class A { var v: Int = 1 }");
    let loc = view.loc("A");
    let past = view.class("A").members.len() as u32;
    assert_eq!(view.projection().kotlin_decl(&loc, past), decl(loc, past));
}

/// The names recorded for the member of `A` whose slot prints as `line`.
fn names(view: &View, line: &str) -> Option<Vec<(JvmNameKind, String)>> {
    let index = index_of(view, "A", line) as usize;
    let id = match &view.class("A").members[index] {
        MemberItem::Method(f) => f.ast_id,
        MemberItem::Field(f) => f.ast_id,
        other => panic!("{other:?} has no name"),
    };
    Some(
        view.projection()
            .member_names(id)?
            .iter()
            .map(|name| (name.kind.clone(), name.name.to_string()))
            .collect(),
    )
}

#[test]
fn every_jvm_name_of_a_declaration_is_recorded_once() {
    let view = View::of(
        "package p\n\
         @JvmInline value class Id(val raw: Int)\n\
         class A {\n\
             fun plain() {}\n\
             var both: Int = 1\n\
             @JvmField var field: Int = 1\n\
             @JvmName(\"other\") fun renamed() {}\n\
             @JvmOverloads fun many(a: Int = 1, b: Int = 2) {}\n\
             @JvmOverloads fun hashed(a: Int, b: Id = Id(1)) {}\n\
             internal fun inside() {}\n\
         }",
    );
    use JvmNameKind::{Field, Getter, Method, Setter};
    for (line, expected) in [
        ("public final void plain()", &[(Method, "plain")][..]),
        (
            "public final int getBoth()",
            &[(Getter, "getBoth"), (Setter, "setBoth")],
        ),
        ("public int field", &[(Field, "field")]),
        ("public final void other()", &[(Method, "other")]),
        ("public final void many(int, int)", &[(Method, "many")]),
        (
            "public final void inside$main()",
            &[(Method, "inside$main")],
        ),
    ] {
        let expected = expected
            .iter()
            .map(|(kind, name)| (kind.clone(), (*name).to_owned()))
            .collect();
        assert_eq!(names(&view, line), Some(expected), "{line}");
    }
    let hashed = view
        .members("A")
        .into_iter()
        .find(|line| line.contains("hashed-"))
        .expect("the mangled method");
    let recorded = names(&view, &hashed).expect("names");
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded[0].1.starts_with("hashed-"));
    assert_eq!(recorded[1], (Method, "hashed".to_owned()));
}

#[test]
fn a_declaration_without_a_jvm_name_has_none_recorded() {
    let view = View::of("class A { @JvmSynthetic fun hidden() {} fun shown() {} }");
    let MemberItem::Initializer(hidden) = &view.class("A").members[0] else {
        panic!("a hidden slot");
    };
    assert_eq!(view.projection().member_names(hidden.ast_id), None);
    assert_eq!(view.projection().member_names(FileAstId(9999)), None);
}

/// Java declares what javac reads, so nothing is projected.
#[test]
fn a_java_file_is_its_own_projection() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p; class A { int f; void m(int... x) {} }");
    db.seal_workspace();
    let projection = jvm_projection(db.db(), file);
    assert!(std::sync::Arc::ptr_eq(
        &projection.tree,
        item_tree(db.db(), file)
    ));
    assert_eq!(projection.module_name, None);
    let loc = ItemLoc::top_level(0);
    assert_eq!(projection.kotlin_decl(&loc, 1), decl(loc.clone(), 1));
}

/// A script's classes reach Java as a file's do.
#[test]
fn a_script_is_projected_like_a_file() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(
        "src/tool.kts",
        "class A { val a: Int = 1 }",
        Language::KotlinScript,
    );
    db.seal_workspace();
    let view = View { db, file };
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final int getA()",
            "private final int a",
        ],
    );
}

/// The module's name, as `internal` names spell it.
#[test]
fn a_projection_states_its_normalized_module() {
    for (option, module, function) in [
        ("-module-name=main", Some("main"), "f$main"),
        (
            "-module-name=my-app.core",
            Some("my_app_core"),
            "f$my_app_core",
        ),
        ("-module-name=", None, "f"),
    ] {
        let view = View::compiled(
            &[],
            "src/Sample.kt",
            "class A { internal fun f() {} }",
            &[option],
        );
        assert_eq!(view.projection().module_name.as_deref(), module, "{option}");
        assert_eq!(
            view.members("A"),
            [format!("public final void {function}()")],
            "{option}"
        );
    }
}

/// An interface keeps the bodies of its functions since Kotlin 2.2.
#[test]
fn the_language_version_decides_where_interface_bodies_go() {
    for (options, bodies) in [
        (&["-language-version=2.0"][..], false),
        (&["-language-version=2.1"], false),
        (&["-language-version=2.2"], true),
        (&[], true),
        (&["-language-version=2.1", "-Xjvm-default=all"], true),
        (
            &["-language-version=2.1", "-Xjvm-default=all-compatibility"],
            true,
        ),
        (&["-language-version=2.1", "-Xjvm-default=disable"], false),
        (&["-jvm-default=disable"], false),
        (&["-jvm-default=enable"], true),
        (&["-jvm-default=no-compatibility"], true),
    ] {
        let view = View::compiled(
            &[],
            "src/Sample.kt",
            "interface I { fun f() {}; fun g() }",
            options,
        );
        let f = if bodies {
            "public default void f()"
        } else {
            "public abstract void f()"
        };
        assert_eq!(
            view.members("I"),
            [f, "public abstract void g()"],
            "{options:?}"
        );
    }
}

/// What the file writes around its declarations comes along.
#[test]
fn a_projection_keeps_the_files_header() {
    let view = View::of("@file:JvmName(\"Named\")\npackage p.q\nimport r.S\nfun f() {}");
    let source = vlie_declaration_index::source_declarations(view.db.db(), view.file);
    let tree = &view.projection().tree;
    assert_eq!(tree.package, source.package);
    assert_eq!(tree.imports, source.imports);
    assert_eq!(tree.file_annotations, source.file_annotations);
    assert_eq!(tree.file, source.file);
}

/// A file of classes has no facade; one top-level function or property gives
/// it one, which sits after every slot of the file.
#[test]
fn the_facade_is_the_last_class_of_the_file() {
    for (source, classes) in [
        ("class A\nclass B", &["A", "B"][..]),
        ("class A\ntypealias T = A", &["A"]),
        ("fun f() {}\nclass A", &["A", "SampleKt"]),
        ("class A\nval v: Int = 1\nclass B", &["A", "B", "SampleKt"]),
    ] {
        let view = View::of(source);
        let names: Vec<&str> = view
            .projection()
            .tree
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Class(c) => c.name.as_ref().map(|n| n.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, classes, "{source}");
    }
}
