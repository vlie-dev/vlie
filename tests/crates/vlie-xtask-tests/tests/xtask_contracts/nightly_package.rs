// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use std::path::{Path, PathBuf};
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_xtask::nightly::package::*;
    use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
    use vlie_xtask_release::release::{
        checksums::{self, SUMS},
        platforms::Platform,
    };

    fn workflow(name: &str) -> Value {
        let text = match name {
            "release-build" => include_str!("../../../../../.github/workflows/release-build.yml"),
            "platforms" => include_str!("../../../../../.github/workflows/platforms.yml"),
            "nightly" => include_str!("../../../../../.github/workflows/nightly.yml"),
            _ => panic!("unknown workflow"),
        };
        oneyaml::from_str(text).unwrap()
    }

    fn matrix(workflow: &Value, job: &str) -> Vec<Value> {
        workflow["jobs"][job]["strategy"]["matrix"]["include"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn the_build_id_has_the_date_and_the_commit() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            build_id("20261231", commit).unwrap(),
            "nightly+20261231.g0123456789ab"
        );
        for commit in ["", "0123456789ab", &format!("g{}", &commit[1..])] {
            assert!(build_id("20261231", commit).is_err(), "{commit}");
        }
    }

    #[test]
    fn the_version_is_that_of_the_workspace() {
        let manifest = "[package]\nname = \"vlie\"\n[workspace.package]\nversion = \"1.2.3\"\n";
        assert_eq!(version(manifest).unwrap(), "1.2.3");
        assert!(version("[package]\nversion = \"1.2.3\"\n").is_err());
    }

    /// An installer refuses a list with two archives for its platform.
    #[test]
    fn a_platform_has_one_archive() {
        let platforms: BTreeSet<&str> = BUILDS.iter().map(|(_, platform)| *platform).collect();
        assert_eq!(platforms.len(), BUILDS.len());
        for platform in platforms {
            Platform::find(platform).unwrap();
        }
    }

    /// The runner decides which systems a binary starts on, so the nightly
    /// builds use those of a release.
    #[test]
    fn the_workflows_build_what_is_packaged() {
        let release = matrix(&workflow("release-build"), "build");
        let platforms = matrix(&workflow("platforms"), "release-build");
        assert_eq!(platforms.len(), 3);
        for (row, (build, platform)) in platforms.iter().zip(&BUILDS[3..]) {
            assert_eq!(row["platform"], *build);
            assert_eq!(row["platform"], *platform);
            // A release also names what its optimization passes need.
            assert!(
                release.iter().any(|other| {
                    ["platform", "target", "runner"]
                        .iter()
                        .all(|field| other[field] == row[field])
                }),
                "{row}"
            );
        }
        let nightly = workflow("nightly");
        assert_eq!(nightly["jobs"]["binaries"]["with"]["release"], "all");
    }

    #[test]
    fn every_file_is_listed_the_way_the_installers_read() {
        let mut files = MemoryFileSystem::default();
        let dir = Path::new("/packages");
        for name in ["b.zip", "a.tar.gz"] {
            files.put_file(dir.join(name), "");
        }
        write_sums(&mut files, dir, digest).unwrap();
        write_sums(&mut files, dir, digest).unwrap();
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let text = files.read_text(&dir.join(SUMS)).unwrap();
        assert_eq!(text, format!("{empty}  a.tar.gz\n{empty}  b.zip\n"));
        checksums::verify(&text, |name| digest(&files, &dir.join(name))).unwrap();
    }

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    fn digest(files: &dyn FileSystem, path: &Path) -> anyhow::Result<String> {
        checksums::sha256_reader(files.read_bytes(path)?.as_slice())
    }

    fn inputs(attach: &[PathBuf]) -> PackageInputs<'_> {
        PackageInputs {
            manifest: "[workspace.package]\nversion = \"1.2.3\"",
            date: "20261231",
            commit: COMMIT,
            binaries: Path::new("/binaries"),
            attach,
            out: Path::new("/packages"),
        }
    }

    fn archive(files: &mut dyn FileSystem, request: &ArchiveRequest<'_>) -> anyhow::Result<()> {
        assert_eq!(request.version, "1.2.3");
        for name in [
            request.platform.archive(request.version),
            request.platform.inventory(request.version),
            request.platform.signing(),
        ] {
            files.write(&request.out.join(name), b"content")?;
        }
        Ok(())
    }

    #[test]
    fn the_package_workflow_writes_all_builds_with_their_signing_record_and_attachments() {
        let mut files = MemoryFileSystem::default();
        files.put_file("/reports/report.md", "summary");
        let attach = [PathBuf::from("/reports/report.md")];
        let mut requests = Vec::new();
        let summary = package(
            &mut files,
            &inputs(&attach),
            |files, request| {
                requests.push((request.platform.name, request.binaries.clone()));
                archive(files, request)
            },
            digest,
        )
        .unwrap();
        assert!(summary.contains("nightly+20261231.g0123456789ab"));
        assert_eq!(
            requests,
            BUILDS.map(|(build, name)| (
                name,
                PathBuf::from(format!("/binaries/release-binaries-{build}"))
            ))
        );
        let info: Value = serde_json::from_str(
            &files
                .read_text(Path::new("/packages/build-info.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(info["commit"], COMMIT);
        assert_eq!(info["version"], "1.2.3");
        for (_, name) in BUILDS {
            assert_eq!(info["signing"][name], "unsigned");
            assert!(
                files
                    .entry_kind(
                        &Path::new("/packages").join(Platform::find(name).unwrap().signing())
                    )
                    .is_err()
            );
        }
        let sums = files.read_text(Path::new("/packages/SHA256SUMS")).unwrap();
        let listed = checksums::verify(&sums, |name| {
            digest(&files, &Path::new("/packages").join(name))
        })
        .unwrap();
        assert_eq!(listed.len(), 14);
        assert!(listed.contains_key("report.md"));
        assert!(listed.contains_key("build-info.json"));
    }

    #[test]
    fn invalid_inputs_do_not_start_packaging() {
        for date in ["20260229", "20261301", "2026123", "2026-12-31"] {
            assert!(build_id(date, COMMIT).is_err());
        }
        for name in [
            "build-info.json",
            SUMS,
            "vlie-1.2.3-linux-x64-glibc.tar.gz",
            "bad\nname",
        ] {
            let mut files = MemoryFileSystem::default();
            assert!(
                package(
                    &mut files,
                    &inputs(&[PathBuf::from(name)]),
                    |_, _| panic!("archive"),
                    digest
                )
                .is_err()
            );
        }
        let mut files = MemoryFileSystem::default();
        files.put_symlink("/packages", "/absent");
        assert!(package(&mut files, &inputs(&[]), |_, _| panic!("archive"), digest).is_err());
    }

    #[test]
    fn a_failed_effect_prevents_the_checksum_manifest() {
        let mut files = MemoryFileSystem::default();
        assert!(
            package(
                &mut files,
                &inputs(&[]),
                |_, _| anyhow::bail!("archive failed"),
                digest
            )
            .is_err()
        );
        assert!(files.entry_kind(Path::new("/packages/SHA256SUMS")).is_err());
        let mut files = MemoryFileSystem::default();
        files.set_failure(
            FileOperation::Remove,
            "/packages/linux-x64-glibc.signing",
            std::io::ErrorKind::PermissionDenied,
        );
        assert!(package(&mut files, &inputs(&[]), archive, digest).is_err());
        assert!(files.entry_kind(Path::new("/packages/SHA256SUMS")).is_err());
        let mut files = MemoryFileSystem::default();
        assert!(
            package(
                &mut files,
                &inputs(&[PathBuf::from("/missing.txt")]),
                archive,
                digest
            )
            .is_err()
        );
        assert!(files.entry_kind(Path::new("/packages/SHA256SUMS")).is_err());
    }

    #[test]
    fn a_manifest_requires_regular_files_and_valid_digests() {
        let dir = Path::new("/packages");
        let mut files = MemoryFileSystem::default();
        files.put_directory(dir);
        assert!(write_sums(&mut files, dir, digest).is_err());
        files.put_symlink(dir.join("link"), "/elsewhere");
        assert!(write_sums(&mut files, dir, digest).is_err());
        files.remove_file(&dir.join("link")).unwrap();
        files.put_file(dir.join("a.zip"), "content");
        assert!(write_sums(&mut files, dir, |_, _| Ok("invalid".to_owned())).is_err());
    }
}
