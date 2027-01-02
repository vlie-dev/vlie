// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use vlie_core::{JavaVersion, TargetVersions};
use vlie_name_resolution::{
    file_import_map, permitted_subtypes, permitted_subtypes_with_completeness,
    resolve_type_ref_to_id,
};
use vlie_salsa::LanguageVersions;
use vlie_test_mocks::TestDb;

#[test]
fn permitted_subtypes_uses_implied_list_when_declaring_file_ignores_permits() {
    let mut db = TestDb::new();
    let (shape_sf, shape_file) = db.add_java(
        "sealed class Shape permits Circle {}\n\
             final class Circle extends Shape {}\n\
             final class Square extends Shape {}\n",
    );
    let (_reader_sf, reader_file) = db.add_java("class Use {}\n");
    db.seal_workspace();

    let mut per_file = BTreeMap::new();
    per_file.insert(
        shape_file,
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    per_file.insert(
        reader_file,
        TargetVersions {
            java: JavaVersion::V17,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    let lv = LanguageVersions::new(db.db(), per_file, TargetVersions::default());
    db.db_mut().set_language_versions(lv);

    let map = file_import_map(db.db(), shape_sf);
    let shape_id = resolve_type_ref_to_id(
        db.db(),
        &map,
        &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Shape")),
    )
    .expect("Shape TypeId");

    // Within the release-16 file itself, nothing is sealed.
    assert!(permitted_subtypes(db.db(), shape_id, shape_file).is_none());

    // From a release-17 reader (or Kotlin via `permitted_subtypes_with_completeness`),
    // the declaring file's unread `permits Circle` is replaced by the
    // compilation unit's implied subtypes `[Circle, Square]`.
    let (types, complete) = permitted_subtypes_with_completeness(db.db(), shape_id, reader_file)
        .expect("permitted subtypes");
    assert!(complete);
    let names: Vec<_> = types
        .iter()
        .map(|id| {
            id.fqn(db.db())
                .class_path
                .last()
                .unwrap()
                .as_str()
                .to_string()
        })
        .collect();
    assert_eq!(names, vec!["Circle", "Square"]);
    assert_eq!(
        permitted_subtypes(db.db(), shape_id, reader_file),
        Some(types)
    );
}

#[test]
fn permitted_subtypes_reads_written_clause_in_compiler_preview_release() {
    let mut db = TestDb::new();
    let (shape_sf, shape_file) = db.add_java(
        "sealed class Shape permits Circle {}\n\
             final class Circle extends Shape {}\n\
             final class Square extends Shape {}\n",
    );
    db.seal_workspace();

    let lv = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V16,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv);

    let map = file_import_map(db.db(), shape_sf);
    let shape_id = resolve_type_ref_to_id(
        db.db(),
        &map,
        &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Shape")),
    )
    .expect("Shape TypeId");

    let types = permitted_subtypes(db.db(), shape_id, shape_file).expect("sealed in preview");
    let names: Vec<_> = types
        .iter()
        .map(|id| {
            id.fqn(db.db())
                .class_path
                .last()
                .unwrap()
                .as_str()
                .to_string()
        })
        .collect();
    assert_eq!(names, vec!["Circle"]);
}

#[test]
fn sealed_permits_does_not_resolve_own_nested_class() {
    let mut db = TestDb::new();
    let (sf, file) = db.add_java(
        "sealed class Outer permits Nested, Outer.RealSub, Outer.RealSub {\n\
                 final class Nested extends Outer {}\n\
                 final class RealSub extends Outer {}\n\
             }\n\
             sealed class Dup permits Sub, Sub {}\n\
             final class Sub extends Dup {}\n",
    );
    db.seal_workspace();

    let map = file_import_map(db.db(), sf);
    let outer_id = resolve_type_ref_to_id(
        db.db(),
        &map,
        &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Outer")),
    )
    .expect("Outer TypeId");
    let (types, complete) =
        permitted_subtypes_with_completeness(db.db(), outer_id, file).expect("Outer sealed");
    assert!(
        !complete,
        "bare Nested must not resolve in Outer's permits clause"
    );
    let names: Vec<_> = types
        .iter()
        .map(|id| id.fqn(db.db()).class_path.join("."))
        .collect();
    assert_eq!(names, vec!["Outer.RealSub"]);

    let dup_id = resolve_type_ref_to_id(
        db.db(),
        &map,
        &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Dup")),
    )
    .expect("Dup TypeId");
    let (dup_types, dup_complete) =
        permitted_subtypes_with_completeness(db.db(), dup_id, file).expect("Dup sealed");
    assert!(dup_complete);
    let dup_names: Vec<_> = dup_types
        .iter()
        .map(|id| id.fqn(db.db()).class_path.join("."))
        .collect();
    assert_eq!(dup_names, vec!["Sub"]);
}
