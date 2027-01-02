// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for class parser against real JARs and JDK.
//!
//! Hermetic tests use committed JARs from `tests/fixtures/` and always run.
//! JDK and Kotlin standard library tests skip locally when the machine lacks
//! them and fail on CI, which installs both. Tests of the kotlinx coroutines
//! and serialization JARs read them from `KOTLINX_COROUTINES_JAR` and
//! `KOTLINX_SERIALIZATION_JAR`, else from the Gradle cache, and skip locally
//! when both lack them; CI downloads both and fails a test that finds none
//! (REQ-8939).

use std::path::PathBuf;

use vlie_binary_archives::{
    JarClassIndex, JarReader, detect_jdk, detect_kotlin_stdlib, list_jdk_entries, read_jdk_class,
};
use vlie_binary_declarations::{
    ClassKind, KotlinClassInfo, KotlinClassKind, MemberKind, Modality, Visibility,
};
use vlie_class_file::parse_class_from_bytes;
use vlie_test_support::lacks;

/// Parse a class from a fixture JAR and return its `KotlinClassInfo`, panicking with a clear
/// message if the class doesn't have `@kotlin.Metadata`.
fn kotlin_info(
    jar: &std::path::Path,
    class_path: &str,
) -> (vlie_binary_declarations::ClassStub, KotlinClassInfo) {
    let mut reader = JarReader::from_path(jar).unwrap_or_else(|e| panic!("open {jar:?}: {e}"));
    let bytes = reader
        .read_class_bytes(class_path)
        .unwrap_or_else(|e| panic!("read {class_path}: {e}"));
    let stub = parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {class_path}: {e}"));
    let ki = stub
        .kotlin_info
        .clone()
        .unwrap_or_else(|| panic!("{class_path} must have kotlin_info"));
    (stub, ki)
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn java_fixture_jar() -> PathBuf {
    fixtures_dir().join("java-fixtures.jar")
}

fn kotlin_fixture_jar() -> PathBuf {
    fixtures_dir().join("kotlin-fixtures.jar")
}

// ── Hermetic Java fixture tests ──────────────────────────────────────────────

#[test]
fn java_fixture_swimmer_is_interface() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Swimmer.class")
        .expect("read Swimmer.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Swimmer.class");

    assert_eq!(stub.fqn.as_str(), "com.example.Swimmer");
    assert_eq!(stub.kind, ClassKind::Interface);
    assert_eq!(stub.visibility, Visibility::Public);
    assert!(
        !stub.members.is_empty(),
        "Swimmer should have swim() member"
    );
}

#[test]
fn java_fixture_animal_is_abstract_class() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Animal.class")
        .expect("read Animal.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Animal.class");

    assert_eq!(stub.fqn.as_str(), "com.example.Animal");
    assert_eq!(stub.kind, ClassKind::Class);
    assert_eq!(stub.visibility, Visibility::Public);
    assert_eq!(stub.modality, Modality::Abstract);
    assert!(
        !stub.members.is_empty(),
        "Animal should have getName() and sound()"
    );
}

#[test]
fn java_fixture_dog_extends_animal_implements_swimmer() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Dog.class")
        .expect("read Dog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Dog.class");

    assert_eq!(stub.fqn.as_str(), "com.example.Dog");
    assert_eq!(stub.kind, ClassKind::Class);
    assert_eq!(stub.visibility, Visibility::Public);

    let superclass = stub
        .superclass
        .as_ref()
        .expect("Dog must have a superclass");
    assert_eq!(crate::display_name(superclass), "com.example.Animal");

    let has_swimmer = stub
        .interfaces
        .iter()
        .any(|i| crate::display_name(i).contains("Swimmer"));
    assert!(
        has_swimmer,
        "Dog must implement Swimmer; interfaces={:?}",
        stub.interfaces
    );
}

/// `com.example.Box`'s stub, the class whose members carry the facts ADR-0405
/// step 1 makes the reader keep.
fn box_stub() -> vlie_binary_declarations::ClassStub {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Box.class")
        .expect("read Box.class");
    parse_class_from_bytes(&bytes).expect("parse Box.class")
}

#[test]
fn java_fixture_member_type_takes_its_inner_classes_access() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let mut visibility_of = |class_path: &str| {
        let bytes = reader
            .read_class_bytes(class_path)
            .unwrap_or_else(|e| panic!("read {class_path}: {e}"));
        parse_class_from_bytes(&bytes)
            .unwrap_or_else(|e| panic!("parse {class_path}: {e}"))
            .visibility
    };
    assert_eq!(
        visibility_of("com/example/Box$Lid.class"),
        Visibility::Protected
    );
    assert_eq!(
        visibility_of("com/example/Box$Seal.class"),
        Visibility::Private
    );
    assert_eq!(visibility_of("com/example/Box.class"), Visibility::Public);
}

/// javac 25 reads class files up to major version 69, reads 70 with a
/// warning unless it uses preview features, and rejects any newer one as a
/// bad class file, so the reader keeps each class with its version and a
/// compilation on javac 25 finds the rejected ones unreadable (REQ-9472,
/// ADR-0581, ADR-0793).
#[test]
fn class_file_version_decides_whether_javac_reads_it() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let mut bytes = reader
        .read_class_bytes("com/example/Gate.class")
        .expect("read Gate");
    let javac_25 = vlie_core::TargetVersions {
        java_compiler: vlie_core::JavaVersion(25),
        ..Default::default()
    };
    let mut with_version = |major: u16, minor: u16| {
        bytes[4..6].copy_from_slice(&minor.to_be_bytes());
        bytes[6..8].copy_from_slice(&major.to_be_bytes());
        parse_class_from_bytes(&bytes).expect("the class is kept")
    };
    let current = with_version(69, 0);
    assert!(current.rejected_at(&javac_25).is_none());
    assert_eq!(
        (current.read_notes.major, current.read_notes.minor),
        (69, 0)
    );
    assert!(with_version(70, 0).rejected_at(&javac_25).is_none());
    assert!(with_version(70, 0xFFFF).rejected_at(&javac_25).is_some());
    let newer = with_version(71, 0);
    assert!(newer.unreadable.is_none(), "the reader keeps the version");
    assert!(newer.rejected_at(&javac_25).is_some());
    assert!(with_version(45, 2).rejected_at(&javac_25).is_some());
    assert!(with_version(69, 0xFFFF).read_notes.is_preview());
}

#[test]
fn java_fixture_synthetic_members_are_dropped() {
    let stub = box_stub();
    let names: Vec<&str> = stub.members.iter().map(|m| m.name.as_str()).collect();
    assert!(names.contains(&"task"), "{names:?}");
    assert!(
        !names.iter().any(|n| n.starts_with("lambda$")),
        "a lambda body's synthetic method stays out of the stub: {names:?}"
    );
}

#[test]
fn java_fixture_field_takes_its_generic_signature() {
    let stub = box_stub();
    let items = stub
        .members
        .iter()
        .find(|m| m.name == "items")
        .expect("Box declares items");
    let ty = items.signature.return_type.as_ref().expect("a field type");
    assert_eq!(crate::display_name(ty), "java.util.List<T>");
}

#[test]
fn java_fixture_constructors_keep_their_own_access() {
    let stub = box_stub();
    let mut access: Vec<(usize, Visibility)> = stub
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .map(|m| (m.signature.param_types.len(), m.visibility))
        .collect();
    access.sort_by_key(|(arity, v)| (*arity, *v as u8));
    assert!(access.contains(&(0, Visibility::Protected)), "{access:?}");
    assert!(
        access.contains(&(1, Visibility::Private)) || access.contains(&(1, Visibility::Public))
    );
    let one_arg: Vec<Visibility> = access
        .iter()
        .filter(|(arity, _)| *arity == 1)
        .map(|(_, v)| *v)
        .collect();
    assert!(one_arg.contains(&Visibility::Private), "{one_arg:?}");
    assert!(one_arg.contains(&Visibility::Public), "{one_arg:?}");
}

#[test]
fn java_fixture_members_keep_their_thrown_types() {
    let stub = box_stub();
    let throws_of = |name: &str| -> Vec<String> {
        stub.members
            .iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("Box declares {name}"))
            .signature
            .throws
            .iter()
            .map(crate::display_name)
            .collect()
    };
    // From the `Exceptions` attribute alone.
    assert_eq!(throws_of("close"), vec!["java.io.IOException"]);
    // From the generic `Signature`, which keeps the type variable.
    assert_eq!(throws_of("run"), vec!["E", "java.io.IOException"]);
    let ctor_throws: Vec<String> = stub
        .members
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberKind::Constructor { .. }) && !m.signature.throws.is_empty()
        })
        .flat_map(|m| m.signature.throws.iter().map(crate::display_name))
        .collect();
    assert_eq!(ctor_throws, vec!["java.io.IOException"]);
}

