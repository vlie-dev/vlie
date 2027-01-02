// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::ErrorKind;
use std::path::PathBuf;
use vlie_core::ContentHash;
use vlie_workspace::freshness::*;

#[test]
fn a_changed_class_directory_service_descriptor_invalidates_bootstrap() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let services = root.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    let descriptor = services.join("p.Svc");
    std::fs::write(&descriptor, "p.One\n").unwrap();
    let stamps = [ArchiveAccess::Ordinary, ArchiveAccess::Authorized].map(|access| ArchiveStamp {
        path: root.to_owned(),
        hash: ArchiveStamp::hash(root, access),
        access,
    });
    assert!(stamps[0].hash.is_some() && stamps[0].hash == stamps[1].hash);
    assert!(stamps.iter().all(ArchiveStamp::is_current));
    std::fs::write(&descriptor, "p.Two\n").unwrap();
    assert!(!stamps.iter().any(ArchiveStamp::is_current));
}

#[cfg(unix)]
#[test]
fn an_unreadable_processor_subdirectory_omits_the_entry_until_it_is_readable() {
    use std::os::unix::fs::PermissionsExt;
    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("processors");
    let unreadable = directory.join("unreadable");
    let class = directory.join("Processor.class");
    std::fs::create_dir_all(&unreadable).unwrap();
    std::fs::write(&class, b"processor").unwrap();
    std::fs::write(unreadable.join("Hidden.class"), b"hidden").unwrap();
    let mode = RestoreMode(unreadable.clone());
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();

    let root = temp.path();
    let mut module = super::workspace_bootstrap_fixture::java_module("app", None, None);
    std::fs::create_dir_all(root.join("app/src/main/java")).unwrap();
    std::fs::write(root.join("app/src/main/java/A.java"), "class A {}").unwrap();
    module.compiler.as_mut().unwrap().java_compiler_args = vec![
        "-processorpath".into(),
        directory.to_string_lossy().into_owned(),
    ];
    let model = super::workspace_bootstrap_fixture::project(vec![module]);
    vlie_sync_core::write_project_config(root, &model).unwrap();
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    // Neither reader gives part of a tree a content identity.
    let options = db.compiler_options().unwrap();
    assert!(options.processor_archives(&db).is_empty());
    assert!(vlie_sync_core::compute_jar_hash(&directory).is_err());
    let stamps = ArchiveStamp::of(&db, &[], Default::default());
    let stamp = stamps.iter().find(|stamp| stamp.path == directory).unwrap();
    assert!(stamp.is_current());
    drop(mode);
    assert!(!stamp.is_current());
}

/// Bootstrap fingerprints retain raw metadata bytes and missing inputs.
#[test]
fn bootstrap_metadata_preserves_raw_content_identities() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let metadata = root.join(".vlie");
    let model = metadata.join("project.json");
    let captured = metadata.join("captured.json");
    let lock = metadata.join("extensions.lock");
    let config = root.join(".vlie.toml");

    let missing = BootstrapSettings::read(root, Some(&config));
    for fingerprint in [missing.model, missing.captured, missing.extension_lock] {
        assert_eq!(fingerprint, Err(ErrorKind::NotFound));
    }

    assert_eq!(
        missing.config.unwrap().settings,
        Err(Err(ErrorKind::NotFound))
    );

    std::fs::create_dir(&metadata).unwrap();
    let model_bytes = b"{}\r\n";
    let captured_bytes = b"[]\n";
    let lock_bytes = b"lock\xff\n";
    let config_bytes = b"[analysis]\r\njobs = 2\r\n";
    std::fs::write(&model, model_bytes).unwrap();
    std::fs::write(&captured, captured_bytes).unwrap();
    std::fs::write(&lock, lock_bytes).unwrap();
    std::fs::write(&config, config_bytes).unwrap();

    let saved = BootstrapSettings::read(root, Some(&config));
    assert_eq!(saved.model, Ok(ContentHash::of_bytes(model_bytes)));
    assert_eq!(saved.captured, Ok(ContentHash::of_bytes(captured_bytes)));
    assert_eq!(saved.extension_lock, Ok(ContentHash::of_bytes(lock_bytes)));
    assert_eq!(
        saved.config.as_ref().unwrap().settings,
        Ok(vlie_workspace::ProjectSettings::new(
            &vlie_project_model::load(&config).unwrap(),
            root
        ))
    );
    std::fs::write(&config, "[analysis]\njobs = 2\n[daemon]\nenabled = false\n").unwrap();
    assert!(saved == BootstrapSettings::read(root, Some(&config)));
    std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
    assert!(saved != BootstrapSettings::read(root, Some(&config)));
    std::fs::write(&config, config_bytes).unwrap();

    // A same-length replacement also invalidates the bootstrap identity.
    std::fs::write(&captured, b"{}\n").unwrap();
    let changed = BootstrapSettings::read(root, Some(&config));
    assert!(saved != changed);
    assert_eq!(changed.captured, Ok(ContentHash::of_bytes(b"{}\n")));
}

#[test]
fn archive_stamp_detects_missing_modified_and_new_archives() {
    let directory = tempfile::tempdir().unwrap();
    let jar = directory.path().join("dep.jar");
    let missing = directory.path().join("absent.jar");
    std::fs::write(&jar, b"v1").unwrap();

    let initial = vec![ArchiveStamp {
        hash: ArchiveStamp::hash(&jar, ArchiveAccess::Ordinary),
        path: jar.clone(),
        access: ArchiveAccess::Ordinary,
    }];
    let db = vlie_salsa::VlieDatabase::default();
    let stamps = ArchiveStamp::of(&db, std::slice::from_ref(&missing), initial);
    assert!(stamps.iter().all(ArchiveStamp::is_current));

    std::fs::write(&jar, b"v2-modified").unwrap();
    assert!(!stamps.iter().all(ArchiveStamp::is_current));

    std::fs::write(&jar, b"v1").unwrap();
    assert!(stamps.iter().all(ArchiveStamp::is_current));

    std::fs::write(&missing, b"arrived").unwrap();
    assert!(!stamps.iter().all(ArchiveStamp::is_current));
}
