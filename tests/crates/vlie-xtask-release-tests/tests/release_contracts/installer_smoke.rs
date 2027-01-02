// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::installer_smoke::*;

    #[test]
    fn installers_smoke_repository_prefers_the_argument_then_the_workflow() {
        let some = |name: &str| Some(name.to_owned());
        for (argument, workflow, expected) in [
            (some("me/fork"), some("other/vlie"), "me/fork"),
            (None, some("other/vlie"), "other/vlie"),
            (None, some(""), "vlie-dev/vlie"),
            (None, None, "vlie-dev/vlie"),
        ] {
            assert_eq!(repository(argument, workflow).unwrap(), expected);
        }
    }
}

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use anyhow::Result;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_release::release::{commands::Commands, installer_smoke::*};

use super::ports::{ScriptedCommands, output};

const VERSION: &str = "1.2.3";
const ASSETS: &str = "dist";
const ROOT: &str = "work";

fn installer() -> &'static str {
    if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    }
}

fn engine(root: &Path) -> PathBuf {
    let name = if cfg!(windows) { "vlied.exe" } else { "vlied" };
    root.join("installed pair").join(name)
}

fn client(root: &Path) -> PathBuf {
    let name = if cfg!(windows) { "vlie.exe" } else { "vlie" };
    root.join("installed pair").join(name)
}

struct Installer {
    commands: ScriptedCommands,
    files: MemoryFileSystem,
    change_pair: bool,
}

impl Installer {
    fn new(responses: impl IntoIterator<Item = Result<Output>>) -> Self {
        let mut files = MemoryFileSystem::default();
        files.put_file(Path::new(ASSETS).join(installer()), b"script");
        files.put_file(Path::new(ASSETS).join("release.tar.gz"), b"release");
        files.put_file(Path::new(ASSETS).join("release.zip"), b"zip");
        files.put_file(Path::new(ASSETS).join("SHA256SUMS"), b"sum");
        files.put_directory(Path::new(ASSETS).join("other.zip"));
        files.put_file(client(Path::new(ROOT)), b"client");
        files.put_file(engine(Path::new(ROOT)), b"engine");
        Self {
            commands: ScriptedCommands::new(responses),
            files,
            change_pair: false,
        }
    }
}

impl Commands for Installer {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        self.commands.status(command, timeout)
    }

    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        let output = self.commands.output(command, timeout)?;
        if self.change_pair && output.stderr.starts_with(b"does not match") {
            self.files.put_file(engine(Path::new(ROOT)), b"damaged");
        }
        Ok(output)
    }
}

impl InstallerIo for Installer {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.files
    }
}

