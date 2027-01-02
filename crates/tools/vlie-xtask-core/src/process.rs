// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Executable lookup and bounded process and channel waits.

use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::Result;

/// The executable file `name` names in the directories of `PATH`, as a shell
/// finds it: a file that isn't executable is passed over.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    find_in_path(name, &std::env::var_os("PATH")?, &extensions, is_executable)
}

/// Searches an explicit PATH using the platform's executable suffix rules
/// and the caller's executable probe, in directory order.
pub fn find_in_path(
    name: &str,
    path: &std::ffi::OsStr,
    pathext: &str,
    mut executable: impl FnMut(&Path) -> bool,
) -> Option<PathBuf> {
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
        if (!cfg!(windows) || has_extension) && executable(&bare) {
            return Some(bare);
        }
        extensions
            .iter()
            .map(|extension| directory.join(format!("{name}{extension}")))
            .find(|candidate| executable(candidate))
    })
}

/// Whether the path resolves to an executable regular file on this platform.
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

/// Receives the next channel value without waiting past the deadline. Like
/// [`wait`], a completed operation wins when it is already observable at the
/// deadline. A zero remaining duration still checks the channel.
///
/// # Errors
///
/// No value is ready by the deadline, or the channel is disconnected.
pub fn receive_until<T>(
    receiver: &Receiver<T>,
    deadline: Instant,
) -> std::result::Result<T, RecvTimeoutError> {
    receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
}

/// Process and monotonic deadline operations needed by a bounded wait.
pub trait WaitContext {
    /// Status returned by a completed process.
    type Status;

    /// Polls for the completed status without blocking.
    ///
    /// # Errors
    /// The child status cannot be polled.
    fn poll(&mut self) -> std::io::Result<Option<Self::Status>>;

    /// Time left until the deadline, or `None` when it has passed.
    fn remaining(&mut self) -> Option<Duration>;

    /// Pauses before polling again.
    fn sleep(&mut self, duration: Duration);

    /// Kills and reaps a process that has reached its deadline.
    fn terminate(&mut self);
}

struct ChildDeadline<'a> {
    child: &'a mut Child,
    deadline: Instant,
}

impl WaitContext for ChildDeadline<'_> {
    type Status = ExitStatus;

    fn poll(&mut self) -> std::io::Result<Option<Self::Status>> {
        self.child.try_wait()
    }

    fn remaining(&mut self) -> Option<Duration> {
        self.deadline.checked_duration_since(Instant::now())
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn terminate(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits for the child until the monotonic deadline, killing and reaping it on expiration.
///
/// # Errors
///
/// Returns an error when the child cannot be polled or the deadline expires.
pub fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    wait(&mut ChildDeadline { child, deadline })
}

/// Drives a bounded wait through the context's process and clock operations.
/// The interval doubles up to 20 milliseconds and never exceeds the remaining time.
///
/// # Errors
///
/// Returns an error on a failed status poll or an expired deadline.
pub fn wait<C: WaitContext>(context: &mut C) -> Result<C::Status> {
    let mut delay = Duration::from_millis(1);
    loop {
        if let Some(status) = context.poll()? {
            return Ok(status);
        }
        let Some(remaining) = context.remaining().filter(|remaining| !remaining.is_zero()) else {
            context.terminate();
            anyhow::bail!("timed out waiting for child process");
        };
        context.sleep(remaining.min(delay));
        delay = (delay * 2).min(Duration::from_millis(20));
    }
}