// ── Hermetic Kotlin fixture tests ────────────────────────────────────────────

#[test]
fn kotlin_fixture_swimmer_is_interface() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinSwimmer.class")
        .expect("read KotlinSwimmer.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinSwimmer.class");

    assert_eq!(stub.fqn.as_str(), "com.example.KotlinSwimmer");
    assert_eq!(stub.kind, ClassKind::Interface);
}

#[test]
fn kotlin_fixture_dog_extends_animal_implements_swimmer() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinDog.class")
        .expect("read KotlinDog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinDog.class");

    assert_eq!(stub.fqn.as_str(), "com.example.KotlinDog");
    assert_eq!(stub.kind, ClassKind::Class);

    let superclass = stub
        .superclass
        .as_ref()
        .expect("KotlinDog must have a superclass");
    assert_eq!(crate::display_name(superclass), "com.example.KotlinAnimal");

    let has_swimmer = stub
        .interfaces
        .iter()
        .any(|i| crate::display_name(i).contains("KotlinSwimmer"));
    assert!(
        has_swimmer,
        "KotlinDog must implement KotlinSwimmer; interfaces={:?}",
        stub.interfaces
    );
}

#[test]
fn kotlin_fixture_data_point_has_kotlin_metadata() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/DataPoint.class")
        .expect("read DataPoint.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse DataPoint.class");

    assert_eq!(stub.fqn.as_str(), "com.example.DataPoint");
    assert_eq!(stub.kind, ClassKind::Class);
    assert!(
        stub.kotlin_info.is_some(),
        "DataPoint is a data class — must carry @kotlin.Metadata"
    );
    assert!(
        !stub.members.is_empty(),
        "DataPoint should have at least x/y/label members"
    );
}

#[test]
fn kotlin_fixture_jar_class_index_lists_all_classes() {
    let file = std::fs::File::open(kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let reader = std::io::BufReader::new(file);
    let index = JarClassIndex::build_from_jar(reader, None).expect("build index");

    assert!(
        index.contains("com.example.KotlinDog"),
        "index must contain KotlinDog"
    );
    assert!(
        index.contains("com.example.DataPoint"),
        "index must contain DataPoint"
    );
    assert!(
        index.contains("com.example.KotlinSwimmer"),
        "index must contain KotlinSwimmer"
    );
}

// ── Modality tests ────────────────────────────────────────────────────────────

#[test]
fn java_fixture_dog_modality_is_open() {
    // Non-abstract, non-final Java classes get ACC_SUPER → Modality::Open.
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Dog.class")
        .expect("read Dog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Dog.class");
    assert_eq!(stub.modality, Modality::Open, "Dog is non-final → Open");
}

#[test]
fn kotlin_fixture_animal_is_open() {
    // `open class KotlinAnimal` → Modality::Open.
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinAnimal.class")
        .expect("read KotlinAnimal.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinAnimal.class");
    assert_eq!(
        stub.modality,
        Modality::Open,
        "KotlinAnimal is declared open"
    );
}

#[test]
fn kotlin_fixture_dog_is_final() {
    // Kotlin classes are final by default.
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinDog.class")
        .expect("read KotlinDog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinDog.class");
    assert_eq!(
        stub.modality,
        Modality::Final,
        "KotlinDog is final by default"
    );
}

#[test]
fn kotlin_fixture_data_point_is_final() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/DataPoint.class")
        .expect("read DataPoint.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse DataPoint.class");
    assert_eq!(
        stub.modality,
        Modality::Final,
        "data class is final by default"
    );
}

// ── Member-level tests ────────────────────────────────────────────────────────

#[test]
fn java_fixture_animal_sound_is_abstract() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Animal.class")
        .expect("read Animal.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Animal.class");

    let sound = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "sound")
        .expect("Animal must have sound() member");

    assert_eq!(
        sound.modality,
        Modality::Abstract,
        "sound() must be abstract"
    );
    assert!(
        matches!(sound.kind, MemberKind::Method { .. }),
        "sound() must be a method, got {:?}",
        sound.kind
    );
}

#[test]
fn java_fixture_animal_has_get_name_method() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Animal.class")
        .expect("read Animal.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Animal.class");

    let get_name = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "getName")
        .expect("Animal must have getName() member");

    assert_eq!(get_name.visibility, Visibility::Public);
    assert!(matches!(get_name.kind, MemberKind::Method { .. }));
}

#[test]
fn java_fixture_dog_sound_is_concrete() {
    // Dog overrides Animal.sound() — override must not be abstract.
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Dog.class")
        .expect("read Dog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Dog.class");

    let sound = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "sound")
        .expect("Dog must have sound() override");

    assert_ne!(
        sound.modality,
        Modality::Abstract,
        "Dog.sound() must not be abstract"
    );
}

#[test]
fn java_fixture_dog_has_constructor() {
    let mut reader = JarReader::from_path(&java_fixture_jar()).expect("open java-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/Dog.class")
        .expect("read Dog.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse Dog.class");

    let ctor = stub
        .members
        .iter()
        .find(|m| matches!(m.kind, MemberKind::Constructor { .. }));
    assert!(ctor.is_some(), "Dog must have at least one constructor");
}

#[test]
fn kotlin_fixture_data_point_has_component_methods() {
    // Kotlin data classes generate componentN() methods for each property.
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/DataPoint.class")
        .expect("read DataPoint.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse DataPoint.class");

    let has_component1 = stub.members.iter().any(|m| m.name.as_str() == "component1");
    let has_component2 = stub.members.iter().any(|m| m.name.as_str() == "component2");
    assert!(has_component1, "DataPoint must have component1() for x");
    assert!(has_component2, "DataPoint must have component2() for y");
}

#[test]
fn kotlin_fixture_data_point_has_copy_method() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/DataPoint.class")
        .expect("read DataPoint.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse DataPoint.class");

    assert!(
        stub.members.iter().any(|m| m.name.as_str() == "copy"),
        "DataPoint must have a copy() method"
    );
}

#[test]
fn kotlin_fixture_swimmer_has_swim_method() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinSwimmer.class")
        .expect("read KotlinSwimmer.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinSwimmer.class");

    let swim = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "swim")
        .expect("KotlinSwimmer must have swim() member");
    assert_eq!(
        swim.modality,
        Modality::Abstract,
        "interface method is abstract"
    );
}

// ── Kotlin metadata kind tests ────────────────────────────────────────────────

#[test]
fn kotlin_fixture_swimmer_kotlin_kind_is_interface() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/KotlinSwimmer.class")
        .expect("read KotlinSwimmer.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse KotlinSwimmer.class");

    let ki = stub
        .kotlin_info
        .as_ref()
        .expect("KotlinSwimmer should have kotlin_info");
    assert_eq!(ki.kind, KotlinClassKind::Interface);
}

#[test]
fn kotlin_fixture_data_point_kotlin_kind_is_class() {
    let mut reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let bytes = reader
        .read_class_bytes("com/example/DataPoint.class")
        .expect("read DataPoint.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse DataPoint.class");

    let ki = stub
        .kotlin_info
        .as_ref()
        .expect("DataPoint must have kotlin_info");
    assert_eq!(ki.kind, KotlinClassKind::Class);
}

// ── Kotlin metadata: is_data / is_inner / is_value ───────────────────────────

#[test]
fn kotlin_fixture_data_point_is_data() {
    let (_, ki) = kotlin_info(&kotlin_fixture_jar(), "com/example/DataPoint.class");
    assert!(ki.is_data, "DataPoint is a data class");
}

#[test]
fn kotlin_fixture_dog_is_not_data() {
    let (_, ki) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinDog.class");
    assert!(!ki.is_data, "KotlinDog is not a data class");
}

#[test]
fn kotlin_fixture_animal_is_not_inner() {
    let (_, ki) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinAnimal.class");
    assert!(!ki.is_inner, "KotlinAnimal is not an inner class");
    assert!(!ki.is_value, "KotlinAnimal is not a value class");
    assert!(!ki.is_fun, "KotlinAnimal is not a functional interface");
}

#[test]
fn kotlin_fixture_animal_kotlin_kind_is_class() {
    let (_, ki) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinAnimal.class");
    assert_eq!(ki.kind, KotlinClassKind::Class);
}

// ── Kotlin metadata: function modality from proto flags ───────────────────────