fn pair_checks() -> [Result<Output>; 3] {
    [
        output(0, "vlie 1.2.3\n", ""),
        output(0, r#"{"build_id":"same"}"#, ""),
        output(0, "same\n", ""),
    ]
}

fn local_steps(last: Result<Output>) -> impl Iterator<Item = Result<Output>> {
    [output(0, "", "")]
        .into_iter()
        .chain(pair_checks())
        .chain([output(0, "", ""), last])
}

fn local(io: &mut Installer) -> Result<()> {
    local_smoke_with(io, VERSION, Path::new(ASSETS), Path::new(ROOT))
}

#[test]
fn local_smoke_copies_only_files_and_rejects_corruption_without_changing_the_pair() {
    let mut io = Installer::new(local_steps(output(1, "", "does not match SHA256SUMS")));
    local(&mut io).unwrap();
    let calls = io.commands.calls();
    assert_eq!(calls.len(), 6);
    assert_eq!(calls[0], calls[4]);
    assert_eq!(calls[0].args, calls[5].args);
    assert!(calls[5].capture);
    assert_eq!(calls[1].program, client(Path::new(ROOT)).as_os_str());
    assert_eq!(calls[2].args, ["version", "--json"]);
    assert_eq!(calls[3].program, engine(Path::new(ROOT)).as_os_str());
    assert_eq!(calls[3].args, ["--build-id"]);
    for (name, original, corrupted) in [
        (
            "release.tar.gz",
            b"release".as_slice(),
            b"releasecorrupted".as_slice(),
        ),
        ("release.zip", b"zip".as_slice(), b"zipcorrupted".as_slice()),
        ("SHA256SUMS", b"sum".as_slice(), b"sum".as_slice()),
    ] {
        assert_eq!(
            io.files.read_bytes(&Path::new(ASSETS).join(name)).unwrap(),
            original
        );
        assert_eq!(
            io.files
                .read_bytes(&Path::new(ROOT).join("assets").join(name))
                .unwrap(),
            corrupted
        );
    }
    assert!(
        io.files
            .entry_kind(&Path::new(ROOT).join("assets/other.zip"))
            .is_err()
    );
}

#[test]
fn local_smoke_fails_on_accepted_corruption_wrong_failure_or_changed_pair() {
    for (status, stderr, change, reason) in [
        (0, "", false, "Corrupted archive was accepted"),
        (1, "network error", false, "expected SHA256SUMS mismatch"),
        (
            1,
            "does not match SHA256SUMS",
            true,
            "Failed install changed the pair",
        ),
    ] {
        let mut io = Installer::new(local_steps(output(status, "", stderr)));
        io.change_pair = change;
        assert!(local(&mut io).unwrap_err().to_string().contains(reason));
    }
}

#[test]
fn local_smoke_stops_on_missing_script_install_reinstall_or_archive() {
    let mut io = Installer::new([]);
    io.files
        .remove_file(&Path::new(ASSETS).join(installer()))
        .unwrap();
    assert!(
        local(&mut io)
            .unwrap_err()
            .to_string()
            .contains("missing installer script")
    );
    assert!(io.commands.calls().is_empty());

    let mut io = Installer::new([output(1, "", "")]);
    assert!(
        local(&mut io)
            .unwrap_err()
            .to_string()
            .contains("initial install failed")
    );
    assert_eq!(io.commands.calls().len(), 1);

    let mut io = Installer::new(
        [output(0, "", "")]
            .into_iter()
            .chain(pair_checks())
            .chain([output(1, "", "")]),
    );
    assert!(
        local(&mut io)
            .unwrap_err()
            .to_string()
            .contains("reinstall failed")
    );
    assert_eq!(io.commands.calls().len(), 5);

    let mut io = Installer::new(
        [output(0, "", "")]
            .into_iter()
            .chain(pair_checks())
            .chain([output(0, "", "")]),
    );
    for name in ["release.tar.gz", "release.zip"] {
        io.files.remove_file(&Path::new(ASSETS).join(name)).unwrap();
    }
    assert!(
        local(&mut io)
            .unwrap_err()
            .to_string()
            .contains("no release archive")
    );
    assert_eq!(io.commands.calls().len(), 5);
}

#[test]
fn installer_rejects_bad_version_json_missing_engine_and_mismatched_build() {
    let cases = [
        (
            vec![output(1, "", "")],
            "installed vlie version failed",
            false,
        ),
        (
            vec![output(0, "vlie 9.9.9", "")],
            "expected `vlie 1.2.3`",
            false,
        ),
        (
            vec![output(0, "vlie 1.2.3", ""), output(1, "", "")],
            "installed vlie version --json failed",
            false,
        ),
        (
            vec![output(0, "vlie 1.2.3", ""), output(0, "invalid", "")],
            "parsing vlie version",
            false,
        ),
        (
            vec![output(0, "vlie 1.2.3", ""), output(0, "{}", "")],
            "reported no build_id",
            false,
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, r#"{"build_id":"same"}"#, ""),
            ],
            "installed engine missing",
            true,
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, r#"{"build_id":"same"}"#, ""),
                output(1, "", ""),
            ],
            "installed vlied --build-id failed",
            false,
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, r#"{"build_id":"same"}"#, ""),
                output(0, "different", ""),
            ],
            "installed build IDs differ",
            false,
        ),
    ];
    for (steps, reason, missing_engine) in cases {
        let expected_calls = steps.len() + 1;
        let mut io = Installer::new([output(0, "", "")].into_iter().chain(steps));
        if missing_engine {
            io.files.remove_file(&engine(Path::new(ROOT))).unwrap();
        }
        let err = local(&mut io).unwrap_err();
        assert!(err.to_string().contains(reason), "{err:#}");
        assert_eq!(io.commands.calls().len(), expected_calls);
    }
}

