// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::{CommandFactory, Parser, error::ErrorKind};
use vlie_xtask::cli::{Cli, Command};

#[test]
fn dispatcher_exposes_every_development_job() {
    Cli::command().debug_assert();
    let command = Cli::command();
    let expected = [
        "codegen",
        "check-jobs",
        "check-contribution",
        "check-editor-protocol",
        "editor-test",
        "check-python",
        "ci",
        "pgo",
        "nightly",
        "release",
        "check-zed",
        "gradle-test-store",
        "guide-test",
        "maven-test-repository",
        "license-headers",
        "release-version",
        "release-notes",
        "release-sbom",
        "release-smoke",
        "installer-smoke",
        "release-acceptance",
        "pgo-train",
        "server-notices",
        "sweep",
        "test-jobs",
        "verify",
        "worktree-seed",
        "corpus",
        "check-corpus",
        "bench",
        "oracle",
        "verdict",
    ];
    for name in expected {
        assert!(command.find_subcommand(name).is_some(), "{name}");
    }
    let names = command.get_subcommands().count();
    assert_eq!(
        names,
        expected.len() + usize::from(cfg!(target_os = "linux"))
    );
    #[cfg(target_os = "linux")]
    assert!(command.find_subcommand("release-first-use").is_some());
}

#[test]
fn dispatcher_parses_codegen_and_reports_invalid_commands() {
    for (arguments, expected) in [
        (vec!["xtask", "codegen"], false),
        (vec!["xtask", "codegen", "--check"], true),
    ] {
        let Command::Codegen { check } = Cli::try_parse_from(arguments).unwrap().command else {
            panic!("expected codegen");
        };
        assert_eq!(check, expected);
    }
    assert_eq!(
        Cli::try_parse_from(["xtask", "unknown"])
            .err()
            .unwrap()
            .kind(),
        ErrorKind::InvalidSubcommand
    );
    assert_eq!(
        Cli::try_parse_from(["xtask", "codegen", "--bogus"])
            .err()
            .unwrap()
            .kind(),
        ErrorKind::UnknownArgument
    );
}

#[test]
fn dispatcher_forwards_flags_and_arguments_verbatim() {
    for job in ["corpus", "check-corpus", "bench", "oracle", "verdict"] {
        let args = ["--help", "a b", "--path=/tmp/a", "-x"];
        let parsed = Cli::try_parse_from(["xtask", job].into_iter().chain(args)).unwrap();
        let (actual, forwarded) = match parsed.command {
            Command::Corpus(f) => ("corpus", f),
            Command::CheckCorpus(f) => ("check-corpus", f),
            Command::Bench(f) => ("bench", f),
            Command::Oracle(f) => ("oracle", f),
            Command::Verdict(f) => ("verdict", f),
            _ => panic!("expected a forwarded job"),
        };
        assert_eq!(actual, job);
        assert_eq!(forwarded.args, args);
    }
}
