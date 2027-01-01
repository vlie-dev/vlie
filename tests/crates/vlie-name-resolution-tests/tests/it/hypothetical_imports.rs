// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_item_tree::{ImportItem, Name, TypeRef};
use vlie_salsa::TestDb;
use vlie_name_resolution::{import_map_with, resolve_type_ref_to_id};

fn named_import(path: &[&str], alias: Option<&str>) -> ImportItem {
    ImportItem::Named {
        path: path.iter().map(|s| Name::new(*s)).collect(),
        alias: alias.map(Name::new),
    }
}

fn star_import(path: &[&str]) -> ImportItem {
    ImportItem::Star {
        path: path.iter().map(|s| Name::new(*s)).collect(),
    }
}

#[test]
fn kotlin_hypothetical_import_map_matches_shared_classifier_rules() {
    let mut db = TestDb::new();
    db.add_kotlin("package a\nclass Dup\nclass B\nclass Target\ntypealias Alias = Target\n");
    db.add_kotlin("package b\nclass Dup\n");
    db.add_kotlin("package priv\nprivate class Vis\n");
    db.add_kotlin("package pubpkg\nclass Vis\n");
    let (use_sf, _) = db.add_kotlin("package u\nclass Use\n");
    db.seal_workspace();
    let db = db.db();

    let type_ref = |name: &str| TypeRef::named([], Name::new(name));

    // 1. Conflicting explicit imports -> Ambiguous -> None.
    let conflicting_explicit = import_map_with(
        db,
        use_sf,
        &[
            named_import(&["a", "Dup"], None),
            named_import(&["b", "Dup"], None),
        ],
    );
    assert_eq!(
        resolve_type_ref_to_id(db, &conflicting_explicit, &type_ref("Dup")),
        None,
        "conflicting explicit imports must resolve to None (ambiguous)"
    );

    // 2. Conflicting star imports -> Ambiguous -> None.
    let conflicting_star =
        import_map_with(db, use_sf, &[star_import(&["a"]), star_import(&["b"])]);
    assert_eq!(
        resolve_type_ref_to_id(db, &conflicting_star, &type_ref("Dup")),
        None,
        "conflicting star imports must resolve to None (ambiguous)"
    );

    // 3. Star-imported typealias expands to its target class.
    let star_alias = import_map_with(db, use_sf, &[star_import(&["a"])]);
    assert_eq!(
        resolve_type_ref_to_id(db, &star_alias, &type_ref("Alias"))
            .map(|id| id.fqn(db).display()),
        Some("a.Target".to_string()),
        "star-imported typealias must resolve to its target class"
    );

    // 4. Renamed import `import a.B as C` binds `C` and hides `B` even beside `import a.*`.
    let renamed = import_map_with(
        db,
        use_sf,
        &[named_import(&["a", "B"], Some("C")), star_import(&["a"])],
    );
    assert_eq!(
        resolve_type_ref_to_id(db, &renamed, &type_ref("C")).map(|id| id.fqn(db).display()),
        Some("a.B".to_string()),
        "renamed import must bind its alias name"
    );
    assert_eq!(
        resolve_type_ref_to_id(db, &renamed, &type_ref("B")),
        None,
        "renamed import `import a.B as C` must hide `a.B` under its original name"
    );

    // 5. Accessible classifier outranks inaccessible one without ambiguity.
    let visibility_ranked = import_map_with(
        db,
        use_sf,
        &[star_import(&["priv"]), star_import(&["pubpkg"])],
    );
    assert_eq!(
        resolve_type_ref_to_id(db, &visibility_ranked, &type_ref("Vis"))
            .map(|id| id.fqn(db).display()),
        Some("pubpkg.Vis".to_string()),
        "accessible classifier must outrank inaccessible one across star imports"
    );
}
