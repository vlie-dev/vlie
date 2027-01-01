// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_metadata_kotlin::kotlin_module::{
    ModuleMappings, parse_kotlin_module, parse_kotlin_module_with_budget,
};
use vlie_metadata_kotlin::kotlin_proto::ProtoError;

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn string_field(field: u32, s: &str, out: &mut Vec<u8>) {
    varint(u64::from(field) << 3 | 2, out);
    varint(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

fn module(parts: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [3u32, 2, 4, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    varint(1 << 3 | 2, &mut bytes);
    varint(parts.len() as u64, &mut bytes);
    bytes.extend_from_slice(parts);
    bytes
}

#[test]
fn parts_link_to_their_facade() {
    let mut parts = Vec::new();
    string_field(1, "kotlin/collections", &mut parts);
    string_field(2, "CollectionsKt___CollectionsKt", &mut parts);
    string_field(2, "MapsKt", &mut parts);
    // packed facade ids: part 0 → facade 1 (one-based), part 1 → none.
    varint(3 << 3 | 2, &mut parts);
    varint(2, &mut parts);
    parts.extend([1, 0]);
    string_field(4, "CollectionsKt", &mut parts);
    let mapping = parse_kotlin_module(&module(&parts)).unwrap();
    assert_eq!(mapping.version, vec![2, 4, 0]);
    assert_eq!(
        mapping.facade_classes("kotlin.collections"),
        vec![
            "kotlin.collections.CollectionsKt___CollectionsKt",
            "kotlin.collections.CollectionsKt",
            "kotlin.collections.MapsKt",
        ]
    );
}

#[test]
fn metadata_module_rejects_malformed_package_and_part_names() {
    for (package, part) in [("a..b", "Part"), ("p", ""), ("p", "sub/Part"), ("p", "A.B")] {
        let mut parts = Vec::new();
        string_field(1, package, &mut parts);
        string_field(2, part, &mut parts);
        assert!(
            parse_kotlin_module(&module(&parts)).is_err(),
            "{package} {part}"
        );
    }
    let mut parts = Vec::new();
    string_field(1, "", &mut parts);
    string_field(2, "RootKt", &mut parts);
    assert_eq!(
        parse_kotlin_module(&module(&parts))
            .unwrap()
            .facade_classes(""),
        ["RootKt"]
    );
    assert!(parse_kotlin_module(&module(&[10, 0, 18, 1, 0xff])).is_err());
}

#[test]
fn invalid_kotlin_module_part_references_are_rejected() {
    let mut parts = Vec::new();
    string_field(1, "p", &mut parts);
    string_field(2, "AKt", &mut parts);
    varint(3 << 3, &mut parts);
    varint(2, &mut parts);
    string_field(4, "Facade", &mut parts);
    assert!(parse_kotlin_module(&module(&parts)).is_err());

    let mut relocated = Vec::new();
    string_field(1, "p", &mut relocated);
    string_field(5, "BKt", &mut relocated);
    assert!(parse_kotlin_module(&module(&relocated)).is_err());
    varint(6 << 3, &mut relocated);
    varint(1, &mut relocated);
    let mut bytes = module(&relocated);
    string_field(3, "jvm/dest", &mut bytes);
    assert!(parse_kotlin_module(&bytes).is_err());
}

#[test]
fn relocated_parts_reuse_the_last_package_id() {
    let mut parts = Vec::new();
    string_field(1, "p", &mut parts);
    string_field(5, "AKt", &mut parts);
    string_field(5, "BKt", &mut parts);
    varint(6 << 3, &mut parts);
    varint(0, &mut parts);
    varint(7 << 3, &mut parts);
    varint(1, &mut parts);
    string_field(4, "Facade", &mut parts);
    let mut bytes = module(&parts);
    string_field(3, "jvm/dest", &mut bytes);
    let mapping = parse_kotlin_module(&bytes).unwrap();
    assert_eq!(
        mapping.facade_classes("p"),
        ["jvm.dest.AKt", "jvm.dest.Facade", "jvm.dest.BKt"]
    );
}

#[test]
fn expanded_module_names_share_a_budget_across_files() {
    let mut parts = Vec::new();
    string_field(1, &"p".repeat(1024), &mut parts);
    for name in ["AKt", "BKt", "CKt"] {
        string_field(2, name, &mut parts);
    }
    let bytes = module(&parts);
    let mut remaining = 6000;
    assert!(parse_kotlin_module_with_budget(&bytes, &mut remaining).is_ok());
    assert!(matches!(
        parse_kotlin_module_with_budget(&bytes, &mut remaining),
        Err(ProtoError::ModuleMappingTooLarge)
    ));
}

#[test]
fn module_merge_keeps_first_occurrence_order() {
    let mut merged = ModuleMappings::default();
    for names in [["AKt", "BKt", "AKt"], ["BKt", "CKt", "AKt"]] {
        let mut parts = Vec::new();
        string_field(1, "p", &mut parts);
        for name in names {
            string_field(2, name, &mut parts);
        }
        merged.add(parse_kotlin_module(&module(&parts)).unwrap());
    }
    let mapping = merged.finish().unwrap();
    assert_eq!(mapping.packages["p"].len(), 3);
    assert_eq!(mapping.facade_classes("p"), ["p.AKt", "p.BKt", "p.CKt"]);
}

#[test]
fn truncated_and_hostile_headers_fail() {
    assert!(parse_kotlin_module(&[]).is_err());
    assert!(parse_kotlin_module(&[0, 0, 0, 2, 0, 0]).is_err());
    assert!(parse_kotlin_module(&[0xff, 0xff, 0xff, 0xff]).is_err());
}

/// A pre-1.4 module file has no flags word.
#[test]
fn an_old_module_file_has_no_flags() {
    let mut bytes = Vec::new();
    for word in [3u32, 1, 1, 16] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    let mut parts = Vec::new();
    string_field(1, "a", &mut parts);
    string_field(2, "BKt", &mut parts);
    varint(1 << 3 | 2, &mut bytes);
    varint(parts.len() as u64, &mut bytes);
    bytes.extend_from_slice(&parts);
    let mapping = parse_kotlin_module(&bytes).unwrap();
    assert_eq!(mapping.facade_classes("a"), vec!["a.BKt"]);
}
