// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration behind every kind of class, and the copies of it that
//! each reader gets.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::{
    KotlinMemberInfo, KotlinModality, KotlinPropertyRole, KotlinTypeAlias, KotlinVisibility,
};
use vlie_binary_declarations::{ClassStub, KotlinClassKind, MemberKind, TypeRef as StubRef};
use vlie_declaration_index::{
    ClassViewKey, TypeDecl, declared_nested_type_id, kotlin_builtin_type_id, type_decl,
    type_decl_in,
};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{Name, Visibility};
use vlie_item_tree::queries::{file_header, item_tree};
use vlie_salsa::{DeclOrigin, FqName, TestDb};

use super::{
    Library, class_id, compilation_id, field, function_member, invariant, kotlin_function,
    kotlin_property, kotlin_stub, kt, kt_of, member_index, method, named, show, source_decl,
    source_id, stub, stub_decl,
};

#[test]
fn a_java_view_exists_only_where_java_reads_the_class_differently() {
    let differs = |stub: ClassStub| {
        let decl = stub_decl(stub);
        let java = decl.with_jvm_view();
        assert!(
            Arc::ptr_eq(&java, &decl.with_jvm_view()),
            "the view is made once"
        );
        assert!(
            Arc::ptr_eq(&java, &java.with_jvm_view()),
            "a Java view is its own Java view"
        );
        !Arc::ptr_eq(&decl, &java)
    };
    let public = || kotlin_stub("p.C", |_| {});
    assert!(!differs(stub("p.C")), "a Java class");
    assert!(!differs(public()), "nothing differs");

    let mut reified = public();
    reified.members.push(method("plain"));
    assert!(!differs(reified.clone()));
    reified.members[0].kotlin_only = true;
    assert!(differs(reified), "a member Java can't call");

    assert!(differs(kotlin_stub("p.C", |info| {
        info.visibility = KotlinVisibility::Internal;
    })));
    let mut same = kotlin_stub("p.C", |info| info.visibility = KotlinVisibility::Protected);
    same.visibility = vlie_binary_declarations::Visibility::Protected;
    assert!(!differs(same));

    let list_of = |argument: &str| {
        let mut list = kotlin_stub("p.C", |info| {
            info.supertypes = vec![kt_of(
                "kotlin.collections.List",
                vec![invariant(kt(argument))],
            )];
        });
        list.interfaces = vec![StubRef::Single("java.util.List".into())];
        list
    };
    // The class file dropped an argument the metadata still has.
    assert!(differs(list_of("p.A")));
    let mut java_list = list_of("p.A");
    java_list.kotlin_info = None;
    assert!(!differs(java_list));

    let mut db = TestDb::new();
    db.add_kotlin("internal class K");
    db.seal_workspace();
    let source = source_decl(db.db(), "", "K");
    assert!(Arc::ptr_eq(&source, &source.with_jvm_view()));
}

#[test]
fn a_compilation_shares_what_does_not_depend_on_it() {
    let mut class = stub("p.C");
    class.members.push(method("m"));
    let mut library = Library::one(vec![class]);
    let java = library.java;
    library.compile(&[(java, "a", &[0])]);
    let db = library.db();
    let id = class_id(db, "p", &["C"]);
    let pool = type_decl(db, id);
    let key = ClassViewKey::of_compilation(db, compilation_id("a"));
    let view = key.compilation_view(db).expect("a compilation");

    let read = pool.with_compilation(view.clone());
    assert!(!Arc::ptr_eq(&pool, &read));
    assert!(Arc::ptr_eq(&read, &read.with_compilation(view.clone())));
    assert!(Arc::ptr_eq(&pool.members(db), &read.members(db)));
    assert!(std::ptr::eq(
        pool.class_stub().expect("a stub"),
        read.class_stub().expect("a stub")
    ));
    assert_ne!(pool, read, "they resolve names in different places");
    assert_eq!(read, pool.with_compilation(view.clone()));

    // A declaration without a place to resolve names is the same everywhere.
    let error = Arc::new(TypeDecl::error(0));
    assert!(Arc::ptr_eq(&error, &error.with_compilation(view)));
}

#[test]
fn equal_declarations_have_the_same_place_and_content() {
    let source = |text: &str, name: &str| {
        let mut db = TestDb::new();
        db.add_java(text);
        db.seal_workspace();
        source_decl(db.db(), "", name)
    };
    let plain = source("class C { int x; }", "C");
    assert_eq!(plain, source("class C { int x; } class D {}", "C"));
    assert_ne!(plain, source("class C { int y; }", "C"));
    assert_ne!(plain, source("class D {} class C { int x; }", "C"));
    assert_eq!(TypeDecl::error(1), TypeDecl::error(1));
    assert_ne!(TypeDecl::error(1), TypeDecl::error(2));
}

