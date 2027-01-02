// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts a class file states about a class and each of its members.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinModality, KotlinTypeParameter, KotlinVariance,
    KotlinVisibility,
};
use vlie_binary_declarations::{
    ClassStub, Deprecation, MemberStub, Modality, PreviewApi, TypeArg, TypeParam,
    TypeRef as StubRef, UnreadableClass,
};
use vlie_core::TargetVersions;
use vlie_declaration_index::{TypeDecl, hierarchy_copies_differ};
use vlie_item_tree::Variance;
use vlie_item_tree::item_tree::{Modifiers, Visibility};
use vlie_salsa::{Db, TestDb};

use super::{
    Library, class_id, invariant, kotlin_stub, kt, kt_of, method, named, shown, stub, stub_decl,
};

type Edit = fn(&mut ClassStub);

fn edited(edit: Edit) -> Arc<TypeDecl> {
    let mut stub = stub("p.C");
    stub.members = vec![method("a"), method("b")];
    edit(&mut stub);
    stub_decl(stub)
}

/// Each fact of `facts` is set alone, so a reader that looks at the wrong
/// field, or at two, disagrees in its row.
#[test]
fn each_class_fact_comes_from_its_own_field() {
    type Read = fn(&TypeDecl, &dyn Db) -> String;
    let facts: [(Edit, Read, &str, &str); 11] = [
        (
            |s| s.is_inner = true,
            |d, db| d.is_inner_class(db).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.is_anonymous = true,
            |d, db| d.is_anonymous_class(db).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.value_based = true,
            |d, db| d.is_value_based(db).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.profile = Some(3),
            |d, db| format!("{:?}", d.profile(db)),
            "None",
            "Some(3)",
        ),
        (
            |s| s.documented = true,
            |d, db| d.is_documented(db).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.annotation_targets = Some(vec!["METHOD".into(), "FIELD".into()]),
            |d, db| format!("{:?}", d.class_file_targets(db)),
            "None",
            r#"Some(["METHOD", "FIELD"])"#,
        ),
        (
            |s| s.class_annotations = vec!["p.Out$A".into()],
            |d, db| format!("{:?}", d.class_file_annotations(db)),
            "[]",
            r#"["p.Out$A"]"#,
        ),
        (
            |s| s.deprecation = Deprecation::ForRemoval,
            |d, db| format!("{:?}", d.deprecation(db)),
            "None",
            "ForRemoval",
        ),
        (
            |s| s.preview = PreviewApi::Reflective,
            |d, db| format!("{:?}", d.preview_api(db)),
            "None",
            "Reflective",
        ),
        (
            |s| s.read_notes.major = 61,
            |d, db| d.read_notes(db).expect("a class file").major.to_string(),
            "0",
            "61",
        ),
        (
            |s| s.requires_identity.type_params = vec![1],
            |d, db| {
                format!(
                    "{:?}",
                    [0, 1, 2].map(|i| d.type_param_requires_identity(db, i))
                )
            },
            "[false, false, false]",
            "[false, true, false]",
        ),
    ];
    let db = TestDb::new();
    let db = db.db();
    for (set, (edit, ..)) in facts.iter().enumerate() {
        let decl = edited(*edit);
        for (read, (_, fact, before, after)) in facts.iter().enumerate() {
            let expected = if read == set { after } else { before };
            assert_eq!(&fact(&decl, db), expected, "fact {read} with {set} set");
        }
    }
}

#[test]
fn each_member_fact_belongs_to_one_member() {
    type Read = fn(&TypeDecl, &dyn Db, u32) -> String;
    let facts: [(Edit, Read, &str, &str); 7] = [
        (
            |s| s.members[1].deprecation = Deprecation::Deprecated,
            |d, db, i| format!("{:?}", d.member_deprecation(db, i)),
            "None",
            "Deprecated",
        ),
        (
            |s| s.members[1].preview = PreviewApi::Preview,
            |d, db, i| format!("{:?}", d.member_preview_api(db, i)),
            "None",
            "Preview",
        ),
        (
            |s| s.members[1].restricted = true,
            |d, db, i| d.member_restricted(db, i).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.members[1].polymorphic_signature = true,
            |d, db, i| d.member_polymorphic_signature(db, i).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.safe_varargs_members = vec![1],
            |d, db, i| d.member_safe_varargs(db, i).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.requires_identity.params = vec![(1, 0)],
            |d, db, i| d.member_param_requires_identity(db, i, 0).to_string(),
            "false",
            "true",
        ),
        (
            |s| s.requires_identity.params = vec![(1, 2)],
            |d, db, i| d.member_param_requires_identity(db, i, 2).to_string(),
            "false",
            "true",
        ),
    ];
    let db = TestDb::new();
    let db = db.db();
    for (set, (edit, ..)) in facts.iter().enumerate() {
        let decl = edited(*edit);
        for (read, (_, fact, before, after)) in facts.iter().enumerate() {
            // The last index is past the members.
            for index in 0..3 {
                let expected = if read == set && index == 1 {
                    after
                } else {
                    before
                };
                assert_eq!(
                    &fact(&decl, db, index),
                    expected,
                    "fact {read} of member {index} with {set} set"
                );
            }
        }
    }
}