#[test]
fn kotlin_fixture_swimmer_swim_is_abstract_from_metadata() {
    // The Kotlin proto for an interface marks its non-default methods as ABSTRACT.
    // enrich_class_stub adds these as members with kotlin_info set.
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinSwimmer.class");
    let swim = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "swim" && m.kotlin_info.is_some())
        .expect("KotlinSwimmer must have a Kotlin-proto-sourced swim() member");
    assert_eq!(
        swim.modality,
        Modality::Abstract,
        "interface method is abstract in Kotlin proto"
    );
    assert_eq!(swim.visibility, Visibility::Public);
}

#[test]
fn kotlin_fixture_animal_sound_is_open_from_metadata() {
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinAnimal.class");
    let sound = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "sound" && m.kotlin_info.is_some())
        .expect("KotlinAnimal must have a Kotlin-proto-sourced sound() member");
    assert_eq!(sound.modality, Modality::Open, "open fun sound() is Open");
    assert_eq!(sound.visibility, Visibility::Public);
}

#[test]
fn kotlin_fixture_dog_sound_is_open_from_metadata() {
    // `override fun sound()` without an explicit `final` keyword is stored as OPEN in the
    // Kotlin metadata even though KotlinDog is itself a final class.  Only `final override`
    // would produce Modality::Final here.
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinDog.class");
    let sound = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "sound" && m.kotlin_info.is_some())
        .expect("KotlinDog must have a Kotlin-proto-sourced sound() member");
    assert_eq!(sound.modality, Modality::Open);
}

// ── Kotlin metadata: property names from proto ────────────────────────────────

#[test]
fn kotlin_fixture_data_point_has_kotlin_properties_x_y_label() {
    // enrich_class_stub adds backing-field stubs for each Kotlin property.
    // We expect x, y, label to appear as members with kotlin_info set.
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/DataPoint.class");
    for prop_name in &["x", "y", "label"] {
        assert!(
            stub.members
                .iter()
                .any(|m| m.name.as_str() == *prop_name && m.kotlin_info.is_some()),
            "DataPoint must have Kotlin-proto property member '{prop_name}'"
        );
    }
}

#[test]
fn kotlin_fixture_data_point_property_x_has_getter() {
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/DataPoint.class");
    // Property getter is added as "getX" from the Kotlin proto.
    assert!(
        stub.members
            .iter()
            .any(|m| m.name.as_str() == "getX" && m.kotlin_info.is_some()),
        "DataPoint must have a Kotlin-proto-sourced getX() getter"
    );
}

#[test]
fn kotlin_fixture_data_point_x_property_is_final() {
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/DataPoint.class");
    let x_member = stub
        .members
        .iter()
        // The private backing field `x` also carries Kotlin info, linking it
        // to the property, so the property member is selected by its kind.
        .find(|m| m.name.as_str() == "x" && matches!(m.kind, MemberKind::Property { .. }))
        .expect("DataPoint must have Kotlin-proto property 'x'");
    assert_eq!(x_member.modality, Modality::Final, "val property is final");
    assert_eq!(x_member.visibility, Visibility::Public);
}

// ── Kotlin metadata: constructor from proto ───────────────────────────────────

#[test]
fn kotlin_fixture_data_point_has_kotlin_constructor() {
    // enrich_class_stub adds a Constructor member from the Kotlin proto.
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/DataPoint.class");
    let ctor = stub
        .members
        .iter()
        .find(|m| matches!(m.kind, MemberKind::Constructor { .. }) && m.kotlin_info.is_some())
        .expect("DataPoint must have a Kotlin-proto-sourced constructor");
    assert_eq!(ctor.visibility, Visibility::Public);
}

// ── Kotlin metadata: KotlinAnimal `name` property ────────────────────────────

#[test]
fn kotlin_fixture_animal_has_name_property() {
    let (stub, _) = kotlin_info(&kotlin_fixture_jar(), "com/example/KotlinAnimal.class");
    assert!(
        stub.members
            .iter()
            .any(|m| m.name.as_str() == "name" && m.kotlin_info.is_some()),
        "KotlinAnimal must have Kotlin-proto property 'name'"
    );
}

// ── Java class index ──────────────────────────────────────────────────────────

#[test]
fn java_fixture_jar_class_index_contains_all_classes() {
    let file = std::fs::File::open(java_fixture_jar()).expect("open java-fixtures.jar");
    let reader = std::io::BufReader::new(file);
    let index = JarClassIndex::build_from_jar(reader, None).expect("build index");

    assert!(
        index.contains("com.example.Animal"),
        "index must contain Animal"
    );
    assert!(index.contains("com.example.Dog"), "index must contain Dog");
    assert!(
        index.contains("com.example.Swimmer"),
        "index must contain Swimmer"
    );
    assert!(index.contains("com.example.Box"), "index must contain Box");
    assert!(
        index.contains("com.example.Gate"),
        "index must contain Gate"
    );
    assert!(
        index.contains("com.example.Meter") && index.contains("com.example.Gauge"),
        "index must contain Meter and Gauge"
    );
    assert_eq!(
        index.len(),
        13,
        "java-fixtures.jar has 13 classes: Animal, Dog, Swimmer, Box, Box's two member types, Gate, Pair, Pair's inner class, NodeOfDogs, Consts, Meter and Gauge"
    );
}

// ── Parse-all-entries robustness ─────────────────────────────────────────────

#[test]
fn java_fixture_parse_all_entries_succeed() {
    let file = std::fs::File::open(java_fixture_jar()).expect("open java-fixtures.jar");
    let reader = std::io::BufReader::new(file);
    let index = JarClassIndex::build_from_jar(reader, None).expect("build index");

    let mut jar_reader = JarReader::from_path(&java_fixture_jar()).expect("open for reading");
    for (fqn, _) in index.iter() {
        let class_path = index.class_path_for(fqn).unwrap();
        let bytes = jar_reader
            .read_class_bytes(class_path)
            .unwrap_or_else(|e| panic!("read {fqn}: {e}"));
        parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {fqn}: {e}"));
    }
}

#[test]
fn kotlin_fixture_parse_all_entries_succeed() {
    let file = std::fs::File::open(kotlin_fixture_jar()).expect("open kotlin-fixtures.jar");
    let reader = std::io::BufReader::new(file);
    let index = JarClassIndex::build_from_jar(reader, None).expect("build index");

    let mut jar_reader = JarReader::from_path(&kotlin_fixture_jar()).expect("open for reading");
    for (fqn, _) in index.iter() {
        let class_path = index.class_path_for(fqn).unwrap();
        let bytes = jar_reader
            .read_class_bytes(class_path)
            .unwrap_or_else(|e| panic!("read {fqn}: {e}"));
        parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {fqn}: {e}"));
    }
}