#[test]
fn a_location_without_a_class_is_an_error() {
    let (mut fixture, source) =
        TestDb::single_kotlin("class C { class In; fun f() {} }\nfun g() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let kind = |top_level, nesting: &[u32]| {
        let loc = ItemLoc {
            top_level,
            nesting: nesting.into(),
        };
        let header = file_header(db, source);
        let decl = TypeDecl::source(header, item_tree(db, source), loc);
        (decl.fqn(db).display(), decl.origin() == DeclOrigin::Error)
    };
    assert_eq!(kind(0, &[]), ("C".to_owned(), false));
    assert_eq!(kind(0, &[0]), ("C.In".to_owned(), false));
    for (top_level, nesting) in [(0, &[1][..]), (0, &[9]), (0, &[0, 0]), (1, &[]), (9, &[])] {
        assert_eq!(
            kind(top_level, nesting),
            (String::new(), true),
            "{top_level} {nesting:?}"
        );
    }
}

#[test]
fn a_class_file_gives_its_jvm_members_as_they_are() {
    let mut class = stub("p.C");
    let kinds = [
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: true,
        },
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        MemberKind::Constructor { is_vararg: true },
        MemberKind::Constructor { is_vararg: false },
    ];
    class.members = kinds
        .into_iter()
        .map(|kind| {
            let mut member = method("m");
            member.kind = kind;
            member
        })
        .collect();
    class.members[1].jvm_descriptor = "()V".into();
    class
        .members
        .push(field("f", StubRef::Single("int".into()), false));
    class.permitted_subclasses = vec![StubRef::simple("p.A"), StubRef::simple("p.Gone")];
    let decl = stub_decl(class);
    let varargs: Vec<_> = (0..6).map(|i| decl.jvm_member_is_vararg(i)).collect();
    assert_eq!(varargs, [true, false, true, false, false, false]);
    let descriptors: Vec<_> = (0..6).map(|i| decl.jvm_member_descriptor(i)).collect();
    assert_eq!(descriptors, [None, Some("()V"), None, None, None, None]);
    assert_eq!(decl.declared_permitted_subtype_count(), Some(2));
    assert!(decl.kotlin_class_info().is_none());
    assert!(decl.kotlin_member(0).is_none() && decl.kotlin_type_aliases().is_empty());

    let mut db = TestDb::new();
    db.add_java("class C { void m(int... x) {} }");
    db.seal_workspace();
    let source = source_decl(db.db(), "", "C");
    assert!(!source.jvm_member_is_vararg(0));
    assert_eq!(source.jvm_member_descriptor(0), None);
    assert_eq!(source.declared_permitted_subtype_count(), None);
    assert!(source.class_stub().is_none() && source.kotlin_class_info().is_none());
    assert!(source.kotlin_member(0).is_none() && source.kotlin_type_aliases().is_empty());
}

#[test]
fn metadata_lists_the_subclasses_of_a_sealed_kotlin_class() {
    let sealed = |fqn: &str, modality, undecoded| {
        kotlin_stub(fqn, |info| {
            info.modality = modality;
            info.metadata_undecoded = undecoded;
            info.sealed_subclasses = vec!["p.A".into(), "p.Gone".into(), "p.S$In".into()];
        })
    };
    let library = Library::one(vec![
        sealed("p.S", KotlinModality::Sealed, false),
        sealed("p.Open", KotlinModality::Open, false),
        sealed("p.Lost", KotlinModality::Sealed, true),
        kotlin_stub("p.None", |info| info.modality = KotlinModality::Sealed),
        stub("p.A"),
        ClassStub {
            enclosing_class: Some("p.S".into()),
            member_class_name: Some("In".into()),
            ..stub("p.S$In")
        },
    ]);
    let db = library.db();
    let read = |name: &str| {
        let subtypes = library.decl("p", &[name]).kotlin_sealed_subtypes(db)?;
        Some(named(db, subtypes))
    };
    assert_eq!(read("S"), Some(vec!["p.A".to_owned(), "p.S.In".to_owned()]));
    assert_eq!(read("None"), Some(vec![]), "a sealed class may have none");
    assert_eq!(read("Open"), None);
    assert_eq!(read("Lost"), None, "the metadata can't be read");
    assert_eq!(read("A"), None, "a Java class");
    assert_eq!(TypeDecl::error(0).kotlin_sealed_subtypes(db), None);
}

