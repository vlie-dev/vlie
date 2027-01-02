// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The supertypes a class file names, and the arguments it gives them.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::KotlinVisibility;
use vlie_binary_declarations::{
    ClassStub, KotlinClassKind, Modality, Nullability as StubNullability, TypeArg, TypeParam,
    TypeRef as StubRef, UnreadableClass,
};
use vlie_declaration_index::{
    ClassViewKey, TypeDecl, hierarchy_copies_differ, type_decl, type_decl_in,
};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use super::{
    Library, class_id, invariant, kotlin_stub, kt, kt_nullable, kt_of, named, show_args, stub,
};

fn extending(fqn: &str, superclass: StubRef) -> ClassStub {
    ClassStub {
        superclass: Some(superclass),
        ..stub(fqn)
    }
}

fn simple(name: &str) -> StubRef {
    StubRef::simple(name)
}

fn generic(fqn: &str, parameters: &[&str]) -> ClassStub {
    ClassStub {
        type_params: parameters
            .iter()
            .map(|name| TypeParam {
                name: (*name).into(),
                bounds: Vec::new(),
            })
            .collect(),
        ..stub(fqn)
    }
}

fn nested(stub: ClassStub, owner: &str, is_inner: bool) -> ClassStub {
    ClassStub {
        enclosing_class: Some(owner.into()),
        member_class_name: stub
            .fqn
            .strip_prefix(owner)
            .and_then(|s| s.strip_prefix('$'))
            .map(Into::into),
        is_inner,
        ..stub
    }
}

/// The superclass, `-` for none, the interfaces, and `+` when every name the
/// class file writes resolved.
fn supertypes(db: &dyn Db, decl: &TypeDecl) -> String {
    let found = decl.binary_supertypes(db).expect("a library class");
    let superclass = found
        .superclass
        .map_or("-".to_owned(), |id| named(db, [id]).remove(0));
    let interfaces = named(db, found.interfaces.iter().copied()).join(", ");
    let complete = if found.complete { " +" } else { "" };
    format!("{superclass}; {interfaces}{complete}")
}

fn superclass<'db>(db: &'db dyn Db, decl: &TypeDecl) -> TypeId<'db> {
    decl.binary_supertypes(db)
        .and_then(|found| found.superclass)
        .expect("a resolved superclass")
}

#[test]
fn a_supertype_the_classpath_lacks_leaves_the_list_incomplete() {
    let with = |interfaces: &[&str], superclass: Option<&str>| {
        let mut sub = stub("p.Sub");
        sub.superclass = superclass.map(simple);
        sub.interfaces = interfaces.iter().map(|name| simple(name)).collect();
        let library = Library::one(vec![
            sub,
            stub("p.Base"),
            stub("p.One"),
            stub("p.Two"),
            stub("Unnamed"),
        ]);
        supertypes(library.db(), &library.decl("p", &["Sub"]))
    };
    assert_eq!(
        with(&["p.Two", "p.One"], Some("p.Base")),
        "p.Base; p.Two, p.One +"
    );
    assert_eq!(with(&["p.One"], None), "-; p.One +");
    assert_eq!(with(&["p.One"], Some("p.Gone")), "-; p.One");
    assert_eq!(with(&["p.Gone", "p.One"], Some("p.Base")), "p.Base; p.One");
    assert_eq!(with(&["Unnamed"], Some("p.Base")), "p.Base; Unnamed +");
}

#[test]
fn a_nested_supertype_is_reached_through_each_class_around_it() {
    let library = Library::one(vec![
        extending("p.Sub", simple("p.Out$Mid$In")),
        extending("p.Missing", simple("p.Out$Gone$In")),
        stub("p.Out"),
        nested(stub("p.Out$Mid"), "p.Out", false),
        nested(stub("p.Out$Mid$In"), "p.Out$Mid", false),
    ]);
    let db = library.db();
    assert_eq!(
        supertypes(db, &library.decl("p", &["Sub"])),
        "p.Out.Mid.In;  +"
    );
    assert_eq!(supertypes(db, &library.decl("p", &["Missing"])), "-; ");
}