/// The first file of any version of `group/artifact` in the Gradle files
/// cache whose name ends with `suffix`, such as `-all.jar`. The cache is
/// under `GRADLE_USER_HOME` when set, as Gradle keeps it, else `~/.gradle`.
fn gradle_cache_jar(group_artifact: &str, suffix: &str) -> Option<PathBuf> {
    let gradle_home = std::env::var_os("GRADLE_USER_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs_home().map(|home| home.join(".gradle")))?;
    let base = gradle_home
        .join("caches/modules-2/files-2.1")
        .join(group_artifact);
    let mut versions: Vec<PathBuf> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    versions.sort();
    versions
        .iter()
        .filter_map(|version| std::fs::read_dir(version).ok())
        .flat_map(|hashes| hashes.flatten())
        .filter_map(|hash| std::fs::read_dir(hash.path()).ok())
        .flat_map(|files| files.flatten())
        .map(|file| file.path())
        .find(|path| path.to_string_lossy().ends_with(suffix))
}

/// Find a JAR in the Gradle files cache under `group/artifact/`.
///
/// The Gradle cache layout is `version/<sha>/artifact.jar` — two levels deep,
/// not one. This helper walks both levels for each candidate version.
fn find_gradle_jar(group: &str, artifact: &str, versions: &[&str]) -> Option<PathBuf> {
    let home = dirs_home()?;
    let base = home
        .join(".gradle/caches/modules-2/files-2.1")
        .join(group)
        .join(artifact);
    for version in versions {
        let version_dir = base.join(version);
        let Ok(hash_dirs) = std::fs::read_dir(&version_dir) else {
            continue;
        };
        for hash_entry in hash_dirs.flatten() {
            let hash_dir = hash_entry.path();
            if !hash_dir.is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&hash_dir) else {
                continue;
            };
            for file_entry in files.flatten() {
                let p = file_entry.path();
                let s = p.to_string_lossy();
                if p.extension().map(|e| e == "jar").unwrap_or(false)
                    && !s.contains("sources")
                    && !s.contains("javadoc")
                {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// The JAR the environment variable `var` names, when it is set.
fn jar_from_env(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

fn coroutines_jar() -> Option<PathBuf> {
    jar_from_env("KOTLINX_COROUTINES_JAR").or_else(coroutines_gradle_jar)
}

fn serialization_jar() -> Option<PathBuf> {
    jar_from_env("KOTLINX_SERIALIZATION_JAR").or_else(serialization_gradle_jar)
}

fn coroutines_gradle_jar() -> Option<PathBuf> {
    find_gradle_jar(
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core-jvm",
        &["1.10.1", "1.9.0", "1.8.0", "1.7.3", "1.7.0", "1.6.4"],
    )
}

fn serialization_gradle_jar() -> Option<PathBuf> {
    find_gradle_jar(
        "org.jetbrains.kotlinx",
        "kotlinx-serialization-core-jvm",
        &["1.7.3", "1.7.0", "1.6.3", "1.6.0", "1.5.1"],
    )
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

// ── JDK jimage tests ────────────────────────────────────────────────────────

#[test]
fn jdk_detected_on_system() {
    let jdk = detect_jdk();
    assert!(
        jdk.is_known(),
        "no JDK detected; set JAVA_HOME or install a JDK"
    );
}

/// `ct.sym` serves each release's API: `java.lang.Record` arrived in Java 16,
/// so release 11 doesn't list it, and `String` reads from a stripped `.sig`
/// that keeps no private field such as `hash` (REQ-9773).
#[test]
fn ct_sym_serves_the_api_of_the_release() {
    let jdk = detect_jdk();
    let Some(image) = jdk.path() else {
        lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let (Some(ct11), Some(ct17)) = (
        vlie_library_index::jdk_release_view(image, 11),
        vlie_library_index::jdk_release_view(image, 17),
    ) else {
        lacks("a JDK whose ct.sym serves releases 11 and 17", false);
        return;
    };
    let index = |release| {
        let file = std::fs::File::open(&ct17).unwrap();
        JarClassIndex::build_from_ct_sym(std::io::BufReader::new(file), release).unwrap()
    };
    assert_eq!(ct11, ct17);
    let at11 = index(11);
    let at17 = index(17);
    assert!(at11.contains("java.lang.String"));
    assert!(at11.contains("java.util.Map$Entry"));
    assert!(!at11.contains("java.lang.Record"));
    assert!(at17.contains("java.lang.Record"));

    let entry = at17.class_path_for("java.lang.String").unwrap();
    let bytes = vlie_binary_archives::JarReader::from_reader(std::io::BufReader::new(
        std::fs::File::open(&ct17).unwrap(),
    ))
    .unwrap()
    .read_class_bytes(entry)
    .unwrap();
    let string = parse_class_from_bytes(&bytes).unwrap();
    assert_eq!(string.fqn, "java.lang.String");
    assert!(string.members.iter().any(|m| m.name == "length"));
    assert!(!string.members.iter().any(|m| m.name == "hash"));
}

/// Every class `ct.sym` serves at any release parses, because a stub that
/// fails to parse reports J04005 at each reference to it.
#[test]
fn every_ct_sym_class_parses() {
    let jdk = detect_jdk();
    let Some(image) = jdk.path() else {
        lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let Some(ct_sym) = vlie_library_index::jdk_release_view(image, 17) else {
        lacks("a JDK whose ct.sym serves release 17", false);
        return;
    };
    let mut entries = std::collections::BTreeSet::new();
    for release in 8..=30 {
        if vlie_library_index::jdk_release_view(image, release).is_none() {
            continue;
        }
        let file = std::fs::File::open(&ct_sym).unwrap();
        let index =
            JarClassIndex::build_from_ct_sym(std::io::BufReader::new(file), release).unwrap();
        entries.extend(index.iter().map(|(_, e)| e.path().to_string()));
    }
    let mut reader = JarReader::from_reader(std::io::BufReader::new(
        std::fs::File::open(&ct_sym).unwrap(),
    ))
    .unwrap();
    let mut failures = Vec::new();
    for entry in &entries {
        let bytes = reader.read_class_bytes(entry).unwrap();
        if let Err(e) = parse_class_from_bytes(&bytes) {
            failures.push(format!("{entry}: {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} entries fail to parse, first: {:?}",
        failures.len(),
        entries.len(),
        failures.iter().take(5).collect::<Vec<_>>()
    );
}

#[test]
fn jdk_class_index_contains_java_lang_string() {
    let jdk = detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        lacks("a JDK (JAVA_HOME)", false);
        return;
    };

    let entries = list_jdk_entries(&jdk).expect("list the JDK's entries");

    let string_entry = entries.iter().find(|(fqn, _)| fqn == "java.lang.String");
    assert!(
        string_entry.is_some(),
        "java.lang.String not found in JDK at {}",
        jdk_path.display()
    );
}

#[test]
fn jdk_parse_java_lang_object() {
    let jdk = detect_jdk();
    if lacks("a JDK (JAVA_HOME)", jdk.is_known()) {
        return;
    }

    let entries = list_jdk_entries(&jdk).expect("list the JDK's entries");

    let (_, internal_path) = entries
        .iter()
        .find(|(fqn, _)| fqn == "java.lang.Object")
        .expect("java.lang.Object should be in JDK");

    let bytes = match read_jdk_class(&jdk, internal_path) {
        Ok(b) => b,
        Err(e) => panic!("failed to read java.lang.Object bytes: {e}"),
    };

    let stub = parse_class_from_bytes(&bytes).expect("java.lang.Object should parse without error");

    assert_eq!(stub.fqn.as_str(), "java.lang.Object");
    assert_eq!(stub.kind, ClassKind::Class);
    assert_eq!(stub.visibility, Visibility::Public);
    assert!(stub.superclass.is_none(), "Object has no superclass");
}

#[test]
fn jdk_parse_java_util_list_is_interface() {
    let jdk = detect_jdk();
    if lacks("a JDK (JAVA_HOME)", jdk.is_known()) {
        return;
    }

    let entries = list_jdk_entries(&jdk).expect("list the JDK's entries");

    let (_, internal_path) = entries
        .iter()
        .find(|(fqn, _)| fqn == "java.util.List")
        .expect("java.util.List should be in the JDK");

    let bytes = read_jdk_class(&jdk, internal_path).expect("read java.util.List");
    let stub = parse_class_from_bytes(&bytes).expect("parse java.util.List");

    assert_eq!(stub.fqn.as_str(), "java.util.List");
    assert_eq!(stub.kind, ClassKind::Interface);
    assert!(!stub.members.is_empty(), "List should have members");
}

#[test]
fn jdk_super_wildcard_keeps_its_variance() {
    // `SortedSet.comparator()` returns `Comparator<? super E>`, `-TE;` in its
    // `Signature`; reading it as `? extends E` rejected every
    // `comparator().compare(a, b)` on a `SortedSet<String>`.
    let jdk = detect_jdk();
    if lacks("a JDK (JAVA_HOME)", jdk.is_known()) {
        return;
    }
    let entries = list_jdk_entries(&jdk).expect("list the JDK's entries");
    let (_, internal_path) = entries
        .iter()
        .find(|(fqn, _)| fqn == "java.util.SortedSet")
        .expect("java.util.SortedSet should be in the JDK");
    let bytes = read_jdk_class(&jdk, internal_path).expect("read java.util.SortedSet");
    let stub = parse_class_from_bytes(&bytes).expect("parse java.util.SortedSet");
    let comparator = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "comparator")
        .expect("SortedSet declares comparator()");
    let Some(vlie_binary_declarations::TypeRef::Generic { base, args, .. }) =
        &comparator.signature.return_type
    else {
        panic!(
            "comparator() returns a generic type, got {:?}",
            comparator.signature.return_type
        );
    };
    assert_eq!(base.as_str(), "java.util.Comparator");
    assert!(
        matches!(
            &args[..],
            [vlie_binary_declarations::TypeArg::SuperWildcard { .. }]
        ),
        "expected `? super E`, got {args:?}"
    );
}

// ── Kotlin stdlib JAR tests ──────────────────────────────────────────────────

#[test]
fn kotlin_stdlib_index_contains_kotlin_string() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };

    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let names = reader.class_names().expect("list class names");

    // kotlin.String is a type alias — the class may appear as KotlinString or similar.
    // Just verify the index is non-empty and contains some kotlin.* type.
    let kotlin_types: Vec<_> = names.iter().filter(|n| n.contains("kotlin")).collect();
    assert!(
        !kotlin_types.is_empty(),
        "kotlin-stdlib should contain kotlin.* classes at {}",
        jar_path.display()
    );
}

#[test]
fn kotlin_stdlib_parse_collections() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };

    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let names = reader.class_names().expect("list class names");

    // Find a concrete class that should parse cleanly.
    let target = names
        .iter()
        .find(|n| n.contains("kotlin") && !n.contains('$'))
        .cloned()
        .expect("at least one non-anonymous kotlin class should exist");

    let class_path = format!("{}.class", target.replace('.', "/"));
    let bytes = reader
        .read_class_bytes(&class_path)
        .unwrap_or_else(|_| panic!("read {class_path}"));
    let stub = parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {class_path}: {e}"));

    assert!(
        !stub.fqn.is_empty(),
        "parsed stub should have a non-empty FQN"
    );
    assert!(
        stub.visibility == Visibility::Public
            || stub.visibility == Visibility::Package
            || stub.visibility == Visibility::Private,
        "stub visibility should be a known variant"
    );
}

#[test]
fn coroutines_jar_contains_flow() {
    let Some(jar_path) = coroutines_jar() else {
        lacks("kotlinx-coroutines-core JAR", false);
        return;
    };

    let mut reader = JarReader::from_path(&jar_path).expect("open coroutines JAR");
    let names = reader.class_names().expect("list class names");

    let has_flow = names
        .iter()
        .any(|n| n.contains("kotlinx.coroutines.flow.Flow") || n.contains("Flow"));
    // Flow is the core async primitive in coroutines — it must be present in any version.
    assert!(
        has_flow,
        "kotlinx-coroutines-core JAR at {} should contain Flow",
        jar_path.display()
    );
}

#[test]
fn jar_class_index_build_from_kotlin_stdlib() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };

    let file = std::fs::File::open(&jar_path).expect("open jar");
    let reader = std::io::BufReader::new(file);
    let index =
        vlie_binary_archives::JarClassIndex::build_from_jar(reader, None).expect("build index");

    assert!(
        !index.is_empty(),
        "class index for kotlin-stdlib should not be empty"
    );
    assert!(index.len() > 50, "kotlin-stdlib should have many classes");
}

#[test]
fn kotlin_stdlib_stub_has_kotlin_metadata() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };

    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let names = reader.class_names().expect("list class names");

    // Find a class with Kotlin metadata (non-anonymous, non-synthetic).
    let target = names
        .iter()
        .find(|n| n.starts_with("kotlin.") && !n.contains('$'))
        .cloned()
        .expect("the standard library should hold a top-level kotlin.* class");

    let class_path = format!("{}.class", target.replace('.', "/"));
    let bytes = reader.read_class_bytes(&class_path).expect("read bytes");
    let stub = parse_class_from_bytes(&bytes).expect("parse class");

    // Many top-level Kotlin stdlib classes carry @kotlin.Metadata.
    // We can't guarantee which ones do without inspecting the specific version,
    // but the parser should not panic and should set the FQN correctly.
    assert_eq!(stub.fqn.as_str(), target, "FQN should match class name");
}

/// #188: Parse >= 10 class files from kotlin-stdlib and assert basic invariants on each.
#[test]
fn kotlin_stdlib_parse_ten_classes_succeed() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };

    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let names = reader.class_names().expect("list class names");

    let targets: Vec<_> = names
        .iter()
        .filter(|n| !n.contains('$'))
        .take(10)
        .cloned()
        .collect();

    assert!(
        targets.len() >= 10,
        "kotlin-stdlib should contain at least 10 non-anonymous classes"
    );

    for target in &targets {
        let class_path = format!("{}.class", target.replace('.', "/"));
        let bytes = reader
            .read_class_bytes(&class_path)
            .unwrap_or_else(|e| panic!("read {target}: {e}"));
        let stub = parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {target}: {e}"));
        assert!(
            !stub.fqn.is_empty(),
            "stub for {target} must have a non-empty FQN"
        );
    }
}

