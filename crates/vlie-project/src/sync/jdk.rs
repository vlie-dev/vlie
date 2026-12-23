// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK a sync's build runs on, which builds the capture plugin and whose
//! javac the capture's wrapper runs.
//!
//! Maven and Gradle pick their JDK from `JAVA_HOME`, else the `java` on the
//! path. A version manager puts a shim for `java` and `javac` on the path
//! that resolves to the manager's own executable, so the directory above a
//! shim's `bin` is no JDK. The JDK a shim stands for is the one the `java`
//! it starts in the project's directory reports as its `java.home`.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The discovery steps that found no JDK, in the order they ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JdkNotFound {
    /// `JAVA_HOME`'s value when it is set to a directory without a javac.
    java_home: Option<PathBuf>,
    /// What came of the `javac` on the path.
    javac: PathStep,
    /// What came of asking the `java` on the path for its `java.home`.
    java: PathStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathStep {
    /// No such command is on the path.
    Absent,
    /// The command resolves to this file, whose JDK has no javac.
    NoJdk(PathBuf),
}

impl fmt::Display for JdkNotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.java_home {
            Some(home) => write!(f, "JAVA_HOME ({}) has no bin/javac", home.display())?,
            None => f.write_str("JAVA_HOME is not set")?,
        }
        match &self.javac {
            PathStep::Absent => f.write_str("; no javac is on the path")?,
            PathStep::NoJdk(tool) => write!(
                f,
                "; the javac on the path resolves to {}, which is in no JDK",
                tool.display()
            )?,
        }
        match &self.java {
            PathStep::Absent => f.write_str("; no java is on the path"),
            PathStep::NoJdk(tool) => write!(
                f,
                "; the java on the path (resolving to {}) reports no JDK with a javac",
                tool.display()
            ),
        }
    }
}

/// The JDK the build at `root` runs on, from the process's environment.
pub(super) fn find(root: &Path) -> Result<PathBuf, JdkNotFound> {
    find_in(
        root,
        std::env::var_os("JAVA_HOME").as_deref(),
        std::env::var_os("PATH").as_deref(),
    )
}

/// The JDK for `java_home` and `path` as the environment variables: a
/// `JAVA_HOME` that holds a javac, else the JDK the `javac` on the path
/// sits in, else the `java.home` the `java` on the path reports when run in
/// `root`, where a version manager's shim picks the project's version.
pub(super) fn find_in(
    root: &Path,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
) -> Result<PathBuf, JdkNotFound> {
    let java_home = java_home.filter(|h| !h.is_empty()).map(PathBuf::from);
    if let Some(home) = java_home.as_ref().filter(|h| has_javac(h)) {
        return Ok(home.clone());
    }
    let on_path = |name: &str| {
        let cwd = std::env::current_dir().unwrap_or_default();
        which::which_in(name, path, cwd).ok()
    };
    let mut javac = PathStep::Absent;
    if let Some(tool) = on_path("javac") {
        let resolved = tool.canonicalize().unwrap_or(tool);
        if let Some(home) = jdk_above_bin(&resolved) {
            return Ok(home);
        }
        javac = PathStep::NoJdk(resolved);
    }
    let mut java = PathStep::Absent;
    if let Some(tool) = on_path("java") {
        if let Some(home) = reported_jdk(root, &tool, path) {
            return Ok(home);
        }
        java = PathStep::NoJdk(tool.canonicalize().unwrap_or(tool));
    }
    Err(JdkNotFound {
        java_home,
        javac,
        java,
    })
}

fn has_javac(home: &Path) -> bool {
    let bin = home.join("bin");
    bin.join("javac").exists() || bin.join("javac.exe").exists()
}

/// The JDK whose `bin` holds `tool`, when it holds a javac.
fn jdk_above_bin(tool: &Path) -> Option<PathBuf> {
    let home = tool.parent()?.parent()?;
    has_javac(home).then(|| home.to_path_buf())
}

/// The `java.home` the `java` at `java` reports, or the directory above it
/// when that is JDK 8's nested `jre`, whichever holds a javac.
fn reported_jdk(root: &Path, java: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    let mut command = Command::new(java);
    command
        .args(["-XshowSettings:properties", "-version"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let output = command.output().ok()?;
    let home = java_home_property(&String::from_utf8_lossy(&output.stderr))?;
    let home = home.canonicalize().unwrap_or(home);
    [Some(home.clone()), home.parent().map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .find(|candidate| has_javac(candidate))
}

/// The value of `java.home` in the settings `java -XshowSettings:properties`
/// prints, one `    name = value` line each.
fn java_home_property(settings: &str) -> Option<PathBuf> {
    settings.lines().find_map(|line| {
        let value = line.trim().strip_prefix("java.home =")?.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    })
}
