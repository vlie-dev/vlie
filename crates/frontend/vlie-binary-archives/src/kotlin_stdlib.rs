// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Detect the Kotlin standard-library JAR (`kotlin-stdlib.jar`).
//!
//! Mirrors [`crate::jdk::detect_jdk`]: the gold test harness (and any real
//! project without an explicit Kotlin dependency) wires the located JAR onto the
//! Salsa classpath so `kotlin.*` types resolve from **real** bytecode — including
//! the Kotlin `@Metadata` that carries nullability, variance, and member
//! signatures — rather than from hand-written stubs.
//!
//! Detection order (first hit wins):
//! 1. `$KOTLIN_STDLIB` — an explicit path to the JAR (used to pin a version in CI).
//! 2. `$KOTLIN_HOME/lib/kotlin-stdlib*.jar`.
//! 3. `kotlinc` on `$PATH` → its sibling `../lib/kotlin-stdlib*.jar`.
//! 4. A bounded search of common install roots (`/opt`, `/usr/local`, …).
//!
//! Returns `None` when no stdlib is found, in which case fixtures fall back to
//! whatever local declarations they provide — exactly as they do without a JDK.

use std::path::{Path, PathBuf};

/// Locate the Kotlin standard-library JAR, or `None` if unavailable.
pub fn detect_kotlin_stdlib() -> Option<PathBuf> {
    // 1. Explicit override.
    if let Some(path) = std::env::var_os("KOTLIN_STDLIB") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }

    // 2. $KOTLIN_HOME/lib.
    if let Some(home) = std::env::var_os("KOTLIN_HOME")
        && let Some(jar) = stdlib_in_dir(&PathBuf::from(home).join("lib"))
    {
        return Some(jar);
    }

    // 3. `kotlinc` on PATH → <home>/bin/kotlinc, stdlib at <home>/lib.
    if let Some(kotlinc) = find_on_path("kotlinc")
        && let Some(lib) = kotlinc
            .parent()
            .and_then(Path::parent)
            .map(|h| h.join("lib"))
        && let Some(jar) = stdlib_in_dir(&lib)
    {
        return Some(jar);
    }

    // 4. Bounded search of common roots.
    for root in ["/opt", "/usr/local", "/usr/share", "/usr/lib"] {
        if let Some(jar) = search_stdlib(Path::new(root), 4) {
            return Some(jar);
        }
    }

    None
}

/// Open the archive [`detect_kotlin_stdlib`] located. It belongs to the
/// toolchain of this process, so it is opened outside the files a confined
/// request may read.
pub fn open_kotlin_stdlib(path: &Path) -> Option<std::fs::File> {
    std::fs::File::open(path).ok()
}

/// Filesystem availability of a JVM Kotlin standard-library JAR.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum StdlibAvailability {
    /// A readable ZIP with a readable `kotlin.Unit` class.
    Readable,
    /// No file exists at the named path.
    Missing,
    /// The file could not be opened or does not carry the expected class.
    Unusable,
}

/// Read a bounded identifying class from the archive without extraction.
pub fn inspect_kotlin_stdlib(path: &Path) -> StdlibAvailability {
    use std::io::Read as _;

    // Unit is tiny. Bound decompression even for a mislabeled archive.
    const MAX_UNIT_BYTES: u64 = 64 * 1024;
    match path.metadata() {
        Ok(metadata) if metadata.is_file() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return StdlibAvailability::Missing;
        }
        _ => return StdlibAvailability::Unusable,
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return StdlibAvailability::Missing;
        }
        Err(_) => return StdlibAvailability::Unusable,
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return StdlibAvailability::Unusable;
    };
    let Ok(unit) = archive.by_name("kotlin/Unit.class") else {
        return StdlibAvailability::Unusable;
    };
    let mut bytes = Vec::new();
    if unit.size() <= MAX_UNIT_BYTES
        && unit
            .take(MAX_UNIT_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_ok()
        && bytes.len() as u64 <= MAX_UNIT_BYTES
        && vlie_class_file::parse_class_from_bytes(&bytes)
            .is_ok_and(|class| class.fqn.as_str() == "kotlin.Unit" && class.unreadable.is_none())
    {
        StdlibAvailability::Readable
    } else {
        StdlibAvailability::Unusable
    }
}

/// True for a Kotlin stdlib JAR file name we want (the main artifact, not its
/// `-sources`/`-javadoc` companions or the `-common`/`-js` variants).
fn is_stdlib_jar(name: &str) -> bool {
    if !name.starts_with("kotlin-stdlib") || !name.ends_with(".jar") {
        return false;
    }
    let stem = &name["kotlin-stdlib".len()..name.len() - ".jar".len()];
    // Accept "kotlin-stdlib" and "kotlin-stdlib-<version>"; reject
    // "kotlin-stdlib-sources", "-common", "-js", "-jdk7/8" add-on artifacts.
    // Accept "kotlin-stdlib" (empty stem) or "kotlin-stdlib-<version>" where the
    // version is only digits and dots — this rejects "-sources", "-common",
    // "-js", "-jdk7/8", and versioned companions like "-2.0.21-sources".
    stem.is_empty()
        || stem
            .strip_prefix('-')
            .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
            .unwrap_or(false)
}

/// The first Kotlin stdlib JAR directly inside `dir`, if any.
fn stdlib_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(is_stdlib_jar)
                    .unwrap_or(false)
        })
        .min()
}

/// Recursively search `dir` (up to `depth` levels) for a Kotlin stdlib JAR.
fn search_stdlib(dir: &Path, depth: usize) -> Option<PathBuf> {
    if let Some(jar) = stdlib_in_dir(dir) {
        return Some(jar);
    }
    if depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir()
            && let Some(jar) = search_stdlib(&path, depth - 1)
        {
            return Some(jar);
        }
    }
    None
}

/// Find an executable named `name` on `$PATH`.
fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_stdlib_jar_names() {
        assert!(is_stdlib_jar("kotlin-stdlib.jar"));
        assert!(is_stdlib_jar("kotlin-stdlib-2.0.21.jar"));
        assert!(!is_stdlib_jar("kotlin-stdlib-sources.jar"));
        assert!(!is_stdlib_jar("kotlin-stdlib-common.jar"));
        assert!(!is_stdlib_jar("kotlin-reflect.jar"));
        assert!(!is_stdlib_jar("kotlin-stdlib-2.0.21-sources.jar"));
    }
}
