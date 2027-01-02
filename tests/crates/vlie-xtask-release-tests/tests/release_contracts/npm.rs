// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use anyhow::{Result, bail, ensure};
    use std::time::Duration;
    use vlie_xtask_release::release::npm::*;

    #[test]
    fn only_a_stable_release_is_the_latest() {
        assert_eq!(dist_tag("1.0.0").unwrap(), "latest");
        assert_eq!(dist_tag("0.0.5-pre-alpha").unwrap(), "next");
        assert!(dist_tag("1.0").is_err());
    }

    #[test]
    fn a_check_is_repeated_ten_times() {
        let mut calls = 0;
        let value = retry(Duration::ZERO, || {
            calls += 1;
            ensure!(calls == 3, "not yet");
            Ok("served")
        });
        assert_eq!(value.unwrap(), "served");
        assert_eq!(calls, 3);
        let mut calls = 0;
        let result: Result<()> = retry(Duration::ZERO, || {
            calls += 1;
            bail!("never")
        });
        assert!(result.is_err());
        assert_eq!(calls, 10);
    }
}

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use anyhow::Result;
use vlie_xtask_release::release::{
    commands::Commands,
    npm::{RegistryIo, publish_with},
};

use super::ports::{ScriptedCommands, output};

struct Registry {
    commands: ScriptedCommands,
    temporary_count: usize,
    waits: Vec<Duration>,
    reads: Vec<PathBuf>,
    served: Vec<u8>,
}

impl Registry {
    fn new(responses: impl IntoIterator<Item = Result<Output>>) -> Self {
        Self {
            commands: ScriptedCommands::new(responses),
            temporary_count: 0,
            waits: Vec::new(),
            reads: Vec::new(),
            served: b"tested".to_vec(),
        }
    }
}

impl Commands for Registry {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        self.commands.status(command, timeout)
    }

    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        self.commands.output(command, timeout)
    }
}

impl RegistryIo for Registry {
    type Directory = PathBuf;

    fn temporary(&mut self) -> Result<Self::Directory> {
        self.temporary_count += 1;
        Ok(format!("attempt{}", self.temporary_count).into())
    }

    fn read(&mut self, path: &Path) -> Result<Vec<u8>> {
        self.reads.push(path.into());
        Ok(if path == Path::new("tested.tgz") {
            b"tested".to_vec()
        } else {
            self.served.clone()
        })
    }

    fn wait(&mut self, duration: Duration) {
        self.waits.push(duration);
    }
}

const WAIT: Duration = Duration::from_secs(15);

fn publish(io: &mut Registry, version: &str) -> Result<()> {
    publish_with(io, Path::new("tested.tgz"), version, WAIT)
}

#[test]
fn npm_publishes_only_missing_versions_with_provenance_and_verifies_new_tag() {
    for (version, tag) in [("1.2.3", "latest"), ("1.2.3-beta", "next")] {
        let mut io = Registry::new([
            output(1, "", "npm ERR! code E404"),
            output(0, "", ""),
            output(0, "", ""),
            output(0, "served.tgz\n", ""),
            output(0, "old", ""),
            output(0, version, ""),
        ]);
        publish(&mut io, version).unwrap();
        let calls = io.commands.calls();
        let package = format!("coc-vlie@{version}");
        let tag_field = format!("dist-tags.{tag}");
        assert_eq!(calls[0].args, ["view", &package, "version"]);
        assert_eq!(
            calls[1].args,
            [
                "publish",
                "tested.tgz",
                "--tag",
                tag,
                "--access",
                "public",
                "--provenance"
            ]
        );
        assert_eq!(
            calls[2].args,
            [
                "install",
                "--prefix",
                "attempt1",
                "--omit=dev",
                "--no-audit",
                "--no-fund",
                "--ignore-scripts",
                "--legacy-peer-deps",
                &package
            ]
        );
        assert_eq!(
            calls[3].args,
            [
                "pack",
                &package,
                "--silent",
                "--pack-destination",
                "attempt2"
            ]
        );
        assert_eq!(calls[4].args, ["view", "coc-vlie", &tag_field]);
        assert_eq!(calls[4], calls[5]);
        assert_eq!(io.waits, [WAIT]);
        assert_eq!(
            io.reads,
            [Path::new("attempt2/served.tgz"), Path::new("tested.tgz")]
        );
    }
}