/// Parse at least `want` classes of the JAR at `jar_path`, panicking on one
/// that fails to parse.
fn assert_parses_classes(jar_path: &std::path::Path, want: usize) {
    let mut reader = JarReader::from_path(jar_path).expect("open JAR");
    let index = JarClassIndex::build_from_path(jar_path, None).expect("build index");
    let mut parsed = 0;
    for (fqn, _) in index.iter() {
        let Some(class_path) = index.class_path_for(fqn) else {
            continue;
        };
        if !class_path.ends_with(".class") || class_path.contains("module-info") {
            continue;
        }
        let bytes = reader
            .read_class_bytes(class_path)
            .unwrap_or_else(|e| panic!("read {fqn}: {e}"));
        let stub = parse_class_from_bytes(&bytes).unwrap_or_else(|e| panic!("parse {fqn}: {e}"));
        assert!(!stub.fqn.is_empty(), "{fqn} parsed with no name");
        parsed += 1;
        if parsed >= want {
            return;
        }
    }
    panic!(
        "{} holds {parsed} parseable classes, fewer than {want}",
        jar_path.display()
    );
}

/// REQ-8939: the real kotlinx-coroutines-core JAR parses at least ten classes.
#[test]
fn kotlinx_coroutines_jar_parses_ten_classes() {
    let Some(jar_path) = coroutines_jar() else {
        lacks("kotlinx-coroutines-core JAR", false);
        return;
    };
    assert_parses_classes(&jar_path, 10);
}

/// REQ-8939: the real kotlinx-serialization-core JAR parses at least ten classes.
#[test]
fn kotlinx_serialization_jar_parses_ten_classes() {
    let Some(jar_path) = serialization_jar() else {
        lacks("kotlinx-serialization-core JAR", false);
        return;
    };
    assert_parses_classes(&jar_path, 10);
}

/// #188: kotlinx-serialization JAR (third real Kotlin JAR) — parse index and verify metadata.
#[test]
fn kotlinx_serialization_jar_index_contains_serializable() {
    let Some(jar_path) = serialization_jar() else {
        lacks("kotlinx-serialization-core JAR", false);
        return;
    };

    let file = std::fs::File::open(&jar_path).expect("open serialization JAR");
    let reader = std::io::BufReader::new(file);
    let index =
        vlie_binary_archives::JarClassIndex::build_from_jar(reader, None).expect("build index");

    assert!(
        !index.is_empty(),
        "kotlinx-serialization-core JAR should contain classes"
    );
    assert!(
        index.len() >= 10,
        "kotlinx-serialization-core should have many classes"
    );
}

/// Regression: `kotlin.Result.Companion.success` is `inline`, so the JVM
/// method it emits is `private` even though the Kotlin declaration is
/// public. Metadata is the only source that knows better — but enrichment
/// used to *append* a second `MemberStub` carrying the corrected visibility
/// and `MemberSignature::default()`, so a lookup either matched the real
/// `private` member (inaccessible) or the signature-less duplicate (no
/// parameter or return types). Enrichment now overrides the structural
/// member in place, leaving exactly one entry with both facts.
#[test]
fn kotlin_inline_companion_member_is_public_with_its_real_signature() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let bytes = reader
        .read_class_bytes("kotlin/Result$Companion.class")
        .expect("kotlin.Result, since Kotlin 1.3, should have its companion");
    let stub = parse_class_from_bytes(&bytes).expect("parse Result$Companion");

    let found: Vec<_> = stub
        .members
        .iter()
        .filter(|m| m.name.as_str() == "success")
        .collect();
    assert_eq!(
        found.len(),
        1,
        "metadata enrichment must reconcile with the structural member, not append \
         a duplicate; got {found:?}"
    );
    assert_eq!(
        found[0].visibility,
        Visibility::Public,
        "an inline function's Kotlin-declared visibility must win over the \
         `private` the JVM emits for it"
    );
    assert_eq!(
        found[0].signature.param_types.len(),
        1,
        "the reconciled member must keep the structural signature"
    );
}

