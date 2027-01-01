// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A confined writer's filesystem authority survives preflight substitutions.

use vlie_test_support as _;

use std::{fs, path::Path};

use vlie_core::ContentHash;
use vlie_runtime::filesystem;
use vlie_workspace_writes::write::{
    FileCreate, FileReplacement, WriteBatch, WriteError, WriteOptions, list_unfinished_runs,
    restore, write_batch, write_batch_stopping_after_commit,
};

#[test]
fn confined_writer_refuses_preflight_substitution_and_recovers() {
    let workspace = tempfile::tempdir().unwrap();
    let outside_temp = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside_temp.path().canonicalize().unwrap();
    filesystem::install(root.clone(), vec![]).unwrap();

    let source = root.join("A.java");
    fs::write(&source, "old").unwrap();
    let parent = root.join("src");
    fs::create_dir(&parent).unwrap();
    let target = parent.join("K.kt");
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
        creates: vec![FileCreate::new(&target, "class K")],
        ..WriteBatch::default()
    };
    let result = write_batch(&root, &batch, &options, |_| {
        fs::remove_dir(&parent)?;
        link_dir(outside_temp.path(), &workspace.path().join("src"))?;
        Ok(Vec::new())
    });
    assert!(matches!(result, Err(WriteError::RolledBack { .. })));
    assert_eq!(fs::read_to_string(&source).unwrap(), "old");
    assert!(!outside.join("K.kt").exists());
    #[cfg(unix)]
    fs::remove_file(&parent).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&parent).unwrap();
    fs::create_dir(&parent).unwrap();

    // Substituting a replacement input after preflight must refuse the
    // backup read itself before any source mutation or durable run remains.
    let nested_source = parent.join("Nested.java");
    let external_source = outside.join("Nested.java");
    fs::write(&nested_source, "inside original").unwrap();
    fs::write(&external_source, "outside secret").unwrap();
    let parked = root.join("parked-src");
    let read_batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &nested_source,
            ContentHash::of("inside original"),
            "changed",
        )],
        ..WriteBatch::default()
    };
    let refused = write_batch(&root, &read_batch, &options, |_| {
        fs::rename(&parent, &parked)?;
        link_dir(outside_temp.path(), &workspace.path().join("src"))?;
        Ok(Vec::new())
    });
    assert!(matches!(refused, Err(WriteError::Io { path, .. }) if path == nested_source));
    assert_eq!(
        fs::read_to_string(&external_source).unwrap(),
        "outside secret"
    );
    assert_eq!(
        fs::read_to_string(parked.join("Nested.java")).unwrap(),
        "inside original"
    );
    assert!(list_unfinished_runs(&root).unwrap().is_empty());
    #[cfg(unix)]
    fs::remove_file(&parent).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&parent).unwrap();
    fs::rename(&parked, &parent).unwrap();

    // A real interrupted transaction can still restore the original state.
    let Err(WriteError::CleanupFailed { run_id, .. }) =
        write_batch_stopping_after_commit(&root, &batch, &options)
    else {
        panic!("expected an interrupted committed run");
    };
    assert_eq!(fs::read_to_string(&source).unwrap(), "new");
    assert!(target.exists());
    let outcome = restore(&root, &run_id).unwrap();
    assert!(outcome.skipped.is_empty());
    assert_eq!(fs::read_to_string(&source).unwrap(), "old");
    assert!(!target.exists());

    // Extension and fingerprint readers share the same boundary.
    assert_eq!(
        vlie_workspace_extensions::read_source_file(&source).unwrap(),
        "old"
    );
    assert!(
        vlie_workspace_extensions::read_source_file(&root)
            .unwrap_err()
            .contains("isn't a regular file")
    );
    let external = outside.join("outside.star");
    fs::write(&external, "secret").unwrap();
    assert!(vlie_workspace_extensions::read_source_file(&external).is_err());
    assert!(vlie_runtime::hash_authorized_classpath_entry_cached(&external).is_err());
    assert_eq!(
        vlie_runtime::hash_authorized_classpath_entry_cached(&source).unwrap(),
        ContentHash::of("old"),
    );
    let link = root.join("linked");
    link_dir(outside_temp.path(), &workspace.path().join("linked")).unwrap();
    assert!(vlie_workspace_extensions::read_source_file(&link.join("outside.star")).is_err());
    fs::write(
        outside.join("lombok.config"),
        "lombok.addLombokGeneratedAnnotation = true",
    )
    .unwrap();
    fs::write(
        root.join("lombok.config"),
        format!("import {}", external.display()),
    )
    .unwrap();
    let config = vlie_workspace_extensions::read_extension_config(
        &root,
        &vlie_workspace_extensions::ConfigNames::bundled(),
    );
    assert_eq!(config.files.len(), 1);
    assert!(config.imported.is_empty());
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