#[test]
fn a_kotlin_builtin_stands_in_for_kotlin_readers_alone() {
    // An `internal` class is public to Java, so Java has a view of its own.
    let internal = kotlin_stub("p.Sub", |info| {
        info.visibility = KotlinVisibility::Internal;
    });
    let mut library = Library::one(vec![
        ClassStub {
            superclass: Some(simple("kotlin.Any")),
            ..internal
        },
        extending("p.Other", simple("kotlin.Anything")),
    ]);
    let read = |library: &Library| {
        let db = library.db();
        let sub = class_id(db, "p", &["Sub"]);
        [library.kotlin, library.java]
            .map(|file| supertypes(db, &type_decl_in(db, ClassViewKey::of_file(db, file), sub)))
    };
    let only_kotlin = ["kotlin.Any;  +".to_owned(), "-; ".to_owned()];
    assert_eq!(read(&library), only_kotlin, "files of no compilation");
    assert_eq!(
        supertypes(library.db(), &library.decl("p", &["Other"])),
        "-; ",
        "a name Kotlin doesn't model"
    );

    let (kotlin, java) = (library.kotlin, library.java);
    library.compile(&[(kotlin, "k", &[0]), (java, "j", &[0])]);
    assert_eq!(read(&library), only_kotlin, "files of a compilation");
}

#[test]
fn a_compilation_reads_the_supertype_it_sees_and_falls_back_to_the_pool() {
    let mut library = Library::new(vec![
        vec![
            extending("p.Sub", simple("p.Base$In")),
            extending("p.Far", simple("q.Only$In")),
        ],
        vec![stub("p.Base"), nested(stub("p.Base$In"), "p.Base", false)],
        vec![stub("p.Base")],
        vec![stub("q.Only"), nested(stub("q.Only$In"), "q.Only", false)],
    ]);
    let (kotlin, java) = (library.kotlin, library.java);
    library.compile(&[(kotlin, "whole", &[0, 1]), (java, "stripped", &[0, 2])]);
    let db = library.db();
    let read = |file, name| {
        let id = class_id(db, "p", &[name]);
        supertypes(db, &type_decl_in(db, ClassViewKey::of_file(db, file), id))
    };
    assert_eq!(read(kotlin, "Sub"), "p.Base.In;  +");
    assert_eq!(
        read(java, "Sub"),
        "-; ",
        "the copy this compilation reads has no such member"
    );
    // No archive of either compilation holds `q.Only`.
    assert_eq!(read(kotlin, "Far"), "q.Only.In;  +");
    assert_eq!(read(java, "Far"), "q.Only.In;  +");
}

#[test]
fn a_platform_class_extends_platform_classes_not_sources_of_their_name() {
    let read = |jdk: bool, base: &str| {
        let mut library = Library::new(vec![
            vec![extending("java.util.Sub", simple(base))],
            vec![stub("java.util.Base")],
        ]);
        library
            .db
            .add_java("package java.util; public class Base {}");
        library
            .db
            .add_java("package java.util; public class Added {}");
        library.db.seal_workspace();
        library.jars[0].jdk_platform = jdk;
        let classpath =
            vlie_salsa::ClasspathInput::new(library.db.db(), Arc::from(library.jars.as_slice()));
        library.db.db_mut().set_classpath(classpath);
        let db = library.db();
        let decl = library.decl("java.util", &["Sub"]);
        match superclass(db, &decl).origin(db) {
            DeclOrigin::Source(_) => "source",
            DeclOrigin::Bytecode => "archive",
            other => panic!("unexpected origin {other:?}"),
        }
    };
    assert_eq!(read(true, "java.util.Base"), "archive");
    assert_eq!(read(false, "java.util.Base"), "source");
    // Nothing but the source declares `Added`.
    assert_eq!(read(true, "java.util.Added"), "source");
}

/// `p.Sub<T>` extends `p.Base` with the arguments of the test.
fn arguments_of(arguments: Vec<TypeArg>) -> String {
    let library = Library::one(vec![
        ClassStub {
            superclass: Some(StubRef::generic("p.Base", arguments)),
            ..generic("p.Sub", &["S", "T"])
        },
        generic("p.Base", &["E"]),
        generic("p.List", &["E"]),
        generic("p.Out", &["O"]),
        nested(generic("p.Out$In", &["I"]), "p.Out", true),
        nested(stub("p.Out$In$Deep"), "p.Out$In", true),
        nested(stub("p.Out$Static"), "p.Out", false),
    ]);
    let db = library.db();
    let decl = library.decl("p", &["Sub"]);
    show_args(db, &decl.supertype_type_args(db, superclass(db, &decl)))
}

