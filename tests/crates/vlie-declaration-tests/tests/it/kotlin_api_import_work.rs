// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin API-version availability resolution (`@SinceKotlin`,
//! `@WasExperimental`, hidden `@Deprecated` / `@DeprecatedSinceKotlin`, and
//! single-pass import scanning).

use std::fmt::Write as _;

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue};
use vlie_core::KotlinVersion;
use vlie_salsa::TestDb;

use vlie_declaration_index::decl_provider::kotlin_api::*;
use vlie_item_tree::Item;
use vlie_item_tree::queries::{file_header, item_tree};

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

/// The entry of a level is looked up when a `@Deprecated` has one, in the
/// imports its name has already read or in a single scan of them.
#[test]
fn a_level_reads_the_imports_of_its_file_once_and_only_when_it_is_there() {
    for (annotations, scans) in [
        ("@kotlin.Deprecated(\"\")", 0),
        ("@kotlin.Suppress(\"\")", 0),
        ("@kotlin.Deprecated(\"\", level = Gone)", 1),
        ("@Deprecated(\"\", level = Gone)", 1),
        (
            "@get:Deprecated(\"\", level = Gone) @set:Deprecated(\"\", level = Gone)",
            1,
        ),
    ] {
        let text = format!(
            "import dep.a.A\nimport dep.b.*\nimport kotlin.DeprecationLevel.HIDDEN as Gone
{annotations} var value: Int = 1\n"
        );
        let (mut fixture, source) = TestDb::single_kotlin(&text);
        fixture.seal_workspace();
        let db = fixture.db();
        let Some(Item::Property(prop)) = item_tree(db, source).items.first() else {
            panic!("the property of {text}");
        };
        reset_import_visits();
        source_property_api_availability(
            db,
            source.file_id(db),
            &prop.annotations,
            &prop.accessors,
        );
        assert_eq!(import_visits(), 3 * scans, "{annotations}");
    }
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
