// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A runtime directory of a test's own, so its clients get their own `vlied`.

use std::fs::File;
use std::path::Path;
use std::process::Command;

/// A run directory with its own configuration and cache, so the clients that
/// use it share a daemon with no other test and none of the user's.
pub struct RuntimeDir {
    dir: tempfile::TempDir,
}

impl Default for RuntimeDir {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeDir {
    /// A fresh runtime directory.
    ///
    /// # Panics
    ///
    /// Panics when the directory can't be made.
    #[must_use]
    pub fn new() -> Self {
        Self {
            dir: short_directory(),
        }
    }

    /// The directory, which holds the `vlie` run directory, `config` and
    /// `cache`.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Takes the permit for the usage collection of the workspace at `root`,
    /// which every collector of this cache waits for until the file is
    /// dropped.
    ///
    /// # Panics
    ///
    /// Panics when the root can't be resolved or the permit can't be taken.
    #[must_use]
    pub fn hold_usage_collection(&self, root: &Path) -> File {
        let root = root.canonicalize().expect("the root resolves");
        let locks = self.path().join("cache/vlie/usage-collection");
        std::fs::create_dir_all(&locks).expect("the cache is writable");
        let key = vlie_common::ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
        let permit = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(locks.join(format!("{key}.lock")))
            .expect("the permit opens");
        File::lock(&permit).expect("the permit is free");
        permit
    }

    /// Sets `command`'s environment to use this directory, whatever the
    /// caller's own says about a daemon.
    pub fn configure(&self, command: &mut Command) {
        command
            .env("VLIE_DAEMON_DIR", self.path())
            .env("VLIE_NO_RELEASE_CHECK", "1")
            .env("XDG_CONFIG_HOME", self.path().join("config"))
            .env("XDG_CACHE_HOME", self.path().join("cache"))
            .env_remove("VLIE_NO_DAEMON")
            .env_remove("VLIE_DAEMON_ENABLED")
            .env_remove("VLIE_DAEMON_IDLE_TIMEOUT_SECS")
            .env_remove("VLIE_DAEMON_MAX_MEMORY_MB")
            .env_remove("VLIE_DAEMON_ADDRESS")
            .env_remove("VLIE_DAEMON_LOG_LEVEL")
            .env_remove("VLIE_DAEMON_ADDR")
            .env_remove("VLIE_DAEMON_TOKEN")
            .env_remove("VLIE_PATH_MAP")
            .env_remove("VLIE_DAEMON_IDLE_SECS")
            // A loaded machine's own memory pressure must not end a test's
            // daemon, so the file it watches is one only a test writes.
            .env("VLIE_DAEMON_PRESSURE_FILE", self.path().join("pressure"));
    }
}

/// A directory of the test's own that only the user can write to, short and
/// free of links, because a socket's path has little room.
fn short_directory() -> tempfile::TempDir {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = Path::new("/tmp")
            .canonicalize()
            .expect("/tmp can be resolved");
        tempfile::Builder::new()
            .prefix("vlie")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(tmp)
            .expect("a runtime directory")
    }
    #[cfg(windows)]
    tempfile::tempdir().expect("a runtime directory")
}