#[test]
fn each_signature_argument_keeps_its_shape() {
    let variable = |name: &str| StubRef::TypeVariable(name.into());
    let list = |arguments| StubRef::generic("p.List", arguments);
    let ty = TypeArg::Type;
    let open = || TypeArg::Wildcard { bound: None };
    let extends = |bound| TypeArg::Wildcard { bound: Some(bound) };
    let cases = [
        (ty(variable("T")), "#1"),
        (ty(variable("U")), "<unresolved>"),
        (ty(simple("p.Gone")), "<unresolved>"),
        (open(), "?"),
        (extends(variable("S")), "? extends #0"),
        (
            TypeArg::SuperWildcard {
                bound: simple("p.Out"),
            },
            "? super p.Out",
        ),
        (ty(StubRef::array(simple("int"), 2)), "int[][]"),
        (
            ty(StubRef::array(list(vec![ty(variable("S"))]), 1)),
            "p.List<#0>[]",
        ),
        (ty(list(vec![ty(list(vec![open()]))])), "p.List<p.List<?>>"),
        // A signature leaves the enclosing type out when it is raw.
        (ty(simple("p.Out$In")), "p.Out~p.Out.In"),
        (ty(simple("p.Out$In$Deep")), "p.Out~p.Out.In~p.Out.In.Deep"),
        (ty(simple("p.Out$Static")), "p.Out.Static"),
        (
            ty(StubRef::inner(
                "p.Out$In",
                vec![ty(variable("T"))],
                Some(StubRef::generic("p.Out", vec![ty(variable("S"))])),
            )),
            "p.Out<#0>~p.Out.In<#1>",
        ),
        // A static member has no enclosing instance, whatever is written.
        (
            ty(StubRef::inner(
                "p.Out$Static",
                vec![],
                Some(simple("p.Out")),
            )),
            "p.Out.Static",
        ),
    ];
    for (argument, expected) in cases {
        assert_eq!(arguments_of(vec![argument]), expected);
    }
    assert_eq!(
        arguments_of(vec![ty(variable("T")), open()]),
        "#1, ?",
        "the list keeps its order"
    );
}

#[test]
fn a_type_variable_may_belong_to_a_class_around_the_subclass() {
    let sub = |variable: &str| ClassStub {
        superclass: Some(StubRef::generic(
            "p.Base",
            vec![TypeArg::Type(StubRef::TypeVariable(variable.into()))],
        )),
        ..nested(generic("p.Out$Mid$Sub", &["S"]), "p.Out$Mid", true)
    };
    let read = |variable| {
        let library = Library::one(vec![
            sub(variable),
            nested(generic("p.Out$Mid", &["M", "N"]), "p.Out", true),
            generic("p.Out", &["O", "N"]),
            generic("p.Base", &["E"]),
        ]);
        let db = library.db();
        let decl = library.decl("p", &["Out", "Mid", "Sub"]);
        show_args(db, &decl.supertype_type_args(db, superclass(db, &decl)))
    };
    assert_eq!(read("S"), "#0");
    assert_eq!(read("M"), "p.Out.Mid#0");
    assert_eq!(read("O"), "p.Out#0");
    assert_eq!(read("N"), "p.Out.Mid#1", "the nearest class wins");
    assert_eq!(read("X"), "<unresolved>");
}

/// `class Sub : Out<String?>.Mid<Int>.In()` as its class file and metadata
/// write it, with `written` for the signature.
fn kotlin_inner_subclass(written: StubRef) -> Library {
    let mid = vlie_binary_declarations::KotlinType {
        outer: Some(Box::new(kt_of(
            "p.Out",
            vec![invariant(kt_nullable("p.A"))],
        ))),
        ..kt_of("p.Out$Mid", vec![invariant(kt("p.B"))])
    };
    let metadata = vlie_binary_declarations::KotlinType {
        outer: Some(Box::new(mid)),
        ..kt("p.Out$Mid$In")
    };
    let mut sub = kotlin_stub("p.Sub", |info| info.supertypes = vec![metadata]);
    sub.superclass = Some(written);
    Library::one(vec![
        sub,
        stub("p.A"),
        stub("p.B"),
        generic("p.Out", &["O"]),
        nested(generic("p.Out$Mid", &["M"]), "p.Out", true),
        nested(stub("p.Out$Mid$In"), "p.Out$Mid", true),
    ])
}