#[test]
fn npm_retries_install_and_pack_with_fresh_directories_and_does_not_republish() {
    for (served, succeeds) in [
        (b"tested".as_slice(), true),
        (b"different".as_slice(), false),
    ] {
        let mut io = Registry::new([
            output(0, "1.2.3", ""),
            output(1, "", "install failed"),
            output(0, "", ""),
            output(1, "", "pack failed"),
            output(0, "served.tgz", ""),
        ]);
        io.served = served.to_vec();
        let result = publish(&mut io, "1.2.3");
        assert_eq!(result.is_ok(), succeeds);
        if let Err(err) = result {
            assert!(err.to_string().contains("differs from the tested tarball"));
        }
        let calls = io.commands.calls();
        assert_eq!(calls.len(), 5);
        assert_eq!(calls[1].args[2], "attempt1");
        assert_eq!(calls[2].args[2], "attempt2");
        assert_eq!(calls[3].args[4], "attempt3");
        assert_eq!(calls[4].args[4], "attempt4");
        assert_eq!(io.waits, [WAIT, WAIT]);
    }
}

#[test]
fn npm_refuses_registry_errors_and_successful_views_of_the_wrong_version() {
    for (reply, reason) in [
        (output(1, "", "E500"), "npm view failed"),
        (output(0, "9.9.9", ""), "expected 1.2.3"),
        (output(0, [0xff], ""), "invalid UTF-8"),
    ] {
        let mut io = Registry::new([reply]);
        assert!(
            publish(&mut io, "1.2.3")
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
        assert_eq!(io.commands.calls().len(), 1);
        assert!(io.waits.is_empty());
    }
    let mut io = Registry::new([output(1, "", "E404"), output(1, "", "publish failed")]);
    assert!(
        publish(&mut io, "1.2.3")
            .unwrap_err()
            .to_string()
            .contains("npm publish failed")
    );
    assert_eq!(io.commands.calls().len(), 2);
}

#[test]
fn npm_stops_after_ten_failed_attempts_and_never_reads_an_unsafe_pack_path() {
    let mut io = Registry::new(
        [output(0, "1.2.3", "")]
            .into_iter()
            .chain((0..10).map(|_| output(1, "", ""))),
    );
    assert!(
        publish(&mut io, "1.2.3")
            .unwrap_err()
            .to_string()
            .contains("doesn't install")
    );
    assert_eq!(io.temporary_count, 10);
    assert_eq!(io.waits, [WAIT; 9]);
    assert!(io.reads.is_empty());

    for name in ["", "../tested.tgz", "/tmp/tested.tgz", "dir/tested.tgz"] {
        let mut io = Registry::new(
            [output(0, "1.2.3", ""), output(0, "", "")]
                .into_iter()
                .chain((0..10).map(|_| output(0, name, ""))),
        );
        assert!(
            publish(&mut io, "1.2.3")
                .unwrap_err()
                .to_string()
                .contains("doesn't serve")
        );
        assert_eq!(io.temporary_count, 11);
        assert_eq!(io.waits, [WAIT; 9]);
        assert!(io.reads.is_empty());
    }

    let mut io = Registry::new(
        [
            output(1, "", "E404"),
            output(0, "", ""),
            output(0, "", ""),
            output(0, "served.tgz", ""),
        ]
        .into_iter()
        .chain((0..10).map(|_| output(0, "old", ""))),
    );
    assert!(
        publish(&mut io, "1.2.3")
            .unwrap_err()
            .to_string()
            .contains("dist-tag doesn't name")
    );
    assert_eq!(io.waits, [WAIT; 9]);
    assert_eq!(io.commands.calls().len(), 14);
}
