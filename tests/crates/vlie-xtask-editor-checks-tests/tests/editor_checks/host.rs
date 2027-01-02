// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Duration;

use anyhow::{Context, Result};
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_editor_checks::editor_test::{
    ClientTestArgs, EditorHost, Finished, ScratchDirectory,
};

pub(super) struct Call {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<OsString, Option<OsString>>,
    pub limit: Option<Duration>,
}

impl Call {
    fn new(command: &Command, limit: Option<Duration>) -> Self {
        Self {
            program: command.get_program().to_owned(),
            args: command.get_args().map(OsString::from).collect(),
            cwd: command.get_current_dir().map(Path::to_owned),
            env: command
                .get_envs()
                .map(|(key, value)| (key.to_owned(), value.map(OsString::from)))
                .collect(),
            limit,
        }
    }
    pub(super) fn environment(&self, name: &str) -> Option<&std::ffi::OsStr> {
        self.env
            .get(std::ffi::OsStr::new(name))
            .and_then(|value| value.as_deref())
    }
}

pub(super) struct TestHost {
    pub files: MemoryFileSystem,
    pub environment: BTreeMap<String, OsString>,
    pub programs: BTreeMap<String, PathBuf>,
    pub lookups: RefCell<Vec<String>>,
    pub calls: ScriptedCalls<Call, Result<Finished>>,
    scratch_count: usize,
}

impl TestHost {
    pub(super) fn new(outcomes: impl IntoIterator<Item = Result<Finished>>) -> Self {
        Self {
            files: MemoryFileSystem::default(),
            environment: BTreeMap::new(),
            programs: BTreeMap::new(),
            lookups: RefCell::new(Vec::new()),
            calls: ScriptedCalls::new(outcomes),
            scratch_count: 0,
        }
    }
}

struct TestDirectory(PathBuf);

impl ScratchDirectory for TestDirectory {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl EditorHost for TestHost {
    fn files(&mut self) -> &mut dyn FileSystem {
        &mut self.files
    }
    fn env(&self, name: &str) -> Option<OsString> {
        self.environment.get(name).cloned()
    }
    fn find(&self, name: &str) -> Option<PathBuf> {
        self.lookups.borrow_mut().push(name.to_owned());
        self.programs.get(name).cloned()
    }
    fn absolute(&self, path: &Path) -> Result<PathBuf> {
        Ok(path.to_owned())
    }
    fn current_exe(&self) -> Result<PathBuf> {
        Ok(PathBuf::from("tools/xtask with spaces"))
    }
    fn scratch(&mut self, prefix: &str) -> Result<Box<dyn ScratchDirectory>> {
        let path = PathBuf::from("scratch").join(format!("{prefix}{}", self.scratch_count));
        self.scratch_count += 1;
        self.files.put_directory(&path);
        Ok(Box::new(TestDirectory(path)))
    }
    fn execute(&mut self, command: &mut Command, limit: Duration) -> Result<Finished> {
        self.calls
            .call(Call::new(command, Some(limit)))
            .context("unexpected command")?
    }
    fn status(&mut self, command: &mut Command) -> Result<ExitStatus> {
        Ok(self
            .calls
            .call(Call::new(command, None))
            .context("unexpected command")??
            .status)
    }
}

pub(super) fn outcome(code: u8, stdout: &str, stderr: &str) -> Result<Finished> {
    Ok(Finished {
        status: exit_status(code),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
    })
}

pub(super) fn selection(tests: &[&str]) -> ClientTestArgs {
    ClientTestArgs {
        quiet: true,
        verbose: false,
        failfast: false,
        tests: tests.iter().map(|test| (*test).to_owned()).collect(),
    }
}