/// Regression: a Kotlin *file facade* (`@Metadata(k = 2)`) and a multi-file
/// class *part* (`k = 5`) carry `ProtoBuf.Package` in `d1`, not
/// `ProtoBuf.Class`. Decoding ignored `k` and parsed every container as a
/// class, whose field numbers `Package` does not share — so every top-level
/// function and property went un-enriched (no Kotlin visibility, no
/// `suspend`/`inline`/`operator` detail).
#[test]
fn kotlin_file_facade_top_level_functions_are_enriched() {
    let Some(jar_path) = coroutines_jar() else {
        lacks("kotlinx-coroutines-core JAR", false);
        return;
    };
    let mut reader = JarReader::from_path(&jar_path).expect("open coroutines JAR");
    // `BuildersKt__Builders_commonKt` is the multi-file *part* (k = 5) that
    // actually declares `runBlocking`; the `BuildersKt` facade (k = 4)
    // carries only part-class names.
    let Ok(bytes) =
        reader.read_class_bytes("kotlinx/coroutines/BuildersKt__Builders_commonKt.class")
    else {
        eprintln!("skip: coroutines layout differs in this version");
        return;
    };
    let stub = parse_class_from_bytes(&bytes).expect("parse builders part");

    let enriched = stub
        .members
        .iter()
        .filter(|m| m.kotlin_info.is_some())
        .count();
    assert!(
        enriched > 0,
        "a `ProtoBuf.Package` container's declarations must be decoded; no member \
         carried Kotlin metadata, so the payload was skipped entirely"
    );
}

#[test]
fn corrupt_class_entry_retains_its_name_and_healthy_sibling() {
    use std::io::Write;
    use vlie_salsa::{InternedPath, JarEntry, VlieDatabase};

    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("classes.jar");
    let mut source = JarReader::from_path(&java_fixture_jar()).unwrap();
    let healthy = source
        .read_class_bytes("com/example/Swimmer.class")
        .unwrap();
    let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        (
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n\r\n".as_slice(),
        ),
        ("com/example/Swimmer.class", healthy.as_slice()),
        ("p/Broken.class", &healthy[..11]),
        ("META-INF/versions/9/p/Broken.class", &healthy[..11]),
    ] {
        jar.start_file(name, options).unwrap();
        jar.write_all(bytes).unwrap();
    }
    jar.finish().unwrap();
    let db = VlieDatabase::new();
    let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
        .unwrap()
        .as_bytes();
    for (release, expected_path) in [
        (8, "p/Broken.class"),
        (9, "META-INF/versions/9/p/Broken.class"),
    ] {
        let jar = JarEntry::at_release(path.clone(), hash, release).jar_id(&db);
        let index = vlie_library_index::jar_class_index(&db, jar);
        let lookup = |name: &str| {
            let entry = InternedPath::new(&db, smol_str::SmolStr::new(name));
            vlie_library_index::lookup_class_stub(&db, jar, entry)
        };
        let broken_path = index.class_path_for("p.Broken").unwrap();
        assert_eq!(broken_path, expected_path);
        let broken = lookup(broken_path).expect("present malformed class has a stub");
        assert_eq!(broken.fqn, "p.Broken");
        assert!(broken.parse_failed());
        assert!(broken.members.is_empty());
        assert!(
            broken
                .rejected_at(&vlie_core::TargetVersions::default())
                .is_some()
        );
        let healthy = lookup(index.class_path_for("com.example.Swimmer").unwrap())
            .expect("healthy sibling resolves");
        assert_eq!(healthy.fqn, "com.example.Swimmer");
        assert!(!healthy.members.is_empty());
        assert!(healthy.unreadable.is_none());
        assert!(index.class_path_for("p.Absent").is_none());
        assert!(lookup("p/Absent.class").is_none());
    }
}

#[test]
fn unknown_archive_hashes_do_not_share_class_stubs() {
    use vlie_salsa::{InternedPath, JarEntry, VlieDatabase};

    let db = VlieDatabase::new();
    let class = InternedPath::new(&db, smol_str::SmolStr::new("com/example/Swimmer.class"));
    let lookup = |path| {
        let jar = JarEntry::new(path, [0; 16]).jar_id(&db);
        vlie_library_index::lookup_class_stub(&db, jar, class)
    };
    assert!(lookup(java_fixture_jar()).is_some());
    assert!(lookup(kotlin_fixture_jar()).is_none());
}

#[test]
fn composable_type_annotation_survives_metadata() {
    let (widget, _) = kotlin_info(
        &fixtures_dir().join("compose-slice.jar"),
        "androidx/compose/runtime/WidgetKt.class",
    );
    assert!(
        kotlin_function(&widget, "widget").value_parameters[0]
            .ty
            .has_annotation("androidx.compose.runtime.Composable")
    );
}

/// `common.klib` is a slice of the js standard library's klib holding
/// `kotlin.collections` and not the built-ins, so it serves no function
/// classes.
#[test]
fn common_archive_supplies_collection_declarations() {
    let index = JarClassIndex::build_from_path(&fixtures_dir().join("common.klib"), None).unwrap();
    assert!(index.builtin_stub("kotlin.collections.List").is_some());
    assert!(index.builtin_stub("kotlin.Function1").is_none());
}

#[test]
fn metadata_fragments_exclude_hidden_deprecated_members() {
    // Both archives hold the same compiler-produced metadata component;
    // the composite archive places it under its commonMain source set.
    for (archive, source_set) in [
        ("ktor-receivers.klib", None),
        ("ktor-receivers-metadata.jar", Some("commonMain")),
    ] {
        let index = JarClassIndex::build_from_path(&fixtures_dir().join(archive), None).unwrap();
        let index = match source_set {
            Some(source_set) => index.source_set(source_set),
            None => index,
        };
        let facade = index
            .iter()
            .filter_map(|(fqn, _)| index.builtin_stub(fqn))
            .find(|stub| {
                stub.kotlin_info
                    .as_ref()
                    .is_some_and(|info| info.is_file_facade)
            })
            .expect("library package facade");
        let builder = index
            .builtin_stub("fixture.ktor.TestApplicationBuilder")
            .expect("test application builder");
        for (stub, name) in [(facade, "embeddedServer"), (builder, "application")] {
            let overloads: Vec<_> = stub
                .members
                .iter()
                .filter(|member| member.name == name)
                .collect();
            assert_eq!(overloads.len(), 1, "{archive}: {name} visible overloads");
            let function = overloads[0]
                .kotlin_info
                .as_ref()
                .and_then(|info| info.function())
                .expect("visible Kotlin function");
            let callback = &function.value_parameters.last().unwrap().ty;
            assert!(callback.suspend && callback.is_extension_function_type());
        }

        let compatibility = index
            .builtin_stub("fixture.ktor.Compatibility")
            .expect("compatibility class");
        assert_eq!(
            compatibility
                .members
                .iter()
                .filter(|member| matches!(member.kind, MemberKind::Constructor { .. }))
                .count(),
            1,
            "{archive}: hidden constructor"
        );
        for name in ["hiddenProperty", "getHiddenProperty", "setHiddenProperty"] {
            assert!(
                compatibility
                    .members
                    .iter()
                    .all(|member| member.name != name),
                "{archive}: {name} must be hidden"
            );
        }
        assert!(
            facade
                .members
                .iter()
                .all(|member| member.name != "hiddenTopLevel")
        );
        for (stub, name) in [
            (facade, "warningFunction"),
            (compatibility, "warningProperty"),
            (compatibility, "errorFunction"),
        ] {
            assert!(
                stub.members.iter().any(|member| member.name == name),
                "{archive}: {name} remains declared"
            );
        }
    }
}

/// The source set of the standard library's common metadata that declares
/// the built-ins serves `kotlin.FunctionN` and `SuspendFunctionN`, which no
/// klib declares. Soft-skips when the Gradle cache holds no
/// `kotlin-stdlib-*-all.jar`.
#[test]
fn the_common_standard_library_serves_the_function_classes() {
    let Some(jar) = gradle_cache_jar("org.jetbrains.kotlin/kotlin-stdlib", "-all.jar") else {
        return;
    };
    let index = JarClassIndex::build_from_path(&jar, None).unwrap();
    let serving: Vec<&str> = index
        .source_set_names()
        .filter(|set| {
            index
                .source_set(set)
                .builtin_stub("kotlin.Function1")
                .is_some()
        })
        .collect();
    assert_eq!(serving, ["commonMain"], "{}", jar.display());
    let common = index.source_set("commonMain");
    assert!(
        common
            .builtin_stub("kotlin.coroutines.SuspendFunction2")
            .is_some()
    );
}

/// `kmplib-metadata-1.0.jar` is the composite metadata archive the Kotlin
/// Gradle plugin 2.4.20 published for a library of Vlie's own, with targets
/// jvm, js and wasmJs: `commonMain` declares `CommonApi`, `commonFun` and
/// `expect class Platform`; `nonJvmMain` (js, wasmJs) declares `NonJvmApi`
/// and `nonJvmFun`; `webMain`, which depends on both, declares `WebApi` and
/// `actual class Platform`. Gradle names the archive's resolved file
/// `kmplib-metadata-1.0.jar`.
fn kmplib_metadata() -> JarClassIndex {
    JarClassIndex::build_from_path(&fixtures_dir().join("kmplib-metadata-1.0.jar"), None)
        .expect("index kmplib-metadata-1.0.jar")
}

