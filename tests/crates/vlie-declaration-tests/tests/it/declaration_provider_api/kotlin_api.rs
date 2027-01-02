// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The API versions at which a Kotlin declaration exists and is hidden.

use std::collections::BTreeMap;

use vlie_binary_declarations::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue};
use vlie_core::{FileId, KotlinVersion, TargetVersions};
use vlie_declaration_index::decl_provider::kotlin_api::{
    KotlinApiAvailability, KotlinApiUseSite, SinceKotlinVersion, binary_api_availability,
    binary_classifier_api_availability, binary_hidden_since, class_gives_way, gives_way,
    script_property_api_availability, source_api_availability, source_classifier_api_availability,
    source_hidden_since, source_property_api_availability, top_level_fn_api_availability,
};
use vlie_item_tree::item_tree::{Annotation, Item};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{LanguageVersions, TestDb};

use super::{Library, class_id, kotlin_stub, source_id};

const fn v(major: u8, minor: u8) -> Option<SinceKotlinVersion> {
    Some(SinceKotlinVersion::new(major, minor, 0))
}

#[test]
fn a_version_has_two_or_three_numbers() {
    for (text, expected) in [
        ("2.1", Some((2, 1, 0))),
        ("2.0.20", Some((2, 0, 20))),
        (" 1.9 ", Some((1, 9, 0))),
        ("255.255.65535", Some((255, 255, 65535))),
        ("256.0", None),
        ("2.256", None),
        ("2.0.65536", None),
        ("2", None),
        ("", None),
        ("2.", None),
        ("2.1.", None),
        ("2.1.0.0", None),
        ("2.x", None),
        ("2.1-beta", None),
        ("-1.0", None),
    ] {
        let expected =
            expected.map(|(major, minor, patch)| SinceKotlinVersion::new(major, minor, patch));
        assert_eq!(SinceKotlinVersion::parse(text), expected, "{text:?}");
    }
}

#[test]
fn a_bound_holds_from_its_version_on() {
    for (bound, api, holds) in [
        ((2, 1, 0), KotlinVersion::V2_0, false),
        ((2, 1, 0), KotlinVersion::V2_1, true),
        ((2, 1, 0), KotlinVersion::V2_2, true),
        // API version 2.1 is 2.1.0, older than any patch of it.
        ((2, 1, 20), KotlinVersion::V2_1, false),
        ((2, 1, 20), KotlinVersion::V2_2, true),
        // The minor number matters within one major version alone.
        ((1, 9, 20), KotlinVersion::V2_0, true),
        ((3, 0, 0), KotlinVersion::V2_5, false),
        ((0, 0, 0), KotlinVersion::V2_0, true),
    ] {
        let (major, minor, patch) = bound;
        let bound = SinceKotlinVersion::new(major, minor, patch);
        assert_eq!(bound.available_at(api), holds, "{bound:?} at {api:?}");
    }
}

#[test]
fn a_use_is_held_to_the_bounds_of_its_site() {
    use KotlinApiUseSite::{Read, Reference, Write};
    let of = |property, getter, setter, hidden_since| KotlinApiAvailability {
        property,
        getter,
        setter,
        hidden_since,
    };
    for (case, declared, expected) in [
        ("always", KotlinApiAvailability::ALWAYS, [true, true, true]),
        (
            "property",
            of(v(2, 2), None, None, None),
            [false, false, false],
        ),
        (
            "reached",
            of(v(2, 1), v(2, 1), v(2, 1), None),
            [true, true, true],
        ),
        ("getter", of(None, v(2, 2), None, None), [false, true, true]),
        ("setter", of(None, None, v(2, 2), None), [true, false, true]),
        (
            "hidden",
            of(None, None, None, v(2, 1)),
            [false, false, false],
        ),
        (
            "hidden later",
            of(None, None, None, v(2, 2)),
            [true, true, true],
        ),
    ] {
        let actual =
            [Read, Write, Reference].map(|site| declared.available_at(KotlinVersion::V2_1, site));
        assert_eq!(actual, expected, "{case}");
    }
}

