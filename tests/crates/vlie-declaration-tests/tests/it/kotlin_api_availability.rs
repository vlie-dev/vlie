// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin API-version availability queries.

use std::fmt::Write as _;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinAccessor, KotlinAnnotation, KotlinAnnotationValue,
    KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    KotlinType, KotlinVisibility,
};
use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub};
use vlie_core::KotlinVersion;
use vlie_declaration_index::decl_provider::kotlin_api::source_hidden_since;
use vlie_declaration_index::{
    ClassViewKey, KotlinApiAvailability, KotlinApiUseSite, SinceKotlinVersion, TypeDecl,
    source_api_availability, source_property_api_availability,
};
use vlie_item_tree::item_tree::{Annotation, AnnotationArgument, Item, Name};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::TestDb;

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

/// Whether code can read, assign and refer to the property of `availability`.
fn uses(availability: KotlinApiAvailability) -> [bool; 3] {
    [
        KotlinApiUseSite::Read,
        KotlinApiUseSite::Write,
        KotlinApiUseSite::Reference,
    ]
    .map(|site| availability.available_at(KotlinVersion::LATEST, site))
}

/// What code can do with each property of `text`.
fn uses_of_properties(text: &str) -> Vec<[bool; 3]> {
    let (mut fixture, source) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let of = |item: &Item| {
        let Item::Property(p) = item else { return None };
        let file = source.file_id(db);
        Some(uses(source_property_api_availability(
            db,
            file,
            &p.annotations,
            &p.accessors,
        )))
    };
    item_tree(db, source).items.iter().filter_map(of).collect()
}

const ALL: [bool; 3] = [true; 3];
const NONE: [bool; 3] = [false; 3];

/// The annotations that hide a property, and the uses kotlinc 2.5.0 then finds
/// unresolved: it reads the deprecation of the nearest site alone, the
/// accessor's before the property's before the whole declaration's.
const SITES: [(&str, [bool; 3]); 12] = [
    ("@Deprecated(\"\", level = HIDDEN) var p = 1", NONE),
    ("@all:Deprecated(\"\", level = HIDDEN) var p = 1", NONE),
    ("@property:Deprecated(\"\", level = HIDDEN) var p = 1", NONE),
    (
        "@get:Deprecated(\"\", level = HIDDEN) var p = 1",
        [false, true, true],
    ),
    (
        "@set:Deprecated(\"\", level = HIDDEN) var p = 1",
        [true, false, true],
    ),
    (
        "var p = 1\n@Deprecated(\"\", level = HIDDEN) get",
        [false, true, true],
    ),
    (
        "var p = 1\n@Deprecated(\"\", level = HIDDEN) set",
        [true, false, true],
    ),
    (
        "@get:Deprecated(\"\") @property:Deprecated(\"\", level = HIDDEN) var p = 1",
        [true, false, false],
    ),
    (
        "@Deprecated(\"\") @get:Deprecated(\"\", level = HIDDEN) var p = 1",
        [false, true, true],
    ),
    ("@get:Deprecated(\"\", level = ERROR) var p = 1", ALL),
    ("@field:Deprecated(\"\", level = HIDDEN) var p = 1", ALL),
    ("@Suppress(\"\") var p = 1", ALL),
];

#[test]
fn a_hidden_property_is_unavailable_to_the_uses_its_annotation_covers() {
    let mut text = "import kotlin.DeprecationLevel.*\n".to_string();
    for (property, _) in SITES {
        writeln!(text, "{property}").unwrap();
    }
    assert_eq!(
        uses_of_properties(&text),
        SITES.map(|(_, expected)| expected)
    );
}

/// Another property or a class takes the name of a property that an annotation
/// with no site, or `@all:`, hides.
#[test]
fn a_property_gives_its_name_up_when_it_is_hidden_as_a_whole() {
    for (site, gives_up) in [
        ("", true),
        ("all:", true),
        ("property:", false),
        ("get:", false),
    ] {
        let text = format!("@{site}Deprecated(\"\", level = DeprecationLevel.HIDDEN) val p = 1");
        let (fixture, source) = TestDb::single_kotlin(&text);
        let db = fixture.db();
        let Some(Item::Property(p)) = item_tree(db, source).items.first() else {
            panic!("the property of {text}");
        };
        let since = source_hidden_since(db, source.file_id(db), &p.annotations);
        assert_eq!(since.is_some(), gives_up, "{text}");
    }
}

