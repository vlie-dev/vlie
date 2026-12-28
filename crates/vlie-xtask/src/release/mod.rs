// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release preparation, artifact inventory, and verification commands.

pub(crate) mod acceptance;
#[cfg(target_os = "linux")]
pub(crate) mod first_use;
pub(crate) mod installer_smoke;
pub(crate) mod notes;
pub(crate) mod pgo_train;
pub(crate) mod sbom;
mod server;
pub(crate) mod smoke;
pub(crate) mod version;
pub(crate) mod zip_archive;

use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

fn output(root: &Path, program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()?;
    ensure!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

/// Resolve `path` to an absolute canonical path without Windows `\\?\` prefix.
pub(crate) fn canonical_path(path: &Path) -> Result<PathBuf> {
    let canonical =
        std::fs::canonicalize(path).with_context(|| format!("resolving {}", path.display()))?;
    #[cfg(windows)]
    {
        if let Some(text) = canonical.to_str()
            && let Some(stripped) = text.strip_prefix(r"\\?\")
        {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(canonical)
}

/// Wait for `child` until `deadline`, killing it if the deadline expires.
pub(crate) fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    let mut delay = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("timed out waiting for child process");
        };
        std::thread::sleep(remaining.min(delay));
        delay = (delay * 2).min(Duration::from_millis(20));
    }
}

/// Recursively copy `src` directory into `dst` (creating `dst`).
pub(crate) fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Signal an isolated Linux process group before reaping its leader.
#[cfg(target_os = "linux")]
pub(crate) fn signal_group(child: &Child, signal: rustix::process::Signal) {
    use rustix::process::{Pid, kill_process_group};
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(pid, signal);
    }
}
