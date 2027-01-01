// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_archives::automatic_module::archive_module;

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
fn opened_archive_uses_its_own_manifest_after_path_replacement() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\nAutomatic-Module-Name: original.module\n",
    );
    let mut archive = vlie_binary_archives::jar::open_archive(&path).unwrap();
    std::fs::rename(&path, dir.path().join("old.jar")).unwrap();
    write_manifest_only_jar(
        dir.path(),
        "Manifest-Version: 1.0\nAutomatic-Module-Name: replacement.module\n",
    );
    assert_eq!(
        archive_module(&mut archive, None, Some(&path))
            .unwrap()
            .unwrap()
            .name,
        "original.module"
    );
}
