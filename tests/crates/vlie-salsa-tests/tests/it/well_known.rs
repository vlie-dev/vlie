// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{FqName, TypeId, WellKnownAnnotation, WellKnownType};

#[test]
fn a_nested_well_known_type_matches_only_its_full_class_path() {
    let entry = FqName::from_segments("java.util", &["Map", "Entry"]);
    assert!(entry.is(WellKnownType::JavaUtilMapEntry));
    assert!(!entry.is(WellKnownType::JavaUtilMap));
    assert_eq!(
        WellKnownType::of(&entry),
        Some(WellKnownType::JavaUtilMapEntry)
    );
    assert_eq!(
        WellKnownType::JavaUtilMapEntry.qualified_name(),
        "java.util.Map.Entry"
    );
    let map = FqName::from_segments("java.util", &["Map"]);
    assert_eq!(WellKnownType::of(&map), Some(WellKnownType::JavaUtilMap));
    let other = FqName::from_segments("java.utilx", &["Map"]);
    assert_eq!(WellKnownType::of(&other), None);
}

#[test]
fn every_well_known_name_maps_back_to_its_variant() {
    for &ty in WellKnownType::ALL {
        let fqn = FqName::from_segments(ty.package(), ty.class_path());
        assert_eq!(WellKnownType::of(&fqn), Some(ty));
        assert!(ty.qualified_name().ends_with(ty.simple_name()));
    }
    for &annotation in WellKnownAnnotation::ALL {
        let fqn = FqName::from_segments(annotation.package(), annotation.class_path());
        assert_eq!(WellKnownAnnotation::of(&fqn), Some(annotation));
    }
}

#[test]
fn every_well_known_name_is_spelled_once() {
    let mut types: Vec<&str> = WellKnownType::ALL
        .iter()
        .map(|t| t.qualified_name())
        .collect();
    types.sort_unstable();
    let count = types.len();
    types.dedup();
    assert_eq!(types.len(), count);
    let mut annotations: Vec<&str> = WellKnownAnnotation::ALL
        .iter()
        .map(|a| a.qualified_name())
        .collect();
    annotations.sort_unstable();
    let count = annotations.len();
    annotations.dedup();
    assert_eq!(annotations.len(), count);
}

#[test]
fn fq_name_and_type_id_match_well_known_types_and_annotations() {
    let db = vlie_salsa::VlieDatabase::new();
    let override_fqn = FqName::from_segments("java.lang", &["Override"]);
    assert!(override_fqn.is_annotation(WellKnownAnnotation::Override));
    assert!(!override_fqn.is_annotation(WellKnownAnnotation::JavaDeprecated));

    let tid = TypeId::new(
        &db,
        vlie_salsa::DeclOrigin::Bytecode,
        FqName::from_segments("java.lang", &["String"]),
    );
    assert!(tid.is(&db, WellKnownType::JavaLangString));
    assert!(!tid.is(&db, WellKnownType::JavaLangObject));
}
