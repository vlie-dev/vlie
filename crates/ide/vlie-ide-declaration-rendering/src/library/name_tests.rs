// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names of a rendered document: each as its language spells it, and
//! found again by the name the class file gives.

use super::tests::{document, member, method, stub};
use super::*;
use vlie_binary_declarations::TypeRef;
use vlie_ide_tests::library_jar::{archive_db, class_file, jar_of};

/// The classes `names` of an archive, rendered as `language` around the first.
fn rendered(names: &[&str], language: Language) -> LibraryDocument {
    let dir = tempfile::tempdir().unwrap();
    let classes: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| (format!("{name}.class"), class_file(name, 52)))
        .collect();
    let entries: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let db = archive_db(jar_of(dir.path().join("names.jar"), &entries));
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
