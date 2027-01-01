// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host JDK installation layouts shared by analysis and build sync.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The directories common Unix installers fill with JDKs, or hold one.
const UNIX_INSTALL_ROOTS: [&str; 7] = [
    "/usr/lib/jvm/default-java",
    "/usr/lib/jvm/default",
    "/usr/lib/jvm/java",
    "/usr/lib/jvm",
    "/Library/Java/JavaVirtualMachines",
    "/System/Library/Java/JavaVirtualMachines",
    "/usr/java",
];

/// The directories under `Program Files` that Windows installers fill with
/// JDKs: Oracle's `Java` and the Eclipse Adoptium, Microsoft, Azul,
/// Amazon Corretto, BellSoft and IBM Semeru distributions.
pub const WINDOWS_VENDOR_DIRS: [&str; 7] = [
    "Java",
    "Eclipse Adoptium",
    "Microsoft",
    "Zulu",
    "Amazon Corretto",
    "BellSoft",
    "Semeru",
];

/// The home of the JDK whose `java` launcher the first `PATH` directory in
/// `path` holds, found by resolving the launcher's links without running it.
/// A launcher that sits in no `bin` directory has no home.
pub fn java_home_on_path(path: &std::ffi::OsStr) -> Option<PathBuf> {
    let launcher = std::env::split_paths(path)
        .flat_map(|dir| [dir.join("java"), dir.join("java.exe")])
        .find(|candidate| candidate.is_file())?;
    let launcher = launcher.canonicalize().ok()?;
    let bin = launcher.parent()?;
    (bin.file_name()? == "bin").then(|| bin.parent().map(Path::to_path_buf))?
}

/// Common Unix installation roots, in discovery order.
pub fn unix_install_roots() -> Vec<PathBuf> {
    UNIX_INSTALL_ROOTS.iter().map(PathBuf::from).collect()
}

/// The distinct Program Files directories from the host environment, where a
/// 64-bit process sees one directory under two of the variables.
pub fn program_files() -> Vec<PathBuf> {
    distinct_dirs(
        ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os),
    )
}

/// The directories `values` name, each once, in the order they are first
/// named. An empty value names none.
/// Deduplicate nonempty installation directory settings in order.
pub fn distinct_dirs(values: impl IntoIterator<Item = OsString>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for value in values {
        let dir = PathBuf::from(value);
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// System installation roots, including each Windows vendor directory.
pub fn system_install_roots(unix_roots: &[PathBuf], program_files: &[PathBuf]) -> Vec<PathBuf> {
    let vendor_roots = program_files.iter().flat_map(|dir| {
        WINDOWS_VENDOR_DIRS
            .iter()
            .map(move |vendor| dir.join(vendor))
    });
    unix_roots.iter().cloned().chain(vendor_roots).collect()
}

/// A macOS bundle's home and the plain JDK home at an installation entry.
pub fn home_candidates(entry: &Path) -> [PathBuf; 2] {
    [entry.join("Contents/Home"), entry.to_path_buf()]
}
