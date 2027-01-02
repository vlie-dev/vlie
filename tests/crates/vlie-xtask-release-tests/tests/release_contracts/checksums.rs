// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;
    use vlie_xtask_release::release::checksums::*;
    use vlie_xtask_release::release::platforms::PLATFORMS;

    fn archives(version: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for platform in &PLATFORMS {
            fs::write(dir.path().join(platform.archive(version)), platform.name).unwrap();
        }
        dir
    }

    #[test]
    fn a_changed_or_missing_file_fails_the_check() {
        let dir = archives("1.2.3");
        write(dir.path(), "1.2.3").unwrap();
        let archive = dir.path().join("vlie-1.2.3-win32-x64.zip");
        fs::write(&archive, "tampered").unwrap();
        assert!(check(dir.path()).is_err());
        assert!(check_file(dir.path(), "vlie-1.2.3-win32-x64.zip").is_err());
        check_file(dir.path(), "vlie-1.2.3-darwin-x64.tar.gz").unwrap();
        fs::remove_file(&archive).unwrap();
        assert!(check(dir.path()).is_err());
    }
}

#[test]
fn checksum_records_only_name_a_single_root_file() {
    use vlie_xtask_release::release::checksums::parse;

    let digest = "ab".repeat(32);
    let records = parse(&format!(
        "{digest}  file one.zip\r\n{digest}  another.tar.gz\n"
    ))
    .unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records["file one.zip"], digest);
    for name in [
        "",
        ".",
        "..",
        "../outside",
        "a/b",
        "a\\b",
        "C:outside",
        "file:stream",
    ] {
        assert!(parse(&format!("{digest}  {name}\n")).is_err(), "{name}");
    }
    for malformed in [
        String::new(),
        format!("{digest} one"),
        format!("{}  one", &digest[..63]),
        format!("{}  one", digest.to_uppercase()),
        format!("{}  one", "g".repeat(64)),
        format!("{digest}  one\n{digest}  one"),
    ] {
        assert!(parse(&malformed).is_err(), "{malformed}");
    }
}

use anyhow::Result;
use std::path::Path;
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_release::release::{checksums::*, platforms::AssetKind};

fn digest(files: &dyn FileSystem, path: &Path) -> Result<String> {
    sha256_reader(files.read_bytes(path)?.as_slice())
}

fn distribution() -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    for name in AssetKind::Archives.names("1.2.3") {
        files.put_file(Path::new("dist").join(&name), name.as_bytes());
    }
    files
}

#[test]
fn checksum_writer_and_verifier_use_exact_sorted_archive_records() {
    let dir = Path::new("dist");
    let mut files = distribution();
    write_with(&mut files, dir, "1.2.3", digest).unwrap();
    let names = AssetKind::Archives.names("1.2.3");
    let manifest = check_with(&files, dir, digest).unwrap();
    assert_eq!(manifest.keys().cloned().collect::<Vec<_>>(), names);
    let mut expected = String::new();
    for name in &names {
        let hash = digest(&files, &dir.join(name)).unwrap();
        let line = format!("{hash}  {name}\n");
        assert_eq!(
            files
                .read_bytes(&dir.join(format!("{name}.sha256")))
                .unwrap(),
            line.as_bytes()
        );
        expected.push_str(&line);
        check_file_with(&files, dir, name, digest).unwrap();
    }
    assert_eq!(
        files.read_bytes(&dir.join(SUMS)).unwrap(),
        expected.as_bytes()
    );
    assert!(
        check_file_with(&files, dir, "missing.zip", |_, _| panic!("no checksum"))
            .unwrap_err()
            .to_string()
            .contains("no checksum")
    );
    files.put_file(dir.join(&names[0]), b"corrupted");
    assert!(
        check_with(&files, dir, digest)
            .unwrap_err()
            .to_string()
            .contains("has the SHA-256")
    );
    assert!(
        check_file_with(&files, dir, &names[0], digest)
            .unwrap_err()
            .to_string()
            .contains("does not match")
    );
}

#[test]
fn checksum_writer_rejects_bad_inputs_before_publishing_sidecars_or_manifest() {
    let dir = Path::new("dist");
    let names = AssetKind::Archives.names("1.2.3");
    for problem in ["missing", "extra", "unreadable", "symlink", "output-link"] {
        let mut files = distribution();
        let asset = dir.join(names.last().unwrap());
        match problem {
            "missing" => files.remove_file(&asset).unwrap(),
            "extra" => files.put_file("dist/extra.zip", b"extra"),
            "unreadable" => files.set_failure(
                FileOperation::Read,
                &asset,
                std::io::ErrorKind::PermissionDenied,
            ),
            "symlink" => files.put_symlink(&asset, "../outside"),
            "output-link" => files.put_symlink(
                dir.join(format!("{}.sha256", names.last().unwrap())),
                "../outside",
            ),
            _ => unreachable!(),
        }
        assert!(
            write_with(&mut files, dir, "1.2.3", digest).is_err(),
            "{problem}"
        );
        assert!(files.entry_kind(&dir.join(SUMS)).is_err());
        for name in &names[..names.len() - 1] {
            assert!(
                files
                    .entry_kind(&dir.join(format!("{name}.sha256")))
                    .is_err(),
                "{problem}: {name}"
            );
        }
    }
    let mut files = distribution();
    files.put_directory("dist/extra.zip");
    assert!(
        names_with(&files, dir, &[".zip"])
            .unwrap_err()
            .to_string()
            .contains("not a regular asset")
    );
}

#[test]
fn checksum_hashes_stream_bytes_and_propagates_read_errors() {
    assert_eq!(
        sha256_reader(&b""[..]).unwrap(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_reader(&b"abc"[..]).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("broken read"))
        }
    }
    assert!(
        sha256_reader(Broken)
            .unwrap_err()
            .to_string()
            .contains("broken read")
    );
    assert!(record_for("bad\nname", &"ab".repeat(32)).is_err());
    assert!(record_for("name.zip", "bad digest").is_err());
}
