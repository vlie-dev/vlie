// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration that owns the type parameters of a method.

use vlie_declaration_index::{
    ClassViewKey, inner_method_type_param_owner, method_type_param_owner,
    method_type_param_owner_in_view, source_facade, source_method_type_param_owner, type_decl_in,
};
use vlie_declaration_types::ItemLoc;
use vlie_salsa::{BodyOwner, Db, DeclOrigin, FqName, TestDb, TypeId};

use super::{Archives, ClassFile, PUBLIC, compile, library_class, reading, source_class};

/// The owner of each member of `tid`, by the member's name as `view` lists
/// it: the owner's name, its place in the file and its slot.
fn owners(db: &dyn Db, view: ClassViewKey<'_>, tid: TypeId<'_>) -> Vec<String> {
    let mut found: Vec<String> = type_decl_in(db, view, tid)
        .members(db)
        .iter()
        .map(|member| {
            let owner = method_type_param_owner_in_view(db, view, tid, member.member_index);
            let place = owner.map(|owner| {
                let name = owner.fqn(db).class_path[0].clone();
                match owner.origin(db) {
                    DeclOrigin::MethodTypeParams {
                        top_level,
                        nesting,
                        member_index,
                        ..
                    } => format!("{name} at {top_level} {nesting:?} {member_index}"),
                    DeclOrigin::BytecodeMethodTypeParams {
                        jar_index,
                        class_path,
                        ..
                    } => format!("{name} in {jar_index} {class_path}"),
                    origin => panic!("{origin:?}"),
                }
            });
            format!("{}: {}", member.name, place.as_deref().unwrap_or("none"))
        })
        .collect();
    found.sort_unstable();
    found
}

