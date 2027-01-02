// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::navigation::unnamed_companion_at`.

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_salsa::{DeclOrigin, Language, TestDb};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_symbols::navigation::{def_target, source_type, unnamed_companion_at};

use crate::support::{full_root, nth_offset, offset_of, single_java_sealed, single_kotlin_sealed};

fn add_bytes(base: TextSize, delta: usize) -> TextSize {
    base + TextSize::try_from(delta).expect("delta fits in TextSize")
}

#[test]
fn companion_and_object_keywords_of_unnamed_companion_resolve_to_companion_type() {
    let source = "package com.example\nclass Widget {\n    companion object {\n        val x = 1\n    }\n}\n";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let companion_start = offset_of(source, "companion");
    let object_start = offset_of(source, "object");

    let by_companion = unnamed_companion_at(db, file, companion_start)
        .expect("companion keyword should resolve unnamed companion");
    let by_companion_mid = unnamed_companion_at(db, file, add_bytes(companion_start, 4))
        .expect("interior of companion keyword should resolve");
    let by_companion_end =
        unnamed_companion_at(db, file, add_bytes(companion_start, "companion".len()))
            .expect("exclusive end of companion keyword should resolve via left bias");

    let by_object = unnamed_companion_at(db, file, object_start)
        .expect("object keyword should resolve unnamed companion");
    let by_object_mid = unnamed_companion_at(db, file, add_bytes(object_start, 3))
        .expect("interior of object keyword should resolve");
    let by_object_end = unnamed_companion_at(db, file, add_bytes(object_start, "object".len()))
        .expect("exclusive end of object keyword should resolve via left bias");

    assert_eq!(by_companion, by_companion_mid);
    assert_eq!(by_companion, by_companion_end);
    assert_eq!(by_companion, by_object);
    assert_eq!(by_object, by_object_mid);
    assert_eq!(by_object, by_object_end);

    let fqn = by_companion.fqn(db);
    assert_eq!(fqn.package.as_str(), "com.example");
    assert_eq!(
        fqn.class_path
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
        ["Widget", "Companion"]
    );
    assert_eq!(fqn.display(), "com.example.Widget.Companion");
    assert_eq!(
        by_companion.origin(db),
        DeclOrigin::Source(file.file_id(db))
    );
}

#[test]
fn unnamed_companion_without_package_has_empty_package_fqn() {
    let source = "class Solo { companion object {} }\n";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let tid = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("unnamed companion in default package");
    let fqn = tid.fqn(db);
    assert_eq!(fqn.package.as_str(), "");
    assert_eq!(fqn.display(), "Solo.Companion");
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "object")),
        Some(tid)
    );
}

#[test]
fn unnamed_companion_without_body_resolves_on_both_keywords() {
    let source = "package p\nclass Bare {\n    companion object\n}\n";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let by_companion = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("bodyless companion resolves on companion keyword");
    let by_object = unnamed_companion_at(db, file, offset_of(source, "object"))
        .expect("bodyless companion resolves on object keyword");
    assert_eq!(by_companion, by_object);
    assert_eq!(by_companion.fqn(db).display(), "p.Bare.Companion");
}

#[test]
fn unnamed_companion_with_modifiers_and_supertypes_resolves_only_on_keywords() {
    let source = "\
interface Factory
class Service {
    private companion object : Factory {
        fun build() = Unit
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "private")),
        None
    );
    let tid = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("private unnamed companion resolves on companion");
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "object")),
        Some(tid)
    );
    assert_eq!(tid.fqn(db).display(), "Service.Companion");
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "Factory", 1)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "build")),
        None
    );
}

#[test]
fn named_companion_returns_none_on_keywords_and_name() {
    let source = "class Host {\n    companion object Factory {\n        val count = 1\n    }\n}\n";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "companion")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "object")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "Factory")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "count")),
        None
    );
}

#[test]
fn plain_top_level_and_nested_objects_return_none() {
    let source = "\
object TopSingleton {
    val a = 1
}
class Outer {
    object NestedSingleton {
        val b = 2
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 0)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "TopSingleton")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 1)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "NestedSingleton")),
        None
    );
}

#[test]
fn object_expression_outside_and_inside_unnamed_companion_returns_none() {
    let source = "\
interface Runnable
class Holder {
    val outside = object : Runnable {}
    companion object {
        val inside = object : Runnable {}
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    // Occurrence 0: `object` in `val outside = object : Runnable {}`
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 0)),
        None
    );
    // Occurrence 1: `object` in `companion object {`
    let companion = unnamed_companion_at(db, file, nth_offset(source, "object", 1))
        .expect("companion object header resolves");
    assert_eq!(companion.fqn(db).display(), "Holder.Companion");
    // Occurrence 2: `object` in `val inside = object : Runnable {}` inside companion body
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 2)),
        None
    );
}

