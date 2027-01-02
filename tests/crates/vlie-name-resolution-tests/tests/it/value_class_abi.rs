// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The signatures of members that take or return value classes in the class
//! file of a Kotlin source, whose value classes are found through the
//! imports and supertypes of the file (REQ-6216).

use std::sync::Arc;

use vlie_declarations_kotlin::jvm_projection::{JvmProjection, jvm_projection};
use vlie_item_tree::{ClassItem, Item, ItemTree, MemberItem, Name, PrimitiveType, TypeRef};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions, Language};
use vlie_test_mocks::TestDb;

// The projection resolves through the entry this crate submits.
use vlie_name_resolution as _;

/// The class file view of `Abi.kt`, which holds `source` and is compiled as
/// the module `main`.
fn projection(source: &str) -> JvmProjection {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_file_at("/w/Abi.kt", source, Language::Kotlin);
    db.seal_workspace();
    let id = CompilationId {
        module: "abi".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&[
            "-module-name=main".to_owned()
        ]))),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        [(file_id, id.clone())].into(),
        [(id, compilation)].into(),
    );
    db.db_mut().set_file_compilations(compilations);
    jvm_projection(db.db(), file).clone()
}

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .expect("the class")
}

fn method_names(class: &ClassItem) -> Vec<&str> {
    class
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(f.name.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn result_mangling_and_unboxing_match_the_declaring_scope() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin\n@JvmInline value class Result<T>(val value: T)");
    fixture.add_kotlin("package ids\nimport java.util.UUID\n@JvmInline value class Id(val value: @Label UUID)\n@JvmInline value class Boxed<T: UUID>(val value: T)");
    fixture.add_kotlin("package abi\n@JvmInline value class Count(val value: Int)");
    let (file, _) = fixture.add_kotlin(
        r#"package app
        import ids.Id
        import ids.Boxed
        import kotlin.Result
        import abi.Count
        class C {
            fun resumeWith(r: Result<String>) {}
            fun justReturn(): Result<String> = Result.success("")
            fun both(r: Result<String>): Result<String> = r
            fun boxed(r: Result<String>?): Result<String>? = r
            fun mixed(r: Result<String>, c: Count) {}
            fun id(a: @Label Id, b: Boxed<java.util.UUID>) {}
        }"#,
    );
    fixture.seal_workspace();
    let projection = jvm_projection(fixture.db(), file);
    let c = class(&projection.tree, "C");
    let method = |prefix: &str| {
        c.members
            .iter()
            .find_map(|member| match member {
                MemberItem::Method(f) if f.name.as_str().starts_with(prefix) => Some(f),
                _ => None,
            })
            .unwrap()
    };
    let resume = method("resumeWith");
    assert_eq!(resume.name.as_str(), "resumeWith");
    assert!(
        matches!(&resume.params[0].type_ref, TypeRef::Named { qualifier, name, .. }
        if name.as_str() == "Object" && qualifier.iter().map(Name::as_str).eq(["java", "lang"]))
    );
    // The reference kotlinc hashes the full signature when a result type or
    // another parameter triggers mangling.
    for name in [
        "justReturn-d1pmJ48",
        "both-bjn95JY",
        "boxed-COHhGOM",
        "mixed-8Mspy1Q",
        "id-zP_1Ybg",
    ] {
        assert_eq!(method(name.split_once('-').unwrap().0).name.as_str(), name);
    }
    let id = method("id-");
    for param in &id.params {
        assert!(
            matches!(&param.type_ref,TypeRef::Named { qualifier, name, .. } if name.as_str()=="UUID" && qualifier.iter().map(Name::as_str).eq(["java","util"]))
        );
    }
}

#[test]
fn projected_value_classes_follow_imports_and_nesting() {
    let mut db = TestDb::new();
    db.add_kotlin("package units\nclass Types { @JvmInline value class Count(val value: Int) }");
    let (file, _) = db.add_kotlin("package users\nimport units.Types\nclass Use { fun echo(n: Types.Count): Types.Count = n }");
    db.seal_workspace();
    let view = jvm_projection(db.db(), file);
    let user = class(&view.tree, "Use");
    assert!(user.members.iter().any(|m| matches!(m, MemberItem::Method(f) if f.name.as_str().starts_with("echo-") && matches!(f.params[0].type_ref, TypeRef::Primitive(_)))));
}

#[test]
fn value_class_mangling_precedes_the_module_suffix() {
    let view = projection(
        r#"package abi
        @JvmInline value class Count(val value: Int)
        class Sample {
            internal fun echo(a: Count): Count = a
            internal val count: Count get() = Count(42)
            internal suspend fun load(id: Int): String = id.toString()
            @Throws(java.io.IOException::class) fun read() {}
            @get:JvmName("span") val String.width: Int get() = length
            @JvmSynthetic fun hidden() {}
        }"#,
    );
    let sample = class(&view.tree, "Sample");
    let methods: Vec<_> = sample
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(
        methods.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        [
            "echo-h3iq5v4$main",
            "getCount-Qq0-j3A$main",
            "load$main",
            "read",
            "span"
        ]
    );
    assert!(matches!(
        &methods[2].params[1].type_ref,
        TypeRef::Named { name, .. } if name.as_str() == "Continuation"
    ));
    assert!(matches!(
        &*methods[3].throws,
        [TypeRef::Named { name, .. }] if name.as_str() == "IOException"
    ));
    assert!(matches!(
        &methods[4].params[0].type_ref,
        TypeRef::Named { name, .. } if name.as_str() == "String"
    ));
}

#[test]
fn value_class_abi_matches_kotlinc() {
    let view = projection(
        "package abi\n@JvmInline value class Count(val value: Int)\nclass Sample { fun echo(a: Count): Count = a\n fun two(i: Int, a: Count): Int = i }\nfun top(a: Count): Count = a",
    );
    let sample = class(&view.tree, "Sample");
    let names = method_names(sample);
    assert!(names.contains(&"echo-h3iq5v4"), "{names:?}");
    assert!(names.contains(&"two-x3IhwSU"));
    assert!(method_names(class(&view.tree, "AbiKt")).contains(&"top-u9jEuYI"));
    let MemberItem::Method(f) = &sample.members[0] else {
        panic!("echo")
    };
    assert_eq!(f.params[0].type_ref, TypeRef::Primitive(PrimitiveType::Int));
    assert_eq!(f.return_type, Some(TypeRef::Primitive(PrimitiveType::Int)));
}
