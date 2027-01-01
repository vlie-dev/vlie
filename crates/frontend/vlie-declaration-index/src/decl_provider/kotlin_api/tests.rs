// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin API-version availability resolution (`@SinceKotlin`,
//! `@WasExperimental`, hidden `@Deprecated` / `@DeprecatedSinceKotlin`, and
//! single-pass import scanning).

use std::fmt::Write as _;

use smol_str::SmolStr;
use vlie_core::KotlinVersion;
use vlie_salsa::TestDb;
use vlie_binary_declarations::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue};

use super::*;

fn src_ann(
    qualifier: Option<&[&str]>,
    name: &str,
    use_site: Option<&str>,
    version: Option<&str>,
) -> Annotation {
    Annotation {
        name: Name::new(name),
        qualifier: qualifier.map(|q| q.iter().copied().map(Name::new).collect()),
        arguments: version
            .map(|v| {
                vec![AnnotationArgument {
                    name: None,
                    class_literal: None,
                    enum_constant: None,
                    boolean: None,
                    number: None,
                    string_value: Some(SmolStr::new(v)),
                    elements: None,
                    annotation: None,
                }]
            })
            .unwrap_or_default()
            .into_boxed_slice(),
        use_site: use_site.map(Name::new),
    }
}

#[test]
fn source_since_kotlin_honors_qualifiers_use_sites_patch_and_was_experimental() {
    let (fixture, source) = TestDb::single_kotlin("");
    let db = fixture.db();
    let file = source.file_id(db);
    let plain =
        source_api_availability(db, file, &[src_ann(None, "SinceKotlin", None, Some("2.1"))]);
    assert_eq!(plain.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert!(!plain.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
    assert!(plain.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

    // Patch version 2.0.20 is newer than API 2.0, available at 2.1.
    let patched = source_api_availability(
        db,
        file,
        &[src_ann(None, "SinceKotlin", None, Some("2.0.20"))],
    );
    assert_eq!(patched.property, Some(SinceKotlinVersion::new(2, 0, 20)));
    assert!(!patched.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
    assert!(patched.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

    let qualified = source_api_availability(
        db,
        file,
        &[src_ann(Some(&["kotlin"]), "SinceKotlin", None, Some("2.2"))],
    );
    assert_eq!(qualified.property, Some(SinceKotlinVersion::new(2, 2, 0)));

    let foreign = source_api_availability(
        db,
        file,
        &[src_ann(
            Some(&["com", "example"]),
            "SinceKotlin",
            None,
            Some("2.3"),
        )],
    );
    assert_eq!(foreign, KotlinApiAvailability::ALWAYS);

    let was_exp = source_api_availability(
        db,
        file,
        &[
            src_ann(None, "SinceKotlin", None, Some("2.2")),
            src_ann(None, "WasExperimental", None, None),
        ],
    );
    assert_eq!(was_exp, KotlinApiAvailability::ALWAYS);

    // `@set:SinceKotlin("2.1")` blocks Write only; Read and Reference stay available.
    let setter_only = source_property_api_availability(
        db,
        file,
        &[src_ann(None, "SinceKotlin", Some("set"), Some("2.1"))],
        &[],
    );
    assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
    assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
    assert!(!setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
    assert!(setter_only.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Write));

    // `@get:SinceKotlin("2.1")` blocks Read only; Write and Reference stay available.
    let getter_only = source_property_api_availability(
        db,
        file,
        &[src_ann(None, "SinceKotlin", Some("get"), Some("2.1"))],
        &[],
    );
    assert!(!getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
    assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
    assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
}

#[test]
fn annotation_facts_gate_properties_and_preserve_experimental_apis() {
    let (fixture, source) = TestDb::single_kotlin(
        r#"
        import kotlin.Deprecated as Old
        @kotlin.Deprecated("old", level = DeprecationLevel.HIDDEN)
        val hidden: Long = 1L
        @Old("old", level = DeprecationLevel.HIDDEN)
        val hiddenByAlias: Long = 1L
        @Deprecated("old", level = DeprecationLevel.ERROR)
        val deprecated: Long = 1L
        @kotlin.SinceKotlin("2.1")
        val future: Long = 1L
        @kotlin.SinceKotlin("2.1")
        @kotlin.WasExperimental(Marker::class)
        val experimental: Long = 1L
    "#,
    );
    let db = fixture.db();
    let file = source.file_id(db);
    let actual: Vec<_> = item_tree(db, source)
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Property(property) => Some(property),
            _ => None,
        })
        .map(|property| {
            source_property_api_availability(db, file, &property.annotations, &property.accessors)
                .available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference)
        })
        .collect();
    assert_eq!(actual, [false, false, true, false, true]);
}

#[test]
fn an_annotation_class_of_the_file_hides_nothing() {
    let (mut fixture, source) = TestDb::single_kotlin(
        r#"
        package p
        annotation class Deprecated(val message: String, val level: DeprecationLevel)
        @Deprecated("old", level = DeprecationLevel.HIDDEN)
        val kept: Long = 1L
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let Some(Item::Property(kept)) = item_tree(db, source).items.last() else {
        panic!("the property `kept`");
    };
    assert_eq!(
        source_property_api_availability(
            db,
            source.file_id(db),
            &kept.annotations,
            &kept.accessors,
        ),
        KotlinApiAvailability::ALWAYS
    );
}

#[test]
fn binary_since_kotlin_combines_annotations_and_hidden_version_requirements() {
    let ann = KotlinAnnotation {
        class: SmolStr::new("kotlin.SinceKotlin"),
        arguments: vec![(
            SmolStr::new("version"),
            KotlinAnnotationValue::String(SmolStr::new("2.0.20")),
        )],
    };
    let avail = binary_api_availability(std::slice::from_ref(&ann), None);
    assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 0, 20)));
    assert!(!avail.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
    assert!(avail.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

    let with_req = binary_api_availability(std::slice::from_ref(&ann), Some((2, 4, 1)));
    assert_eq!(with_req.property, Some(SinceKotlinVersion::new(2, 4, 1)));

    let was_exp = binary_api_availability(
        &[
            ann,
            KotlinAnnotation {
                class: SmolStr::new("kotlin.WasExperimental"),
                arguments: Vec::new(),
            },
        ],
        None,
    );
    assert_eq!(was_exp.property, None);
}

#[test]
fn stdlib_builtins_and_classfile_declarations_expose_api_availability() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        if std::env::var_os("CI").is_some() {
            panic!("CI must provide kotlin-stdlib");
        }
        return;
    };
    let mut fixture = TestDb::new();
    let pool = vlie_salsa::ClasspathInput::new(
        fixture.db_mut(),
        std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])]),
    );
    fixture.db_mut().set_classpath(pool);
    fixture.seal_workspace();
    let db = fixture.db();

    // `.kotlin_builtins` class declaration: `@SinceKotlin("2.1") class AtomicInt`.
    let atomic_int =
        crate::classpath_type_id(db, "kotlin.concurrent.atomics", "AtomicInt").unwrap();
    let atomic_decl = crate::type_decl(db, atomic_int);
    assert_eq!(
        atomic_decl.kotlin_api_availability(db).property,
        Some(SinceKotlinVersion::new(2, 1, 0))
    );

    // `.class` file facade callable: `@SinceKotlin("2.1") fun AtomicInteger.asKotlinAtomic()`.
    let members: Vec<_> = crate::classpath_package_members(
        db,
        ClassViewKey::POOL,
        "kotlin.concurrent.atomics",
        "asKotlinAtomic",
    )
    .collect();
    assert!(!members.is_empty());
    for (owner, index) in members {
        let decl = crate::type_decl(db, owner);
        assert_eq!(
            decl.member_kotlin_api_availability(db, index).property,
            Some(SinceKotlinVersion::new(2, 1, 0))
        );
    }
}