#[test]
fn enclosing_arguments_are_listed_from_the_nearest_class_out() {
    let enclosing = |library: &Library, decl: &TypeDecl| {
        let db = library.db();
        let supertype = superclass(db, decl);
        assert_eq!(show_args(db, &decl.supertype_type_args(db, supertype)), "");
        decl.supertype_enclosing_type_args(db, supertype)
            .iter()
            .map(|level| show_args(db, level))
            .collect::<Vec<_>>()
    };
    let of = |base: &str, argument: &str, outer| {
        StubRef::inner(base, vec![TypeArg::Type(simple(argument))], outer)
    };
    let signature = StubRef::inner(
        "p.Out$Mid$In",
        vec![],
        Some(of("p.Out$Mid", "p.B", Some(of("p.Out", "p.A", None)))),
    );
    let written = kotlin_inner_subclass(signature);
    let decl = written.decl("p", &["Sub"]);
    assert_eq!(enclosing(&written, &decl), ["p.B!", "p.A?"]);

    // Only metadata has the arguments, so only a Kotlin reader gets them.
    let erased = kotlin_inner_subclass(simple("p.Out$Mid$In"));
    let decl = erased.decl("p", &["Sub"]);
    assert_eq!(enclosing(&erased, &decl), ["p.B!", "p.A?"]);
    assert!(enclosing(&erased, &decl.with_jvm_view()).is_empty());

    // A level without arguments keeps its place.
    let partly = kotlin_inner_subclass(StubRef::inner(
        "p.Out$Mid$In",
        vec![],
        Some(of("p.Out$Mid", "p.B", Some(simple("p.Out")))),
    ));
    let java = partly.decl("p", &["Sub"]).with_jvm_view();
    assert_eq!(enclosing(&partly, &java), ["p.B!", ""]);
}

#[test]
fn a_class_that_is_no_supertype_gets_no_arguments() {
    let library = kotlin_inner_subclass(simple("p.Out$Mid$In"));
    let db = library.db();
    let decl = library.decl("p", &["Sub"]);
    for path in [&["Out"][..], &["A"]] {
        let other = class_id(db, "p", path);
        assert!(decl.supertype_type_args(db, other).is_empty());
        assert!(decl.supertype_enclosing_type_args(db, other).is_empty());
    }
    let base = type_decl(db, class_id(db, "p", &["A"]));
    assert_eq!(supertypes(db, &base), "-;  +");
}

#[test]
fn metadata_of_another_arity_states_nothing_about_the_arguments() {
    let read = |metadata: Vec<_>| {
        let mut sub = kotlin_stub("p.Sub", |info| {
            info.supertypes = vec![kt_of("p.Base", metadata)];
        });
        sub.superclass = Some(StubRef::generic(
            "p.Base",
            vec![TypeArg::Type(simple("p.A"))],
        ));
        let library = Library::one(vec![sub, generic("p.Base", &["E"]), stub("p.A")]);
        let db = library.db();
        let decl = library.decl("p", &["Sub"]);
        show_args(db, &decl.supertype_type_args(db, superclass(db, &decl)))
    };
    assert_eq!(read(vec![invariant(kt_nullable("p.A"))]), "p.A?");
    assert_eq!(
        read(vec![invariant(kt("p.A")), invariant(kt("p.A"))]),
        "p.A"
    );
    assert_eq!(read(vec![]), "p.A");
}

/// Two archives hold `p.C`, and the second copy differs by `edit`.
fn copies_differ(edit: impl FnOnce(&mut ClassStub)) -> bool {
    let first = || {
        let mut copy = kotlin_stub("p.C", |info| info.supertypes = vec![kt("p.Base")]);
        copy.superclass = Some(simple("p.Base"));
        copy.interfaces = vec![simple("p.One")];
        copy.type_params = generic("p.C", &["T"]).type_params;
        copy
    };
    let mut second = first();
    edit(&mut second);
    let library = Library::new(vec![vec![first()], vec![second]]);
    let db = library.db();
    hierarchy_copies_differ(db, class_id(db, "p", &["C"]))
}

#[test]
fn two_copies_have_one_hierarchy_unless_a_supertype_fact_differs() {
    assert!(!copies_differ(|_| {}));
    assert!(!copies_differ(|c| c.members = vec![super::method("added")]));
    assert!(!copies_differ(
        |c| c.deprecation = vlie_binary_declarations::Deprecation::Deprecated
    ));
    type Edit = fn(&mut ClassStub);
    let edits: [(&str, Edit); 9] = [
        ("kind", |c| {
            c.kotlin_info.as_mut().expect("metadata").kind = KotlinClassKind::Interface;
        }),
        ("inner", |c| c.is_inner = true),
        ("unreadable", |c| {
            c.unreadable = Some(UnreadableClass::Rejected("bad".into()));
        }),
        ("default nullability", |c| {
            c.nullability_default = StubNullability::NonNull;
        }),
        ("type parameters", |c| c.type_params.clear()),
        ("superclass", |c| c.superclass = Some(simple("p.Else"))),
        ("interfaces", |c| c.interfaces.clear()),
        ("metadata supertypes", |c| {
            c.kotlin_info.as_mut().expect("metadata").supertypes = vec![kt_nullable("p.Base")];
        }),
        ("metadata", |c| c.kotlin_info = None),
    ];
    for (fact, edit) in edits {
        assert!(copies_differ(edit), "{fact}");
    }
    assert!(!copies_differ(|c| c.modality = Modality::Final));
}