fn draft() -> Draft {
    Draft {
        github: "gh".into(),
        repository: "owner/repo".into(),
        version: VERSION.into(),
    }
}

#[test]
fn draft_smoke_downloads_only_the_installer_and_checks_the_installed_pair() {
    let mut io = Installer::new(
        [output(0, "", ""), output(0, "", "")]
            .into_iter()
            .chain(pair_checks()),
    );
    draft_smoke_with(&mut io, &draft(), Path::new(ROOT)).unwrap();
    let calls = io.commands.calls();
    assert_eq!(calls.len(), 5);
    assert_eq!(
        calls[0].args,
        [
            "release",
            "download",
            "v1.2.3",
            "--repo",
            "owner/repo",
            "--pattern",
            installer(),
            "--dir",
            ROOT
        ]
    );
    assert!(!calls[1].args.iter().any(|arg| arg == "--assets"));
    for (steps, reason) in [
        (vec![output(1, "", "")], "gh release download failed"),
        (
            vec![output(0, "", ""), output(1, "", "")],
            "draft release install failed",
        ),
    ] {
        let mut io = Installer::new(steps);
        assert!(
            draft_smoke_with(&mut io, &draft(), Path::new(ROOT))
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }
}

#[test]
fn container_smoke_attests_the_selected_musl_archive_and_disables_network_and_tokens() {
    for (architecture, suffix) in [("x86_64", "x64"), ("aarch64", "arm64")] {
        let mut io = ScriptedCommands::new((0..3).map(|_| output(0, "", "")));
        container_smoke_with(
            &mut io,
            &draft(),
            "alpine",
            Path::new("xtask"),
            Path::new("docker"),
            Path::new("dist"),
            architecture,
        )
        .unwrap();
        let calls = io.calls();
        let archive = format!("vlie-1.2.3-linux-{suffix}-musl.tar.gz");
        assert_eq!(
            calls[0].args,
            [
                "release",
                "download",
                "v1.2.3",
                "--repo",
                "owner/repo",
                "--pattern",
                "install.sh",
                "--pattern",
                "SHA256SUMS",
                "--pattern",
                &archive,
                "--dir",
                "dist"
            ]
        );
        let path = Path::new("dist").join(&archive);
        assert_eq!(
            calls[1].args,
            [
                "attestation",
                "verify",
                path.to_str().unwrap(),
                "--repo",
                "owner/repo",
                "--signer-workflow",
                "owner/repo/.github/workflows/release.yml",
                "--source-ref",
                "refs/tags/v1.2.3"
            ]
        );
        assert_eq!(
            calls[2].args,
            [
                "run",
                "--rm",
                "--network",
                "none",
                "--volume",
                "dist:/dist:ro",
                "--volume",
                "xtask:/usr/local/bin/xtask:ro",
                "alpine",
                "xtask",
                "installer-smoke",
                "--assets",
                "/dist",
                VERSION
            ]
        );
        for token in ["GH_TOKEN", "GITHUB_TOKEN"] {
            assert_eq!(
                calls[2].environment.get(std::ffi::OsStr::new(token)),
                Some(&None)
            );
        }
    }
}

#[test]
fn container_smoke_refuses_unsupported_architecture_and_failed_download_attestation_or_run() {
    let run = |io: &mut ScriptedCommands, architecture| {
        container_smoke_with(
            io,
            &draft(),
            "alpine",
            Path::new("xtask"),
            Path::new("docker"),
            Path::new("dist"),
            architecture,
        )
    };
    let mut io = ScriptedCommands::new([]);
    assert!(
        run(&mut io, "riscv64")
            .unwrap_err()
            .to_string()
            .contains("no musl archive")
    );
    for (steps, reason) in [
        (1, "gh release download failed"),
        (2, "attestation verification failed"),
        (3, "the installer failed in alpine"),
    ] {
        let mut io =
            ScriptedCommands::new((1..=steps).map(|n| output(u8::from(n == steps), "", "")));
        assert!(
            run(&mut io, "x86_64")
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
        assert_eq!(io.calls().len(), steps);
    }
}
