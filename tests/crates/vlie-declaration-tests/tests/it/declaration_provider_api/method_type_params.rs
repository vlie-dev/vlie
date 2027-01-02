// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type parameters of one method, constructor or property.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinMemberInfo, KotlinTypeParameter, KotlinVariance,
};
use vlie_binary_declarations::{MemberStub, TypeParam, TypeRef as StubRef};
use vlie_declaration_index::{
    ClassViewKey, TypeDecl, declared_nested_type_id, type_decl, type_decl_in,
};
use vlie_declaration_types::{DeclKind, ItemLoc};
use vlie_item_tree::item_tree::Variance;
use vlie_item_tree::queries::{file_header, item_tree};
use vlie_salsa::{Db, DeclOrigin, FqName, ModuleAssignments, SourceFile, TestDb, TypeId};

use super::{
    Library, compilation_id, function_member, kotlin_constructor, kotlin_function, kotlin_property,
    kotlin_stub, kt, method, named, shown, source_id, stub,
};

fn read(db: &dyn Db, source: SourceFile, top_level: u32, nesting: &[u32], member: u32) -> TypeDecl {
    let loc = ItemLoc {
        top_level,
        nesting: nesting.into(),
    };
    let origin = DeclOrigin::MethodTypeParams {
        file: source.file_id(db),
        top_level,
        nesting: nesting.into(),
        member_index: member,
    };
    TypeDecl::method_type_params(
        file_header(db, source),
        item_tree(db, source),
        &loc,
        member,
        origin,
    )
}

/// The name of the declaration, and each parameter with its bounds.
fn shape(db: &dyn Db, decl: &TypeDecl) -> (String, Vec<String>) {
    let parameters = decl
        .type_params(db)
        .iter()
        .map(|p| {
            let reified = if p.is_reified { "reified " } else { "" };
            let only = if p.is_only_input_types { "only " } else { "" };
            assert_eq!(p.variance, Variance::Invariant);
            format!(
                "{reified}{only}{}: {}",
                p.name,
                shown(&p.bounds).join(" & ")
            )
        })
        .collect();
    let fqn = decl.fqn(db);
    assert_eq!(fqn.package, "<method-type-param>");
    (fqn.class_path[0].to_string(), parameters)
}

#[test]
fn each_generic_kotlin_declaration_gives_its_parameters() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "package p
         inline fun <reified T : Any, @kotlin.internal.OnlyInputTypes U> top() {}
         val <P> P.x: Int get() = 1
         class C<K> {
             fun <M : K> m() {}
             val <Q> Q.y: Int get() = 1
             constructor()
             class In { fun <N> n() {} }
         }
         typealias A<Z> = Z",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let of = |top_level, nesting: &[u32], member| {
        shape(db, &read(db, source, top_level, nesting, member))
    };
    let owned = |name: &str, parameters: &[&str]| {
        (
            name.to_owned(),
            parameters.iter().map(|p| (*p).to_owned()).collect(),
        )
    };
    assert_eq!(
        of(0, &[], 0),
        owned("top", &["reified T: Any!", "only U: "])
    );
    assert_eq!(of(1, &[], 0), owned("x", &["P: "]));
    assert_eq!(of(2, &[], 0), owned("m", &["M: K!"]));
    assert_eq!(of(2, &[], 1), owned("y", &["Q: "]));
    assert_eq!(of(2, &[], 2), owned("<init>", &[]));
    assert_eq!(of(2, &[3], 0), owned("n", &["N: "]));
    // A class, an alias and a missing item have no method parameters.
    for (top_level, nesting, member) in [(2, &[][..], 3), (3, &[], 0), (9, &[], 0), (2, &[], 9)] {
        let missing = of(top_level, nesting, member);
        assert_eq!(missing, owned("", &[]), "{top_level} {member}");
    }
}

