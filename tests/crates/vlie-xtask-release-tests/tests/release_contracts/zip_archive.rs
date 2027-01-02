// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use anyhow::Result;
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::{
        fs::{self, File},
        path::PathBuf,
    };
    use vlie_xtask_release::release::zip_archive::*;
    use zip::{DateTime, ZipArchive};

    #[test]
    fn writes_deflated_entries_at_archive_root() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = dir.path().join("stage");
        fs::create_dir(&stage)?;
        fs::write(stage.join("vlie.exe"), b"client-bytes")?;
        fs::write(stage.join("LICENSE"), b"Apache-2.0\n")?;
        let out = dir.path().join("out/vlie.zip");

        create_zip(
            &out,
            &stage,
            &[PathBuf::from("vlie.exe"), PathBuf::from("LICENSE")],
        )?;

        let mut archive = ZipArchive::new(File::open(&out)?)?;
        let mut read = BTreeMap::new();
        for idx in 0..archive.len() {
            let mut entry = archive.by_index(idx)?;
            // No clock of the build machine reaches the archive.
            assert_eq!(entry.last_modified(), Some(DateTime::default()));
            assert_eq!(entry.unix_mode().map(|mode| mode & 0o777), Some(0o644));
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            read.insert(entry.name()?.into_owned(), bytes);
        }
        assert_eq!(
            read.get("vlie.exe").map(Vec::as_slice),
            Some(b"client-bytes".as_slice())
        );
        assert_eq!(
            read.get("LICENSE").map(Vec::as_slice),
            Some(b"Apache-2.0\n".as_slice())
        );
        Ok(())
    }

    #[test]
    fn rejects_parent_traversal_and_missing_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("out.zip");
        assert!(create_zip(&out, dir.path(), &[PathBuf::from("../secret")]).is_err());
        assert!(create_zip(&out, dir.path(), &[PathBuf::from("missing.txt")]).is_err());
        Ok(())
    }

    #[test]
    fn a_failed_run_leaves_no_archive() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("LICENSE"), b"Apache-2.0\n")?;
        let out = dir.path().join("out.zip");
        let entries = [PathBuf::from("LICENSE"), PathBuf::from("missing.txt")];
        assert!(create_zip(&out, dir.path(), &entries).is_err());
        assert!(!out.exists());
        Ok(())
    }
}

#[test]
fn embedded_server_files_are_nonempty_and_executable_where_required() {
    use std::io::{Cursor, Write};
    use vlie_xtask_release::release::{platforms::Platform, zip_archive::check_vsix};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    fn package(files: &[(&str, u32, &str)]) -> Cursor<Vec<u8>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, mode, contents) in files {
            writer
                .start_file(
                    format!("extension/server/{name}"),
                    SimpleFileOptions::default().unix_permissions(*mode),
                )
                .unwrap();
            writer.write_all(contents.as_bytes()).unwrap();
        }
        writer.finish().unwrap()
    }
    let linux = Platform::find("linux-x64-glibc").unwrap();
    let notices = ("THIRD-PARTY-NOTICES.txt", 0o644, "license");
    let client = ("vlie", 0o755, "client");
    let engine = ("vlied", 0o755, "engine");
    check_vsix(package(&[notices, client, engine]), linux).unwrap();
    for (files, error) in [
        (&[client, engine][..], "no server notices"),
        (
            &[client, engine, (notices.0, notices.1, " \n")][..],
            "empty server notices",
        ),
        (&[notices, client][..], "no vlied"),
        (&[notices, engine][..], "no vlie"),
        (
            &[notices, client, (engine.0, engine.1, "")][..],
            "vlied is empty",
        ),
        (
            &[notices, engine, (client.0, 0o644, client.2)][..],
            "vlie is not executable",
        ),
    ] {
        let failure = check_vsix(package(files), linux).unwrap_err();
        assert!(failure.to_string().contains(error), "{failure:#}");
    }
    let windows = Platform::find("win32-x64").unwrap();
    check_vsix(
        package(&[
            notices,
            ("vlie.exe", 0o644, "client"),
            ("vlied.exe", 0o644, "engine"),
        ]),
        windows,
    )
    .unwrap();
    assert!(check_vsix(Cursor::new(Vec::<u8>::new()), linux).is_err());
}

#[test]
fn vsix_set_requires_each_platform_and_rejects_bad_contents_before_further_checks() {
    use std::{
        io::{Cursor, Write},
        path::Path,
    };
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_release::release::{platforms::PLATFORMS, zip_archive::check_packages};
    let mut files = MemoryFileSystem::default();
    let dir = Path::new("dist");
    for platform in &PLATFORMS {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in platform
            .binaries()
            .into_iter()
            .chain(["THIRD-PARTY-NOTICES.txt"])
        {
            zip.start_file(
                format!("extension/server/{name}"),
                zip::write::SimpleFileOptions::default().unix_permissions(0o755),
            )
            .unwrap();
            zip.write_all(b"contents").unwrap();
        }
        files.put_file(
            dir.join(platform.vsix_package("1.2.3")),
            zip.finish().unwrap().into_inner(),
        );
    }
    let mut opened = Vec::new();
    check_packages(&files, dir, "1.2.3", |files, path| {
        opened.push(path.to_owned());
        Ok(Cursor::new(files.read_bytes(path)?))
    })
    .unwrap();
    assert_eq!(opened.len(), PLATFORMS.len());
    let name = PLATFORMS[0].vsix_package("1.2.3");
    files.put_file(dir.join(&name), b"broken");
    opened.clear();
    assert!(
        check_packages(&files, dir, "1.2.3", |files, path| {
            opened.push(path.to_owned());
            Ok(Cursor::new(files.read_bytes(path)?))
        })
        .unwrap_err()
        .to_string()
        .contains(&name)
    );
    assert_eq!(opened.len(), 1);
    files.remove_file(&dir.join(&name)).unwrap();
    assert!(
        check_packages::<Cursor<Vec<u8>>>(&files, dir, "1.2.3", |_, _| panic!("incomplete set"))
            .is_err()
    );
}
