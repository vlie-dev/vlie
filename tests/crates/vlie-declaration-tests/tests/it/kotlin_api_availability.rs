// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin API-version availability queries.

use smol_str::SmolStr;
use vlie_core::KotlinVersion;
use vlie_declaration_index::{
    ClassViewKey, KotlinApiAvailability, KotlinApiUseSite, SinceKotlinVersion,
    source_api_availability, source_property_api_availability,
};
use vlie_item_tree::item_tree::{Annotation, AnnotationArgument, Item, Name};
use vlie_item_tree::queries::item_tree;
use vlie_test_mocks::TestDb;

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
        vlie_declaration_index::classpath_type_id(db, "kotlin.concurrent.atomics", "AtomicInt")
            .unwrap();
    let atomic_decl = vlie_declaration_index::type_decl(db, atomic_int);
    assert_eq!(
        atomic_decl.kotlin_api_availability(db).property,
        Some(SinceKotlinVersion::new(2, 1, 0))
    );

    // `.class` file facade callable: `@SinceKotlin("2.1") fun AtomicInteger.asKotlinAtomic()`.
    let members: Vec<_> = vlie_declaration_index::classpath_package_members(
        db,
        ClassViewKey::POOL,
        "kotlin.concurrent.atomics",
        "asKotlinAtomic",
    )
    .collect();
    assert!(!members.is_empty());
    for (owner, index) in members {
        let decl = vlie_declaration_index::type_decl(db, owner);
        assert_eq!(
            decl.member_kotlin_api_availability(db, index).property,
            Some(SinceKotlinVersion::new(2, 1, 0))
        );
    }
}
