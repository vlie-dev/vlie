// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::Value;

    use std::path::Path;
    use vlie_xtask_release::release::linux::*;

    fn needed(library: &str) -> String {
        format!(" 0x0000000000000001 (NEEDED)             Shared library: [{library}]\n")
    }

    #[test]
    fn a_binary_needs_only_what_the_packages_declare() {
        let known: String = LIBRARIES.iter().map(|name| needed(name)).collect();
        let dynamic = known + &needed("ld-linux-x86-64.so.2");
        let symbols =
            "  0x0010:   Name: GLIBC_2.35  Flags: none\n  Name: GLIBC_2.4  Name: GLIBC_2.2.5";
        check_dependencies(&dynamic, symbols).unwrap();
        check_dependencies("", "").unwrap();
        assert!(check_dependencies(&needed("libssl.so.3"), "").is_err());
        for newer in ["GLIBC_2.36", "GLIBC_2.35.1", "GLIBC_3.0", "GLIBC_2.100"] {
            assert!(check_dependencies("", newer).is_err(), "{newer}");
        }
    }

    #[test]
    fn the_configuration_declares_the_dependencies_and_the_files() {
        let text = nfpm_config("x64", "0.1.0-pre-alpha", Path::new("/stage")).unwrap();
        let config: Value = oneyaml::from_str(&text).unwrap();
        assert_eq!(config["arch"], "amd64");
        assert_eq!(config["version"], "0.1.0~pre.alpha");
        assert_eq!(
            config["overrides"]["deb"]["depends"][0],
            format!("libc6 (>= {GLIBC})")
        );
        assert_eq!(
            config["overrides"]["rpm"]["depends"][0],
            format!("glibc >= {GLIBC}")
        );
        let contents = config["contents"].as_array().unwrap();
        let targets = |packager: &str| {
            contents
                .iter()
                .filter(|entry| {
                    entry["packager"]
                        .as_str()
                        .is_none_or(|name| name == packager)
                })
                .map(|entry| entry["dst"].as_str().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets("deb"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/doc/vlie/copyright",
                "/usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert_eq!(
            targets("rpm"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/licenses/vlie",
                "/usr/share/licenses/vlie/LICENSE",
                "/usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert!(nfpm_config("x86", "0.1.0", Path::new("/stage")).is_err());
    }

    #[test]
    fn each_image_is_pinned_by_its_digest() {
        for image in CURRENT.iter().chain(&OLDER) {
            let (name, digest) = image.split_once("@sha256:").unwrap();
            assert!(name.contains(':') && digest.len() == 64, "{image}");
        }
        assert_eq!(CURRENT.map(format_of), ["deb", "deb", "rpm"]);
        assert_eq!(OLDER.map(format_of), ["deb", "rpm"]);
    }
}

#[test]
fn packaging_rejects_unknown_architectures_and_versions() {
    use std::path::Path;
    use vlie_xtask_release::release::linux::{check_dependencies, nfpm_config};

    assert!(nfpm_config("riscv64", "1.0.0", Path::new("stage")).is_err());
    assert!(nfpm_config("x64", "v1.0.0", Path::new("stage")).is_err());
    assert!(check_dependencies(" 0x1 (NEEDED) missing brackets", "").is_err());
    assert!(check_dependencies(" 0x1 (NEEDED) [ld-linux-aarch64.so.1]", "GLIBC_2.35").is_ok());
    assert!(check_dependencies("", "GLIBC_2.9 GLIBC_2.35.1").is_err());
}

use super::ports::{ScriptedCommands, output};
use anyhow::{Result, anyhow};
use std::path::Path;
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_release::release::{
    commands::Commands,
    linux::{
        CURRENT, GLIBC, LinuxIo, OLDER, PackageInput, VerifyInput, format_of, package_as_with,
        verify_with,
    },
    platforms::Platform,
};

struct LinuxMock {
    files: MemoryFileSystem,
    commands: ScriptedCommands,
    checks: ScriptedCalls<String, Result<()>>,
}
impl LinuxMock {
    fn new(
        commands: impl IntoIterator<Item = Result<Output>>,
        checks: impl IntoIterator<Item = Result<()>>,
    ) -> Self {
        let mut files = MemoryFileSystem::default();
        files.put_directory("stage");
        for arch in ["x64", "arm64"] {
            files.put_file(
                format!("dist/vlie-1.2.3-beta-linux-{arch}-glibc.tar.gz"),
                b"archive",
            );
        }
        Self {
            files,
            commands: ScriptedCommands::new(commands),
            checks: ScriptedCalls::new(checks),
        }
    }
}
impl Commands for LinuxMock {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        self.commands.status(command, timeout)
    }
    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        self.commands.output(command, timeout)
    }
}
impl LinuxIo for LinuxMock {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.files
    }
    fn checksum(&mut self, directory: &Path, name: &str) -> Result<()> {
        assert_eq!(directory, Path::new("dist"));
        self.checks.call(name.into()).unwrap()
    }
    fn extract(&mut self, archive: &Path, stage: &Path, platform: &Platform) -> Result<()> {
        assert_eq!(stage, Path::new("stage"));
        assert_eq!(
            archive,
            Path::new("dist").join(platform.archive("1.2.3-beta"))
        );
        self.checks.call("extract".into()).unwrap()
    }
}
fn input(arch: &str) -> PackageInput<'_> {
    PackageInput {
        version: "1.2.3-beta",
        arch,
        recorded: "1.2.3-beta",
        archives: Path::new("dist"),
        out: Path::new("out"),
        stage: Path::new("stage"),
    }
}
fn verification() -> VerifyInput<'static> {
    VerifyInput {
        arch: "x64",
        version: "1.2.3-beta",
        root: Path::new("repo"),
        packages: Path::new("dist"),
        previous: Path::new("previous"),
        stage: Path::new("stage"),
    }
}
fn package_responses() -> [Result<Output>; 6] {
    [
        output(0, "(NEEDED) Shared library: [libc.so.6]", ""),
        output(0, "Name: GLIBC_2.35", ""),
        output(0, "(NEEDED) Shared library: [libgcc_s.so.1]", ""),
        output(0, "Name: GLIBC_2.17", ""),
        output(0, "", ""),
        output(0, "", ""),
    ]
}

