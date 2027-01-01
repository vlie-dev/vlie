// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Executable lookup and bounded child-process waits.

use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use anyhow::Result;

/// The executable file `name` names in the directories of `PATH`, as a shell
/// finds it: a file that isn't executable is passed over.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    find_in(name, &std::env::var_os("PATH")?, &extensions)
}

fn find_in(name: &str, path: &std::ffi::OsStr, pathext: &str) -> Option<PathBuf> {
    // Windows runs only the files whose extension `PATHEXT` lists.
    let extensions: Vec<&str> = if cfg!(windows) {
        pathext
            .split(';')
            .filter(|extension| !extension.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let has_extension = extensions
        .iter()
        .any(|extension| name.to_lowercase().ends_with(&extension.to_lowercase()));
    std::env::split_paths(path).find_map(|directory| {
        let bare = directory.join(name);
        if (!cfg!(windows) || has_extension) && is_executable(&bare) {
            return Some(bare);
        }
        extensions
            .iter()
            .map(|extension| directory.join(format!("{name}{extension}")))
            .find(|candidate| is_executable(candidate))
    })
}

pub fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}


/// Waits for the child until the monotonic deadline, killing and reaping it on expiration.
pub fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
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

