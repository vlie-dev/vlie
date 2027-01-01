// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_extension_declarations::extensions::source_declarations as kotlin_declarations;
use vlie_item_tree::{ClassItem, Item, MemberItem};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::TestDb;

fn add_serialization_runtime(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlinx.serialization\n\
         annotation class Serializable\n\
         annotation class MetaSerializable\n\
         interface KSerializer<T>\n",
    );
}

fn nested_class<'a>(class: &'a ClassItem, name: &str) -> Option<&'a ClassItem> {
    class.members.iter().find_map(|member| match member {
        MemberItem::Nested(nested)
            if nested.name.as_ref().is_some_and(|n| n.as_str() == name) =>
        {
            Some(nested.as_ref())
        }
        _ => None,
    })
}

fn serializer_count(class: &ClassItem) -> usize {
    class
        .members
        .iter()
        .filter(
            |member| matches!(member, MemberItem::Method(m) if m.name.as_str() == "serializer"),
        )
        .count()
}

#[test]
fn inner_class_does_not_get_generated_serializer() {
    let mut db = TestDb::new();
    add_serialization_runtime(&mut db);
    let (file, _) = db.add_kotlin(
        "import kotlinx.serialization.Serializable\n\
         class Outer {\n\
             @Serializable inner class Inner\n\
             @Serializable class Nested\n\
         }\n",
    );
    db.seal_workspace();

    let tree = kotlin_declarations(db.db(), file);
    let Item::Class(outer) = &tree.items[0] else {
        panic!("expected Outer");
    };
    let inner = nested_class(outer, "Inner").expect("Inner");
    assert!(nested_class(inner, "Companion").is_none());
    assert_eq!(serializer_count(inner), 0);

    let nested = nested_class(outer, "Nested").expect("Nested");
    let companion = nested_class(nested, "Companion").expect("generated Companion");
    assert_eq!(serializer_count(companion), 1);
}

#[test]
fn existing_serializer_is_not_duplicated() {
    let mut db = TestDb::new();
    add_serialization_runtime(&mut db);
    let (file, _) = db.add_kotlin(
        "import kotlinx.serialization.Serializable\n\
         import kotlinx.serialization.KSerializer\n\
         @Serializable class WithCompanion {\n\
             companion object {\n\
                 fun serializer(): KSerializer<WithCompanion> = TODO()\n\
             }\n\
         }\n\
         @Serializable object Singleton {\n\
             fun serializer(): KSerializer<Singleton> = TODO()\n\
         }\n",
    );
    db.seal_workspace();

    let raw = item_tree(db.db(), file);
    let tree = kotlin_declarations(db.db(), file);
    assert!(Arc::ptr_eq(raw, tree));

    let Item::Class(with_companion) = &tree.items[0] else {
        panic!("expected WithCompanion");
    };
    let companion = nested_class(with_companion, "Companion").expect("Companion");
    assert_eq!(serializer_count(companion), 1);

    let Item::Class(singleton) = &tree.items[1] else {
        panic!("expected Singleton");
    };
    assert_eq!(serializer_count(singleton), 1);
}

#[test]
fn unannotated_kotlin_file_shares_raw_tree() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin("class Plain { class Nested; fun f() {} }");
    db.seal_workspace();

    let raw = item_tree(db.db(), file);
    let tree = kotlin_declarations(db.db(), file);
    assert!(Arc::ptr_eq(raw, tree));
}

#[test]
fn unrelated_serializer_overloads_still_synthesize_exact_serializer() {
    let mut db = TestDb::new();
    add_serialization_runtime(&mut db);
    let (file, _) = db.add_kotlin(
        "import kotlinx.serialization.Serializable\n\
         import kotlinx.serialization.KSerializer\n\
         @Serializable class FormatOverload {\n\
             companion object {\n\
                 fun serializer(format: String): KSerializer<FormatOverload> = TODO()\n\
             }\n\
         }\n\
         @Serializable class ExtensionOverload {\n\
             companion object {\n\
                 fun Box<String>.serializer(): KSerializer<ExtensionOverload> = TODO()\n\
             }\n\
         }\n\
         @Serializable class Box<T> {\n\
             companion object {\n\
                 fun serializer(tag: String): KSerializer<Box<String>> = TODO()\n\
             }\n\
         }\n\
         @Serializable class ZeroArgGeneric<T> {\n\
             companion object {\n\
                 fun serializer(): KSerializer<ZeroArgGeneric<Any>> = TODO()\n\
             }\n\
         }\n\
         @Serializable class ExactGeneric<T> {\n\
             companion object {\n\
                 fun <T> serializer(typeSerial0: KSerializer<T>): KSerializer<ExactGeneric<T>> = TODO()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let tree = kotlin_declarations(db.db(), file);
    let companion_of = |idx: usize| -> &ClassItem {
        let Item::Class(class) = &tree.items[idx] else {
            panic!("expected class at {idx}");
        };
        nested_class(class, "Companion").expect("Companion")
    };

    // Unrelated overloads keep their written method AND receive the synthesized one.
    assert_eq!(serializer_count(companion_of(0)), 2);
    assert_eq!(serializer_count(companion_of(1)), 2);
    assert_eq!(serializer_count(companion_of(2)), 2);
    assert_eq!(serializer_count(companion_of(3)), 2);
    // Exact matching KSerializer signature is not duplicated.
    assert_eq!(serializer_count(companion_of(4)), 1);
}
