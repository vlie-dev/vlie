// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `workspace_subtypes`, `file_named_types`, and `warm_subtypes`.

use super::*;

#[test]
fn workspace_subtypes_finds_nested_local_anonymous_and_cross_file_subtypes() {
    let mut db = TestDb::new();
    let (_, base_file) = db.add_file_at(
        "p/Base.java",
        "package p; public class Base {}",
        Language::Java,
    );
    db.add_file_at(
        "q/Sub.java",
        "package q;\n\
         import p.Base;\n\
         public class CrossSub extends Base {\n\
             static class NestedSub extends Base { class DeepSub extends Base {} }\n\
             CrossSub() { class CtorLocal extends Base {} }\n\
             void m() { class MethodLocal extends Base {} Object anon = new Base() {}; }\n\
         }\n",
        Language::Java,
    );
    db.add_file_at(
        "r/Other.java",
        "package r; class Base {} class Unrelated extends Base {}",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();

    let found = workspace_subtypes(db, source(db, base_file, "Base"));
    assert_eq!(found.len(), 6);
    let named = names(db, &found);
    for expected in [
        "CrossSub",
        "CrossSub.NestedSub",
        "CrossSub.NestedSub.DeepSub",
        "CtorLocal",
        "MethodLocal",
    ] {
        assert!(
            named.iter().any(|n| n == expected),
            "missing `{expected}` in {named:?}"
        );
    }
    assert!(!named.iter().any(|n| n == "Unrelated"));
    assert_eq!(
        found
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        1
    );
}

#[test]
fn workspace_subtypes_finds_anonymous_classes_in_field_initializers_and_annotation_bodies() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_file_at(
        "p/JavaInit.java",
        "package p;\n\
         class JBase {}\n\
         @interface JAnn { Object value() default new JBase() {}; }\n\
         class JHolder { JBase field = new JBase() {}; }\n",
        Language::Java,
    );
    let (_, kt_file) = db.add_file_at(
        "k/KtInit.kt",
        "package k\n\
         open class KBase\n\
         annotation class KAnn(val x: Any)\n\
         val topProp: KBase = object : KBase() {}\n\
         @KAnn(object : KBase() {})\n\
         class KHolder {\n\
             val memberProp: KBase = object : KBase() {}\n\
             val computed: KBase\n\
                 get() { class GetterLocal : KBase(); return object : KBase() {} }\n\
         }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();

    // Java: field initializer + annotation default value = 2 anonymous subtypes.
    let j_found = workspace_subtypes(db, source(db, java_file, "JBase"));
    assert_eq!(
        j_found
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        2
    );

    // Kotlin: topProp + @KAnn + memberProp + getter local + getter anonymous = 5 subtypes.
    let k_found = workspace_subtypes(db, source_in(db, kt_file, "k", &["KBase"]));
    assert_eq!(k_found.len(), 5);
    assert!(names(db, &k_found).iter().any(|n| n == "GetterLocal"));
    assert_eq!(
        k_found
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        4
    );
}

#[test]
fn workspace_subtypes_follows_kotlin_typealias_chains_and_terminates_on_cycles() {
    let mut db = TestDb::new();
    let (_, base_file) = db.add_file_at(
        "p/Base.kt",
        "package p\n\
         open class Base\n\
         typealias Alias1 = Base\n\
         typealias LoopA = LoopB\n\
         typealias LoopB = LoopA\n\
         typealias SelfLoop = SelfLoop\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "p/Aliases.kt",
        "package p\ntypealias Alias2 = Alias1\ntypealias Alias3 = Alias2\n",
        Language::Kotlin,
    );
    let consumer_text = "package p\n\
         class NamedViaChain : Alias3()\n\
         fun make() { class LocalViaChain : Alias2(); val anon = object : Alias3() {} }\n";
    assert!(!consumer_text.contains("Base"));
    db.add_file_at("p/Use.kt", consumer_text, Language::Kotlin);
    db.add_file_at(
        "q/Other.kt",
        "package q\nopen class Base\ntypealias QAlias = Base\nclass QSub : QAlias()\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();

    let found = workspace_subtypes(db, source(db, base_file, "Base"));
    assert_eq!(found.len(), 3);
    let found_names = names(db, &found);
    assert!(found_names.iter().any(|n| n == "NamedViaChain"));
    assert!(found_names.iter().any(|n| n == "LocalViaChain"));
    assert!(!found_names.iter().any(|n| n == "QSub"));
    assert_eq!(
        found
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        1
    );
}

#[test]
fn workspace_subtypes_returns_empty_for_anonymous_and_error_and_handles_local_targets() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/Locals.java",
        "package p;\n\
         class Root {}\n\
         class Host {\n\
             void m() {\n\
                 class LocalBase extends Root {}\n\
                 class LocalChild extends LocalBase {}\n\
                 Object a1 = new LocalBase() {};\n\
                 Object a2 = new Root() {};\n\
             }\n\
         }\n",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();

    let root_subs = workspace_subtypes(db, source(db, file, "Root"));
    let local_base = root_subs
        .iter()
        .copied()
        .find(|tid| matches!(tid.origin_ref(db), DeclOrigin::Local { .. }))
        .expect("expected LocalBase");
    let anon_of_root = root_subs
        .iter()
        .copied()
        .find(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
        .expect("expected anonymous subclass of Root");

    assert!(workspace_subtypes(db, anon_of_root).is_empty());
    let error_tid = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"]));
    assert!(workspace_subtypes(db, error_tid).is_empty());

    let local_subs = workspace_subtypes(db, local_base);
    assert_eq!(local_subs.len(), 2);
    assert!(names(db, &local_subs).iter().any(|n| n == "LocalChild"));
    assert_eq!(
        local_subs
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        1
    );
}

/// Per SPC-0280, implicit roots (`java.lang.Object`, `kotlin.Any`, and the
/// implicit enum/record/annotation roots) list all named top-level subtypes
/// even in files that never spell the root's name, while local/anonymous body
/// subtypes are only lowered for files that spell the root or an alias of it.
#[test]
fn workspace_subtypes_for_implicit_roots_finds_named_and_spelled_body_subtypes() {
    let mut db = TestDb::new();
    let (_, obj_file) = db.add_file_at(
        "java/lang/Object.java",
        "package java.lang; public class Object {}",
        Language::Java,
    );
    let (_, enum_file) = db.add_file_at(
        "java/lang/Enum.java",
        "package java.lang; public abstract class Enum<E> {}",
        Language::Java,
    );
    let (_, rec_file) = db.add_file_at(
        "java/lang/Record.java",
        "package java.lang; public abstract class Record {}",
        Language::Java,
    );
    let (_, ann_file) = db.add_file_at(
        "java/lang/annotation/Annotation.java",
        "package java.lang.annotation; public interface Annotation {}",
        Language::Java,
    );
    let java_user_text = "package p;\n\
        class Plain {}\n\
        enum Color { RED }\n\
        record Point(int x) {}\n\
        @interface Tag {}\n\
        class Host { void run() { class Local {} } }\n";
    for forbidden in ["Object", "Enum", "Record", "Annotation"] {
        assert!(!java_user_text.contains(forbidden));
    }
    db.add_file_at("p/JavaUser.java", java_user_text, Language::Java);
    db.add_file_at(
        "p/JavaSpelled.java",
        "package p;\n\
         class SpelledHost {\n\
             void run() {\n\
                 class SpelledLocal {}\n\
                 Object anon = new Object() {};\n\
             }\n\
         }\n",
        Language::Java,
    );

    let (_, any_file) = db.add_file_at(
        "kotlin/Any.kt",
        "package kotlin\nopen class Any\n",
        Language::Kotlin,
    );
    let kt_user_text =
        "package k\nclass PlainKt\nfun run() { class LocalKt; val anon = object {} }\n";
    assert!(!kt_user_text.contains("Any"));
    db.add_file_at("k/KtUser.kt", kt_user_text, Language::Kotlin);
    db.add_file_at(
        "k/KtAlias.kt",
        "package k\ntypealias TopAlias = Any\n",
        Language::Kotlin,
    );
    let kt_spelled_text = "package k\n\
        fun spelledRun(x: TopAlias) { class SpelledLocalKt; val anon = object {} }\n";
    assert!(!kt_spelled_text.contains("Any"));
    db.add_file_at("k/KtSpelled.kt", kt_spelled_text, Language::Kotlin);
    db.seal_workspace();
    let db = db.db();

    let obj_subs = workspace_subtypes(db, source_in(db, obj_file, "java.lang", &["Object"]));
    let obj_names = names(db, &obj_subs);
    for expected in ["Plain", "Host", "SpelledHost", "SpelledLocal"] {
        assert!(
            obj_names.iter().any(|n| n == expected),
            "Object missing `{expected}` in {obj_names:?}"
        );
    }
    assert!(
        !obj_names.iter().any(|n| n == "Local"),
        "unspelled Java local class must not be lowered for Object: {obj_names:?}"
    );
    assert_eq!(
        obj_subs
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        1,
        "Object should include the anonymous class from the file spelling Object"
    );

    let any_subs = workspace_subtypes(db, source_in(db, any_file, "kotlin", &["Any"]));
    let any_names = names(db, &any_subs);
    for expected in ["PlainKt", "SpelledLocalKt"] {
        assert!(
            any_names.iter().any(|n| n == expected),
            "Any missing `{expected}` in {any_names:?}"
        );
    }
    assert!(
        !any_names.iter().any(|n| n == "LocalKt"),
        "unspelled Kotlin local class must not be lowered for Any: {any_names:?}"
    );
    assert_eq!(
        any_subs
            .iter()
            .filter(|tid| matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. }))
            .count(),
        1,
        "kotlin.Any should include only the anonymous `object {{}}` in the alias-spelling file"
    );

    assert!(
        names(
            db,
            &workspace_subtypes(db, source_in(db, enum_file, "java.lang", &["Enum"]))
        )
        .iter()
        .any(|n| n == "Color")
    );
    assert!(
        names(
            db,
            &workspace_subtypes(db, source_in(db, rec_file, "java.lang", &["Record"]))
        )
        .iter()
        .any(|n| n == "Point")
    );
    assert!(
        names(
            db,
            &workspace_subtypes(
                db,
                source_in(db, ann_file, "java.lang.annotation", &["Annotation"]),
            ),
        )
        .iter()
        .any(|n| n == "Tag")
    );
}

