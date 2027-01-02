// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::path::Path;
use vlie_binary_archives::automatic_module::identified_jar_module;
use vlie_binary_archives::jar::MAX_ENTRY_BYTES;
use vlie_binary_archives::{
    archive_module, archive_version_fingerprint, automatic_module_name, declared_archive_module,
    manifest_class_path, manifest_class_path_from_file,
};

fn name_from_archive_file(file: &str) -> SmolStr {
    let dir = tempfile::tempdir().unwrap();
    let original = write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\n");
    let named = dir.path().join(file);
    std::fs::rename(original, &named).unwrap();
    automatic_module_name(&named).expect("an automatic module name")
}

#[test]
fn derives_name_from_simple_versioned_filename() {
    assert_eq!(
        name_from_archive_file("simpleclient-0.16.0.jar"),
        "simpleclient"
    );
}

#[test]
fn derives_name_replacing_dashes_with_dots() {
    assert_eq!(
        name_from_archive_file("micrometer-core-1.12.0.jar"),
        "micrometer.core"
    );
    assert_eq!(
        name_from_archive_file("metrics-healthchecks-4.2.19.jar"),
        "metrics.healthchecks"
    );
}

#[test]
fn derives_name_with_no_version_suffix() {
    assert_eq!(name_from_archive_file("guava.jar"), "guava");
}

#[test]
fn derives_name_collapsing_multiple_separators() {
    assert_eq!(
        name_from_archive_file("some_lib--v2-1.0.jar"),
        "some.lib.v2"
    );
}

#[test]
fn manifest_automatic_module_name_missing_jar_returns_none() {
    assert_eq!(
        declared_archive_module(Path::new("/nonexistent/path.jar")).map(|m| m.name),
        None
    );
}

/// Build a real (in-memory-then-on-disk) JAR containing only a
/// `META-INF/MANIFEST.MF` with the given contents, for testing manifest
/// reading against an actual zip archive rather than hand-parsing.
fn write_manifest_only_jar(dir: &std::path::Path, manifest: &str) -> std::path::PathBuf {
    let jar_path = dir.join("test.jar");
    let file = std::fs::File::create(&jar_path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file::<_, ()>("META-INF/MANIFEST.MF", Default::default())
        .unwrap();
    std::io::Write::write_all(&mut writer, manifest.as_bytes()).unwrap();
    writer.finish().unwrap();
    jar_path
}

#[test]
fn reads_a_manifest_class_path_against_the_archives_directory() {
    // REQ-6966: javac adds each entry of `Class-Path`, a continuation
    // line included, read against the archive's directory.
    let dir = tempfile::TempDir::new().unwrap();
    let jar = write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\nClass-Path: mchange-commons-java-0.2.15.jar lib/der\n by.jar\n",
    );
    assert_eq!(
        manifest_class_path(&jar),
        [
            dir.path().join("mchange-commons-java-0.2.15.jar"),
            dir.path().join("lib/derby.jar"),
        ]
    );
}

#[test]
fn module_identity_requires_a_readable_archive_and_descriptor() {
    use std::io::Write;
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("valid.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("META-INF/MANIFEST.MF", options).unwrap();
    zip.write_all(b"Manifest-Version: 1.0\nAutomatic-Module-Name: valid.module\n")
        .unwrap();
    zip.start_file("module-info.class", options).unwrap();
    zip.write_all(b"broken").unwrap();
    zip.finish().unwrap();
    assert_eq!(archive_module(&path), None);
    assert_eq!(declared_archive_module(&path), None);
    assert_eq!(identified_jar_module(&path, None).0, None);

    std::fs::write(&path, b"broken zip").unwrap();
    assert_eq!(archive_module(&path), None);
    assert_eq!(identified_jar_module(&path, None), (None, None));
}

#[test]
fn module_identity_rejects_invalid_manifest_names_without_filename_fallback() {
    let dir = tempfile::TempDir::new().unwrap();
    for name in ["a..b", "org.class", "3bad", "", " spaced", "spaced "] {
        let path = write_manifest_only_jar(
            dir.path(),
            &format!("Manifest-Version: 1.0\nAutomatic-Module-Name: {name}\n"),
        );
        assert_eq!(automatic_module_name(&path), None, "{name:?}");
        assert_eq!(declared_archive_module(&path), None, "{name:?}");
    }
    let path = write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\nAutomatic-Module-Name: α.β\n",
    );
    assert_eq!(automatic_module_name(&path).as_deref(), Some("α.β"));
}

#[test]
fn module_identity_uses_javac_filename_version_boundaries() {
    for (file, name) in [
        ("a-3beta.jar", "a.3beta"),
        ("a-12v-b-93.jar", "a.12v.b"),
        ("a-3-SNAPSHOT.jar", "a.3.SNAPSHOT"),
        ("a-3.0-SNAPSHOT.jar", "a"),
        ("3invalid.jar", "3invalid"),
    ] {
        assert_eq!(name_from_archive_file(file), name, "{file}");
    }
    let dir = tempfile::tempdir().unwrap();
    let jar = write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\n");
    let empty = dir.path().join("....jar");
    std::fs::rename(jar, &empty).unwrap();
    assert_eq!(archive_module(&empty), None);
}