#[test]
fn body_tokens_including_identifiers_named_companion_or_object_return_none() {
    let source = "\
class C {
    companion object {
        val companion = 1
        val `object` = 2
        fun helper() = companion
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    // Header keywords resolve.
    let header_companion = unnamed_companion_at(db, file, nth_offset(source, "companion", 0))
        .expect("header companion");
    let header_object =
        unnamed_companion_at(db, file, nth_offset(source, "object", 0)).expect("header object");
    assert_eq!(header_companion, header_object);

    // Body property named `companion` and reference to `companion` must not resolve.
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "companion", 1)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "companion", 2)),
        None
    );
    // Backticked property `` `object` `` inside body must not resolve.
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "`object`")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "helper")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "val")),
        None
    );
}

#[test]
fn nested_named_object_inside_unnamed_companion_returns_none() {
    let source = "\
class Outer {
    companion object {
        object Inner {
            val v = 1
        }
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let outer = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("outer unnamed companion");
    assert_eq!(outer.fqn(db).display(), "Outer.Companion");

    // Inner `object` belongs to named `Inner`, not the outer unnamed companion.
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 1)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "Inner")),
        None
    );
}

#[test]
fn nested_classes_with_unnamed_companions_resolve_distinct_paths() {
    let source = "\
package a.b
class Outer {
    companion object {
        class InsideCompanion {
            companion object {}
        }
    }
    class Nested {
        companion object {}
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let outer_c = unnamed_companion_at(db, file, nth_offset(source, "companion", 0))
        .expect("Outer.Companion");
    let outer_o = unnamed_companion_at(db, file, nth_offset(source, "object", 0))
        .expect("Outer.Companion via object");
    assert_eq!(outer_c, outer_o);
    assert_eq!(outer_c.fqn(db).display(), "a.b.Outer.Companion");

    let inside_c = unnamed_companion_at(db, file, nth_offset(source, "companion", 1))
        .expect("Outer.Companion.InsideCompanion.Companion");
    let inside_o = unnamed_companion_at(db, file, nth_offset(source, "object", 1))
        .expect("InsideCompanion.Companion via object");
    assert_eq!(inside_c, inside_o);
    assert_eq!(
        inside_c.fqn(db).display(),
        "a.b.Outer.Companion.InsideCompanion.Companion"
    );

    let nested_c = unnamed_companion_at(db, file, nth_offset(source, "companion", 2))
        .expect("Outer.Nested.Companion");
    let nested_o = unnamed_companion_at(db, file, nth_offset(source, "object", 2))
        .expect("Outer.Nested.Companion via object");
    assert_eq!(nested_c, nested_o);
    assert_eq!(nested_c.fqn(db).display(), "a.b.Outer.Nested.Companion");

    assert_ne!(outer_c, inside_c);
    assert_ne!(outer_c, nested_c);
    assert_ne!(inside_c, nested_c);
}

#[test]
fn backtick_escaped_outer_class_and_package_names_are_unescaped_in_fqn() {
    let source = "\
package p.`in`
class `class` {
    class `fun` {
        companion object {
            val v = 1
        }
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let tid = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("backticked outer class unnamed companion");
    let fqn = tid.fqn(db);
    assert_eq!(fqn.package.as_str(), "p.in");
    assert_eq!(
        fqn.class_path
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
        ["class", "fun", "Companion"]
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "object")),
        Some(tid)
    );
}

#[test]
fn interface_and_enum_class_unnamed_companions_resolve() {
    let source = "\
interface Api {
    companion object {
        val V = 1
    }
}
enum class Mode {
    A;
    companion object {
        fun default() = A
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let api_c = unnamed_companion_at(db, file, nth_offset(source, "companion", 0))
        .expect("interface unnamed companion");
    assert_eq!(api_c.fqn(db).display(), "Api.Companion");
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 0)),
        Some(api_c)
    );

    let mode_c = unnamed_companion_at(db, file, nth_offset(source, "companion", 1))
        .expect("enum class unnamed companion");
    assert_eq!(mode_c.fqn(db).display(), "Mode.Companion");
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 1)),
        Some(mode_c)
    );
}

#[test]
fn java_file_always_returns_none_even_for_companion_and_object_identifiers() {
    let source = "\
class JavaHost {
    int companion = 1;
    int object = 2;
    void companion() {}
    void object() {}
}
";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    for needle in ["companion", "object", "JavaHost", "class"] {
        for (byte, _) in source.match_indices(needle) {
            let offset = TextSize::try_from(byte).expect("offset fits");
            assert_eq!(
                unnamed_companion_at(db, file, offset),
                None,
                "Java file must return None at {needle:?} ({byte})"
            );
        }
    }
}

