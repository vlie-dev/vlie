// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Launch the engine's background release check with only terminal stderr.

use std::io::IsTerminal as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// Start the detached worker after the command has completed.
pub fn launch_terminal_worker(root: &Path, config: Option<&Path>) {
    if !std::io::stderr().is_terminal()
        || !vlie_release_check::environment_enabled(|key| std::env::var_os(key))
    {
        return;
    }
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let executable = executable.canonicalize().unwrap_or(executable);
    let engine = executable.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    #[cfg(windows)]
    crate::handoff::console::withhold_streams();
    let _ = Command::new(engine)
        .arg(vlie_release_check::WORKER_ARG)
        .arg(root)
        .args(config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn();
}
