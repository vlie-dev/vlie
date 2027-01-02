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

#[test]
fn archive_targets_must_be_named_root_files() {
    use std::path::Path;
    use vlie_xtask_release::release::archive::target;

    let root = Path::new("output");
    assert_eq!(
        target(root, "file with space", true).unwrap(),
        root.join("file with space")
    );
    assert!(target(root, "folder", false).is_err());
    for name in ["", ".", "..", "a/b", "a\\b", "C:file", "name:stream"] {
        assert!(target(root, name, true).is_err(), "{name}");
    }
}

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use super::ports::{ScriptedCommands, output};
use anyhow::{Result, anyhow};
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_release::release::{archive::*, commands::Commands, platforms::Platform};

fn archive_bytes(platform: &Platform, entries: &[(&str, u32)]) -> Vec<u8> {
    if platform.is_windows() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, mode) in entries {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            if name.ends_with('/') {
                zip.add_directory(*name, options).unwrap();
            } else {
                zip.start_file(*name, options).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    } else {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut tar = tar::Builder::new(encoder);
        for (name, mode) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_mode(*mode);
            header.set_size(name.len() as u64);
            tar.append_data(&mut header, name, name.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }
}

fn entries(platform: &Platform) -> Vec<(&str, u32)> {
    platform
        .binaries()
        .into_iter()
        .map(|name| (name, 0o755))
        .chain([(LICENSE, 0o644), (NOTICES, 0o644)])
        .collect()
}

#[test]
fn archive_stream_requires_the_exact_root_files_and_preserves_binary_modes() {
    for name in ["darwin-x64", "win32-x64"] {
        let platform = Platform::find(name).unwrap();
        let files = entries(platform);
        let mut read = Vec::new();
        extract_with(
            Cursor::new(archive_bytes(platform, &files)),
            platform,
            |name, body, mode| {
                let mut bytes = Vec::new();
                body.read_to_end(&mut bytes)?;
                read.push((name.to_owned(), bytes, mode));
                Ok(())
            },
        )
        .unwrap();
        for (item, (name, mode)) in read.iter().zip(&files) {
            assert_eq!(item.0, *name);
            assert_eq!(item.1, name.as_bytes());
            assert_eq!(item.2, (!platform.is_windows()).then_some(*mode));
        }
        let mut missing = files.clone();
        missing.pop();
        assert!(
            extract_with(
                Cursor::new(archive_bytes(platform, &missing)),
                platform,
                |_, _, _| Ok(())
            )
            .unwrap_err()
            .to_string()
            .contains("missing")
        );
        for unexpected in ["other", "folder/vlie"] {
            let mut extra = files.clone();
            extra.push((unexpected, 0o644));
            assert!(
                extract_with(
                    Cursor::new(archive_bytes(platform, &extra)),
                    platform,
                    |name, _, _| {
                        assert_ne!(name, unexpected);
                        Ok(())
                    }
                )
                .is_err()
            );
        }
    }
}

#[test]
fn archive_stream_never_writes_non_files_duplicate_or_nonexecutable_binary_entries() {
    let tar = Platform::find("darwin-x64").unwrap();
    let mut missing_mode = entries(tar);
    missing_mode[0].1 = 0o644;
    assert!(
        extract_with(
            Cursor::new(archive_bytes(tar, &missing_mode)),
            tar,
            |_, _, _| panic!("unsafe write")
        )
        .unwrap_err()
        .to_string()
        .contains("not executable")
    );
    let duplicate = [("vlie", 0o755), ("vlie", 0o755)];
    let mut writes = 0;
    assert!(
        extract_with(
            Cursor::new(archive_bytes(tar, &duplicate)),
            tar,
            |_, _, _| {
                writes += 1;
                Ok(())
            }
        )
        .is_err()
    );
    assert_eq!(writes, 1);
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o777);
    header.set_size(0);
    header.set_entry_type(tar::EntryType::Symlink);
    builder.append_link(&mut header, "vlie", "outside").unwrap();
    let link = builder.into_inner().unwrap().finish().unwrap();
    assert!(extract_with(Cursor::new(link), tar, |_, _, _| panic!("link write")).is_err());
    let zip = Platform::find("win32-x64").unwrap();
    assert!(
        extract_with(
            Cursor::new(archive_bytes(zip, &[("vlie.exe/", 0o755)])),
            zip,
            |_, _, _| panic!("directory write")
        )
        .is_err()
    );
    assert!(extract_with(Cursor::new(b"broken"), zip, |_, _, _| panic!("broken zip")).is_err());
    assert!(
        extract_with(
            Cursor::new(archive_bytes(tar, &entries(tar))),
            tar,
            |_, _, _| Err(anyhow!("write failed"))
        )
        .unwrap_err()
        .to_string()
        .contains("write failed")
    );
}

struct ArchiveMock {
    commands: ScriptedCommands,
    fs: MemoryFileSystem,
    steps: ScriptedCalls<String, Result<()>>,
}