#[test]
fn file_named_types_lists_top_level_and_nested_types_and_ignores_non_types() {
    let mut db = TestDb::new();
    let (java_sf, java_id) = db.add_file_at(
        "p/sub/Multi.java",
        "package p.sub;\n\
         class A { static class B { class C {} } int field; void method() {} }\n\
         interface I {}\nenum E { ONE }\nrecord R(int x) {}\n@interface Ann {}\n",
        Language::Java,
    );
    let (kt_sf, kt_id) = db.add_file_at(
        "k/Decls.kt",
        "package k\n\
         fun topLevelFun() {}\nval topLevelVal = 1\ntypealias Alias = Outer\n\
         class Outer { class Mid { object Leaf }; companion object; fun m() {}; val v = 2 }\n\
         interface Iface\n",
        Language::Kotlin,
    );
    let (bare_sf, bare_id) =
        db.add_file_at("Bare.kt", "fun onlyFn() {}\nclass Bare\n", Language::Kotlin);
    let (empty_sf, _) = db.add_file_at("Empty.kt", "fun nothingHere() {}\n", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();

    let java_types = file_named_types(db, java_sf);
    assert!(
        java_types
            .iter()
            .all(|tid| tid.origin(db) == DeclOrigin::Source(java_id))
    );
    assert_eq!(
        fqns(db, &java_types),
        [
            "p.sub.A",
            "p.sub.A.B",
            "p.sub.A.B.C",
            "p.sub.Ann",
            "p.sub.E",
            "p.sub.I",
            "p.sub.R"
        ]
    );

    let kt_types = file_named_types(db, kt_sf);
    assert!(
        kt_types
            .iter()
            .all(|tid| tid.origin(db) == DeclOrigin::Source(kt_id))
    );
    assert_eq!(
        fqns(db, &kt_types),
        [
            "k.Iface",
            "k.Outer",
            "k.Outer.Companion",
            "k.Outer.Mid",
            "k.Outer.Mid.Leaf"
        ]
    );

    assert_eq!(
        file_named_types(db, bare_sf),
        [source_in(db, bare_id, "", &["Bare"])]
    );
    assert!(file_named_types(db, empty_sf).is_empty());
}

#[test]
fn warm_subtypes_builds_indices_on_empty_and_multi_file_workspaces() {
    let unsealed = TestDb::new();
    warm_subtypes(unsealed.db());

    let mut empty = TestDb::new();
    empty.seal_workspace();
    warm_subtypes(empty.db());

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (_, base_file) = db.add_file_at(
        "p/Base.kt",
        "package p\nopen class Base\ntypealias B = Base\n",
        Language::Kotlin,
    );
    db.add_file_at("p/Sub.kt", "package p\nclass Sub : B()\n", Language::Kotlin);
    db.add_file_at(
        "p/JavaSub.java",
        "package p; class JavaSub extends Base {}",
        Language::Java,
    );
    db.seal_workspace();

    warm_subtypes(db.db());
    *logs.lock() = Some(Vec::new());
    let spelled = workspace_spelled_subtypes(db.db());
    assert_eq!(
        spellings_through_aliases(&spelled, "Base".into()),
        ["Base", "B"]
    );
    let subs = workspace_subtypes(db.db(), source(db.db(), base_file, "Base"));
    assert_eq!(names(db.db(), &subs), ["JavaSub", "Sub"]);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|e| {
            e.contains("workspace_spelled_subtypes(") || e.contains("workspace_named_subtypes(")
        }),
        "warmed queries should not re-execute: {ran:#?}"
    );
}