#[test]
fn a_value_class_is_told_from_its_look_alikes() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "@JvmInline value class V(val x: Int)
         class Plain(val x: Int)
         value class Two(val x: Int, val y: Int)
         value class None
         value class Bound<T : Comparable<T>>(val x: T)",
    );
    db.seal_workspace();
    let db = db.db();
    let read = |name: &str| {
        let decl = source_decl(db, "", name);
        let representation = decl.value_class_representation(db).map(|ty| show(&ty));
        (decl.is_kotlin_value_class(), representation)
    };
    assert_eq!(read("V"), (true, Some("kotlin.Int!".to_owned())));
    assert_eq!(read("Plain"), (false, None));
    assert_eq!(read("Two"), (true, None), "it wraps one value");
    assert_eq!(read("None"), (true, None));
    assert_eq!(
        read("Bound"),
        (true, Some("kotlin.Comparable<T!>!".to_owned())),
        "the first bound stands for the type parameter"
    );

    let wraps = stub_decl(kotlin_stub("p.V", |info| {
        info.value_class = Some(("x".into(), kt("kotlin.Int")));
    }));
    assert!(wraps.is_kotlin_value_class());
    let representation = wraps.value_class_representation(db).expect("an Int");
    assert_eq!(show(&representation), "kotlin.Int!");
    let class = stub_decl(kotlin_stub("p.C", |info| {
        info.kind = KotlinClassKind::Class;
    }));
    assert!(!class.is_kotlin_value_class());
    assert_eq!(class.value_class_representation(db), None);
    assert!(!TypeDecl::error(0).is_kotlin_value_class());
}

#[test]
fn a_function_with_a_block_body_has_an_address() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun block() {}\nfun expression() = 1\nval x = 1
         class C { fun block() {}\nfun expression() = 1\nval x = 1
           class In { val y = 1\nfun block() {} } }
         abstract class A { abstract fun none() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let file = source.file_id(db);
    let address = |decl: &TypeDecl, index| {
        decl.source_block_function_address(index)
            .map(|(at, loc, member)| {
                assert_eq!(at, file);
                (loc.top_level, loc.nesting.to_vec(), member)
            })
    };
    let class = source_decl(db, "", "C");
    assert_eq!(address(&class, 0), Some((3, vec![], 0)));
    for index in [1, 2, 3, 9] {
        assert_eq!(address(&class, index), None, "{index}");
    }
    let inner = declared_nested_type_id(db, source_id(db, "", "C"), "In").expect("In");
    assert_eq!(address(&type_decl(db, inner), 1), Some((3, vec![3], 1)));
    assert_eq!(address(&source_decl(db, "", "A"), 0), None);

    let tree = item_tree(db, source);
    let facade = TypeDecl::source_facade(file, tree, FqName::from_segments("", &["TestKt"]));
    assert!(facade.is_source_facade() && !class.is_source_facade());
    assert_eq!(address(&facade, 0), Some((0, vec![], 0)));
    for index in [1, 2, 3, 9] {
        assert_eq!(address(&facade, index), None, "{index}");
    }
    assert_eq!(address(&TypeDecl::error(0), 0), None);
}

#[test]
fn a_package_member_has_its_kotlin_name() {
    let name_of = |class: ClassStub| {
        let decl = stub_decl(class);
        let db = TestDb::new();
        let member = decl.member(db.db(), 0).expect("one member");
        decl.kotlin_package_member_name(&member).map(str::to_owned)
    };
    let with = |undecoded: bool, info: Option<KotlinMemberInfo>| {
        let mut class = kotlin_stub("p.AKt", |info| {
            info.is_file_facade = true;
            info.metadata_undecoded = undecoded;
        });
        let mut member = method("jvmName");
        member.kotlin_info = info;
        class.members.push(member);
        class
    };
    let function = || KotlinMemberInfo::Function(Box::new(kotlin_function("written")));
    let property = || Box::new(kotlin_property("written", kt("kotlin.Int")));
    let written = Some("written".to_owned());
    assert_eq!(name_of(with(false, Some(function()))), written);
    assert_eq!(
        name_of(with(false, Some(KotlinMemberInfo::Property(property())))),
        written
    );
    let getter = KotlinMemberInfo::PropertyPart {
        property: "written".into(),
        role: KotlinPropertyRole::Getter,
    };
    assert_eq!(
        name_of(with(false, Some(getter))),
        None,
        "no member of the package"
    );
    assert_eq!(
        name_of(with(false, None)),
        None,
        "the metadata has no such member"
    );
    // Without metadata the class file's name is all there is.
    let jvm = Some("jvmName".to_owned());
    assert_eq!(name_of(with(true, None)), jvm);
    let mut ambiguous = with(false, None);
    ambiguous.ambiguous_kotlin_function_members = vec![0];
    assert_eq!(name_of(ambiguous), jvm);
    let mut java = stub("p.C");
    java.members.push(method("jvmName"));
    assert_eq!(name_of(java), jvm);
}

