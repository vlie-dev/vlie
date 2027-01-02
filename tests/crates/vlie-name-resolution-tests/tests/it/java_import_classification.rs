// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::ImportItem;

use vlie_declaration_resolution::StarImportSource;
use vlie_declaration_resolution::import_map::{
    OWNER_SCAN_STEPS, StarPath, file_import_map, import_map_with, star_path,
};
use vlie_test_mocks::TestDb;

#[test]
fn empty_star_import_does_not_add_unnamed_package() {
    let mut db = TestDb::new();
    let (sf, file) = db.add_java("package bar; class X {}");
    db.seal_workspace();
    let index = vlie_declaration_index::ScopedTypeIndex::new(db.db(), file);
    let named = star_path(db.db(), Language::Java, &[], &index);
    assert!(matches!(named, StarPath::Missing));
    assert!(named.import(&[]).is_none());

    let map = import_map_with(db.db(), sf, &[ImportItem::Star { path: Box::new([]) }]);
    let has_unnamed = map.on_demand.iter().any(|star| {
        matches!(
            &star.source,
            StarImportSource::Package(pkg) if pkg.segments().is_empty()
        )
    });
    assert!(
        !has_unnamed,
        "an empty star import must not push an unnamed-package on-demand source"
    );
}

#[test]
fn owner_scan_steps_are_linear_for_deep_nested_star_import() {
    use std::fmt::Write as _;

    // 20-deep nested Java class `p.C0.C1...C19`.
    let mut decl = String::from("package p;\n");
    for i in 0..20 {
        let _ = writeln!(
            decl,
            "public {}class C{i} {{",
            if i == 0 { "" } else { "static " }
        );
    }
    for _ in 0..20 {
        decl.push_str("}\n");
    }

    // 20-segment unresolved star import: `p`, `C0`..`C17`, `Missing`.
    let k = 20usize;
    let mut nested_path = String::from("p");
    for i in 0..18 {
        let _ = write!(nested_path, ".C{i}");
    }
    nested_path.push_str(".Missing");
    let nested_src = format!("package q;\nimport {nested_path}.*;\nclass Use {{}}");

    let mut pkg_path = String::from("a0");
    for i in 1..k {
        let _ = write!(pkg_path, ".a{i}");
    }
    let pkg_src = format!("package q;\nimport {pkg_path}.*;\nclass Use2 {{}}");

    let mut db = TestDb::new();
    db.add_java(&decl);
    let (nested_sf, _) = db.add_java(&nested_src);
    let (pkg_sf, _) = db.add_java(&pkg_src);
    db.seal_workspace();

    OWNER_SCAN_STEPS.with(|steps| steps.set(0));
    let nested_map = file_import_map(db.db(), nested_sf);
    let nested_steps = OWNER_SCAN_STEPS.with(|steps| steps.get());
    assert!(
        nested_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnresolvedImport),
        "unresolved nested member star import must emit J03001, got {:?}",
        nested_map.diagnostics
    );
    assert!(
        nested_steps <= 2 * k,
        "owner scan must be strictly linear (<= {}), got {nested_steps} (quadratic would be ~{})",
        2 * k,
        k * (k + 1) / 2
    );

    OWNER_SCAN_STEPS.with(|steps| steps.set(0));
    let pkg_map = file_import_map(db.db(), pkg_sf);
    let pkg_steps = OWNER_SCAN_STEPS.with(|steps| steps.get());
    assert!(
        pkg_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::PackageDoesNotExist),
        "unresolved package star import must emit J03002, got {:?}",
        pkg_map.diagnostics
    );
    assert!(
        pkg_steps <= 2 * k,
        "package star owner scan must be strictly linear (<= {}), got {pkg_steps}",
        2 * k
    );
}
