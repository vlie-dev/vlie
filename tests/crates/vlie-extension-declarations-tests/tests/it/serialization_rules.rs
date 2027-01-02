// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The functions the compiler plugin of kotlinx.serialization adds to a
//! Kotlin class, each case as `kotlinc` with the plugin compiles it.

use std::path::PathBuf;
use std::sync::Arc;

use vlie_extension_declarations::extensions::{java_declarations, source_declarations};
use vlie_item_tree::item_tree::{ClassItem, ClassKind, Item, ItemTree, MemberItem, Modifiers};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{SourceFile, TestDb};

use crate::support::*;

const RUNTIME: &str = concat!(
    "package kotlinx.serialization\n",
    "annotation class Serializable(val with: kotlin.reflect.KClass<*> = Any::class)\n",
    "annotation class MetaSerializable\n",
    "annotation class KeepGeneratedSerializer\n",
    "interface KSerializer<T>\n",
);

/// `source` in the package `p`, which imports the runtime.
fn with_runtime(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_kotlin(RUNTIME);
    let (file, _) = db.add_kotlin(&format!(
        "package p\nimport kotlinx.serialization.*\n@MetaSerializable annotation class Meta\n\
         annotation class Plain\n{source}"
    ));
    db.seal_workspace();
    (db, file)
}