#[test]
fn metadata_lists_the_type_aliases_of_a_file() {
    let decl = stub_decl(kotlin_stub("p.AKt", |info| {
        info.type_aliases = vec![KotlinTypeAlias {
            name: "Alias".into(),
            visibility: KotlinVisibility::Public,
            type_parameters: Vec::new(),
            underlying_type: Some(kt("p.A")),
            expanded_type: Some(kt("p.A")),
            annotations: Vec::new(),
            hidden_api_since: None,
        }];
    }));
    let names: Vec<_> = decl
        .kotlin_type_aliases()
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, ["Alias"]);
    assert!(
        stub_decl(kotlin_stub("p.BKt", |_| {}))
            .kotlin_type_aliases()
            .is_empty()
    );
}

#[test]
fn only_a_class_without_source_states_resolved_supertypes() {
    let mut class = stub("p.C");
    class.superclass = Some(StubRef::Single("p.A".into()));
    class.interfaces = vec![StubRef::Single("p.Gone".into())];
    let library = Library::one(vec![class, stub("p.A")]);
    let db = library.db();
    let read = |decl: &TypeDecl| {
        decl.binary_supertypes(db).map(|found| {
            let all = found
                .superclass
                .into_iter()
                .chain(found.interfaces.iter().copied());
            (named(db, all), found.complete)
        })
    };
    let class = library.decl("p", &["C"]);
    assert_eq!(
        read(&class),
        Some((vec!["p.A".to_owned()], false)),
        "one is missing"
    );
    let list = kotlin_builtin_type_id(db, "MutableList").expect("a builtin");
    let (names, complete) = read(&type_decl(db, list)).expect("a builtin states them");
    assert_eq!(
        names,
        [
            "kotlin.Any",
            "kotlin.collections.List",
            "kotlin.collections.MutableCollection"
        ]
    );
    assert!(complete);
    assert_eq!(read(&TypeDecl::error(0)), None);

    let (fixture, source) = TestDb::single_kotlin("fun f() {}");
    let file = source.file_id(fixture.db());
    let tree = item_tree(fixture.db(), source);
    let facade = TypeDecl::source_facade(file, tree, FqName::from_segments("", &["TestKt"]));
    assert_eq!(read(&facade), Some((vec![], true)), "a facade has none");
}

#[test]
fn a_class_read_for_a_file_is_the_java_view_of_its_compilation() {
    let mut library = Library::one(vec![kotlin_stub("p.C", |info| {
        info.visibility = KotlinVisibility::Internal;
    })]);
    let (kotlin, java) = (library.kotlin, library.java);
    library.compile(&[(kotlin, "k", &[0]), (java, "j", &[0])]);
    let db = library.db();
    let id = class_id(db, "p", &["C"]);
    let read = |file| type_decl_in(db, ClassViewKey::of_file(db, file), id);
    assert_eq!(read(kotlin).visibility(db), Visibility::Internal);
    assert_eq!(read(java).visibility(db), Visibility::Public);
}

#[test]
fn a_members_number_survives_a_lookup_by_name() {
    let mut class = kotlin_stub("p.C", |_| {});
    class.members = vec![
        method("a"),
        function_member(kotlin_function("b")),
        method("a"),
    ];
    let decl = stub_decl(class);
    let db = TestDb::new();
    let db = db.db();
    assert_eq!(member_index(&decl, db, "b"), 1);
    let named = decl.members_by_name(db, &Name::new("a"));
    assert_eq!(
        named.iter().map(|m| m.member_index).collect::<Vec<_>>(),
        [0, 2]
    );
    assert_eq!(named.iter().next_back().map(|m| m.member_index), Some(2));
    assert_eq!((named.len(), named.is_empty()), (2, false));
    assert_eq!(named.first().map(|m| m.member_index), Some(0));
    let none = decl.members_by_name(db, &Name::new("c"));
    assert_eq!(
        (none.len(), none.is_empty(), none.first().is_none()),
        (0, true, true)
    );
    assert!(decl.member(db, 3).is_none());
}