/// Only a method, a constructor and a property can declare type parameters
/// (JLS 8.4.4, 8.8.4; Kotlin's property declarations).
#[test]
fn a_java_member_owns_its_type_parameters_in_its_own_place() {
    let mut fixture = TestDb::new();
    let (_, other) = fixture.add_java("class Other {}");
    let (_, file) = fixture.add_java(
        "class First {} class C { <A> C(A a) {} int field; <B> void m(B b) {} \
         class In { int first; <D> void n() {} } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let outer = source_class(db, file, "", &["C"]);
    let inner = source_class(db, file, "", &["C", "In"]);
    let mut all = owners(db, view, outer);
    all.extend(owners(db, view, inner));
    for expected in [
        "field: none",
        "m: m at 1 [] 2",
        "first: none",
        "n: n at 1 [3] 1",
    ] {
        assert!(
            all.iter().any(|owner| owner == expected),
            "{expected}: {all:?}"
        );
    }
    let constructor = method_type_param_owner(db, file, outer, 0).unwrap();
    assert_eq!(
        constructor.fqn(db).class_path[0],
        vlie_item_tree::CONSTRUCTOR_NAME
    );
    // A file's owner is its view's, and the one made from a place in source.
    let by_place = source_method_type_param_owner(db, file, &ItemLoc::top_level(1), 2, "m");
    for from in [file, other] {
        assert_eq!(method_type_param_owner(db, from, outer, 2), Some(by_place));
    }
    assert_ne!(
        by_place,
        source_method_type_param_owner(db, file, &ItemLoc::top_level(1).nested(3), 2, "m")
    );
}

/// kotlinc compiles one generic property to two methods and a
/// `@JvmStatic` function of a companion to one on the class around it. The
/// Kotlin declaration owns the type parameters of them all.
#[test]
fn a_jvm_member_leaves_its_type_parameters_to_the_kotlin_declaration() {
    let mut fixture = TestDb::new();
    let (source, file) = fixture.add_kotlin(
        "class K {\n\
           val plain = 1\n\
           var <T> List<T>.edge: T\n    get() = this[0]\n    set(value) {}\n\
           companion object { @JvmStatic fun <S> make(s: S) {} }\n\
         }\n\
         object O { fun <U> o() {} }\n\
         var <V> List<V>.end: V\n    get() = this[0]\n    set(value) {}\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let (declared, jvm) = (ClassViewKey::POOL, ClassViewKey::POOL.jvm());
    let class = source_class(db, file, "", &["K"]);
    let object = source_class(db, file, "", &["O"]);
    let facade = source_facade(db, source).unwrap();
    let has = |view, tid, expected: &str| {
        let all = owners(db, view, tid);
        assert!(
            all.iter().any(|owner| owner == expected),
            "{expected}: {all:?}"
        );
    };
    has(declared, class, "edge: edge at 0 [] 1");
    has(jvm, class, "getEdge: edge at 0 [] 1");
    has(jvm, class, "setEdge: edge at 0 [] 1");
    has(jvm, class, "make: make at 0 [2] 0");
    has(jvm, class, "Companion: none");
    has(jvm, object, "o: o at 1 [] 0");
    has(jvm, object, "INSTANCE: none");
    // A top-level declaration is member 0 of its own item.
    has(declared, facade, "end: end at 2 [] 0");
    has(jvm, facade, "getEnd: end at 2 [] 0");
    has(jvm, facade, "setEnd: end at 2 [] 0");
    // Item 1 of the file is an object, which is no member of the facade.
    assert!(method_type_param_owner_in_view(db, declared, facade, 1).is_none());
    assert!(method_type_param_owner_in_view(db, declared, facade, 9).is_none());
}

/// A class file's member owns its type parameters in the archive its reader
/// has the class from, and in the pool's first where it has none.
#[test]
fn a_library_member_is_owned_in_the_copy_its_reader_has() {
    let library = ClassFile {
        flags: 0x4031,
        superclass: "java/lang/Enum",
        fields: &[(0x4019, "ONE", "Lp/L;"), (PUBLIC, "field", "I")],
        methods: &[(PUBLIC, "<init>", "()V"), (PUBLIC, "run", "()V")],
        ..ClassFile::new("p/L")
    };
    let mut archives = Archives::new();
    let first = archives.add("first.jar", std::slice::from_ref(&library));
    let second = archives.add("second.jar", &[library]);
    let mut fixture = TestDb::new();
    let (_, ahead) = fixture.add_java("class A {}");
    let (_, behind) = fixture.add_java("class B {}");
    let (_, without) = fixture.add_java("class C {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(ahead, "ahead"), (behind, "behind"), (without, "without")],
        [
            ("ahead", reading(&[&first])),
            ("behind", reading(&[&second, &first])),
            ("without", reading(&[])),
        ],
    );
    let db = fixture.db();
    let tid = library_class(db, "p", &["L"]);
    for (from, jar) in [(ahead, 0), (behind, 1), (without, 0)] {
        let all = owners(db, ClassViewKey::of_file(db, from), tid);
        let run = format!("run: run in {jar} p/L.class");
        assert!(all.contains(&run), "{all:?}");
        assert!(all.contains(&"ONE: none".to_owned()), "{all:?}");
        assert!(all.contains(&"field: none".to_owned()), "{all:?}");
        let constructors = format!("<init> in {jar} p/L.class");
        assert_eq!(all.iter().filter(|o| o.ends_with(&constructors)).count(), 1);
        assert!(method_type_param_owner(db, from, tid, 99).is_none());
    }
}

/// A class file's Kotlin property is one member, whose accessors share its
/// type parameters.
#[test]
fn a_library_property_owns_its_type_parameters() {
    let mut archives = Archives::new();
    archives.fixture("kotlin-callables.jar");
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let (facade, head) =
        vlie_declaration_index::classpath_package_member(db, "lib.calls", "head").unwrap();
    let owner = method_type_param_owner_in_view(db, ClassViewKey::POOL, facade, head);
    assert!(owner.is_some());
}

/// A class in a body has no place in the file's declarations, so its own
/// origin is the owner's.
#[test]
fn a_member_of_a_body_class_is_owned_through_that_class() {
    let fixture = TestDb::new();
    let db = fixture.db();
    let file = vlie_salsa::FileId::new(0);
    let local = DeclOrigin::Local {
        file,
        top_level: Some(0),
        nesting: Box::default(),
        owner: BodyOwner::Member(0),
        inner: Box::default(),
        local_index: 1,
    };
    let anonymous = DeclOrigin::Anonymous {
        file,
        top_level: Some(0),
        nesting: Box::default(),
        owner: BodyOwner::Member(0),
        inner: Box::default(),
        anon_index: 1,
    };
    let class = |origin| TypeId::new(db, origin, FqName::from_segments("", &["L"]));
    for origin in [local, anonymous] {
        let owner = inner_method_type_param_owner(db, class(origin.clone()), 4, "m").unwrap();
        assert_eq!(
            owner.origin(db),
            DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(origin.clone()),
                member_index: 4,
            }
        );
        assert_eq!(owner.fqn(db).class_path[0], "m");
        assert!(inner_method_type_param_owner(db, class(origin.clone()), 4, "").is_none());
        // Its members are read from the body, which these queries don't see.
        let view = ClassViewKey::POOL;
        assert!(method_type_param_owner_in_view(db, view, class(origin), 4).is_none());
    }
    for origin in [
        DeclOrigin::Source(file),
        DeclOrigin::Bytecode,
        DeclOrigin::Error,
    ] {
        assert!(inner_method_type_param_owner(db, class(origin), 4, "m").is_none());
    }
}
