// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names of a rendered document: each as its language spells it, and
//! found again by the name the class file gives.

use super::*;
use crate::mocked_library_queries::binary_db;
use smol_str::SmolStr;
use vlie_test_mocks::{MemoryBinaryArchiveReader, class_with_inner_classes};

/// The classes `names` of an archive, rendered as `language` around the first.
fn rendered(names: &[&str], language: Language) -> LibraryDocument {
    let members = [
        ("p/Box$object", Some("p/Box"), Some("object")),
        ("p/Box$object$in", Some("p/Box$object"), Some("in")),
        ("p/Box$two words", Some("p/Box"), Some("two words")),
        ("p/Box$class", Some("p/Box"), Some("class")),
        ("p/Box$Plain", Some("p/Box"), Some("Plain")),
        ("p/Box$a:b", Some("p/Box"), Some("a:b")),
        ("p/Box$1", None, None),
    ];
    let classes: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| {
            let enclosing = (*name == "p/Box$1").then_some("p/Box");
            (
                format!("{name}.class"),
                class_with_inner_classes(name, &members, enclosing),
            )
        })
        .collect();
    let entries: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_zip("virtual/names.jar".into(), &entries);
    let db = binary_db(reader, vec![entry]);
    let classpath = db.db().classpath().unwrap();
    let index =
        vlie_library_index::jar_class_index(db.db(), classpath.jars(db.db())[0].jar_id(db.db()));
    let nested = nested_classes(db.db(), 0, &index, "p.Box", language);
    let top = class_stub(db.db(), 0, &"p/Box.class".into()).unwrap();
    let text = if language == Language::Kotlin {
        render_kotlin(&top, &nested)
    } else {
        render_java(&top, &nested)
    };
    document(text, language)
}

/// A nested class whose name is a keyword is in the Kotlin document, in
/// backticks, with the classes in it, and is found there by its own name. A
/// name no source of the language can spell is in neither document.
#[test]
fn a_nested_class_named_by_a_keyword_is_rendered_and_located() {
    let names = [
        "p/Box",
        "p/Box$object",
        "p/Box$object$in",
        "p/Box$two words",
        "p/Box$class",
        "p/Box$Plain",
        "p/Box$a:b",
        "p/Box$1",
        "p/Box$Separate",
    ];
    for (language, expected) in [
        (
            Language::Kotlin,
            vec![
                (vec!["Box", "Plain"], "Plain"),
                (vec!["Box", "class"], "`class`"),
                (vec!["Box", "object"], "`object`"),
                (vec!["Box", "object", "in"], "`in`"),
                (vec!["Box", "two words"], "`two words`"),
            ],
        ),
        (
            Language::Java,
            vec![
                (vec!["Box", "Plain"], "Plain"),
                (vec!["Box", "object"], "object"),
                (vec!["Box", "object", "in"], "in"),
            ],
        ),
    ] {
        let doc = rendered(&names, language);
        let parsed = Parsed::of(&doc);
        for (path, written) in &expected {
            let path = path.iter().map(|name| SmolStr::new(*name)).collect();
            let fqn = FqName::new("p".into(), path);
            let (_, focus) = locate(&parsed, &fqn, None)
                .unwrap_or_else(|| panic!("{written} is in {}", doc.text));
            assert_eq!(&doc.text[focus], *written);
        }
        assert!(!doc.text.contains("Separate"), "{}", doc.text);
        let headers = doc.text.lines().filter(|line| line.contains(" class "));
        assert_eq!(headers.count() - 1, expected.len(), "{}", doc.text);
    }
}