/// Each function the plugin adds to the classes of `tree`, after the class
/// that holds it, `KS` standing for the serializer interface.
fn generated(tree: &ItemTree) -> Vec<String> {
    fn of_class(class: &ClassItem, path: &str, out: &mut Vec<String>) {
        let name = class.name.as_ref().map_or("-", |name| name.as_str());
        let path = if path.is_empty() {
            name.to_owned()
        } else {
            format!("{path}.{name}")
        };
        for member in &class.members {
            match member {
                MemberItem::Method(m)
                    if m.modifiers.contains(Modifiers::SYNTHETIC)
                        // An enum's `values()` is synthetic too.
                        && m.name.as_str().ends_with("erializer") =>
                {
                    let text = member_text(member)
                        .replace("kotlinx.serialization.KSerializer", "KS")
                        .replace('!', "");
                    let text = text
                        .strip_prefix("public final ")
                        .expect("public and final");
                    out.push(format!("{path}: {text}"));
                }
                MemberItem::Nested(nested) => of_class(nested, &path, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for item in &tree.items {
        if let Item::Class(class) = item {
            of_class(class, "", &mut out);
        }
    }
    out
}

fn generated_for(source: &str) -> Vec<String> {
    let (db, file) = with_runtime(source);
    generated(source_declarations(db.db(), file))
}

#[test]
fn each_serializable_kind_of_class_gets_a_serializer() {
    for mark in [
        "@Serializable",
        "@Meta",
        "@Serializable @Meta",
        "@Plain @Meta",
    ] {
        for class in [
            "class C",
            "open class C",
            "abstract class C",
            "sealed class C",
            "data class C(val x: Int)",
            "@JvmInline value class C(val x: Int)",
            "private class C",
            "enum class C { A }",
            "sealed interface C",
            "class C { companion object }",
            "class C { private companion object { fun f() {} } }",
        ] {
            assert_eq!(
                generated_for(&format!("{mark} {class}")),
                ["C.Companion: KS<p.C> serializer()"],
                "{mark} {class}"
            );
        }
        for object in ["object C", "data object C", "private object C"] {
            assert_eq!(
                generated_for(&format!("{mark} {object}")),
                ["C: KS<p.C> serializer()"],
                "{mark} {object}"
            );
        }
    }
}

#[test]
fn another_declaration_gets_no_serializer() {
    for source in [
        "class C",
        "@Plain class C",
        "@Serializable interface C",
        "@Meta interface C",
        "@Meta(1) interface C",
        "@Serializable fun interface C { fun f() }",
        "@Serializable annotation class C",
        "@Meta annotation class C",
        "class O { @Serializable inner class C }",
        "@Missing class C",
        "@Serializable fun f() {}",
        "@Serializable val x = 1",
        "class C { @Serializable fun f() {} }",
        "@MetaSerializable class C",
    ] {
        assert_eq!(generated_for(source), [""; 0], "{source}");
    }
}

/// An interface that isn't sealed has a serializer only when its annotation
/// names one.
#[test]
fn an_open_interface_needs_a_serializer_of_its_own() {
    assert_eq!(
        generated_for("@Serializable(with = S::class) interface C"),
        ["C.Companion: KS<p.C> serializer()"]
    );
    assert_eq!(
        generated_for("@Serializable(with = S::class) interface C<T>"),
        ["C.Companion: <T> KS<p.C<T>> serializer(KS<T> typeSerial0)"]
    );
}

/// The function of a generic class takes a serializer for each parameter,
/// declared anew without variance or bounds.
#[test]
fn a_generic_class_takes_a_serializer_for_each_parameter() {
    for (class, expected) in [
        (
            "class C<T>",
            "C.Companion: <T> KS<p.C<T>> serializer(KS<T> typeSerial0)",
        ),
        (
            "class C<in A : Comparable<A>, out B : Any>",
            "C.Companion: <A, B> KS<p.C<A, B>> serializer(KS<A> typeSerial0, KS<B> typeSerial1)",
        ),
        (
            "sealed interface C<T>",
            "C.Companion: <T> KS<p.C<T>> serializer(KS<T> typeSerial0)",
        ),
    ] {
        assert_eq!(generated_for(&format!("@Serializable {class}")), [expected]);
    }
    let (db, file) = with_runtime("@Serializable class C<out T : Any>");
    let companion = class(source_declarations(db.db(), file), "C.Companion");
    let MemberItem::Method(getter) = &companion.members[0] else {
        panic!("the function");
    };
    assert_eq!(
        type_text(getter.return_type.as_ref().unwrap()),
        "kotlinx.serialization.KSerializer<p.C<T!>!>!",
        "no type of it is nullable"
    );
    let parameter = &getter.type_params[0];
    assert!(parameter.bounds.is_empty());
    assert_eq!(
        parameter.variance,
        vlie_item_tree::item_tree::Variance::Invariant
    );
}

#[test]
fn nested_classes_are_named_from_their_package() {
    assert_eq!(
        generated_for(concat!(
            "class O { @Serializable class C { @Serializable object In } class D { ",
            "@Serializable enum class E { A } } }"
        )),
        [
            "O.C.In: KS<p.O.C.In> serializer()",
            "O.C.Companion: KS<p.O.C> serializer()",
            "O.D.E.Companion: KS<p.O.D.E> serializer()",
        ]
    );
    let mut db = TestDb::new();
    db.add_kotlin(RUNTIME);
    let (file, _) = db.add_kotlin("@kotlinx.serialization.Serializable class C");
    db.seal_workspace();
    assert_eq!(
        generated(source_declarations(db.db(), file)),
        ["C.Companion: KS<C> serializer()"],
        "the default package"
    );
}

/// A companion object that is serializable itself has its own serializer,
/// and its class's has no place beside it.
#[test]
fn a_serializable_companion_keeps_its_own_serializer() {
    for class in [
        "@Serializable class C { @Serializable companion object }",
        "class C { @Serializable companion object }",
        "@Serializable class C<T> { @Meta companion object }",
    ] {
        assert_eq!(
            generated_for(class),
            ["C.Companion: KS<p.C.Companion> serializer()"],
            "{class}"
        );
    }
    assert_eq!(
        generated_for("@Serializable class C { @Serializable companion object Named }"),
        ["C.Named: KS<p.C.Named> serializer()"]
    );
    // Another object inside is no companion.
    assert_eq!(
        generated_for("@Serializable class C { @Serializable object Other }"),
        [
            "C.Other: KS<p.C.Other> serializer()",
            "C.Companion: KS<p.C> serializer()"
        ]
    );
}

#[test]
fn a_named_companion_takes_the_function() {
    let (db, file) = with_runtime("@Serializable class C { companion object Named { val x = 1 } }");
    let tree = source_declarations(db.db(), file);
    assert_eq!(generated(tree), ["C.Named: KS<p.C> serializer()"]);
    assert_eq!(class(tree, "C").members.len(), 1, "no second companion");
}

/// A companion the plugin makes stands where its class does.
#[test]
fn a_generated_companion_is_marked_as_generated() {
    let (db, file) = with_runtime("@Serializable class C { val x = 1 }");
    let c = class(source_declarations(db.db(), file), "C");
    let [MemberItem::Property(_), MemberItem::Nested(companion)] = &c.members[..] else {
        panic!("the property, then the companion: {:?}", c.members);
    };
    assert_eq!(companion.kind, ClassKind::CompanionObject);
    assert!(
        companion
            .modifiers
            .contains(Modifiers::COMPANION | Modifiers::SYNTHETIC)
    );
    assert_eq!(companion.ast_id, c.ast_id);
    let MemberItem::Method(getter) = &companion.members[0] else {
        panic!("the function");
    };
    assert_eq!(getter.ast_id, c.ast_id);
}

/// `@KeepGeneratedSerializer` adds a second function for the serializer the
/// plugin would have made, and nothing where the plugin makes none.
#[test]
fn a_kept_serializer_has_a_function_of_its_own() {
    for (class, expected) in [
        (
            "@Serializable(with = S::class) @KeepGeneratedSerializer class C",
            &[
                "C.Companion: KS<p.C> serializer()",
                "C.Companion: KS<p.C> generatedSerializer()",
            ][..],
        ),
        (
            "@Meta @KeepGeneratedSerializer enum class C { A }",
            &[
                "C.Companion: KS<p.C> serializer()",
                "C.Companion: KS<p.C> generatedSerializer()",
            ],
        ),
        (
            "@Serializable @KeepGeneratedSerializer object C",
            &[
                "C: KS<p.C> serializer()",
                "C: KS<p.C> generatedSerializer()",
            ],
        ),
        (
            "@Serializable @KeepGeneratedSerializer class C<T>",
            &[
                "C.Companion: <T> KS<p.C<T>> serializer(KS<T> typeSerial0)",
                "C.Companion: <T> KS<p.C<T>> generatedSerializer(KS<T> typeSerial0)",
            ],
        ),
        ("@KeepGeneratedSerializer class C", &[]),
        ("@KeepGeneratedSerializer @Plain class C", &[]),
        (
            "class C { @Serializable @KeepGeneratedSerializer companion object }",
            &["C.Companion: KS<p.C.Companion> serializer()"],
        ),
        (
            concat!(
                "@Serializable @KeepGeneratedSerializer class C { companion object { ",
                "fun generatedSerializer(): KSerializer<C> = TODO() } }"
            ),
            &["C.Companion: KS<p.C> serializer()"],
        ),
        (
            concat!(
                "@Serializable @KeepGeneratedSerializer class C { companion object { ",
                "fun serializer(): KSerializer<C> = TODO() } }"
            ),
            &["C.Companion: KS<p.C> generatedSerializer()"],
        ),
    ] {
        assert_eq!(generated_for(class), expected, "{class}");
    }
}

/// Only a function callers could not tell from the generated one stands for
/// it: of the same name and parameters, in the object that would hold it.
#[test]
fn a_written_function_stands_for_the_generated_one_only_when_it_is_the_same() {
    for (class, kept) in [
        (
            "class C { companion object { fun serializer(): KSerializer<C> = TODO() } }",
            true,
        ),
        (
            "object C { fun serializer(): KSerializer<C> = TODO() }",
            true,
        ),
        (
            concat!(
                "class C<T> { companion object { fun <T> serializer(a: ",
                "kotlinx.serialization.KSerializer<T>): KSerializer<C<T>> = TODO() } }"
            ),
            true,
        ),
        (
            "class C { companion object { fun serializer(x: String) = 1 } }",
            false,
        ),
        (
            "class C { companion object { fun String.serializer() = 1 } }",
            false,
        ),
        (
            "class C { companion object { context(x: String) fun serializer() = 1 } }",
            false,
        ),
        (
            "class C { companion object { fun Serializer() = 1 } }",
            false,
        ),
        ("class C { companion object { val serializer = 1 } }", false),
        ("class C { fun serializer() = 1 }", false),
        ("class C { object Other { fun serializer() = 1 } }", false),
        (
            "class C<T> { companion object { fun <T> serializer(a: List<T>) = 1 } }",
            false,
        ),
        (
            "class C<T> { companion object { fun <T> serializer(a: (T) -> T) = 1 } }",
            false,
        ),
        ("object C { fun serializer(x: KSerializer<C>) = 1 }", false),
    ] {
        let found = generated_for(&format!("@Serializable {class}"));
        assert_eq!(found.is_empty(), kept, "{class}: {found:?}");
    }
}

/// The plugin knows an annotation by the class its name means in the file.
#[test]
fn an_annotation_is_known_by_what_its_name_means() {
    for (imports, annotation, known) in [
        (
            "import kotlinx.serialization.Serializable",
            "Serializable",
            true,
        ),
        ("import kotlinx.serialization.*", "Serializable", true),
        ("import kotlinx.serialization.Serializable as S", "S", true),
        (
            "import kotlinx.serialization.Serializable as S",
            "Serializable",
            false,
        ),
        ("", "kotlinx.serialization.Serializable", true),
        ("", "Serializable", false),
        ("import java.io.Serializable", "Serializable", false),
        ("import q.Mark", "Mark", true),
        ("import q.*", "Mark", true),
        ("import q.Box", "Box.Inner", true),
        ("import q.Box.Inner", "Inner", true),
        ("import q.Box.*", "Inner", true),
        ("", "q.Box.Inner", true),
        ("import q.Box", "Box", false),
        ("", "q.Box.Missing", false),
        ("import q.Other", "Other", false),
        ("import q.NoAnnotation", "NoAnnotation", false),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin(RUNTIME);
        db.add_kotlin(concat!(
            "package q\nimport kotlinx.serialization.MetaSerializable\n",
            "@MetaSerializable annotation class Mark\n",
            "class Box { @MetaSerializable annotation class Inner }\n",
            "annotation class Other\n",
            "@MetaSerializable class NoAnnotation\n",
        ));
        let (file, _) = db.add_kotlin(&format!("package p\n{imports}\n@{annotation} class C"));
        db.seal_workspace();
        assert_eq!(
            !generated(source_declarations(db.db(), file)).is_empty(),
            known,
            "`{imports}` and @{annotation}"
        );
    }
}

/// The runtime and an annotation marked with `@MetaSerializable` are as
/// often in a library as in the workspace.
#[test]
fn a_library_gives_the_runtime_and_its_own_marks() {
    let jar = jar_entry(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/serialization-runtime.jar"),
    );
    for (annotation, known) in [
        ("kotlinx.serialization.Serializable", true),
        ("lib.meta.Top", true),
        ("lib.meta.Marks.Meta", true),
        ("lib.meta.Marks.Outer", true),
        ("lib.meta.Marks.Plain", false),
        ("lib.meta.Marks.Outer.Inner", false),
        ("lib.meta.Marks", false),
        ("lib.meta.Marks.Missing", false),
        ("lib.meta.Missing", false),
        ("kotlinx.serialization.MetaSerializable", false),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(&format!("package p\n@{annotation} class C"));
        set_classpath(&mut db, vec![jar.clone()]);
        db.seal_workspace();
        assert_eq!(
            generated(source_declarations(db.db(), file)).len(),
            usize::from(known),
            "@{annotation}"
        );
    }
    // Without the runtime nothing says what the marks mean.
    let mut db = TestDb::new();
    db.add_kotlin("package q\n@kotlinx.serialization.MetaSerializable annotation class Mark");
    let (file, _) = db.add_kotlin("package p\n@q.Mark class C");
    db.seal_workspace();
    assert_eq!(generated(source_declarations(db.db(), file)), [""; 0]);
}

/// Only the classes on the way to a generated function are copied.
#[test]
fn a_class_without_a_generated_function_stays_shared() {
    let (db, file) = with_runtime(concat!(
        "@Serializable class C\n@Plain class D\n",
        "class O { @Plain class In; @Serializable class S }\n",
    ));
    let base = item_tree(db.db(), file);
    let tree = source_declarations(db.db(), file);
    let same = |name: &str| std::ptr::eq(class(base, name), class(tree, name));
    for (name, shared) in [
        ("C", false),
        ("D", true),
        ("O", false),
        ("O.In", true),
        ("O.S", false),
        ("Meta", true),
    ] {
        assert_eq!(same(name), shared, "{name}");
    }
    // A file in which the plugin makes nothing keeps its own tree.
    let (db, file) = with_runtime("@Plain class D");
    assert!(Arc::ptr_eq(
        item_tree(db.db(), file),
        source_declarations(db.db(), file)
    ));
    // The plugin is Kotlin's, so a Java file has its own declarations.
    let mut db = TestDb::new();
    db.add_kotlin(RUNTIME);
    let (java, _) = db.add_java("@kotlinx.serialization.Serializable class C {}");
    db.seal_workspace();
    assert!(Arc::ptr_eq(
        source_declarations(db.db(), java),
        &java_declarations(db.db(), java).tree
    ));
    assert!(
        class(source_declarations(db.db(), java), "C")
            .members
            .is_empty()
    );
}

/// The mark of an annotation is read where the annotation is declared, so an
/// edit there changes the classes it marks, and an edit that changes no
/// declaration computes nothing again.
#[test]
fn an_edit_recomputes_the_generated_functions_only_when_they_can_change() {
    let executed = Executed::default();
    let mut db = executed.database();
    db.add_kotlin(RUNTIME);
    let mark = |mark: &str, body: &str| {
        format!(
            "package q\nimport kotlinx.serialization.*\n{mark} annotation class Mark\n\
             fun f() {{ {body} }}"
        )
    };
    let (marks, _) = db.add_kotlin(&mark("@MetaSerializable", ""));
    let source = |annotation: &str, body: &str| {
        format!("package p\n@{annotation} class C {{ fun g() {{ {body} }} }}")
    };
    let (file, _) = db.add_kotlin(&source("q.Mark", ""));
    db.seal_workspace();
    let serializers = |db: &TestDb| generated(source_declarations(db.db(), file)).len();
    let runs = |db: &TestDb| {
        executed.during(&["kotlin_declarations"], || {
            serializers(db);
        })
    };
    assert_eq!(serializers(&db), 1);

    db.set_file_text(file, &source("q.Mark", "val x = 1"));
    assert_eq!(runs(&db), [], "a body of the class's own file");
    db.set_file_text(marks, &mark("@MetaSerializable", "val x = 1"));
    assert_eq!(runs(&db), [], "a body of the annotation's file");

    db.set_file_text(marks, &mark("", "val x = 1"));
    assert_eq!(runs(&db), [("kotlin_declarations", 1)]);
    assert_eq!(serializers(&db), 0);
    db.set_file_text(marks, &mark("@MetaSerializable", ""));
    assert_eq!(serializers(&db), 1);
    db.set_file_text(file, &source("q.Other", ""));
    assert_eq!(serializers(&db), 0);
}