#[test]
fn a_merge_keeps_the_stricter_bound_of_each_slot() {
    let left = KotlinApiAvailability {
        property: v(2, 1),
        getter: None,
        setter: v(1, 9),
        hidden_since: v(2, 3),
    };
    let right = KotlinApiAvailability {
        property: v(2, 2),
        getter: v(2, 0),
        setter: v(1, 8),
        hidden_since: v(2, 2),
    };
    let both = KotlinApiAvailability {
        property: v(2, 2),
        getter: v(2, 0),
        setter: v(1, 9),
        // A declaration is gone once either says so.
        hidden_since: v(2, 2),
    };
    assert_eq!((left.merge(right), right.merge(left)), (both, both));
    for one in [left, right] {
        assert_eq!(one.merge(KotlinApiAvailability::ALWAYS), one);
        assert_eq!(KotlinApiAvailability::ALWAYS.merge(one), one);
    }
}

fn annotation(class: &str, arguments: &[(&str, KotlinAnnotationValue)]) -> KotlinAnnotation {
    KotlinAnnotation {
        class: class.into(),
        arguments: arguments
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect(),
    }
}

fn text(value: &str) -> KotlinAnnotationValue {
    KotlinAnnotationValue::String(value.into())
}

fn level(entry: &str) -> KotlinAnnotationValue {
    KotlinAnnotationValue::Enum {
        class: "kotlin.DeprecationLevel".into(),
        entry: entry.into(),
    }
}

#[test]
fn a_class_file_annotation_states_when_a_callable_is_hidden() {
    let deprecated = |arguments: &[_]| annotation("kotlin.Deprecated", arguments);
    let versioned = |arguments: &[_]| annotation("kotlin.DeprecatedSinceKotlin", arguments);
    let hidden = deprecated(&[("message", text("")), ("level", level("HIDDEN"))]);
    for (case, annotations, expected) in [
        ("none", vec![], None),
        ("warning by default", vec![deprecated(&[])], None),
        (
            "error",
            vec![deprecated(&[("level", level("ERROR"))])],
            None,
        ),
        ("hidden", vec![hidden.clone()], v(0, 0)),
        (
            "another class",
            vec![annotation("p.Deprecated", &[("level", level("HIDDEN"))])],
            None,
        ),
        (
            "versioned",
            vec![deprecated(&[]), versioned(&[("hiddenSince", text("2.1"))])],
            v(2, 1),
        ),
        (
            "versioned before hidden",
            vec![versioned(&[("hiddenSince", text("2.1"))]), hidden.clone()],
            v(2, 1),
        ),
        (
            "never hidden",
            vec![hidden, versioned(&[("errorSince", text("2.1"))])],
            None,
        ),
        (
            "the default, an empty version",
            vec![deprecated(&[]), versioned(&[("hiddenSince", text(""))])],
            None,
        ),
        (
            "no string",
            vec![
                deprecated(&[]),
                versioned(&[("hiddenSince", KotlinAnnotationValue::Int(2))]),
            ],
            None,
        ),
        (
            "not deprecated",
            vec![versioned(&[("hiddenSince", text("2.1"))])],
            None,
        ),
    ] {
        assert_eq!(binary_hidden_since(&annotations), expected, "{case}");
        assert_eq!(
            binary_api_availability(&annotations, None).hidden_since,
            expected,
            "{case}"
        );
        // A hidden class still resolves, so its availability leaves it out.
        assert_eq!(
            binary_classifier_api_availability(&annotations, None),
            KotlinApiAvailability::ALWAYS,
            "{case}"
        );
    }
}

