// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression test for library document text change detection (REQ-9875).

use std::path::Path;

use vlie_lsp_delivery::refresh::changed_library_documents;
use vlie_lsp_editor_state::library_documents::text_hash;
use vlie_salsa::VlieDatabase;

/// REQ-9875: a served document whose text the classpath now gives
/// differently is found changed, and one served as it
/// is now isn't. A machine without a JDK has no class to serve.
#[test]
fn a_served_document_with_new_text_is_changed() {
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        return;
    };
    let mut db = VlieDatabase::new();
    let entry = vlie_salsa::JarEntry::new(image, [9u8; 16]);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
    let classpath = vlie_salsa::ClasspathInput::new(&db, jars);
    db.set_classpath(classpath);
    let path = format!("/{}/java/lang/String.java", "09".repeat(16));
    let now = vlie_ide_declaration_rendering::library::library_document_at(&db, &path).unwrap();
    let hash = text_hash(&now.text);
    assert!(changed_library_documents(&db, &[(path.clone(), hash)]).is_empty());
    // The text a stub had before a source archive replaced it.
    assert_eq!(
        changed_library_documents(&db, &[(path.clone(), hash ^ 1)]),
        [path]
    );
    let gone = format!("/{}/java/lang/NoSuchClass.java", "09".repeat(16));
    assert!(changed_library_documents(&db, &[(gone, 0)]).is_empty());
}