#[test]
fn a_class_is_sealed_by_what_it_permits_or_by_its_metadata() {
    let db = TestDb::new();
    let db = db.db();
    let modifiers = |edit: Edit, metadata: Option<KotlinModality>| {
        let mut stub = match metadata {
            Some(modality) => kotlin_stub("p.C", |info| info.modality = modality),
            None => stub("p.C"),
        };
        edit(&mut stub);
        stub_decl(stub).modifiers(db)
    };
    let permits: Edit = |s| {
        s.modality = Modality::Abstract;
        s.permitted_subclasses = vec![StubRef::simple("p.A")];
    };
    let plain: Edit = |s| s.modality = Modality::Abstract;
    assert_eq!(modifiers(plain, None), Modifiers::ABSTRACT);
    assert_eq!(
        modifiers(permits, None),
        Modifiers::ABSTRACT | Modifiers::SEALED
    );
    assert_eq!(
        modifiers(plain, Some(KotlinModality::Sealed)),
        Modifiers::ABSTRACT | Modifiers::SEALED
    );
    assert_eq!(
        modifiers(plain, Some(KotlinModality::Abstract)),
        Modifiers::ABSTRACT
    );
}

#[test]
fn a_permitted_class_the_classpath_lacks_is_left_out() {
    let mut sealed = stub("p.S");
    sealed.permitted_subclasses = vec![
        StubRef::simple("p.B"),
        StubRef::simple("p.Gone"),
        StubRef::simple("p.A"),
    ];
    let library = Library::one(vec![sealed, stub("p.A"), stub("p.B")]);
    let db = library.db();
    let decl = library.decl("p", &["S"]);
    let permitted = decl.permitted_subtypes(db).expect("a sealed class");
    assert_eq!(named(db, permitted.iter().copied()), ["p.B", "p.A"]);
    assert_eq!(decl.declared_permitted_subtype_count(), Some(3));
    let open = library.decl("p", &["A"]);
    assert!(open.permitted_subtypes(db).is_none());
    assert_eq!(open.declared_permitted_subtype_count(), Some(0));
}

#[test]
fn a_record_lists_its_components_and_may_have_none() {
    let db = TestDb::new();
    let db = db.db();
    let components = |superclass: &str, components: &[(&str, &str)]| {
        let mut stub = stub("p.R");
        stub.superclass = Some(StubRef::simple(superclass));
        stub.record_components = components
            .iter()
            .map(|(name, ty)| ((*name).into(), StubRef::simple(*ty)))
            .collect();
        stub_decl(stub)
            .record_component_type_refs(db)
            .map(|types| shown(&types))
    };
    let owned = |types: &[&str]| Some(types.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        components("java.lang.Record", &[("x", "int"), ("s", "p.A")]),
        owned(&["int", "p.A"])
    );
    // `record R() {}` is a record all the same.
    assert_eq!(components("java.lang.Record", &[]), owned(&[]));
    assert_eq!(components("java.lang.Object", &[]), None);
    assert_eq!(components("p.Record", &[]), None, "another class `Record`");
}