#[test]
fn versioned_module_descriptors_require_manifest_opt_in_and_release() {
    use std::io::Write;
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("release-view.jar");
    let db = vlie_salsa::VlieDatabase::new();
    for (manifest, release, expected) in [
        ("Manifest-Version: 1.0\n", 17, "release.view"),
        (
            "Manifest-Version: 1.0\nMulti-Release: true\n",
            11,
            "release.view",
        ),
        ("Manifest-Version: 1.0\nMulti-Release: true\n", 17, "api"),
    ] {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", options).unwrap();
        zip.write_all(manifest.as_bytes()).unwrap();
        zip.start_file("META-INF/versions/17/module-info.class", options)
            .unwrap();
        zip.write_all(include_bytes!("../fixtures/modules/api/module-info.class"))
            .unwrap();
        zip.finish().unwrap();
        let hash = archive_version_fingerprint(&path);
        let jar = vlie_salsa::JarEntry::at_release(path.clone(), hash, release).jar_id(&db);
        assert_eq!(
            vlie_library_index::jar_module(&db, jar).unwrap().name,
            expected
        );
    }
}

#[test]
fn manifest_attributes_use_the_main_section_and_ignore_ascii_case() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\r\nautomatic-module-name: actual.module\r\n\r\nName: p/A.class\r\nAutomatic-Module-Name: ignored.module\r\nClass-Path: ignored.jar\r\n",
    );
    assert_eq!(automatic_module_name(&path).unwrap(), "actual.module");
    assert!(manifest_class_path(&path).is_empty());
}

#[test]
fn manifest_class_path_uses_the_open_archive_after_recreation() {
    let dir = tempfile::tempdir().unwrap();
    let jar = write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\nClass-Path: old.jar\n");
    let file = vlie_runtime::filesystem::open_read(&jar).unwrap();
    std::fs::rename(&jar, dir.path().join("old-archive.jar")).unwrap();
    write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\nClass-Path: new.jar\n");
    assert_eq!(
        manifest_class_path_from_file(&jar, file),
        [dir.path().join("old.jar")]
    );
}

#[test]
fn reads_automatic_module_name_from_a_real_manifest() {
    let dir = tempfile::TempDir::new().unwrap();
    let jar = write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\nAutomatic-Module-Name: org.slf4j\n",
    );
    assert_eq!(
        declared_archive_module(&jar).map(|m| m.name),
        Some(SmolStr::new("org.slf4j"))
    );
    assert_eq!(automatic_module_name(&jar), Some(SmolStr::new("org.slf4j")));
}

#[test]
fn a_declared_module_needs_a_descriptor_or_a_manifest_name() {
    // ADR-0678: Gradle's module detector takes an archive named by its
    // manifest, or a directory with a descriptor, and leaves an archive
    // whose module name only its file name gives on the class path.
    let named = tempfile::TempDir::new().unwrap();
    let jar = write_manifest_only_jar(
        named.path(),
        "Manifest-Version: 1.0\nAutomatic-Module-Name: de.siegmar.fastcsv\n",
    );
    assert_eq!(
        declared_archive_module(&jar).map(|m| m.name),
        Some(SmolStr::new("de.siegmar.fastcsv"))
    );
    let klib = named.path().join("named.klib");
    std::fs::rename(&jar, &klib).unwrap();
    assert!(declared_archive_module(&klib).is_none());
    assert!(archive_module(&klib).is_none());
    assert!(identified_jar_module(&klib, None).0.is_none());
    let plain = tempfile::TempDir::new().unwrap();
    let jar = write_manifest_only_jar(plain.path(), "Manifest-Version: 1.0\n");
    assert_eq!(declared_archive_module(&jar), None);
    assert!(declared_archive_module(&plain.path().join("missing.jar")).is_none());
    let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modules");
    assert_eq!(
        declared_archive_module(&modules.join("api")).map(|m| m.name),
        Some(SmolStr::new("api"))
    );
    assert_eq!(declared_archive_module(&modules.join("classes-only")), None);
    assert_eq!(
        declared_archive_module(&modules.join("api")),
        archive_module(&modules.join("api"))
    );
}

#[test]
fn a_class_directory_is_a_module_only_with_a_descriptor() {
    // `tests/fixtures/modules/api` is javac 25's output for `module api {}`
    // with one class of package `api`; `classes-only` holds the class
    // alone.
    let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modules");
    let exploded = archive_module(&modules.join("api")).unwrap();
    assert_eq!(exploded.name, "api");
    let descriptor = exploded.descriptor.unwrap();
    assert!(descriptor.exports.is_empty());
    assert_eq!(archive_module(&modules.join("classes-only")), None);

    let dir = tempfile::tempdir().unwrap();
    let copied = dir.path().join("module-info.class");
    std::fs::copy(modules.join("api/module-info.class"), &copied).unwrap();
    assert_eq!(declared_archive_module(dir.path()).unwrap().name, "api");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&copied)
        .unwrap()
        .set_len(MAX_ENTRY_BYTES + 1)
        .unwrap();
    assert!(archive_module(dir.path()).is_none());
}

#[test]
fn falls_back_to_filename_when_manifest_has_no_automatic_module_name() {
    let dir = tempfile::TempDir::new().unwrap();
    let jar_path = dir.path().join("guava-32.1.0-jre.jar");
    let file = std::fs::File::create(&jar_path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file::<_, ()>("META-INF/MANIFEST.MF", Default::default())
        .unwrap();
    std::io::Write::write_all(&mut writer, b"Manifest-Version: 1.0\n").unwrap();
    writer.finish().unwrap();

    assert_eq!(declared_archive_module(&jar_path).map(|m| m.name), None);
    assert_eq!(
        automatic_module_name(&jar_path),
        Some(SmolStr::new("guava"))
    );
}