#[test]
fn a_class_file_version_is_the_newest_one_stated() {
    let since = |value| annotation("kotlin.SinceKotlin", &[("version", value)]);
    let experimental = || annotation("kotlin.WasExperimental", &[]);
    for (case, annotations, requirement, expected) in [
        ("requirement alone", vec![], Some((2, 1, 0)), v(2, 1)),
        ("annotation alone", vec![since(text("2.2"))], None, v(2, 2)),
        (
            "annotation newer",
            vec![since(text("2.2"))],
            Some((2, 1, 0)),
            v(2, 2),
        ),
        (
            "requirement newer",
            vec![since(text("2.0"))],
            Some((2, 1, 0)),
            v(2, 1),
        ),
        ("unreadable", vec![since(text("new"))], None, None),
        (
            "no string",
            vec![since(KotlinAnnotationValue::Int(2))],
            None,
            None,
        ),
        (
            "no version",
            vec![annotation("kotlin.SinceKotlin", &[])],
            None,
            None,
        ),
        (
            "another argument",
            vec![annotation("kotlin.SinceKotlin", &[("value", text("2.1"))])],
            None,
            None,
        ),
        (
            "another class",
            vec![annotation("p.SinceKotlin", &[("version", text("2.1"))])],
            None,
            None,
        ),
        (
            "experimental",
            vec![since(text("2.2")), experimental()],
            None,
            None,
        ),
        // Opting in lifts the annotation's bound, not the compiler's own.
        (
            "experimental with requirement",
            vec![since(text("2.2")), experimental()],
            Some((2, 1, 0)),
            v(2, 1),
        ),
    ] {
        let of_class = binary_classifier_api_availability(&annotations, requirement);
        assert_eq!(of_class.property, expected, "{case}");
        assert_eq!(
            binary_api_availability(&annotations, requirement),
            of_class,
            "{case}"
        );
    }
}

/// Runs `read` with the annotations of the class or function that is the
/// last item of `text`.
fn with_annotations<T>(
    text: &str,
    read: impl FnOnce(&dyn vlie_salsa::Db, FileId, &[Annotation]) -> T,
) -> T {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package shadow\nannotation class Deprecated(val message: String)");
    fixture.add_kotlin("package kotlin.more\nannotation class Other");
    let (source, file) = fixture.add_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = item_tree(db, source);
    let annotations = match tree.items.last() {
        Some(Item::Function(f)) => &f.annotations,
        Some(Item::Class(c)) => &c.annotations,
        other => panic!("{other:?}"),
    };
    read(db, file, annotations)
}

#[test]
fn a_source_annotation_states_when_a_callable_is_hidden() {
    for (annotations, expected) in [
        ("", None),
        ("@Deprecated(\"\")", None),
        (
            "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)",
            v(0, 0),
        ),
        ("@Deprecated(\"\", level = HIDDEN)", v(0, 0)),
        (
            "@Deprecated(\"\", ReplaceWith(\"g\"), DeprecationLevel.HIDDEN)",
            v(0, 0),
        ),
        (
            "@Deprecated(\"\", ReplaceWith(\"g\"), DeprecationLevel.ERROR)",
            None,
        ),
        // The third parameter is the level, and the second isn't.
        ("@Deprecated(\"\", DeprecationLevel.HIDDEN)", None),
        ("@Deprecated(\"\", level = \"HIDDEN\")", None),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"2.1\")",
            v(2, 1),
        ),
        (
            "@DeprecatedSinceKotlin(\"1.4\", \"1.5\", \"2.1\") @Deprecated(\"\")",
            v(2, 1),
        ),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(\"1.4\", \"1.5\")",
            None,
        ),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"soon\")",
            None,
        ),
        (
            "@Deprecated(\"\", level = HIDDEN) @DeprecatedSinceKotlin(errorSince = \"1.5\")",
            None,
        ),
        ("@DeprecatedSinceKotlin(hiddenSince = \"2.1\")", None),
        ("@shadow.Deprecated(\"\", level = HIDDEN)", None),
    ] {
        let text = format!("package p\n{annotations} fun f() {{}}");
        with_annotations(&text, |db, file, list| {
            assert_eq!(
                source_hidden_since(db, file, list),
                expected,
                "{annotations}"
            );
            let callable = source_api_availability(db, file, list);
            assert_eq!(callable.hidden_since, expected, "{annotations}");
            assert_eq!(
                source_classifier_api_availability(db, file, list),
                KotlinApiAvailability::ALWAYS,
                "{annotations}"
            );
        });
    }
}