#[test]
fn a_type_parameter_takes_its_variance_from_the_metadata_of_its_name() {
    let db = TestDb::new();
    let db = db.db();
    let variance_of = |index: usize| {
        [
            KotlinVariance::Out,
            KotlinVariance::In,
            KotlinVariance::Invariant,
        ][index % 3]
    };
    // Up to eight parameters are searched one by one, and more by a table.
    for count in [1, 8, 9, 12] {
        let mut stub = kotlin_stub("p.C", |info| {
            // The metadata's order is the reverse of the signature's.
            info.type_parameters = (0..count)
                .rev()
                .map(|index| KotlinTypeParameter {
                    id: index as u32,
                    name: format!("T{index}").into(),
                    variance: variance_of(index),
                    reified: true,
                    upper_bounds: Vec::new(),
                    annotations: (index == 0)
                        .then(|| KotlinAnnotation {
                            class: "kotlin.internal.OnlyInputTypes".into(),
                            arguments: Vec::new(),
                        })
                        .into_iter()
                        .collect(),
                })
                .collect();
        });
        stub.type_params = (0..=count)
            .map(|index| TypeParam {
                name: format!("T{index}").into(),
                bounds: vec![StubRef::simple("p.B")],
            })
            .collect();
        let parameters = stub_decl(stub).type_params(db);
        assert_eq!(parameters.len(), count + 1);
        for (index, parameter) in parameters.iter().enumerate() {
            let expected = match variance_of(index) {
                KotlinVariance::Out if index < count => Variance::Covariant,
                KotlinVariance::In if index < count => Variance::Contravariant,
                // The metadata has no parameter of the last name.
                _ => Variance::Invariant,
            };
            assert_eq!(parameter.name.as_str(), format!("T{index}"));
            assert_eq!(parameter.variance, expected, "T{index} of {count}");
            assert_eq!(parameter.is_only_input_types, index == 0);
            assert!(!parameter.is_reified, "no class has a reified parameter");
            assert_eq!(shown(&parameter.bounds), ["p.B"]);
        }
    }
}

#[test]
fn a_bound_resolves_when_the_classpath_has_its_class() {
    let mut class = stub("p.C");
    class.type_params = [
        ("A", vec![]),
        ("B", vec!["p.One", "p.Gone", "p.Two"]),
        ("D", vec!["p.Gone"]),
    ]
    .into_iter()
    .map(|(name, bounds)| TypeParam {
        name: name.into(),
        bounds: bounds.into_iter().map(StubRef::simple).collect(),
    })
    .collect();
    let library = Library::one(vec![class, stub("p.One"), stub("p.Two")]);
    let db = library.db();
    let decl = library.decl("p", &["C"]);
    let bounds = |index| named(db, decl.type_param_bounds(db, index).iter().copied());
    assert!(bounds(0).is_empty());
    assert_eq!(bounds(1), ["p.One", "p.Two"]);
    assert!(bounds(2).is_empty());
    assert!(bounds(3).is_empty(), "past the parameters");
}

#[test]
fn metadata_states_the_visibility_of_a_class_alone() {
    let db = TestDb::new();
    let db = db.db();
    let visibility = |container, visibility| {
        let decl = stub_decl(kotlin_stub("p.C", |info| {
            info.container = container;
            info.visibility = visibility;
        }));
        (decl.visibility(db), decl.with_jvm_view().visibility(db))
    };
    for (stated, expected) in [
        (KotlinVisibility::Public, Visibility::Public),
        (KotlinVisibility::Protected, Visibility::Protected),
        (KotlinVisibility::PrivateToThis, Visibility::Private),
        (KotlinVisibility::Local, Visibility::Private),
    ] {
        for container in [0, 1] {
            assert_eq!(
                visibility(container, stated),
                (expected, Visibility::Public)
            );
        }
        for container in [2, 3, 4, 5] {
            assert_eq!(
                visibility(container, stated),
                (Visibility::Public, Visibility::Public),
                "container {container}"
            );
        }
    }
}

#[test]
fn a_class_file_past_the_compiler_or_unreadable_is_rejected() {
    let db = TestDb::new();
    let db = db.db();
    let versions = TargetVersions::default();
    let last = versions.max_class_major();
    let reason = |major, unreadable| {
        let mut stub = stub("p.C");
        stub.read_notes.major = major;
        stub.unreadable = unreadable;
        stub_decl(stub).rejected_at(db, &versions)
    };
    assert_eq!(reason(last, None), None);
    // javac reads one version past its own with a warning.
    assert_eq!(reason(last + 1, None), None);
    let expected = format!(
        "class file has wrong version {}.0, should be {last}.0",
        last + 2
    );
    assert_eq!(reason(last + 2, None).as_deref(), Some(expected.as_str()));
    let bad = Some(UnreadableClass::Rejected("bad signature".into()));
    assert_eq!(reason(last, bad).as_deref(), Some("bad signature"));
}

