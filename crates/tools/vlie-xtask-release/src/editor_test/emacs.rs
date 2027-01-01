// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Emacs client's checks.
//!
//! The input test drives Eglot, and lsp-mode when `VLIE_TEST_PLUGINS` holds
//! it and its dependencies, one directory each. `VLIE_TEST_EMACS` names the
//! Emacs.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use super::{
    Cases, ClientTestArgs, Outcome, find_on_path, missing, path_with_first, read, run_within,
};

const CONFIGURED: [&str; 14] = [
    "java-mode",
    "kotlin-mode",
    "lsp-register-client",
    "eglot-server-programs",
    "\"vlie\" \"lsp\"",
    "\"vlie\" \"sync\"",
    "eglot-reconnect",
    "lsp-workspace-restart",
    "(defun vlie-restart",
    "(vlie-restart)",
    "vlie-eglot-server",
    "\"vlie/inputRequest\"",
    "(eql vlie/inputRequest)",
    "vlieInputRequest",
];

pub(super) fn run_tests(root: &Path, args: &ClientTestArgs) -> Result<ExitCode> {
    let mut cases = Cases::new(args);
    let required = cases.required();
    let plugins = std::env::var_os("VLIE_TEST_PLUGINS")
        .filter(|plugins| !plugins.is_empty())
        .map(PathBuf::from);
    cases.case("EmacsClient.test_configuration", || {
        check_configuration(root)?;
        Ok(Outcome::Passed)
    });
    cases.case("EmacsClient.test_eglot_input_request", || {
        input_request(
            root,
            required,
            plugins.as_deref(),
            "vlie-eglot-input-request",
        )
    });
    cases.case("EmacsClient.test_lsp_mode_input_request", || {
        if plugins.is_none() {
            return missing(required, "VLIE_TEST_PLUGINS (lsp-mode)");
        }
        input_request(
            root,
            required,
            plugins.as_deref(),
            "vlie-lsp-mode-input-request",
        )
    });
    Ok(cases.finish())
}

/// What `vlie.el` has to name, and balanced parentheses.
fn check_configuration(root: &Path) -> Result<()> {
    let elisp = read(&root.join("editors/emacs/vlie.el"))?;
    for item in CONFIGURED {
        ensure!(elisp.contains(item), "vlie.el doesn't contain {item}");
    }
    let (open, close) = (elisp.matches('(').count(), elisp.matches(')').count());
    ensure!(open == close, "vlie.el has {open} `(` and {close} `)`");
    Ok(())
}

fn emacs() -> Option<PathBuf> {
    std::env::var_os("VLIE_TEST_EMACS")
        .filter(|emacs| !emacs.is_empty())
        .map(PathBuf::from)
        .or_else(|| find_on_path("emacs"))
}

fn input_request(
    root: &Path,
    required: bool,
    plugins: Option<&Path>,
    test: &str,
) -> Result<Outcome> {
    let Some(emacs) = emacs() else {
        return missing(required, "Emacs");
    };
    let client = root.join("editors/emacs");
    let work = tempfile::tempdir()?;
    let temporary = work.path();
    let xtask = std::env::current_exe().context("locating this executable")?;
    let launcher = temporary.join("vlie");
    std::fs::write(
        &launcher,
        format!(
            "#!/bin/sh\nexec \"{}\" editor-test input-server \"$VLIE_TEST_REPORT\"\n",
            xtask.display()
        ),
    )?;
    make_executable(&launcher)?;
    let mut command = Command::new(&emacs);
    command
        .args(["--batch", "-Q", "-L"])
        .arg(&client)
        .current_dir(temporary)
        .env("HOME", temporary)
        .env("VLIE_TEST_REPORT", temporary.join("input.json"))
        .env("PATH", path_with_first(temporary)?);
    if let Some(plugins) = plugins {
        let mut directories: Vec<PathBuf> = std::fs::read_dir(plugins)
            .with_context(|| format!("reading {}", plugins.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<_>>()?;
        directories.sort();
        for plugin in directories {
            command.arg("-L").arg(plugin);
        }
    }
    command
        .arg("-l")
        .arg(client.join("test/vlie-input-test.el"))
        .arg("--eval")
        .arg(format!("(ert-run-tests-batch-and-exit \"{test}\")"));
    let finished = run_within(&mut command, Duration::from_secs(120), true)?;
    if !finished.status.success() {
        bail!("{}{}", finished.stdout, finished.stderr);
    }
    ensure!(
        finished
            .stderr
            .contains("Ran 1 tests, 1 results as expected"),
        "{}{}",
        finished.stdout,
        finished.stderr
    );
    Ok(Outcome::Passed)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    bail!("the Emacs tests run `vlie` as a shell script")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository_root() -> PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    #[test]
    fn the_repository_configuration_passes() {
        check_configuration(&repository_root()).unwrap();
    }

    #[test]
    fn a_missing_item_or_unbalanced_parenthesis_fails() {
        let elisp =
            std::fs::read_to_string(repository_root().join("editors/emacs/vlie.el")).unwrap();
        for (broken, expected) in [
            (
                elisp.replace("vlie-eglot-server", "other"),
                "vlie-eglot-server",
            ),
            (format!("{elisp}("), "`(`"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(directory.path().join("editors/emacs")).unwrap();
            std::fs::write(directory.path().join("editors/emacs/vlie.el"), broken).unwrap();
            let error = check_configuration(directory.path()).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