#[test]
fn a_simple_name_is_the_standard_annotation_unless_the_file_says_otherwise() {
    const HIDDEN: &str = "@Deprecated(\"\", level = HIDDEN) fun f() {}";
    for (case, head, expected) in [
        ("default import", "package p", v(0, 0)),
        ("package kotlin", "package kotlin", v(0, 0)),
        ("another name", "package p\nimport shadow.Other", v(0, 0)),
        ("named import", "package p\nimport shadow.Deprecated", None),
        ("missing import", "package p\nimport gone.Deprecated", None),
        (
            "aliased import",
            "package p\nimport shadow.Other as Deprecated",
            None,
        ),
        (
            "other alias",
            "package p\nimport shadow.Deprecated as Other",
            v(0, 0),
        ),
        (
            "standard import",
            "package p\nimport kotlin.Deprecated",
            v(0, 0),
        ),
        (
            "another standard class",
            "package p\nimport kotlin.Any as Deprecated",
            None,
        ),
        (
            "first import",
            "package p\nimport kotlin.Deprecated\nimport shadow.Deprecated",
            v(0, 0),
        ),
        ("star import", "package p\nimport shadow.*", None),
        (
            "star import twice",
            "package p\nimport shadow.*\nimport shadow.*",
            None,
        ),
        (
            "star import of none",
            "package p\nimport kotlin.more.*",
            v(0, 0),
        ),
        (
            "standard star import",
            "package p\nimport kotlin.*",
            v(0, 0),
        ),
        ("same package", "package shadow", None),
        (
            "named before star",
            "package p\nimport shadow.*\nimport kotlin.Deprecated",
            v(0, 0),
        ),
    ] {
        let hidden = with_annotations(&format!("{head}\n{HIDDEN}"), |db, file, list| {
            source_hidden_since(db, file, list)
        });
        assert_eq!(hidden, expected, "{case}");
    }
}

#[test]
fn a_use_site_target_picks_the_part_of_a_property() {
    let of = |property: &str| {
        let (mut db, source) = TestDb::single_kotlin(&format!("package p\n{property}"));
        db.seal_workspace();
        let db = db.db();
        let tree = item_tree(db, source);
        let Some(Item::Property(p)) = tree.items.first() else {
            panic!("a property: {property}");
        };
        let found =
            source_property_api_availability(db, source.file_id(db), &p.annotations, &p.accessors);
        [
            found.property,
            found.getter,
            found.setter,
            found.hidden_since,
        ]
    };
    const S: &str = "SinceKotlin(\"2.1\")";
    for (text, expected) in [
        ("var x = 1".to_owned(), [None; 4]),
        (format!("@{S} var x = 1"), [v(2, 1), None, None, None]),
        (
            format!("@property:{S} var x = 1"),
            [v(2, 1), None, None, None],
        ),
        (format!("@all:{S} var x = 1"), [v(2, 1), None, None, None]),
        (format!("@field:{S} var x = 1"), [None; 4]),
        (format!("@get:{S} var x = 1"), [None, v(2, 1), None, None]),
        (format!("@set:{S} var x = 1"), [None, None, v(2, 1), None]),
        (format!("var x = 1\n @{S} get"), [None, v(2, 1), None, None]),
        (format!("var x = 1\n @{S} set"), [None, None, v(2, 1), None]),
        // The newer of the two places that name the getter.
        (
            format!("@get:SinceKotlin(\"2.2\") var x = 1\n @{S} get"),
            [None, v(2, 2), None, None],
        ),
        (
            format!("@get:SinceKotlin(\"2.0\") var x = 1\n @{S} get"),
            [None, v(2, 1), None, None],
        ),
        (
            "@SinceKotlin(version = \"2.1\") @SinceKotlin(\"2.2\") val x = 1".to_owned(),
            [v(2, 2), None, None, None],
        ),
        ("@SinceKotlin val x = 1".to_owned(), [None; 4]),
        (
            "@SinceKotlin(value = \"2.1\") val x = 1".to_owned(),
            [None; 4],
        ),
        // Opting in to one part leaves the others alone.
        (
            format!("@get:WasExperimental(M::class) @get:{S} @set:{S} var x = 1"),
            [None, None, v(2, 1), None],
        ),
        (
            "@property:Deprecated(\"\", level = HIDDEN) val x = 1".to_owned(),
            [None, None, None, v(0, 0)],
        ),
        (
            "@get:Deprecated(\"\", level = HIDDEN) val x = 1".to_owned(),
            [None; 4],
        ),
    ] {
        assert_eq!(of(&text), expected, "{text}");
    }
}