#[test]
fn whitespace_comments_other_tokens_and_eof_return_none() {
    let source = "\
class Box {
    // companion object
    companion   object   {
        val x = 1
    }
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    // Inside line comment mentioning `companion object`.
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "companion", 0)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 0)),
        None
    );

    // Strictly inside spaces between `companion` and `object`.
    let gap = offset_of(source, "   object");
    assert_eq!(unnamed_companion_at(db, file, add_bytes(gap, 1)), None);
    assert_eq!(unnamed_companion_at(db, file, add_bytes(gap, 2)), None);

    // Strictly inside spaces after `object` before `{`.
    let after_object = offset_of(source, "   {");
    assert_eq!(
        unnamed_companion_at(db, file, add_bytes(after_object, 1)),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, add_bytes(after_object, 2)),
        None
    );

    // Other tokens and EOF.
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "class")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, offset_of(source, "Box")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db, file, TextSize::try_from(source.len()).expect("len")),
        None
    );

    // Exact header keywords still resolve.
    let tid = unnamed_companion_at(db, file, nth_offset(source, "companion", 1))
        .expect("real companion keyword");
    assert_eq!(
        unnamed_companion_at(db, file, nth_offset(source, "object", 1)),
        Some(tid)
    );
}

#[test]
fn kotlin_script_unnamed_companion_resolves() {
    let source = "class ScriptHost {\n    companion object {\n        val k = 1\n    }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_lang(source, Language::KotlinScript);
    db.seal_workspace();
    let db = db.db();

    let by_companion = unnamed_companion_at(db, file, offset_of(source, "companion"))
        .expect("KotlinScript companion resolves");
    let by_object = unnamed_companion_at(db, file, offset_of(source, "object"))
        .expect("KotlinScript object resolves");
    assert_eq!(by_companion, by_object);
    assert_eq!(by_companion.fqn(db).display(), "ScriptHost.Companion");
}

#[test]
fn incremental_edits_renaming_companion_and_enclosing_class_update_results() {
    let unnamed_v1 =
        "package p\nclass Box {\n    companion object {\n        val x = 1\n    }\n}\n";
    let named_v2 =
        "package p\nclass Box {\n    companion object Custom {\n        val x = 1\n    }\n}\n";
    let renamed_outer_v3 =
        "package p\nclass RenamedBox {\n    companion object {\n        val x = 1\n    }\n}\n";

    let (mut db, file) = single_kotlin_sealed(unnamed_v1);

    // Revision 1: unnamed companion resolves.
    let fqn1 = unnamed_companion_at(db.db(), file, offset_of(unnamed_v1, "companion"))
        .expect("initial unnamed companion")
        .fqn(db.db())
        .display();
    assert_eq!(fqn1, "p.Box.Companion");

    // Revision 2: adding an explicit name makes `unnamed_companion_at` return None.
    db.set_file_text(file, named_v2);
    assert_eq!(
        unnamed_companion_at(db.db(), file, offset_of(named_v2, "companion")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db.db(), file, offset_of(named_v2, "object")),
        None
    );
    assert_eq!(
        unnamed_companion_at(db.db(), file, offset_of(named_v2, "Custom")),
        None
    );

    // Revision 3: removing the name restores resolution.
    db.set_file_text(file, unnamed_v1);
    let fqn3 = unnamed_companion_at(db.db(), file, offset_of(unnamed_v1, "object"))
        .expect("restored unnamed companion")
        .fqn(db.db())
        .display();
    assert_eq!(fqn3, fqn1);

    // Revision 4: renaming the enclosing class updates the companion's FQN.
    db.set_file_text(file, renamed_outer_v3);
    let fqn4 = unnamed_companion_at(db.db(), file, offset_of(renamed_outer_v3, "companion"))
        .expect("renamed outer class unnamed companion")
        .fqn(db.db())
        .display();
    assert_eq!(fqn4, "p.RenamedBox.Companion");
    assert_ne!(fqn4, fqn1);
}

#[test]
fn unnamed_companion_matches_source_type_and_def_target_focuses_object_keyword() {
    let source = "class Shell {\n    companion object {\n        val a = 1\n    }\n}\n";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let tid =
        unnamed_companion_at(db, file, offset_of(source, "companion")).expect("unnamed companion");
    let root = full_root(db, file);
    let object_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_OBJECT_DECL)
        .expect("KT_OBJECT_DECL");
    assert_eq!(source_type(db, file, &object_decl), Some(tid));

    let target = def_target(db, &DefKind::Type(tid)).expect("target for unnamed companion");
    assert_eq!(target.file, file.file_id(db));
    assert_eq!(&source[target.focus_range], "object");
    assert!(target.full_range.contains_range(target.focus_range));
    assert!(source[target.full_range].starts_with("companion object"));
}