#[test]
fn linux_package_checks_both_executables_before_generating_deb_and_rpm() {
    for (arch, package_arch) in [("x64", "amd64"), ("arm64", "arm64")] {
        let mut io = LinuxMock::new(package_responses(), [Ok(()), Ok(())]);
        package_as_with(&mut io, &input(arch)).unwrap();
        let calls = io.commands.calls();
        assert_eq!(calls.len(), 6);
        for (i, binary) in ["vlie", "vlied"].into_iter().enumerate() {
            let path = Path::new("stage").join(binary);
            assert_eq!(calls[i * 2].args, ["-dW", path.to_str().unwrap()]);
            assert_eq!(calls[i * 2 + 1].args, ["-VW", path.to_str().unwrap()]);
        }
        for (i, format) in ["deb", "rpm"].into_iter().enumerate() {
            let target = Path::new("out").join(format!("vlie-1.2.3-beta-linux-{arch}.{format}"));
            assert_eq!(
                calls[4 + i].args,
                [
                    "package",
                    "--packager",
                    format,
                    "--config",
                    Path::new("stage").join("nfpm.yaml").to_str().unwrap(),
                    "--target",
                    target.to_str().unwrap()
                ]
            );
        }
        let config = io.files.read_text(Path::new("stage/nfpm.yaml")).unwrap();
        assert!(config.contains(&format!("arch: {package_arch}")));
        assert!(config.contains("version: \"1.2.3~beta\""));
        assert_eq!(io.checks.calls().len(), 2);
    }
}

