// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::time::{Duration, SystemTime};

    use flate2::read::GzDecoder;
    use std::{
        fs::{self, File},
        path::{Path, PathBuf},
    };
    use vlie_xtask_release::release::archive::*;
    use vlie_xtask_release::release::{platforms::Platform, zip_archive};

    fn stage(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            fs::write(dir.path().join(file), file).unwrap();
        }
        dir
    }

    fn entries(files: &[&str]) -> Vec<PathBuf> {
        files.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn an_archive_holds_the_pair_the_license_and_the_notices() {
        for (name, files) in [
            ("darwin-x64", ["vlie", "vlied", LICENSE, NOTICES]),
            ("win32-x64", ["vlie.exe", "vlied.exe", LICENSE, NOTICES]),
        ] {
            let platform = Platform::find(name).unwrap();
            let (from, to) = (stage(&files), stage(&[]));
            let write = |files: &[&str]| {
                let archive = from.path().join(platform.archive("1.2.3"));
                if platform.is_windows() {
                    zip_archive::create_zip(&archive, from.path(), &entries(files)).unwrap();
                } else {
                    create_tar(&archive, from.path(), &entries(files)).unwrap();
                }
                archive
            };
            extract(&write(&files), to.path(), platform).unwrap();
            for file in files {
                assert_eq!(fs::read_to_string(to.path().join(file)).unwrap(), file);
            }
            assert!(extract(&write(&files[1..]), to.path(), platform).is_err());
        }
    }

    #[test]
    fn an_archive_belongs_to_root_and_its_pair_is_executable() {
        let from = stage(&["vlie", LICENSE]);
        let archive = from.path().join("a.tar.gz");
        create_tar(&archive, from.path(), &entries(&["vlie", LICENSE])).unwrap();
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(archive).unwrap()));
        let headers: Vec<_> = tar
            .entries()
            .unwrap()
            .map(|entry| {
                let header = entry.unwrap().header().clone();
                (
                    header.mode().unwrap(),
                    header.uid().unwrap(),
                    header.gid().unwrap(),
                )
            })
            .collect();
        assert_eq!(headers, [(0o755, 0, 0), (0o644, 0, 0)]);
    }

    #[test]
    fn an_archive_depends_only_on_the_content_of_its_files() {
        for (name, file) in [("darwin-x64", "vlie"), ("win32-x64", "vlie.exe")] {
            let platform = Platform::find(name).unwrap();
            let [first, second] = [1_000_000_000, 1_500_000_000].map(|seconds| {
                let from = stage(&[file, LICENSE]);
                for file in [file, LICENSE] {
                    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
                    let file = File::options().write(true).open(from.path().join(file));
                    file.unwrap().set_modified(modified).unwrap();
                }
                let archive = from.path().join(platform.archive("1.2.3"));
                let entries = entries(&[file, LICENSE]);
                if platform.is_windows() {
                    zip_archive::create_zip(&archive, from.path(), &entries).unwrap();
                } else {
                    create_tar(&archive, from.path(), &entries).unwrap();
                }
                fs::read(archive).unwrap()
            });
            assert!(first == second, "{name}");
        }
    }

    /// What a failed run leaves behind could be uploaded as the archive.
    #[test]
    fn an_interrupted_archive_leaves_no_file() {
        let (from, to) = (stage(&["vlie"]), stage(&[]));
        let archive = to.path().join("a.tar.gz");
        assert!(create_tar(&archive, from.path(), &entries(&["vlie", LICENSE])).is_err());
        assert_eq!(fs::read_dir(to.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_entry_outside_the_root_is_refused() {
        for name in ["../vlie", "bin/vlie", r"..\vlie", "C:vlie", ".."] {
            assert!(target(Path::new("/out"), name, true).is_err(), "{name}");
        }
        assert!(target(Path::new("/out"), "vlie", false).is_err());
    }

    #[test]
    fn each_system_has_its_own_word_for_signed() {
        let signed =
            |platform: &str, status: &str| is_signed(Platform::find(platform).unwrap(), status);
        assert!(signed("darwin-x64", "signed and notarized").unwrap());
        assert!(signed("win32-x64", "signed").unwrap());
        assert!(!signed("linux-x64-glibc", "unsigned").unwrap());
        assert!(!signed("win32-arm64", "unsigned").unwrap());
        for (platform, status) in [
            ("darwin-x64", "signed"),
            ("win32-x64", "signed and notarized"),
            ("linux-x64-glibc", "signed"),
            ("darwin-arm64", ""),
        ] {
            assert!(signed(platform, status).is_err(), "{platform} {status}");
        }
    }
}
