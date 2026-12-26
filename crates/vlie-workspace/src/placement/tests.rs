// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::bootstrap::bootstrap_workspace;

/// A stray file beside the text lies outside the synced build, so the
/// text takes the module of a built file instead, and adding it again
/// lists it once.
#[test]
fn a_text_is_placed_by_the_files_the_build_compiles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".", "dependencies": [],
        "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}]
    }]});
    std::fs::create_dir_all(root.join(".vlie")).expect("directory");
    std::fs::create_dir_all(root.join("src/main/java")).expect("directory");
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).expect("model");
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").expect("source");
    std::fs::write(root.join("Stray.java"), "class Stray {}").expect("source");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let stray = vfs.lookup(&root.join("Stray.java")).expect("indexed");
    let build = db.default_build().expect("a synced build");
    assert!(!build.builds(&db, stray));

    let mut add = |db: &mut vlie_salsa::VlieDatabase| {
        add_text_file(
            db,
            &mut vfs,
            &root.join("<stdin>"),
            FileLanguage::Java,
            Arc::from("class B {}"),
        )
        .expect("a workspace")
    };
    let text = add(&mut db);
    assert_eq!(add(&mut db), text);

    let modules = db.module_assignments().expect("modules");
    assert_eq!(modules.module_of(&db, text).as_deref(), Some(":app"));
    let build = db.default_build().expect("a synced build");
    assert!(build.builds(&db, text));
    let workspace = db.workspace().expect("a workspace");
    let listed = workspace
        .files(&db)
        .iter()
        .filter(|&&id| id == text)
        .count();
    assert_eq!(listed, 1);
}
