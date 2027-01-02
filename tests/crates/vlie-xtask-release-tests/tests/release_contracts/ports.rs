// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Command outcomes recorded through the shared script substitute.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use anyhow::Result;
use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
use vlie_xtask_release::release::commands::Commands;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Invocation {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub directory: Option<PathBuf>,
    pub environment: BTreeMap<OsString, Option<OsString>>,
    pub timeout: Option<Duration>,
    pub capture: bool,
}

impl Invocation {
    pub fn from_command(command: &Command, timeout: Option<Duration>, capture: bool) -> Self {
        Self {
            program: command.get_program().to_owned(),
            args: command.get_args().map(ToOwned::to_owned).collect(),
            directory: command.get_current_dir().map(ToOwned::to_owned),
            environment: command
                .get_envs()
                .map(|(key, value)| (key.to_owned(), value.map(ToOwned::to_owned)))
                .collect(),
            timeout,
            capture,
        }
    }
}

pub(super) struct ScriptedCommands {
    script: ScriptedCalls<Invocation, Result<Output>>,
}

impl ScriptedCommands {
    pub fn new(responses: impl IntoIterator<Item = Result<Output>>) -> Self {
        Self {
            script: ScriptedCalls::new(responses),
        }
    }

    pub fn calls(&self) -> &[Invocation] {
        self.script.calls()
    }
}

impl Commands for ScriptedCommands {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        Ok(self
            .script
            .call(Invocation::from_command(command, timeout, false))
            .unwrap()?
            .status)
    }

    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        self.script
            .call(Invocation::from_command(command, timeout, true))
            .unwrap()
    }
}

pub(super) fn output(
    code: u8,
    stdout: impl AsRef<[u8]>,
    stderr: impl AsRef<[u8]>,
) -> Result<Output> {
    Ok(Output {
        status: exit_status(code),
        stdout: stdout.as_ref().to_vec(),
        stderr: stderr.as_ref().to_vec(),
    })
}
