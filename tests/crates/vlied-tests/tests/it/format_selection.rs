// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_salsa::{Db, VlieDatabase};
use vlie_vfs::Vfs;
use vlied_format::{FmtOptions, discover_targets, run_fmt};

#[test]
fn explicit_source_uses_its_projects_encoding_without_rewriting_siblings() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[{"id":"app",
            "source_roots":[{"path":"src","kind":"source","language":"java"}],
            "compiler":{"java_compiler_args":["-encoding","UTF-16LE"]}}]}"#,
    )
    .unwrap();
    let file = root.join("src/A.java");
    let sibling = root.join("src/B.kt");
    let utf16 = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    std::fs::write(&file, utf16("class A{}")).unwrap();
    std::fs::write(&sibling, "class B{}").unwrap();
    let opts = FmtOptions {
        paths: vec![file.clone()],
        ..FmtOptions::default()
    };
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let targets = discover_targets(
        &opts.paths,
        &mut db,
        &mut vfs,
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(targets, [(file.clone(), Language::Java)]);
    let id = vfs.lookup(&sibling).unwrap();
    assert!(db.workspace().unwrap().files(&db).contains(&id));
    let outcome = run_fmt(&opts, std::io::empty()).unwrap();
    assert_eq!(outcome.files_checked, 1);
    assert_eq!(std::fs::read(&file).unwrap(), utf16("class A {}\n"));
    assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "class B{}");
    assert!(
        run_fmt(&opts, std::io::empty())
            .unwrap()
            .files_changed
            .is_empty()
    );
}