#[test]
fn a_java_constructor_may_have_parameters_of_its_own() {
    let (mut fixture, source) = TestDb::single_java(
        "package p; class C<K> { <T extends Number> C(T t) {} <U> void m() {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let (name, parameters) = shape(db, &read(db, source, 0, &[], 0));
    assert_eq!(name, "<init>");
    assert_eq!(parameters, ["T: Number"]);
    assert_eq!(shape(db, &read(db, source, 0, &[], 1)).1, ["U: "]);
}

#[test]
fn a_source_bound_resolves_in_the_classes_around_the_method() {
    let mut fixture = TestDb::new();
    let (source, _) = fixture.add_java(
        "package p; class C<K> { class In {}
            <T extends In & I, U extends T, V extends K, W extends Gone, X> void m() {}
            class Mid { <Y extends In> void n() {} } }
         class In {} interface I {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let decl = read(db, source, 0, &[], 1);
    let bounds =
        |decl: &TypeDecl, index| named(db, decl.type_param_bounds(db, index).iter().copied());
    assert_eq!(
        bounds(&decl, 0),
        ["p.C.In", "p.I"],
        "the member class comes first"
    );
    for index in 1..6 {
        assert!(bounds(&decl, index).is_empty(), "{index}");
    }
    assert_eq!(*decl.type_param_bound_vars(db, 1), [0]);
    assert_eq!(bounds(&read(db, source, 0, &[2], 0), 0), ["p.C.In"]);
    let id = declared_nested_type_id(db, source_id(db, "p", "C"), "In").expect("In");
    assert_eq!(type_decl(db, id).fqn(db).display(), "p.C.In");
}

#[test]
fn a_method_owner_declares_nothing_else() {
    let (mut fixture, source) = TestDb::single_kotlin("fun <@Mark T, U> f() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let decl = read(db, source, 0, &[], 0);
    assert_eq!(decl.kind(db), DeclKind::Error);
    assert!(decl.members(db).is_empty() && decl.nested_types(db).is_empty());
    assert!(decl.annotations(db).is_empty() && decl.source_location(db).is_none());
    assert!(matches!(decl.origin(), DeclOrigin::MethodTypeParams { .. }));
    let marks = |index| decl.type_param_annotations(db, index).len();
    assert_eq!([marks(0), marks(1), marks(2)], [1, 0, 0]);
    let found = decl.binary_supertypes(db).expect("it is no source class");
    assert!(found.complete && found.superclass.is_none() && found.interfaces.is_empty());
    assert!(decl.bytecode_method_class_type_params(db).is_none());
}

fn generic(mut member: MemberStub, parameters: &[(&str, &[StubRef])]) -> MemberStub {
    member.signature.type_params = parameters
        .iter()
        .map(|(name, bounds)| TypeParam {
            name: (*name).into(),
            bounds: bounds.to_vec(),
        })
        .collect();
    member
}

fn metadata_parameter(name: &str, reified: bool, annotation: Option<&str>) -> KotlinTypeParameter {
    KotlinTypeParameter {
        id: 0,
        name: name.into(),
        reified,
        variance: KotlinVariance::Invariant,
        upper_bounds: Vec::new(),
        annotations: annotation
            .map(|class| KotlinAnnotation {
                class: class.into(),
                arguments: Vec::new(),
            })
            .into_iter()
            .collect(),
    }
}

fn library_method<'db>(db: &'db dyn Db, member: u32) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::BytecodeMethodTypeParams {
            jar_index: 0,
            class_path: "p/C.class".into(),
            member_index: member,
        },
        FqName::from_segments("<method-type-param>", &["m"]),
    )
}

