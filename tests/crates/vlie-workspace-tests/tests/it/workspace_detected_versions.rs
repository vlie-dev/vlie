// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap::{
    apply_workspace_scan, discovery::discover_modules, resolve_modules,
};

#[test]
fn undetected_root_inherits_configured_target_on_an_older_jdk() {
    use vlie_core::JavaVersion;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}").unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
    let root_src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&root_src).unwrap();
    std::fs::write(root_src.join("Root.java"), "class Root {}").unwrap();
    let submodule = tmp.path().join("pinned");
    let sub_src = submodule.join("src/main/java");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::write(
        submodule.join("build.gradle"),
        "sourceCompatibility = \"27\"\n",
    )
    .unwrap();
    std::fs::write(sub_src.join("Pinned.java"), "class Pinned {}").unwrap();
    for detected in [JavaVersion::V21, JavaVersion::V25, JavaVersion::V27] {
        let mut vfs = Vfs::new();
        let reader = vfs.disk_reader();
        let mut db = VlieDatabase::new();
        let discovered = discover_modules(
            tmp.path(),
            &reader,
            resolve_modules(tmp.path()),
            &FxHashMap::default(),
            None,
            None,
            detected,
        );
        let report = apply_workspace_scan(&mut db, &mut vfs, discovered.read(&reader, || {}));
        let java_files: Vec<_> = report
            .files_indexed
            .into_iter()
            .filter(|&file| {
                vfs.file_path(file)
                    .extension()
                    .is_some_and(|ext| ext == "java")
            })
            .collect();
        assert_eq!(java_files.len(), 3);
        let mut config = vlie_project_model::Config::default();
        for target in [None, Some(JavaVersion(11)), Some(JavaVersion::V26), None] {
            config.project.java_version = target;
            vlie_workspace::apply_language_versions(&mut db, &config);
            for &file in &java_files {
                let pinned = vfs.file_path(file).file_name().unwrap() == "Pinned.java";
                let expected = if pinned {
                    JavaVersion::V27
                } else {
                    target.unwrap_or(JavaVersion::LATEST)
                };
                let versions = vlie_salsa::resolve_target_versions(&db, file);
                assert_eq!(versions.java, expected, "{:?}", vfs.file_path(file));
                assert_eq!(versions.java_compiler, detected.max(expected));
                assert_eq!(
                    db.language_versions()
                        .unwrap()
                        .overrides(&db)
                        .contains_key(&file),
                    pinned
                );
            }
        }
    }
}
