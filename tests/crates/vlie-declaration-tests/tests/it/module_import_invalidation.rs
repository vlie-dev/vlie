// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_declaration_visibility::module_imports::{
    module_import_packages, workspace_module_descriptors,
};
use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

#[test]
fn module_descriptor_edit_updates_packages_and_body_edit_backdates() {
    let mut db = TestDb::new();
    let (mod_sf, _) = db.add_file_at(
        "/w/lib/module-info.java",
        "module my.lib { exports com.lib.a; }",
        Language::Java,
    );
    let (code_sf, code_file) = db.add_file_at(
        "/w/app/Use.java",
        "class Use { void f() { int x = 1; } }",
        Language::Java,
    );
    db.seal_workspace();

    let desc_before = workspace_module_descriptors(db.db());
    assert_eq!(
        module_import_packages(db.db(), code_file, "my.lib").as_deref(),
        Some(&[SmolStr::new("com.lib.a")][..])
    );

    // Editing a non-module-info source file leaves descriptors equal.
    let before = module_import_packages(db.db(), code_file, "my.lib").unwrap();
    db.set_file_text(code_sf, "class Use { void f() { int x = 2; } }");
    assert_eq!(desc_before, workspace_module_descriptors(db.db()));
    let after = module_import_packages(db.db(), code_file, "my.lib").unwrap();
    assert!(
        Arc::ptr_eq(&before, &after),
        "a body edit recomputed the export closure"
    );

    // Editing module-info.java updates exported packages immediately.
    db.set_file_text(
        mod_sf,
        "module my.lib { exports com.lib.a; exports com.lib.b; }",
    );
    assert_eq!(
        module_import_packages(db.db(), code_file, "my.lib").as_deref(),
        Some(&[SmolStr::new("com.lib.a"), SmolStr::new("com.lib.b")][..])
    );
}
