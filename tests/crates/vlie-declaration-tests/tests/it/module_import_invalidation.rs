// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_declaration_visibility::module_import_packages;
use vlie_salsa::Language;
use vlie_salsa::TestDb;

#[test]
fn module_descriptor_edit_updates_packages_and_body_edit_backdates() {
    let log = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&log));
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

    assert_eq!(
        module_import_packages(db.db(), code_file, "my.lib").as_deref(),
        Some(&[SmolStr::new("com.lib.a")][..])
    );

    // Editing a non-module-info source file leaves descriptors equal.
    let before = module_import_packages(db.db(), code_file, "my.lib").unwrap();
    db.set_file_text(code_sf, "class Use { void f() { int x = 2; } }");
    *log.lock() = Some(Vec::new());
    let after = module_import_packages(db.db(), code_file, "my.lib").unwrap();
    let events: Vec<String> = log.lock().take().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| event.contains("workspace_module_descriptors(")),
        "{events:#?}"
    );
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
