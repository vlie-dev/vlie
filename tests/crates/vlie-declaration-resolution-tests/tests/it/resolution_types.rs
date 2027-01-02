// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types that name resolution answers with.

use vlie_declaration_resolution::{Namespace, file_import_map};
use vlie_salsa::TestDb;

#[test]
fn namespace_eq() {
    assert_eq!(Namespace::Type, Namespace::Type);
    assert_ne!(Namespace::Type, Namespace::Value);
}

/// An interned id prints itself from the database, which a failing assertion
/// has none of.
#[test]
fn an_import_target_prints_its_kind_without_the_database() {
    let mut db = TestDb::new();
    db.add_kotlin("package a\nclass C\nobject O { val p = 1; fun f() = 1 }\ntypealias A = C");
    let (file, _) =
        db.add_kotlin("package u\nimport a.C\nimport a.O.f\nimport a.A\nimport a.gone\n");
    let (java, _) = db.add_java("package u; import a.Gone; class U {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), file);
    for (name, printed) in [
        ("C", "[ImportTarget::Type(...)]"),
        ("f", "[ImportTarget::Member { member_index: 1 }]"),
        ("A", "[ImportTarget::TypeAlias(...)]"),
    ] {
        assert_eq!(format!("{:?}", map.explicit[name]), printed, "{name}");
    }
    let map = file_import_map(db.db(), java);
    assert_eq!(
        format!("{:?}", map.explicit["Gone"]),
        "[ImportTarget::Unresolved]"
    );
}