#[test]
fn a_top_level_member_is_found_by_its_place_in_a_kotlin_file() {
    let text = "@SinceKotlin(\"2.1\") fun f() {}\n@SinceKotlin(\"2.2\") val x = 1\nclass C";
    let (mut fixture, kotlin) = TestDb::single_kotlin(text);
    let (_, java) = fixture.add_java("@SinceKotlin(\"2.1\") class J { }");
    fixture.seal_workspace();
    let db = fixture.db();
    let kotlin = kotlin.file_id(db);
    let missing = FileId::new(9_999);
    for (file, index, function, property) in [
        (kotlin, 0, v(2, 1), None),
        (kotlin, 1, None, v(2, 2)),
        (kotlin, 2, None, None),
        (kotlin, 3, None, None),
        (java, 0, None, None),
        (missing, 0, None, None),
    ] {
        let found = top_level_fn_api_availability(db, file, index);
        assert_eq!(found.property, function, "{file:?} {index}");
        let found = script_property_api_availability(db, file, index);
        assert_eq!(found.property, property, "{file:?} {index}");
    }
}

fn set_version(fixture: &mut TestDb, kotlin: KotlinVersion) {
    let versions = TargetVersions {
        kotlin,
        ..TargetVersions::default()
    };
    let input = LanguageVersions::new(fixture.db(), BTreeMap::new(), versions);
    fixture.db_mut().set_language_versions(input);
}

#[test]
fn a_source_class_gives_way_before_its_version_and_once_hidden() {
    let mut fixture = TestDb::new();
    let (_, from) = fixture.add_kotlin(
        "package p
         class Plain
         @SinceKotlin(\"2.2\") class New
         @Deprecated(\"\", level = HIDDEN) class Hidden
         @Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"2.2\") class Going",
    );
    fixture.add_java("package p; @Deprecated @SinceKotlin(\"9.0\") class J {}");
    fixture.seal_workspace();
    for (version, expected) in [
        (KotlinVersion::V2_1, ["New", "Hidden"]),
        (KotlinVersion::V2_2, ["Hidden", "Going"]),
    ] {
        set_version(&mut fixture, version);
        let db = fixture.db();
        let given: Vec<_> = ["Plain", "New", "Hidden", "Going", "J"]
            .into_iter()
            .filter(|name| class_gives_way(db, from, source_id(db, "p", name)))
            .collect();
        assert_eq!(given, expected, "{version:?}");
    }
}

#[test]
fn a_library_class_gives_way_by_its_metadata() {
    let class = |fqn: &str, annotations: Vec<KotlinAnnotation>| {
        kotlin_stub(fqn, |info| info.annotations = annotations)
    };
    let mut library = Library::one(vec![
        class("p.Plain", vec![]),
        class(
            "p.New",
            vec![annotation(
                "kotlin.SinceKotlin",
                &[("version", text("2.2"))],
            )],
        ),
        class(
            "p.Hidden",
            vec![annotation(
                "kotlin.Deprecated",
                &[("level", level("HIDDEN"))],
            )],
        ),
        super::stub("p.Java"),
    ]);
    for (version, expected) in [
        (KotlinVersion::V2_1, &["New", "Hidden"][..]),
        (KotlinVersion::V2_2, &["Hidden"]),
    ] {
        set_version(&mut library.db, version);
        let db = library.db();
        let given: Vec<_> = ["Plain", "New", "Hidden", "Java"]
            .into_iter()
            .filter(|name| class_gives_way(db, library.kotlin, class_id(db, "p", &[name])))
            .collect();
        assert_eq!(given, expected, "{version:?}");
    }
}

#[test]
fn the_stated_hidden_version_replaces_the_declared_one() {
    let (mut fixture, source) = TestDb::single_kotlin("");
    fixture.seal_workspace();
    set_version(&mut fixture, KotlinVersion::V2_1);
    let db = fixture.db();
    let file = source.file_id(db);
    let hidden = KotlinApiAvailability {
        hidden_since: v(2, 0),
        ..KotlinApiAvailability::ALWAYS
    };
    let setter = KotlinApiAvailability {
        setter: v(2, 2),
        ..KotlinApiAvailability::ALWAYS
    };
    assert!(!gives_way(db, file, hidden, None));
    assert!(gives_way(db, file, hidden, v(2, 1)));
    assert!(!gives_way(db, file, hidden, v(2, 2)));
    assert!(
        !gives_way(db, file, setter, None),
        "a name is read, not written"
    );
}
