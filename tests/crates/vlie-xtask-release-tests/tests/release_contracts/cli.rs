// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::{CommandFactory, Parser, Subcommand, error::ErrorKind};
use vlie_xtask_release::{
    pgo::PgoArgs,
    release::{
        ReleaseArgs, acceptance::AcceptanceArgs, installer_smoke::InstallerSmokeArgs,
        notes::NotesArgs, pgo_train::PgoTrainArgs, sbom::SbomArgs, smoke::SmokeArgs,
        version::VersionArgs,
    },
};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Operation,
}

#[derive(Subcommand)]
enum Operation {
    Pgo(PgoArgs),
    Release(ReleaseArgs),
    PgoTrain(PgoTrainArgs),
    ReleaseAcceptance(AcceptanceArgs),
    ReleaseNotes(NotesArgs),
    ReleaseSbom(SbomArgs),
    ReleaseSmoke(SmokeArgs),
    ReleaseVersion(VersionArgs),
    InstallerSmoke(InstallerSmokeArgs),
}

#[test]
fn release_and_pgo_expose_every_workflow_step_through_their_public_cli() {
    Cli::command().debug_assert();
    for (command, subcommands) in [
        ("pgo", &["prepare", "train", "merge", "bolt", "compare"][..]),
        (
            "release",
            &[
                "check-prepare",
                "check-static",
                "check-tag",
                "check-tools",
                "check-vsix",
                "verify-pair",
                "verify-archive",
                "verify-linux-packages",
                "sign-macos",
                "package-archive",
                "package-linux",
                "checksums",
                "bundle",
                "publish-draft",
                "publish-final",
                "publish-npm",
                "report",
            ],
        ),
        ("release-notes", &["prepare"]),
        ("pgo-train", &["list", "run"]),
    ] {
        let cli = Cli::command();
        let subcommand = cli.find_subcommand(command).unwrap();
        let actual: Vec<_> = subcommand
            .get_subcommands()
            .map(clap::Command::get_name)
            .collect();
        assert_eq!(actual, subcommands);
        for step in subcommands {
            let error = Cli::try_parse_from(["xtask", command, step, "--help"])
                .err()
                .unwrap();
            assert_eq!(error.kind(), ErrorKind::DisplayHelp, "{command} {step}");
        }
    }
}

#[test]
fn archive_and_bundle_commands_accept_their_required_arguments() {
    for args in [
        &["xtask", "release", "check-vsix", "assets", "1.2.3"][..],
        &[
            "xtask",
            "release",
            "bundle",
            "assets",
            "1.2.3",
            "--build-id",
            "build",
            "--commit",
            "commit",
        ],
        &["xtask", "release", "checksums", "assets", "--check"],
        &[
            "xtask",
            "release",
            "checksums",
            "assets",
            "--version",
            "1.2.3",
        ],
        &["xtask", "release-smoke", "vlie"],
        &["xtask", "release-version", "1.2.3", "numeric"],
        &["xtask", "pgo", "bolt", "vlied"],
        &["xtask", "pgo", "merge", "profiles", "merged.profdata"],
        &["xtask", "pgo", "train", "vlied", "profiles"],
        &[
            "xtask",
            "pgo",
            "compare",
            "plain",
            "optimized",
            "2",
            "--platform",
            "linux-x64-glibc",
            "--pgo",
        ],
    ] {
        assert!(
            Cli::try_parse_from(args.iter().copied()).is_ok(),
            "{args:?}"
        );
    }
}

#[test]
fn cli_rejects_mixed_modes_and_invalid_training_filters() {
    for (args, kind) in [
        (
            &[
                "xtask",
                "release",
                "checksums",
                "assets",
                "--check",
                "--version",
                "1.2.3",
            ][..],
            ErrorKind::ArgumentConflict,
        ),
        (
            &[
                "xtask",
                "pgo-train",
                "run",
                "vlied",
                "--parallel",
                "--static-profile",
                "profile",
            ][..],
            ErrorKind::ArgumentConflict,
        ),
        (
            &["xtask", "pgo-train", "list", "--language", "rust"][..],
            ErrorKind::InvalidValue,
        ),
        (
            &[
                "xtask",
                "pgo",
                "compare",
                "a",
                "b",
                "0",
                "--platform",
                "linux-x64-glibc",
            ][..],
            ErrorKind::ValueValidation,
        ),
        (
            &["xtask", "release-notes", "prepare", "--next", "nightly"][..],
            ErrorKind::InvalidValue,
        ),
        (
            &[
                "xtask",
                "installer-smoke",
                "1.2.3",
                "--assets",
                "assets",
                "--repo",
                "a/b",
            ][..],
            ErrorKind::ArgumentConflict,
        ),
    ] {
        let error = Cli::try_parse_from(args.iter().copied()).err().unwrap();
        assert_eq!(error.kind(), kind, "{args:?}: {error}");
    }
}

#[test]
fn file_uris_escape_the_absolute_path_and_refuse_relative_paths() {
    use std::path::Path;
    use vlie_xtask_release::release::file_uri;

    let absolute = if cfg!(windows) {
        "C:\\work dir\\file#name.java"
    } else {
        "/work dir/file#name.java"
    };
    let uri = file_uri(Path::new(absolute)).unwrap();
    assert!(uri.starts_with("file:///"));
    assert!(uri.ends_with("/work%20dir/file%23name.java"));
    assert!(file_uri(Path::new("relative/file.java")).is_err());
}