#[test]
fn import_list_is_scanned_exactly_once_for_many_annotations_and_zero_for_qualified() {
    let mut src = String::from("package p\n");
    for i in 0..40 {
        let _ = writeln!(src, "import dep.pkg{i}.Type{i}");
    }
    src.push_str("import dep.star1.*\nimport dep.star2.*\n");
    src.push_str("import kotlin.SinceKotlin as Since\n");
    for i in 0..32 {
        let _ = writeln!(src, "@Ann{i}");
    }
    src.push_str("@Since(\"2.1\")\n@get:Since(\"2.2\")\n@set:Since(\"2.3\")\nvar value: Int = 1\n");

    let (mut fixture, source) = TestDb::single_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let file = source.file_id(db);
    let import_count = file_header(db, source).imports.len();
    assert_eq!(import_count, 43);
    let Some(Item::Property(prop)) = item_tree(db, source).items.first() else {
        panic!("expected top-level property");
    };

    reset_import_visits();
    let avail = source_property_api_availability(db, file, &prop.annotations, &prop.accessors);
    assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(avail.getter, Some(SinceKotlinVersion::new(2, 2, 0)));
    assert_eq!(avail.setter, Some(SinceKotlinVersion::new(2, 3, 0)));
    assert_eq!(
        import_visits(),
        import_count,
        "each import in header.imports must be visited exactly once"
    );

    // Qualified-only annotations never touch header.imports at all.
    let (mut q_fixture, q_source) = TestDb::single_kotlin(
        "package p\nimport dep.a.A\nimport dep.b.*\n@kotlin.SinceKotlin(\"2.1\")\nval q: Int = 1\n",
    );
    q_fixture.seal_workspace();
    let q_db = q_fixture.db();
    let q_file = q_source.file_id(q_db);
    let Some(Item::Property(q_prop)) = item_tree(q_db, q_source).items.first() else {
        panic!("expected qualified property");
    };
    reset_import_visits();
    let q_avail =
        source_property_api_availability(q_db, q_file, &q_prop.annotations, &q_prop.accessors);
    assert_eq!(q_avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(import_visits(), 0);
}

#[test]
fn first_import_wins_and_star_import_shadowing_respects_single_scan() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package shadow\nannotation class SinceKotlin(val version: String)\n");
    let (shadowed_src, shadowed_file) = fixture.add_kotlin(
        "package use1\nimport shadow.*\n@SinceKotlin(\"2.1\")\n@get:SinceKotlin(\"2.2\")\nval x: Int = 1\n",
    );
    let (first_wins_src, first_wins_file) = fixture.add_kotlin(
        "package use2\nimport shadow.SinceKotlin\nimport kotlin.SinceKotlin\n@SinceKotlin(\"2.1\")\nval y: Int = 1\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let Some(Item::Property(x)) = item_tree(db, shadowed_src).items.first() else {
        panic!("expected x");
    };
    reset_import_visits();
    assert_eq!(
        source_property_api_availability(db, shadowed_file, &x.annotations, &x.accessors),
        KotlinApiAvailability::ALWAYS
    );
    assert_eq!(import_visits(), file_header(db, shadowed_src).imports.len());

    let Some(Item::Property(y)) = item_tree(db, first_wins_src).items.first() else {
        panic!("expected y");
    };
    reset_import_visits();
    assert_eq!(
        source_property_api_availability(db, first_wins_file, &y.annotations, &y.accessors),
        KotlinApiAvailability::ALWAYS
    );
    assert_eq!(
        import_visits(),
        file_header(db, first_wins_src).imports.len()
    );
}