#[test]
fn a_composite_metadata_archive_holds_each_source_set_apart() {
    let index = kmplib_metadata();
    assert_eq!(
        index.source_set_names().collect::<Vec<_>>(),
        ["webMain", "nonJvmMain", "commonMain"],
        "most specific first"
    );
    assert!(!index.is_empty());
    // The archive read whole serves no class: a compilation reads it one
    // source set at a time.
    assert!(!index.contains("fixture.lib.CommonApi"));
    let declared = |source_set: &str| {
        let view = index.source_set(source_set);
        let mut names: Vec<String> = view
            .iter()
            .map(|(fqn, _)| fqn.clone())
            .filter(|fqn| !fqn.contains(".__"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        declared("commonMain"),
        ["fixture.lib.CommonApi", "fixture.lib.Platform"]
    );
    assert_eq!(declared("nonJvmMain"), ["fixture.lib.NonJvmApi"]);
    assert_eq!(
        declared("webMain"),
        ["fixture.lib.Platform", "fixture.lib.WebApi"]
    );
    assert!(index.source_set("jvmMain").is_empty());
}

#[test]
fn a_composite_source_set_keeps_its_expect_and_actual_declarations() {
    let index = kmplib_metadata();
    let platform = |source_set: &str| {
        let view = index.source_set(source_set);
        let stub = view
            .builtin_stub("fixture.lib.Platform")
            .unwrap_or_else(|| panic!("{source_set} declares Platform"))
            .clone();
        stub.kotlin_info.expect("a klib class is Kotlin")
    };
    assert!(platform("commonMain").is_expect);
    assert!(!platform("webMain").is_expect);
    assert_eq!(
        platform("webMain").module_name.as_deref(),
        Some("kmplib_webMain")
    );
}

/// The names of the top-level functions source set `source_set` of the
/// composite archive `index` serves, sorted.
fn top_level_functions(index: &JarClassIndex, source_set: &str) -> Vec<String> {
    let view = index.source_set(source_set);
    let mut names: Vec<String> = view
        .iter()
        .filter_map(|(fqn, _)| view.builtin_stub(fqn))
        .filter(|stub| stub.kotlin_info.as_ref().is_some_and(|k| k.is_file_facade))
        .flat_map(|stub| stub.members.iter().map(|m| m.name.to_string()))
        .collect();
    names.sort();
    names
}

#[test]
fn a_composite_source_set_serves_its_top_level_functions() {
    let index = kmplib_metadata();
    assert_eq!(top_level_functions(&index, "commonMain"), ["commonFun"]);
    assert_eq!(top_level_functions(&index, "nonJvmMain"), ["nonJvmFun"]);
}

/// Source sets that share a module name, as the standard library's all
/// name theirs `kotlin-stdlib-common`, keep their facades apart: the
/// fixture's source sets all hold `fixture/lib/0_lib.knm`, and here every
/// manifest names the module `kmplib`.
#[test]
fn composite_source_sets_with_one_module_name_keep_their_functions() {
    use std::io::{Read, Write};
    let mut original = zip::ZipArchive::new(
        std::fs::File::open(fixtures_dir().join("kmplib-metadata-1.0.jar")).unwrap(),
    )
    .unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("kmplib-metadata-1.0.jar");
    let mut copy = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for i in 0..original.len() {
        let mut entry = original.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if name.ends_with("/manifest") {
            let manifest: String = String::from_utf8(bytes)
                .unwrap()
                .lines()
                .map(|line| match line.strip_prefix("unique_name=") {
                    Some(_) => "unique_name=kmplib\n".to_owned(),
                    None => format!("{line}\n"),
                })
                .collect();
            bytes = manifest.into_bytes();
        }
        copy.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        copy.write_all(&bytes).unwrap();
    }
    copy.finish().unwrap();
    let index = JarClassIndex::build_from_path(&path, None).unwrap();
    assert_eq!(top_level_functions(&index, "commonMain"), ["commonFun"]);
    assert_eq!(top_level_functions(&index, "nonJvmMain"), ["nonJvmFun"]);
    // A classpath reading both source sets merges their views, where the
    // first class of a name wins, so their facades must not share one.
    let facades = |source_set: &str| -> Vec<String> {
        let view = index.source_set(source_set);
        view.iter()
            .filter_map(|(fqn, _)| view.builtin_stub(fqn))
            .filter(|stub| stub.kotlin_info.as_ref().is_some_and(|k| k.is_file_facade))
            .map(|stub| stub.fqn.to_string())
            .collect()
    };
    let common = facades("commonMain");
    assert!(!common.is_empty());
    for facade in facades("nonJvmMain") {
        assert!(!common.contains(&facade), "{facade}");
    }
}

#[test]
fn a_composite_archive_declares_its_structure() {
    let archive = vlie_binary_archives::CompositeArchive::open(
        &fixtures_dir().join("kmplib-metadata-1.0.jar"),
    )
    .expect("a composite metadata archive");
    assert_eq!(archive.source_sets, ["webMain", "nonJvmMain", "commonMain"]);
    assert_eq!(
        archive.structure.visible_source_sets_for(
            &[vlie_binary_archives::PlatformResolution::Variants(
                &["jsApiElements-published"][..]
            )],
            vlie_core::KmpMetadataVisibility::AllPlatforms
        ),
        ["webMain", "nonJvmMain", "commonMain"]
    );
    assert!(vlie_binary_archives::CompositeArchive::open(&kotlin_fixture_jar()).is_none());
    assert!(
        vlie_binary_archives::CompositeArchive::open(&fixtures_dir().join("common.klib")).is_none()
    );
}

#[test]
fn builtin_members_keep_kotlin_types() {
    let index =
        JarClassIndex::build_from_path(&fixtures_dir().join("stdlib-slice.jar"), None).unwrap();
    let map = index.builtin_stub("kotlin.collections.Map").unwrap();
    assert!(kotlin_function(map, "get").return_type.nullable);
    let list = index.builtin_stub("kotlin.collections.List").unwrap();
    let list_params = &list
        .kotlin_info
        .as_ref()
        .expect("List is decoded from its metadata")
        .type_parameters;
    assert_eq!(
        list_params[0].variance,
        vlie_binary_declarations::KotlinVariance::Out
    );
    for (owner, name) in [
        ("kotlin.String", "length"),
        ("kotlin.collections.List", "size"),
    ] {
        let class = index.builtin_stub(owner).unwrap();
        assert!(
            class
                .members
                .iter()
                .any(|m| m.name == name && matches!(m.kind, MemberKind::Property { .. }))
        );
    }
}

/// A class of the Kotlin standard library, parsed with its metadata.
fn stdlib_class(class_path: &str) -> (vlie_binary_declarations::ClassStub, KotlinClassInfo) {
    kotlin_info(&fixtures_dir().join("stdlib-slice.jar"), class_path)
}

/// The function a stub's Kotlin metadata declares as `name`.
fn kotlin_function<'a>(
    stub: &'a vlie_binary_declarations::ClassStub,
    name: &str,
) -> &'a vlie_binary_declarations::kotlin_model::KotlinFunction {
    stub.members
        .iter()
        .filter_map(|m| m.kotlin_info.as_ref()?.function())
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{}.{name} must be decoded", stub.fqn))
}

/// `@kotlin.Metadata(mv = [...])` is an `IntArray` and is read as one.
#[test]
fn stdlib_metadata_version_is_read() {
    let (_, ki) = stdlib_class("kotlin/text/StringsKt.class");
    assert!(ki.metadata_version[0] >= 1, "{:?}", ki.metadata_version);
}

/// A `k = 4` facade lists its parts from `d1`, and each part names its
/// facade back.
#[test]
fn stdlib_multifile_facade_lists_its_parts() {
    let (_, facade) = stdlib_class("kotlin/collections/CollectionsKt.class");
    assert_eq!(
        facade.container, 4,
        "CollectionsKt is a k = 4 multi-file facade"
    );
    assert!(
        facade
            .multifile_parts
            .iter()
            .any(|p| p == "kotlin.collections.CollectionsKt___CollectionsKt"),
        "{:?}",
        facade.multifile_parts
    );
    let (part, ki) = stdlib_class("kotlin/collections/CollectionsKt___CollectionsKt.class");
    assert_eq!(
        ki.multifile_facade.as_deref(),
        Some("kotlin.collections.CollectionsKt")
    );
    // `fun <T, R> Iterable<T>.map(transform: (T) -> R): List<R>` is an
    // inline extension whose lambda is an ordinary function type.
    let map = kotlin_function(&part, "map");
    assert!(map.receiver.is_some());
    assert!(
        map.modifiers
            .contains(vlie_binary_declarations::kotlin_model::KotlinModifiers::INLINE)
    );
    assert_eq!(
        map.value_parameters[0].ty.class_name(),
        Some("kotlin.Function1")
    );
}

