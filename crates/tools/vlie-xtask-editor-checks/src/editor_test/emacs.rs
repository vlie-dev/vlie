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
    Cases, ClientTestArgs, EditorHost, Outcome, Prerequisites, missing, path_with_first, read,
    required,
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

/// Runs the selected Emacs configuration and input-request checks.
///
/// # Errors
/// Returns an error when the command cannot initialize its checks.
pub fn run_tests(
    host: &mut dyn EditorHost,
    root: &Path,
    args: &ClientTestArgs,
) -> Result<ExitCode> {
    let mut output = std::io::stdout();
    let mut error = std::io::stderr();
    let mut cases = Cases::new(args, required(host), &mut output, &mut error);
    let required = cases.prerequisites();
    let plugins = host
        .env("VLIE_TEST_PLUGINS")
        .filter(|plugins| !plugins.is_empty())
        .map(PathBuf::from);
    cases.case("EmacsClient.test_configuration", || {
        check_configuration(&read(host, &root.join("editors/emacs/vlie.el"))?)?;
        Ok(Outcome::Passed)
    });
    cases.case("EmacsClient.test_eglot_input_request", || {
        input_request(
            host,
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
            host,
            root,
            required,
            plugins.as_deref(),
            "vlie-lsp-mode-input-request",
        )
    });
    Ok(cases.finish())
}

/// What `vlie.el` has to name, and balanced parentheses.
/// Validates the checked-in client configuration without launching the editor.
///
/// # Errors
/// Reports unbalanced Elisp or a missing client configuration entry.
pub fn check_configuration(source: &str) -> Result<()> {
    let mut elisp = String::new();
    let mut depth = 0usize;
    let mut characters = source.chars();
    let mut in_string = false;
    while let Some(character) = characters.next() {
        if !in_string && character == ';' {
            for next in characters.by_ref() {
                if next == '\n' {
                    elisp.push(next);
                    break;
                }
            }
            continue;
        }
        elisp.push(character);
        if character == '\\' {
            if let Some(escaped) = characters.next() {
                elisp.push(escaped);
            }
            continue;
        }
        if character == '"' {
            in_string = !in_string;
        } else if !in_string {
            match character {
                '(' => depth += 1,
                ')' => {
                    depth = depth
                        .checked_sub(1)
                        .context("vlie.el has a `)` without `(`")?;
                }
                _ => {}
            }
        }
    }
    ensure!(!in_string, "vlie.el has an unterminated string");
    ensure!(depth == 0, "vlie.el has {depth} unmatched `(`");
    for item in CONFIGURED {
        ensure!(elisp.contains(item), "vlie.el doesn't contain {item}");
    }
    Ok(())
}

fn emacs(host: &dyn EditorHost) -> Option<PathBuf> {
    host.env("VLIE_TEST_EMACS")
        .filter(|emacs| !emacs.is_empty())
        .map(PathBuf::from)
        .or_else(|| host.find("emacs"))
}

fn input_request(
    host: &mut dyn EditorHost,
    root: &Path,
    required: Prerequisites,
    plugins: Option<&Path>,
    test: &str,
) -> Result<Outcome> {
    let Some(emacs) = emacs(host) else {
        return missing(required, "Emacs");
    };
    let client = root.join("editors/emacs");
    let work = host.scratch("vlie-emacs-")?;
    let temporary = work.path();
    let xtask = host.current_exe().context("locating this executable")?;
    let launcher = temporary.join("vlie");
    host.files().write(
        &launcher,
        b"#!/bin/sh\nexec \"$VLIE_TEST_XTASK\" editor-test input-server \"$VLIE_TEST_REPORT\"\n",
    )?;
    host.files().set_executable(&launcher)?;
    let mut command = Command::new(&emacs);
    command
        .args(["--batch", "-Q", "-L"])
        .arg(&client)
        .current_dir(temporary)
        .env("HOME", temporary)
        .env("VLIE_TEST_XTASK", xtask)
        .env("VLIE_TEST_REPORT", temporary.join("input.json"))
        .env("PATH", path_with_first(host, temporary)?);
    if let Some(plugins) = plugins {
        let mut directories = host
            .files()
            .children(plugins)
            .with_context(|| format!("reading {}", plugins.display()))?;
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
    let finished = host.execute(&mut command, Duration::from_secs(120))?;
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