impl ArchiveMock {
    fn new(
        platform: &Platform,
        commands: impl IntoIterator<Item = Result<Output>>,
        steps: impl IntoIterator<Item = Result<()>>,
    ) -> Self {
        let mut fs = MemoryFileSystem::default();
        fs.put_directory("stage");
        fs.put_file("repo/LICENSE", b"license");
        for name in platform.binaries() {
            fs.put_file(Path::new("binaries").join(name), name);
        }
        fs.put_file(
            Path::new("dist").join(platform.archive("1.2.3")),
            b"archive",
        );
        fs.put_file(
            "dist/build-info.json",
            serde_json::json!({"signing":{(platform.name):"unsigned"}}).to_string(),
        );
        Self {
            commands: ScriptedCommands::new(commands),
            fs,
            steps: ScriptedCalls::new(steps),
        }
    }
    fn step(&mut self, step: String) -> Result<()> {
        self.steps.call(step).unwrap()
    }
}

impl Commands for ArchiveMock {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        self.commands.status(command, timeout)
    }
    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        self.commands.output(command, timeout)
    }
}
impl PackageIo for ArchiveMock {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.fs
    }
    fn inventory(&mut self, root: &Path, target: &str, version: &str, out: &Path) -> Result<()> {
        assert_eq!(root, Path::new("repo"));
        assert_eq!(version, "1.2.3");
        self.step(format!("inventory {target}:{}", out.display()))
    }
    fn write_archive(
        &mut self,
        platform: &Platform,
        archive: &Path,
        stage: &Path,
        entries: &[PathBuf],
    ) -> Result<()> {
        assert_eq!(stage, Path::new("stage"));
        let expected: Vec<_> = platform
            .binaries()
            .into_iter()
            .chain([LICENSE, NOTICES])
            .map(PathBuf::from)
            .collect();
        assert_eq!(entries, expected);
        for entry in entries {
            assert!(self.fs.file_len(&stage.join(entry)).is_some());
        }
        self.step(format!("archive {}", archive.display()))
    }
}
impl VerifyIo for ArchiveMock {
    fn files(&self) -> &impl ReadFileSystem {
        &self.fs
    }
    fn checksum(&mut self, _: &Path, name: &str) -> Result<()> {
        self.step(format!("checksum {name}"))
    }
    fn extract(&mut self, archive: &Path, out: &Path, _: &Platform) -> Result<()> {
        assert_eq!(out, Path::new("stage"));
        self.step(format!("extract {}", archive.display()))
    }
    fn verify_mac(
        &mut self,
        _: &Platform,
        binaries: &[&Path],
        signature: vlie_xtask_release::release::macos::SignatureCheck,
    ) -> Result<String> {
        assert_eq!(
            binaries,
            [Path::new("stage/vlie"), Path::new("stage/vlied")]
        );
        self.step(format!(
            "mac {}",
            signature == vlie_xtask_release::release::macos::SignatureCheck::Signed
        ))?;
        Ok("macOS".into())
    }
    fn windows_script(&self) -> Result<PathBuf> {
        Ok("verify.ps1".into())
    }
    fn verify_pair(&mut self, client: &Path, engine: &Path, version: &str) -> Result<()> {
        self.step(format!(
            "pair {} {} {version}",
            client.display(),
            engine.display()
        ))
    }
    fn smoke(&mut self, client: &Path) -> Result<()> {
        self.step(format!("smoke {}", client.display()))
    }
}

fn package_input<'a>(platform: &'a Platform, signing: &'a str) -> PackageInput<'a> {
    PackageInput {
        platform,
        version: "1.2.3",
        binaries: Path::new("binaries"),
        signing,
        out: Path::new("out"),
        root: Path::new("repo"),
        stage: Path::new("stage"),
        xtask: Path::new("xtask"),
    }
}
fn verify_input<'a>(
    platform: &'a Platform,
    signing: Option<&'a str>,
    signer: Option<&'a str>,
) -> VerifyInput<'a> {
    VerifyInput {
        platform,
        directory: Path::new("dist"),
        version: "1.2.3",
        signing,
        signer,
        work: Path::new("stage"),
    }
}

#[test]
fn archive_packaging_stages_only_expected_files_and_writes_signing_after_inventory_and_archive() {
    for name in ["darwin-x64", "win32-x64", "linux-x64-musl"] {
        let platform = Platform::find(name).unwrap();
        let mut io = ArchiveMock::new(platform, [output(0, "notices", "")], [Ok(()), Ok(())]);
        let archive = package_with(&mut io, &package_input(platform, "unsigned")).unwrap();
        assert_eq!(archive, Path::new("out").join(platform.archive("1.2.3")));
        let invocation = &io.commands.calls()[0];
        assert_eq!(
            invocation.args,
            ["server-notices", "--target", platform.target]
        );
        assert_eq!(invocation.directory.as_deref(), Some(Path::new("repo")));
        assert_eq!(io.steps.calls().len(), 2);
        assert!(io.steps.calls()[0].starts_with("inventory "));
        assert!(io.steps.calls()[1].starts_with("archive "));
        assert_eq!(
            io.fs
                .read_text(&Path::new("out").join(platform.signing()))
                .unwrap(),
            "unsigned\n"
        );
        assert_eq!(
            io.fs
                .read_text(Path::new("stage/THIRD-PARTY-NOTICES.txt"))
                .unwrap(),
            "notices"
        );
    }
}