#[test]
fn metadata_adds_what_a_class_file_signature_cannot_say() {
    const ONLY: &str = "kotlin.internal.OnlyInputTypes";
    let object = || [StubRef::Single("java.lang.Object".into())];
    let mut function = kotlin_function("f");
    function.type_parameters = vec![
        metadata_parameter("T", true, None),
        metadata_parameter("U", false, Some(ONLY)),
        metadata_parameter("V", false, Some("p.OnlyInputTypes")),
    ];
    let mut property = kotlin_property("x", kt("kotlin.Int"));
    property.type_parameters = vec![metadata_parameter("T", true, None)];
    let mut getter = method("getX");
    getter.kotlin_info = Some(KotlinMemberInfo::Property(Box::new(property)));
    let mut constructor = method("<init>");
    constructor.kotlin_info = Some(KotlinMemberInfo::Constructor(Box::new(kotlin_constructor(
        Vec::new(),
    ))));
    let mut wide = kotlin_function("wide");
    let names: Vec<_> = (0..9).map(|i| format!("T{i}")).collect();
    wide.type_parameters = names
        .iter()
        .enumerate()
        .map(|(i, name)| metadata_parameter(name, i == 8, (i == 7).then_some(ONLY)))
        .collect();
    let wide_signature: Vec<(&str, &[StubRef])> = names
        .iter()
        .rev()
        .map(|name| (name.as_str(), &[][..]))
        .collect();

    let mut class = kotlin_stub("p.C", |_| {});
    class.members = vec![
        generic(
            function_member(function),
            &[("T", &object()), ("U", &[]), ("V", &[]), ("W", &[])],
        ),
        generic(getter, &[("T", &[])]),
        generic(constructor, &[("T", &[])]),
        generic(method("plain"), &[("T", &[])]),
        generic(function_member(wide), &wide_signature),
    ];
    let library = Library::one(vec![class]);
    let db = library.db();
    let of = |member| shape(db, &type_decl(db, library_method(db, member)));
    assert_eq!(
        of(0),
        (
            "f".to_owned(),
            ["reified T: java.lang.Object", "only U: ", "V: ", "W: "]
                .map(str::to_owned)
                .to_vec()
        )
    );
    assert_eq!(of(1).1, ["reified T: "]);
    assert_eq!(of(2).1, ["T: "], "a constructor has none in metadata");
    assert_eq!(of(3).1, ["T: "]);
    // The order of a long list is the signature's, matched by name.
    let wide = of(4).1;
    assert_eq!(wide[0], "reified T8: ");
    assert_eq!(wide[1], "only T7: ");
    assert!(
        wide[2..]
            .iter()
            .all(|p| !p.contains(' ') || p.ends_with(": "))
    );
    assert_eq!(wide.iter().filter(|p| p.contains("reified")).count(), 1);
    assert_eq!(of(9), (String::new(), vec![]), "no such member");
}

#[test]
fn a_class_file_bound_resolves_for_the_reader_of_the_class() {
    let simple = |name: &str| StubRef::Single(name.into());
    let mut class = stub("p.C");
    class.type_params = vec![TypeParam {
        name: "K".into(),
        bounds: Vec::new(),
    }];
    class.members = vec![generic(
        method("m"),
        &[
            ("T", &[simple("p.A"), simple("p.Gone")]),
            ("U", &[StubRef::TypeVariable("T".into())]),
            ("V", &[]),
        ],
    )];
    class.requires_identity.method_type_params = vec![(0, 1), (1, 0)];
    let mut library = Library::new(vec![vec![class], vec![stub("p.A")]]);
    let kotlin = library.kotlin;
    let (_, java) = library.db.add_java("package p; public class A {}");
    library.db.seal_workspace();
    library.compile(&[(kotlin, "library", &[0, 1]), (java, "source", &[0])]);
    // Neither module depends on the other.
    let modules = ["library", "source"].map(|name| compilation_id(name).module);
    let stated = modules.iter().map(|m| (m.clone(), Vec::new())).collect();
    let module_of = [kotlin, java].into_iter().zip(modules).collect();
    let assignments = ModuleAssignments::new(library.db.db(), module_of, stated);
    library.db.db_mut().set_module_assignments(assignments);
    let db = library.db();
    let id = library_method(db, 0);
    let bounds =
        |decl: &TypeDecl, index| named(db, decl.type_param_bounds(db, index).iter().copied());
    let pool = type_decl(db, id);
    assert_eq!(bounds(&pool, 0), ["p.A"], "the missing bound is left out");
    for index in 1..4 {
        assert!(bounds(&pool, index).is_empty(), "{index}");
    }
    assert_eq!(*pool.type_param_bound_vars(db, 1), [0]);
    let identity: Vec<_> = (0..3)
        .map(|i| pool.type_param_requires_identity(db, i))
        .collect();
    assert_eq!(identity, [false, true, false]);
    let (owner, parameters) = pool
        .bytecode_method_class_type_params(db)
        .expect("the class of the method");
    assert_eq!(named(db, [owner]), ["p.C"]);
    assert_eq!((parameters.len(), parameters[0].name.as_str()), (1, "K"));

    // Each module reads its own `p.A`.
    for (module, expected) in [
        ("library", DeclOrigin::Bytecode),
        ("source", DeclOrigin::Source(java)),
    ] {
        let view = ClassViewKey::of_compilation(db, compilation_id(module));
        let read = type_decl_in(db, view, id);
        let origins: Vec<_> = read
            .type_param_bounds(db, 0)
            .iter()
            .map(|id| id.origin(db))
            .collect();
        assert_eq!(origins, [expected], "{module}");
        let view = view.compilation_view(db).expect("a compilation");
        assert!(Arc::ptr_eq(&read, &read.with_compilation(view)));
    }
}