/// The names of the classes around and including `path`, as the class that
/// declares a generic method gets them.
fn canonical(stubs: Vec<ClassStub>, path: &[&str]) -> Vec<String> {
    let library = Library::one(stubs);
    let db = library.db();
    let decl = library.decl("p", path);
    let stub = Arc::new(decl.class_stub().expect("a class file").clone());
    let copy = decl.class_copy().expect("an archive");
    let method = TypeDecl::bytecode_method_type_params(stub, copy, 0, DeclOrigin::Error);
    let (class, _) = method
        .bytecode_method_class_type_params(db)
        .expect("a method of a class file");
    class
        .fqn(db)
        .class_path
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_name_is_split_only_where_the_class_files_say_so() {
    let owner = |name: &str| stub(name);
    assert_eq!(
        canonical(
            vec![
                nested(stub("p.A$B$C"), "p.A$B", false),
                nested(stub("p.A$B"), "p.A", false),
                owner("p.A")
            ],
            &["A", "B", "C"]
        ),
        ["A", "B", "C"]
    );
    // `A$B` is a top-level class, so its dollar sign is part of the name.
    assert_eq!(
        canonical(
            vec![nested(stub("p.A$B$C"), "p.A$B", false), owner("p.A$B")],
            &["A", "B", "C"]
        ),
        ["A$B", "C"]
    );
    // EnclosingMethod records lexical ownership for a local class without
    // declaring a member class of that owner.
    let mut local = stub("p.A$Local");
    local.enclosing_class = Some("p.A".into());
    assert_eq!(
        canonical(vec![local, owner("p.A")], &["A$Local"]),
        ["A$Local"]
    );
    // A missing owner retains its binary name; an invalid entry cannot
    // establish member identity.
    assert_eq!(
        canonical(vec![nested(stub("p.A$B$C"), "p.A$B", false)], &["A$B", "C"]),
        ["A$B", "C"]
    );
    for (case, stubs) in [
        (
            "an owner of another name",
            vec![nested(stub("p.A$B$C"), "p.X", false), owner("p.X")],
        ),
        (
            "an owner of its own",
            vec![nested(stub("p.A$B$C"), "p.A$B$C", false)],
        ),
    ] {
        assert_eq!(canonical(stubs, &["A$B$C"]), ["A$B$C"], "{case}");
    }
}

/// The default a class's own field type takes from the scopes around it.
#[test]
fn null_marking_follows_the_scopes_of_the_archive() {
    const MARKED: &str = "org.jspecify.annotations.NullMarked";
    const UNMARKED: &str = "org.jspecify.annotations.NullUnmarked";
    let scoped = |fqn: &str, annotations: &[&str]| ClassStub {
        nullability_scope_annotations: annotations.iter().map(|a| (*a).into()).collect(),
        ..stub(fqn)
    };
    let read = |mut around: Vec<ClassStub>, own: &[&str]| {
        let mut class = nested(scoped("p.Out$In", own), "p.Out", false);
        class.members = vec![super::field("f", simple("p.A"), false)];
        around.push(class);
        let library = Library::one(around);
        let db = library.db();
        let decl = library.decl("p", &["Out", "In"]);
        let info = decl
            .java_member_nullability_info(db, 0)
            .expect("a Java member");
        (info.scopes.null_marked, info.scopes.annotations.len())
    };
    let out = |annotations: &[&str]| scoped("p.Out", annotations);
    assert_eq!(read(vec![out(&[])], &[]), (false, 0));
    assert_eq!(read(vec![out(&[MARKED])], &[]), (true, 1));
    assert_eq!(read(vec![out(&[MARKED])], &[UNMARKED]), (false, 2));
    assert_eq!(read(vec![out(&[UNMARKED])], &[MARKED]), (true, 2));
    assert_eq!(
        read(vec![out(&[]), scoped("module-info", &[MARKED])], &[]),
        (true, 1)
    );
    assert_eq!(
        read(
            vec![
                out(&[]),
                scoped("module-info", &[MARKED]),
                scoped("p.package-info", &[UNMARKED])
            ],
            &[]
        ),
        (false, 2)
    );
    assert_eq!(
        read(vec![out(&[]), scoped("q.package-info", &[MARKED])], &[]),
        (false, 0),
        "another package"
    );
    // Two classes that name each other as owners still end the walk.
    let around = nested(scoped("p.Out", &[MARKED]), "p.Out$In", false);
    assert_eq!(read(vec![around], &[]), (true, 1));
}