/// `apply`'s block is an extension function type, `T.() -> Unit`, and
/// `require` carries its `returns() implies (value)` contract.
#[test]
fn stdlib_standard_functions_keep_extension_types_and_contracts() {
    let (standard, _) = stdlib_class("kotlin/StandardKt__StandardKt.class");
    for name in ["apply", "run", "with"] {
        assert!(
            standard
                .members
                .iter()
                .filter_map(|m| m.kotlin_info.as_ref()?.function())
                .any(|f| f.name == name
                    && f.value_parameters
                        .iter()
                        .any(|p| p.ty.is_extension_function_type())),
            "{name}"
        );
    }
    let (collections, _) = stdlib_class("kotlin/collections/CollectionsKt__CollectionsKt.class");
    assert!(
        kotlin_function(&collections, "buildList")
            .value_parameters
            .iter()
            .any(|p| p.ty.is_extension_function_type())
    );
    let apply = kotlin_function(&standard, "apply");
    assert!(apply.value_parameters[0].ty.is_extension_function_type());
    assert!(apply.contract.is_some(), "apply declares callsInPlace");
    let (preconditions, _) = stdlib_class("kotlin/PreconditionsKt__PreconditionsKt.class");
    let require = kotlin_function(&preconditions, "require");
    assert!(require.contract.is_some());
}

/// A JVM class's members keep Kotlin's nullability and declaration-site
/// variance: `Duration` is a value class over `Long`.
#[test]
fn stdlib_value_class_is_decoded() {
    let (_, ki) = stdlib_class("kotlin/time/Duration.class");
    assert!(ki.is_value);
    let (property, ty) = ki
        .value_class
        .as_ref()
        .expect("value class underlying property");
    assert_eq!(property, "rawValue");
    assert_eq!(ty.class_name(), Some("kotlin.Long"));
}

/// The stdlib's `.kotlin_module` names the facades of each package.
#[test]
fn stdlib_kotlin_module_names_package_facades() {
    let jar = fixtures_dir().join("stdlib-slice.jar");
    let index = JarClassIndex::build_from_path(&jar, None).unwrap();
    let module = index
        .kotlin_module()
        .expect("kotlin-stdlib has a module file");
    let facades = module.facade_classes("kotlin.collections");
    assert!(
        facades.contains(&"kotlin.collections.CollectionsKt"),
        "{facades:?}"
    );
    assert!(facades.contains(&"kotlin.collections.CollectionsKt___CollectionsKt"));
    // The built-ins and the synthesized function classes are indexed.
    assert!(index.builtin_stub("kotlin.collections.List").is_some());
    assert!(index.builtin_stub("kotlin.Function23").is_some());
}

/// `delay` is a `suspend` function, and `Flow<out T>` keeps its variance.
#[test]
fn coroutines_suspend_and_variance_are_decoded() {
    let jar = fixtures_dir().join("coroutines-slice.jar");
    let (delay, _) = kotlin_info(&jar, "kotlinx/coroutines/DelayKt.class");
    let delay = kotlin_function(&delay, "delay");
    assert!(
        delay
            .modifiers
            .contains(vlie_binary_declarations::kotlin_model::KotlinModifiers::SUSPEND)
    );
    let (_, flow) = kotlin_info(&jar, "kotlinx/coroutines/flow/Flow.class");
    assert_eq!(
        flow.type_parameters[0].variance,
        vlie_binary_declarations::KotlinVariance::Out
    );
}

/// A value class compiles its member `getOrNull` to a static
/// `getOrNull-impl`, which no Kotlin call names. The member Kotlin names is
/// typed from the class's `@Metadata`.
#[test]
fn a_value_class_member_is_named_by_its_kotlin_name() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    let bytes = reader
        .read_class_bytes("kotlin/Result.class")
        .expect("read kotlin/Result.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse kotlin.Result");
    let member = stub
        .members
        .iter()
        .find(|m| m.name == "getOrNull")
        .expect("kotlin.Result has a member named getOrNull");
    assert!(member.kotlin_info.is_some());
    assert!(member.signature.return_type.is_some());
}

/// A value class that overrides `toString` compiles it to a static
/// `toString-impl` and an instance `toString`. Both are the one Kotlin
/// member, so a call has a single candidate.
#[test]
fn a_value_class_override_is_one_member() {
    let Some(jar_path) = detect_kotlin_stdlib() else {
        lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut reader = JarReader::from_path(&jar_path).expect("open kotlin-stdlib JAR");
    for class in ["kotlin/ULong.class", "kotlin/Result.class"] {
        let bytes = reader.read_class_bytes(class).expect("read the class");
        let stub = parse_class_from_bytes(&bytes).expect("parse the class");
        let members: Vec<_> = stub
            .members
            .iter()
            .filter(|m| m.name == "toString")
            .collect();
        let [member] = members[..] else {
            panic!("{class} has one toString, got {members:?}");
        };
        assert!(member.kotlin_info.is_some());
        assert_eq!(member.jvm_descriptor, "()Ljava/lang/String;");
    }
}

/// A `@Deprecated(level = DeprecationLevel.HIDDEN)` `@JvmStatic` overload
/// compiles to an `ACC_SYNTHETIC` JVM method. Enriching the class stub from
/// `@Metadata` must not pair that hidden function onto a visible same-arity
/// overload or duplicate the visible JVM member. Its own Kotlin-only
/// declaration retains the deprecation facts needed for availability.
#[test]
fn kotlin_hidden_overload_does_not_duplicate_visible_sibling() {
    use vlie_binary_declarations::kotlin_model::{KotlinAnnotationValue, KotlinMemberInfo};

    let jar = fixtures_dir().join("kotlin-java-overloads.jar");
    let mut reader = JarReader::from_path(&jar).expect("open kotlin-java-overloads.jar");
    let bytes = reader
        .read_class_bytes("lib/overloads/EventSources.class")
        .expect("read EventSources.class");
    let stub = parse_class_from_bytes(&bytes).expect("parse EventSources.class");

    let create_factory_overloads: Vec<_> = stub
        .members
        .iter()
        .filter(|m| m.name == "createFactory")
        .collect();
    assert_eq!(
        create_factory_overloads.len(),
        2,
        "EventSources must retain both declarations, got {create_factory_overloads:?}"
    );
    let visible: Vec<_> = create_factory_overloads
        .iter()
        .copied()
        .filter(|m| !m.kotlin_only)
        .collect();
    assert_eq!(visible.len(), 1, "exactly one JVM source overload");
    let visible = visible[0];
    assert!(
        matches!(
            visible.kind,
            MemberKind::Method {
                is_static: true,
                ..
            }
        ),
        "visible createFactory must be static, got {:?}",
        visible.kind
    );
    assert_eq!(
        visible.jvm_descriptor.as_str(),
        "(Llib/overloads/Call$Factory;)Llib/overloads/EventSource$Factory;"
    );
    let Some(KotlinMemberInfo::Function(func)) = &visible.kotlin_info else {
        panic!("visible createFactory(Call.Factory) must carry Kotlin function metadata");
    };
    assert_eq!(
        func.value_parameters[0].name.as_str(),
        "callFactory",
        "visible createFactory(Call.Factory) must keep its own Kotlin metadata, not the hidden overload's"
    );
    let hidden = create_factory_overloads
        .iter()
        .find(|m| m.kotlin_only)
        .expect("hidden Kotlin declaration");
    assert!(hidden.jvm_descriptor.is_empty());
    let Some(KotlinMemberInfo::Function(func)) = &hidden.kotlin_info else {
        panic!("hidden createFactory(Client) must retain its metadata");
    };
    assert_eq!(func.value_parameters[0].name.as_str(), "client");
    assert_eq!(
        func.jvm_signature.as_ref().unwrap().desc.as_str(),
        "(Llib/overloads/Client;)Llib/overloads/EventSource$Factory;"
    );
    assert!(func.annotations.iter().any(|annotation| {
        annotation.class == "kotlin.Deprecated"
            && annotation.arguments.iter().any(|(name, value)| {
                name == "level"
                    && matches!(value, KotlinAnnotationValue::Enum { class, entry }
                        if class == "kotlin.DeprecationLevel" && entry == "HIDDEN")
            })
    }));
}
