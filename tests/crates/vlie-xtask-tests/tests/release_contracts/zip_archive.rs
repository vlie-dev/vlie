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