/// Every name of a rendered Kotlin declaration that needs backticks has them,
/// and the declaration is found by the class file's name.
#[test]
fn a_kotlin_name_that_needs_backticks_has_them_everywhere() {
    let mut fun = method(
        "fun",
        vec![TypeRef::simple("int"), TypeRef::simple("int")],
        None,
    );
    fun.signature.param_names = Box::new([Some("in".into()), Some("a.b".into())]);
    let property = MemberKind::Property {
        is_static: false,
        is_var: false,
        is_const: false,
        is_lateinit: false,
        getter: None,
        setter: None,
        backing_field: None,
    };
    let mut class = stub(
        "when.p.Box",
        vec![
            fun,
            member("is", property, vec![], Some(TypeRef::simple("int"))),
            method("a:b", vec![], None),
        ],
    );
    class.type_params = vec![vlie_binary_declarations::TypeParam {
        name: "object".into(),
        bounds: vec![],
    }];
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let doc = document(render_kotlin(&class, &[]), Language::Kotlin);
    for expected in [
        "package `when`.p\n",
        "class Box<`object`>",
        "fun `fun`(`in`: Int, arg1: Int)",
        "val `is`: Int",
    ] {
        assert!(doc.text.contains(expected), "{expected}: {}", doc.text);
    }
    // No Kotlin name holds a colon, so the member has no declaration.
    assert!(!doc.text.contains("a:b"), "{}", doc.text);
    let fqn = FqName::new("when.p".into(), Box::new(["Box".into()]));
    for (index, written) in [(0, "`fun`"), (1, "`is`")] {
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&class.members[index])).unwrap();
        assert_eq!(&doc.text[focus], written);
    }
}

#[test]
fn a_dollar_is_not_a_synthetic_member_flag() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinFunction, KotlinMemberInfo, KotlinModifiers, KotlinPropertyRole, KotlinType,
    };

    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let mut java = stub(
        "p.Box",
        vec![
            method("get$rate", vec![], Some(TypeRef::simple("int"))),
            member(
                "COST$TOTAL",
                MemberKind::Field {
                    is_static: true,
                    is_volatile: false,
                },
                vec![],
                Some(TypeRef::simple("long")),
            ),
        ],
    );
    let mut bridge = method("get$rate$default", vec![], Some(TypeRef::simple("int")));
    bridge.kotlin_info = Some(KotlinMemberInfo::DefaultBridge {
        of: "get$rate".into(),
    });
    java.members.push(bridge.clone());
    let doc = document(render_java(&java, &[]), Language::Java);
    let parsed = Parsed::of(&doc);
    for (index, name) in [(0, "get$rate"), (1, "COST$TOTAL")] {
        let (_, focus) = locate(&parsed, &fqn, Some(&java.members[index])).unwrap();
        assert_eq!(&doc.text[focus], name);
    }
    assert!(!doc.text.contains("get$rate$default"), "{}", doc.text);

    let function = |jvm: &str, source: &str| {
        let mut method = method(jvm, vec![], Some(TypeRef::simple("int")));
        method.kotlin_info = Some(KotlinMemberInfo::Function(Box::new(KotlinFunction {
            name: source.into(),
            visibility: Default::default(),
            modality: Default::default(),
            member_kind: Default::default(),
            modifiers: KotlinModifiers::default(),
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            value_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Int"),
            contract: None,
            jvm_signature: None,
            annotations: Vec::new(),
            hidden_api_since: None,
        })));
        method
    };
    let mut accessor = method("getCost", vec![], Some(TypeRef::simple("int")));
    accessor.kotlin_info = Some(KotlinMemberInfo::PropertyPart {
        property: "cost".into(),
        role: KotlinPropertyRole::Getter,
    });
    let mut private = function("private$module", "privateMember");
    private.visibility = vlie_binary_declarations::Visibility::Private;
    let mut constructor_bridge = member(
        "<init>",
        MemberKind::Constructor { is_vararg: false },
        vec![TypeRef::simple("int"), TypeRef::simple("java.lang.Object")],
        None,
    );
    constructor_bridge.kotlin_info = Some(KotlinMemberInfo::DefaultBridge {
        of: "<init>".into(),
    });
    let mut kotlin = stub(
        "p.Box",
        vec![
            function("rate$module", "rate"),
            function("cost$rate", "cost$rate"),
            method("jvm$literal", vec![], None),
            bridge,
            accessor,
            private,
            constructor_bridge,
        ],
    );
    kotlin.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let doc = document(render_kotlin(&kotlin, &[]), Language::Kotlin);
    let parsed = Parsed::of(&doc);
    for (index, name) in [(0, "rate"), (1, "`cost$rate`"), (2, "`jvm$literal`")] {
        let (_, focus) = locate(&parsed, &fqn, Some(&kotlin.members[index])).unwrap();
        assert_eq!(&doc.text[focus], name);
    }
    for hidden in [
        "rate$module",
        "get$rate$default",
        "getCost",
        "privateMember",
        "constructor(",
    ] {
        assert!(!doc.text.contains(hidden), "{hidden}: {}", doc.text);
    }
}