#[test]
fn a_library_class_shows_the_annotations_its_metadata_keeps() {
    let db = TestDb::new();
    let db = db.db();
    let decl = stub_decl(kotlin_stub("p.C", |info| {
        info.annotations = vec![KotlinAnnotation {
            class: "kotlin.SinceKotlin".into(),
            arguments: vec![(
                "version".into(),
                KotlinAnnotationValue::String("2.1".into()),
            )],
        }];
    }));
    let annotations = decl.annotations(db);
    let [annotation] = annotations.as_ref() else {
        panic!("one annotation: {annotations:?}");
    };
    assert_eq!(annotation.name.as_str(), "SinceKotlin");
    assert_eq!(annotation.arguments[0].string_value.as_deref(), Some("2.1"));
    let since = decl.kotlin_api_availability(db).property.expect("a bound");
    assert_eq!((since.major, since.minor, since.patch), (2, 1, 0));

    // A Java class file's annotations are names, read separately.
    let java = edited(|s| s.class_annotations = vec!["kotlin.SinceKotlin".into()]);
    assert!(java.annotations(db).is_empty());
    assert_eq!(java.kotlin_api_availability(db).property, None);
}

/// Whether compilations may resolve a name `p.C` writes differently, when
/// the workspace declares `p.Shared` and `p.C` is as `edit` makes it.
fn names_a_workspace_class(compiled: bool, edit: impl FnOnce(&mut ClassStub)) -> bool {
    let mut class = kotlin_stub("p.C", |_| {});
    edit(&mut class);
    let mut library = Library::one(vec![class]);
    library.db.add_java("package p; public class Shared {}");
    library.db.seal_workspace();
    if compiled {
        let (kotlin, java) = (library.kotlin, library.java);
        library.compile(&[(kotlin, "k", &[0]), (java, "j", &[0])]);
    }
    let db = library.db();
    hierarchy_copies_differ(db, class_id(db, "p", &["C"]))
}

#[test]
fn a_name_the_workspace_declares_makes_a_hierarchy_depend_on_its_reader() {
    let shared = || StubRef::simple("p.Shared");
    let of = |argument| StubRef::generic("q.List", vec![argument]);
    let extending = |superclass: StubRef| {
        names_a_workspace_class(true, |class| class.superclass = Some(superclass))
    };
    assert!(extending(shared()));
    assert!(!extending(StubRef::simple("q.Shared")), "another package");
    assert!(!extending(StubRef::simple("p.Other")), "another class");
    assert!(extending(StubRef::simple("p.Shared$In")), "a member of it");
    assert!(extending(StubRef::generic("p.Shared", vec![])));
    for argument in [
        TypeArg::Type(shared()),
        TypeArg::Type(StubRef::array(shared(), 1)),
        TypeArg::Wildcard {
            bound: Some(shared()),
        },
        TypeArg::SuperWildcard { bound: shared() },
        TypeArg::Type(of(TypeArg::Type(shared()))),
    ] {
        assert!(extending(of(argument.clone())), "{argument:?}");
    }
    for argument in [
        TypeArg::Type(StubRef::TypeVariable("Shared".into())),
        TypeArg::Wildcard { bound: None },
        TypeArg::Type(StubRef::array(StubRef::simple("int"), 1)),
    ] {
        assert!(!extending(of(argument.clone())), "{argument:?}");
    }
    let inner = StubRef::inner(
        "q.Out$In",
        vec![],
        Some(StubRef::generic("q.Out", vec![TypeArg::Type(shared())])),
    );
    assert!(extending(inner), "an enclosing type's argument");

    type StubEdit = fn(&mut ClassStub);
    let elsewhere: [(&str, StubEdit); 4] = [
        ("an interface", |c| {
            c.interfaces = vec![StubRef::simple("p.Shared")];
        }),
        ("a permitted class", |c| {
            c.permitted_subclasses = vec![StubRef::simple("p.Shared")];
        }),
        ("a bound", |c| {
            c.type_params = vec![TypeParam {
                name: "T".into(),
                bounds: vec![StubRef::simple("p.Shared")],
            }];
        }),
        ("an argument only metadata has", |c| {
            c.superclass = Some(StubRef::simple("q.List"));
            c.kotlin_info.as_mut().expect("metadata").supertypes =
                vec![kt_of("q.List", vec![invariant(kt("p.Shared"))])];
        }),
    ];
    for (place, edit) in elsewhere {
        assert!(names_a_workspace_class(true, edit), "{place}");
        assert!(
            !names_a_workspace_class(false, edit),
            "{place}, in a workspace of no compilation"
        );
    }
    let member: fn(&mut ClassStub) = |c| {
        let mut member = MemberStub::default();
        member.signature.return_type = Some(StubRef::simple("p.Shared"));
        c.members = vec![member];
    };
    assert!(
        !names_a_workspace_class(true, member),
        "a member's type is no part of the hierarchy"
    );
}