#[test]
fn archive_packaging_stops_on_bad_signing_notices_missing_source_or_serialization() {
    for (name, signing) in [
        ("linux-x64-glibc", ""),
        ("linux-x64-glibc", "signed"),
        ("linux-x64-glibc", "signed and notarized"),
        ("darwin-x64", "signed"),
        ("win32-x64", "signed and notarized"),
    ] {
        let platform = Platform::find(name).unwrap();
        let mut io = ArchiveMock::new(platform, [], []);
        assert!(package_with(&mut io, &package_input(platform, signing)).is_err());
        assert!(io.commands.calls().is_empty());
    }
    let platform = Platform::find("linux-x64-glibc").unwrap();
    let mut io = ArchiveMock::new(platform, [], []);
    io.fs.remove_file(Path::new("binaries/vlied")).unwrap();
    assert!(package_with(&mut io, &package_input(platform, "unsigned")).is_err());
    for result in [output(1, "notice", ""), output(0, " \n", "")] {
        let mut io = ArchiveMock::new(platform, [result], []);
        assert!(
            package_with(&mut io, &package_input(platform, "unsigned"))
                .unwrap_err()
                .to_string()
                .contains("no third-party notices")
        );
        assert!(io.steps.calls().is_empty());
    }
    for steps in [
        vec![Err(anyhow!("inventory failed"))],
        vec![Ok(()), Err(anyhow!("archive failed"))],
    ] {
        let mut io = ArchiveMock::new(platform, [output(0, "notice", "")], steps);
        assert!(package_with(&mut io, &package_input(platform, "unsigned")).is_err());
        assert!(
            io.fs
                .file_len(&Path::new("out").join(platform.signing()))
                .is_none()
        );
    }
}

#[test]
fn archive_verification_checks_checksum_extraction_platform_signature_pair_and_smoke_in_order() {
    for (name, signing, signer, checks) in [
        ("darwin-x64", Some("signed and notarized"), None, 5),
        ("win32-x64", Some("signed"), Some("Subject"), 4),
        ("linux-x64-glibc", None, None, 4),
        ("darwin-x64", None, None, 5),
    ] {
        let platform = Platform::find(name).unwrap();
        let mut io = ArchiveMock::new(platform, [output(0, "", "")], (0..checks).map(|_| Ok(())));
        let line = verify_with(&mut io, &verify_input(platform, signing, signer)).unwrap();
        assert_eq!(io.steps.calls().len(), checks);
        assert!(io.steps.calls()[0].starts_with("checksum "));
        assert!(io.steps.calls()[1].starts_with("extract "));
        assert!(io.steps.calls()[checks - 2].starts_with("pair "));
        assert!(io.steps.calls()[checks - 1].starts_with("smoke "));
        if name.starts_with("darwin") {
            assert_eq!(io.steps.calls()[2], format!("mac {}", signing.is_some()));
        }
        if name.starts_with("win32") {
            let args = &io.commands.calls()[0].args;
            assert_eq!(args[0..3], ["-NoProfile", "-File", "verify.ps1"]);
            assert_eq!(args[args.len() - 2..], ["-Subject", "Subject"]);
        }
        assert!(line.contains(if signing.is_some() {
            " verified"
        } else {
            " not verified"
        }));
    }
}

#[test]
fn archive_verification_refuses_missing_status_archive_signer_and_stops_at_failed_check() {
    let platform = Platform::find("darwin-x64").unwrap();
    for contents in ["{}", "not json"] {
        let mut io = ArchiveMock::new(platform, [], []);
        io.fs.put_file("dist/build-info.json", contents);
        assert!(verify_with(&mut io, &verify_input(platform, None, None)).is_err());
        assert!(io.steps.calls().is_empty());
    }
    let mut io = ArchiveMock::new(platform, [], []);
    io.fs
        .remove_file(&Path::new("dist").join(platform.archive("1.2.3")))
        .unwrap();
    assert!(
        verify_with(&mut io, &verify_input(platform, None, None))
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    for failed in 0..5 {
        let mut io = ArchiveMock::new(
            platform,
            [],
            (0..=failed).map(|i| {
                if i == failed {
                    Err(anyhow!("step failed"))
                } else {
                    Ok(())
                }
            }),
        );
        assert!(verify_with(&mut io, &verify_input(platform, None, None)).is_err());
        assert_eq!(io.steps.calls().len(), failed + 1);
    }
    let win = Platform::find("win32-x64").unwrap();
    let mut io = ArchiveMock::new(win, [], [Ok(()), Ok(())]);
    assert!(
        verify_with(&mut io, &verify_input(win, Some("signed"), None))
            .unwrap_err()
            .to_string()
            .contains("no signer")
    );
    let mut io = ArchiveMock::new(win, [output(1, "", "")], [Ok(()), Ok(())]);
    assert!(
        verify_with(&mut io, &verify_input(win, Some("signed"), Some("Subject")))
            .unwrap_err()
            .to_string()
            .contains("check of the signatures")
    );
    assert_eq!(io.steps.calls().len(), 2);
}
