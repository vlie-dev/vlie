// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host environment and filesystem observations for agent detection.

use std::path::Path;
use std::path::PathBuf;

use super::TargetOs;
use super::join_slash_path;

/// Filesystem observations needed to detect installed coding agents and
/// choose their active configuration paths.
pub trait AgentPathProbe {
    /// Whether a file or directory exists, following symbolic links.
    fn exists(&self, path: &Path) -> bool;

    /// Whether a path resolves to a regular file.
    fn is_file(&self, path: &Path) -> bool;

    /// Whether a regular file can be executed on the given platform.
    fn is_executable(&self, path: &Path, os: TargetOs) -> bool;
}

/// The host filesystem adapter for agent detection.
pub struct FilesystemProbe;

impl AgentPathProbe for FilesystemProbe {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_executable(&self, path: &Path, os: TargetOs) -> bool {
        match os {
            TargetOs::Windows => path.is_file(),
            TargetOs::Linux | TargetOs::MacOs => is_unix_executable(path),
        }
    }
}

/// Snapshot of host environment paths used for agent detection and path
/// resolution.
///
/// Passing an explicit [`HostEnv`] lets callers and tests resolve Linux,
/// macOS, and Windows layouts or probe fake `HOME` and `PATH` directories
/// without mutating process environment variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEnv {
    /// Target operating system for path conventions.
    pub os: TargetOs,
    /// User home directory (`HOME` on Unix, `USERPROFILE` on Windows).
    pub home: Option<PathBuf>,
    /// Optional `XDG_CONFIG_HOME` override on Unix.
    pub xdg_config_home: Option<PathBuf>,
    /// Optional `APPDATA` roaming config directory on Windows.
    pub app_data: Option<PathBuf>,
    /// Directories searched when probing for agent executables on `PATH`.
    pub path_dirs: Vec<PathBuf>,
}

impl HostEnv {
    /// Captures the current process's OS, home/config directories, and `PATH`.
    #[must_use]
    pub fn from_process() -> Self {
        let os = TargetOs::current();
        let home = match os {
            TargetOs::Windows => std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            TargetOs::Linux | TargetOs::MacOs => std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        };
        let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let app_data = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let path_dirs = std::env::var_os("PATH")
            .map(|raw| std::env::split_paths(&raw).collect())
            .unwrap_or_default();
        Self {
            os,
            home,
            xdg_config_home,
            app_data,
            path_dirs,
        }
    }

    /// Constructs a [`HostEnv`] with an explicit OS, home directory, and
    /// `PATH` search directories.
    #[must_use]
    pub fn new(os: TargetOs, home: impl Into<PathBuf>, path_dirs: Vec<PathBuf>) -> Self {
        Self {
            os,
            home: Some(home.into()),
            xdg_config_home: None,
            app_data: None,
            path_dirs,
        }
    }

    /// The executable `name` in [`HostEnv::path_dirs`], as the target system
    /// would find it.
    #[must_use]
    pub fn find_executable(&self, name: &str) -> Option<PathBuf> {
        self.find_executable_with(name, &FilesystemProbe)
    }

    /// Searches this environment's PATH using the supplied filesystem probe.
    #[must_use]
    pub fn find_executable_with(&self, name: &str, probe: &dyn AgentPathProbe) -> Option<PathBuf> {
        let suffixes: &[&str] = match self.os {
            TargetOs::Windows => &["", ".exe", ".cmd", ".bat"],
            TargetOs::Linux | TargetOs::MacOs => &[""],
        };
        self.path_dirs
            .iter()
            .flat_map(|dir| {
                suffixes
                    .iter()
                    .map(move |suffix| dir.join(format!("{name}{suffix}")))
            })
            .find(|candidate| probe.is_executable(candidate, self.os))
    }

    /// Whether `path` is a file the target system would run.
    #[must_use]
    pub fn is_executable(&self, path: &Path) -> bool {
        FilesystemProbe.is_executable(path, self.os)
    }

    pub(super) fn xdg_config_dir(&self) -> Option<PathBuf> {
        if let Some(xdg) = &self.xdg_config_home {
            return Some(xdg.clone());
        }
        self.home.as_ref().map(|home| home.join(".config"))
    }

    pub(super) fn windows_app_data_dir(&self) -> Option<PathBuf> {
        if let Some(app_data) = &self.app_data {
            return Some(app_data.clone());
        }
        self.home
            .as_ref()
            .map(|home| join_slash_path(home, "AppData/Roaming"))
    }
}

fn is_unix_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
