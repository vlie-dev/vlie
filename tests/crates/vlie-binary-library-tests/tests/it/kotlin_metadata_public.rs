// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin metadata payload decoding and class enrichment.

use smol_str::SmolStr;
use vlie_binary_declarations::class_stub::{
    ClassStub, KotlinClassKind, MemberKind, MemberSignature, MemberStub, TypeRef, Visibility,
};
use vlie_metadata_kotlin::kotlin_metadata::{
    MetadataAnnotation, decode_proto_bytes, enrich_class_stub_with_kotlin_metadata_with_discarded,
};

fn enrich_class_stub_with_kotlin_metadata(stub: &mut ClassStub, meta: MetadataAnnotation) {
    enrich_class_stub_with_kotlin_metadata_with_discarded(stub, meta, &[]);
}

fn method(name: &str, desc: &str, params: Vec<TypeRef>) -> MemberStub {
    MemberStub {
        name: name.into(),
        visibility: Visibility::Public,
        jvm_descriptor: desc.into(),
        signature: MemberSignature {
            param_types: params,
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    }
}

#[test]
fn utf8_mode_marker_is_stripped() {
    let s = "\u{0000}\u{0008}\u{0066}".to_string();
    let bytes = decode_proto_bytes(&[s]);
    assert_eq!(bytes, vec![0x08, 0x66]);
}

#[test]
fn decode_proto_bytes_empty() {
    assert!(decode_proto_bytes(&[]).is_empty());
}

#[test]
fn a_truncated_eight_to_seven_payload_does_not_panic() {
    for len in 0..20 {
        let s: String = std::iter::repeat_n('\u{7f}', len).collect();
        let _ = decode_proto_bytes(&[s]);
    }
}

#[test]
fn enrich_class_stub_basic() {
    let mut stub = ClassStub::new(SmolStr::from("test.Test"));
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            version: [2, 4, 0],
            ..MetadataAnnotation::default()
        },
    );
    let info = stub.kotlin_info.unwrap();
    assert_eq!(info.kind, KotlinClassKind::Class);
    assert_eq!(info.metadata_version, [2, 4, 0]);
    assert!(!info.is_data);
}

#[test]
fn jvm_enum_without_entries_flag_has_generated_property() {
    let mut stub = ClassStub::new(SmolStr::new("p.Old"));
    stub.kind = vlie_binary_declarations::class_stub::ClassKind::Enum;
    // UTF-8 marker, empty JVM string table, public enum class flags.
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            data1: vec!["\0\0\u{8}\u{86}\u{1}".into()],
            ..MetadataAnnotation::default()
        },
    );
    let info = stub.kotlin_info.as_ref().unwrap();
    assert_eq!(info.kind, KotlinClassKind::EnumClass);
    assert!(!info.has_enum_entries);
    let [member] = stub.members.as_slice() else {
        panic!("expected one generated property")
    };
    assert_eq!(member.name, "entries");
    assert!(matches!(
        member.kind,
        MemberKind::Property {
            is_static: true,
            getter: None,
            ..
        }
    ));
    let property = member.kotlin_info.as_ref().unwrap().property().unwrap();
    assert_eq!(
        property.return_type.class_name(),
        Some("kotlin.enums.EnumEntries")
    );
    assert!(property.jvm.getter.is_none());
}

/// A class whose `@Metadata` carries no payload or does not decode has
/// lost its class-level facts, so they are recorded as unknown; a file
/// facade has none to lose.
#[test]
fn undecodable_class_metadata_is_recorded() {
    let enriched = |meta: MetadataAnnotation| {
        let mut stub = ClassStub::new(SmolStr::from("test.Test"));
        enrich_class_stub_with_kotlin_metadata(&mut stub, meta);
        stub.kotlin_info.unwrap()
    };
    let empty = enriched(MetadataAnnotation {
        kind: 1,
        ..MetadataAnnotation::default()
    });
    assert!(empty.metadata_undecoded, "empty class payload");
    let garbage = enriched(MetadataAnnotation {
        kind: 1,
        data1: vec!["garbage".into()],
        data2: vec!["Companion".into()],
        ..MetadataAnnotation::default()
    });
    assert!(garbage.metadata_undecoded, "garbage class payload");
    assert_eq!(garbage.companion_object_name, None);
    let facade = enriched(MetadataAnnotation {
        kind: 2,
        ..MetadataAnnotation::default()
    });
    assert!(!facade.metadata_undecoded, "file facade");
}

/// A multi-file facade lists its parts in `d1`, and a part names its
/// facade in `xs`.
#[test]
fn multifile_facades_and_parts_link() {
    let mut facade = ClassStub::new(SmolStr::from("kotlin.collections.CollectionsKt"));
    enrich_class_stub_with_kotlin_metadata(
        &mut facade,
        MetadataAnnotation {
            kind: 4,
            data1: vec!["kotlin/collections/CollectionsKt___CollectionsKt".into()],
            ..MetadataAnnotation::default()
        },
    );
    let info = facade.kotlin_info.unwrap();
    assert!(info.is_file_facade);
    assert_eq!(
        info.multifile_parts,
        vec![SmolStr::new(
            "kotlin.collections.CollectionsKt___CollectionsKt"
        )]
    );
    let mut part = ClassStub::new(SmolStr::from(
        "kotlin.collections.CollectionsKt___CollectionsKt",
    ));
    enrich_class_stub_with_kotlin_metadata(
        &mut part,
        MetadataAnnotation {
            kind: 5,
            extra_string: Some("kotlin/collections/CollectionsKt".into()),
            ..MetadataAnnotation::default()
        },
    );
    assert_eq!(
        part.kotlin_info.unwrap().multifile_facade.as_deref(),
        Some("kotlin.collections.CollectionsKt")
    );
}

/// Garbage `d1` leaves the structural stub as the class file gave it.
#[test]
fn invalid_metadata_leaves_the_structural_stub() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    stub.members.push(method("f", "()V", Vec::new()));
    let before = stub.members.clone();
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            data1: vec!["\u{0}\u{ff}\u{ff}\u{ff}".into()],
            ..MetadataAnnotation::default()
        },
    );
    assert_eq!(stub.members, before);
    assert!(stub.kotlin_info.is_some());
}
