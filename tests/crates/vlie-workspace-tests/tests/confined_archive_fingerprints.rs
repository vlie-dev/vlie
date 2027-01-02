// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::{fs, path::Path};
use vlie_runtime::filesystem;

#[test]
fn confined_archive_fingerprints_reject_substituted_and_ungranted_paths() {
    let workspace = tempfile::tempdir().unwrap();
    let outside_temp = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside_temp.path().canonicalize().unwrap();
    filesystem::install(root.clone(), vec![]).unwrap();
    let source = root.join("A.java");
    fs::write(&source, "old").unwrap();
    let external = outside.join("outside.star");
    fs::write(&external, "secret").unwrap();
    assert!(vlie_runtime::hash_authorized_classpath_entry_cached(&external).is_err());
    assert_eq!(
        vlie_runtime::hash_authorized_classpath_entry_cached(&source).unwrap(),
        vlie_core::ContentHash::of("old"),
    );
    let mut db = vlie_salsa::VlieDatabase::new();
    let javac = std::sync::Arc::new(vlie_salsa::JavacOptions {
        processor_path: Some(vec![external]),
        ..Default::default()
    });
    let compiler_options = vlie_salsa::CompilerOptions::builder(
        Default::default(),
        Default::default(),
        javac,
        Default::default(),
        Default::default(),
    )
    .new(&db);
    db.set_compiler_options(compiler_options);
    let missing_archive = outside.join("outside.jar");
    fs::write(&missing_archive, b"outside archive").unwrap();

    let generated = root.join("generated");
    let generated_class = generated.join("p").join("G.class");
    let external_class = outside.join("p").join("G.class");
    fs::create_dir_all(generated_class.parent().unwrap()).unwrap();
    fs::create_dir_all(external_class.parent().unwrap()).unwrap();
    fs::write(&generated_class, b"generated").unwrap();
    fs::write(&external_class, b"generated").unwrap();
    let hash = vlie_runtime::hash_authorized_classpath_entry_cached(&generated_class).unwrap();
    let captured = vlie_salsa::ExternalDiagnostics::builder(
        Default::default(),
        vec![vlie_salsa::GeneratedClassFile {
            module: None,
            name: "p.G".into(),
            root: vlie_salsa::JarEntry::new(generated.clone(), *hash.as_bytes()),
            class_path: "p/G.class".into(),
        }]
        .into(),
    )
    .new(&db);
    db.set_external_diagnostics(captured);
    let stamps = vlie_workspace::ArchiveStamp::of(&db, &[missing_archive], Default::default());
    assert_eq!(stamps.len(), 3);
    assert!(
        stamps.iter().all(vlie_workspace::ArchiveStamp::is_current),
        "refused archive paths must retain absent fingerprints"
    );
    fs::rename(&generated, root.join("parked-generated")).unwrap();
    link_dir(outside_temp.path(), &workspace.path().join("generated")).unwrap();
    assert_eq!(
        stamps.iter().filter(|stamp| !stamp.is_current()).count(),
        1,
        "an identical class behind a substituted parent is not an authorized generated class"
    );
    assert_eq!(fs::read(external_class).unwrap(), b"generated");
}

#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("mklink failed"))
    }
}