/// An import can name the entry, its enum or another entry. kotlinc 2.5.0
/// compares the name of the entry it finds.
#[test]
fn the_level_is_read_through_the_imports_of_the_file() {
    for (imports, level, expected) in [
        (
            "import kotlin.DeprecationLevel.HIDDEN as Gone",
            "Gone",
            NONE,
        ),
        (
            "import kotlin.DeprecationLevel.HIDDEN as Gone",
            "(Gone)",
            NONE,
        ),
        ("import kotlin.DeprecationLevel.HIDDEN", "HIDDEN", NONE),
        ("import kotlin.DeprecationLevel.*", "HIDDEN", NONE),
        (
            "import kotlin.DeprecationLevel as Level",
            "Level.HIDDEN",
            NONE,
        ),
        ("", "kotlin.DeprecationLevel.HIDDEN", NONE),
        (
            "import kotlin.DeprecationLevel.ERROR as HIDDEN",
            "HIDDEN",
            ALL,
        ),
        ("import kotlin.DeprecationLevel.ERROR as Gone", "Gone", ALL),
        (
            "import kotlin.DeprecationLevel.HIDDEN as Gone",
            "DeprecationLevel.ERROR",
            ALL,
        ),
        // The name of another import says nothing of a qualified entry.
        (
            "import q.State.VISIBLE as HIDDEN",
            "DeprecationLevel.HIDDEN",
            NONE,
        ),
        // An entry of another enum is a type error, and hides by its name.
        ("import q.Own.HIDDEN as Gone", "Gone", NONE),
        ("import q.Own", "Own.HIDDEN", NONE),
    ] {
        for annotation in ["Deprecated", "kotlin.Deprecated"] {
            let text = format!("{imports}\n@{annotation}(\"\", level = {level}) var p = 1");
            assert_eq!(uses_of_properties(&text), [expected], "{text}");
        }
    }
}

/// `@DeprecatedSinceKotlin` states the version of each level, and the level
/// of `@Deprecated` counts for nothing beside it.
#[test]
fn a_versioned_deprecation_replaces_the_level() {
    for (arguments, expected) in [
        ("hiddenSince = \"2.5\"", NONE),
        ("\"1.0\", \"1.1\", \"1.2\"", NONE),
        ("hiddenSince = \"99.0\"", ALL),
        ("errorSince = \"1.0\"", ALL),
        ("hiddenSince = \"soon\"", ALL),
    ] {
        let text = format!(
            "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)
@DeprecatedSinceKotlin({arguments}) var p = 1"
        );
        assert_eq!(uses_of_properties(&text), [expected], "{text}");
    }
}

/// A class file keeps the annotations of a property and of its accessors
/// apart, and kotlinc 2.5.0 gives a compiled property the verdict it gives a
/// source one.
#[test]
fn a_compiled_property_is_hidden_as_its_source_is() {
    let deprecated = |entry: &str| KotlinAnnotation {
        class: "kotlin.Deprecated".into(),
        arguments: vec![(
            "level".into(),
            KotlinAnnotationValue::Enum {
                class: "kotlin.DeprecationLevel".into(),
                entry: entry.into(),
            },
        )],
    };
    for (property, getter, setter, expected) in [
        (Some("HIDDEN"), None, None, NONE),
        (None, Some("HIDDEN"), None, [false, true, true]),
        (None, None, Some("HIDDEN"), [true, false, true]),
        (Some("HIDDEN"), Some("WARNING"), None, [true, false, false]),
        (Some("WARNING"), Some("HIDDEN"), None, [false, true, true]),
        (Some("ERROR"), None, None, ALL),
        (None, None, None, ALL),
    ] {
        let annotations = |level: Option<&str>| level.map(deprecated).into_iter().collect();
        let accessor = |level| KotlinAccessor {
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            is_not_default: false,
            is_external: false,
            is_inline: false,
            annotations: annotations(level),
        };
        let info = KotlinProperty {
            name: "p".into(),
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers::VAR,
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Int"),
            getter: Some(accessor(getter)),
            getter_contract: None,
            setter: Some(accessor(setter)),
            setter_parameter: None,
            jvm: JvmPropertySignature::default(),
            annotations: annotations(property),
            hidden_api_since: None,
        };
        let mut stub = ClassStub::new("p.C".into());
        stub.members.push(MemberStub {
            name: "p".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: true,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(info))),
            ..Default::default()
        });
        let decl = TypeDecl::bytecode(
            Arc::new(stub),
            vlie_salsa::DeclOrigin::Bytecode,
            vlie_library_index::ClassLocation {
                jar_index: 0,
                class_path: "p/C.class".into(),
            },
        );
        let db = TestDb::new();
        assert_eq!(
            uses(decl.member_kotlin_api_availability(db.db(), 0)),
            expected,
            "{property:?} {getter:?} {setter:?}"
        );
    }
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