#[test]
fn linux_package_stops_on_missing_archive_bad_checksum_unexpected_dependency_or_packager_failure() {
    let mut io = LinuxMock::new([], []);
    io.files
        .remove_file(Path::new("dist/vlie-1.2.3-beta-linux-x64-glibc.tar.gz"))
        .unwrap();
    assert!(
        package_as_with(&mut io, &input("x64"))
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    for checks in [
        vec![Err(anyhow!("bad checksum"))],
        vec![Ok(()), Err(anyhow!("bad tar"))],
    ] {
        let mut io = LinuxMock::new([], checks);
        assert!(package_as_with(&mut io, &input("x64")).is_err());
        assert!(io.commands.calls().is_empty());
    }
    for (dynamic, symbols, reason) in [
        ("(NEEDED) [libssl.so.3]", "GLIBC_2.35", "needs libssl.so.3"),
        ("(NEEDED) [libc.so.6]", "GLIBC_2.36", "needs glibc 2.36"),
    ] {
        let mut io = LinuxMock::new(
            [output(0, dynamic, ""), output(0, symbols, "")],
            [Ok(()), Ok(())],
        );
        let err = package_as_with(&mut io, &input("x64")).unwrap_err();
        assert!(format!("{err:#}").contains(reason));
        assert_eq!(io.commands.calls().len(), 2);
    }
    for failed in 0..6 {
        let mut io = LinuxMock::new(
            (0..=failed).map(|i| output(u8::from(i == failed), "", "")),
            [Ok(()), Ok(())],
        );
        assert!(package_as_with(&mut io, &input("x64")).is_err());
        assert_eq!(io.commands.calls().len(), failed + 1);
    }
}

#[test]
fn linux_container_checks_use_previous_version_and_all_current_and_older_distribution_modes() {
    let mut io = LinuxMock::new(
        package_responses()
            .into_iter()
            .chain((0..10).map(|_| output(0, "", ""))),
        (0..7).map(|_| Ok(())),
    );
    verify_with(&mut io, &verification()).unwrap();
    assert!(
        io.files
            .read_text(Path::new("stage/nfpm.yaml"))
            .unwrap()
            .contains("version: \"0.0.0\"")
    );
    let calls = io.commands.calls();
    assert_eq!(calls.len(), 16);
    for (index, (image, mode)) in CURRENT
        .into_iter()
        .map(|name| (name, "lifecycle"))
        .chain(OLDER.into_iter().map(|name| (name, "refused")))
        .enumerate()
    {
        let format = format_of(image);
        let pull = &calls[6 + 2 * index];
        let run = &calls[7 + 2 * index];
        assert_eq!(pull.args, [image, "docker", "pull", image]);
        assert_eq!(run.program, "docker");
        assert!(
            run.args
                .iter()
                .any(|arg| arg.to_string_lossy().contains(&format!(
                    "vlie-0.0.0-linux-x64.{format}:/packages/previous.{format}:ro"
                )))
        );
        assert_eq!(
            run.args[run.args.len() - 8..],
            [
                image,
                "sh",
                "/check-linux-package.sh",
                mode,
                format,
                "1.2.3-beta",
                "1.2.3~beta",
                GLIBC
            ]
        );
    }
    assert_eq!(io.checks.calls().len(), 7);
}

#[test]
fn linux_container_verification_stops_on_bad_package_checksum_pull_or_check() {
    let mut io = LinuxMock::new(
        package_responses(),
        [Ok(()), Ok(()), Err(anyhow!("bad package checksum"))],
    );
    assert!(
        verify_with(&mut io, &verification())
            .unwrap_err()
            .to_string()
            .contains("bad package checksum")
    );
    assert_eq!(io.commands.calls().len(), 6);
    for failed in 0..10 {
        let mut io = LinuxMock::new(
            package_responses()
                .into_iter()
                .chain((0..=failed).map(|i| output(u8::from(i == failed), "", ""))),
            (0..7).map(|_| Ok(())),
        );
        assert!(verify_with(&mut io, &verification()).is_err());
        assert_eq!(io.commands.calls().len(), 7 + failed);
    }
}
