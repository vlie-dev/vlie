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
    let override_jar = std::env::var_os("KOTLIN_STDLIB").map(PathBuf::from);
    let kotlin_home = std::env::var_os("KOTLIN_HOME").map(PathBuf::from);
    let kotlinc = find_on_path("kotlinc");
    let default_roots = [
        Path::new("/opt"),
        Path::new("/usr/local"),
        Path::new("/usr/share"),
        Path::new("/usr/lib"),
    ];
    detect_kotlin_stdlib_in(
        override_jar.as_deref(),
        kotlin_home.as_deref(),
        kotlinc.as_deref(),
        &default_roots,
    )
}

/// Locate the Kotlin standard-library JAR using explicit discovery inputs:
/// an override JAR path, a `KOTLIN_HOME` directory, a `kotlinc` binary path,
/// and fallback install roots searched up to depth 4.
pub fn detect_kotlin_stdlib_in(
    override_jar: Option<&Path>,
    kotlin_home: Option<&Path>,
    kotlinc_on_path: Option<&Path>,
    search_roots: &[&Path],
) -> Option<PathBuf> {
    // 1. Explicit override.
    if let Some(path) = override_jar
        && path.is_file()
    {
        return Some(path.to_path_buf());
    }

    // 2. $KOTLIN_HOME/lib.
    if let Some(home) = kotlin_home
        && let Some(jar) = stdlib_in_dir(&home.join("lib"))
    {
        return Some(jar);
    }

    // 3. `kotlinc` on PATH → <home>/bin/kotlinc, stdlib at <home>/lib.
    if let Some(kotlinc) = kotlinc_on_path
        && let Some(lib) = kotlinc
            .parent()
            .and_then(Path::parent)
            .map(|h| h.join("lib"))
        && let Some(jar) = stdlib_in_dir(&lib)
    {
        return Some(jar);
    }

    // 4. Bounded search of common roots.
    for root in search_roots {
        if let Some(jar) = search_stdlib(root, 4) {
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
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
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

/// Validated numeric version components of a Kotlin stdlib JAR filename.
///
/// Accepts `kotlin-stdlib.jar` (empty component list) and
/// `kotlin-stdlib-<n>(.<n>)*\.jar` where every component parses as a `u64`
/// from ASCII digits (rejecting empty segments, signs, suffixes like
/// `-sources`/`-common`/`-js`/`-jdk8`, and overflowing decimal numbers).
fn parse_stdlib_version(name: &str) -> Option<Vec<u64>> {
    let stem = name.strip_prefix("kotlin-stdlib")?.strip_suffix(".jar")?;
    if stem.is_empty() {
        return Some(Vec::new());
    }
    let rest = stem.strip_prefix('-')?;
    if rest.is_empty() {
        return None;
    }
    rest.split('.')
        .map(|seg| {
            (!seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
                .then(|| seg.parse::<u64>().ok())
                .flatten()
        })
        .collect()
}

/// True for a Kotlin stdlib JAR file name we want (the main artifact, not its
/// `-sources`/`-javadoc` companions, `-common`/`-js`/`-jdk7`/`-jdk8` variants,
/// or malformed/overflowing version strings).
pub fn is_stdlib_jar(name: &str) -> bool {
    parse_stdlib_version(name).is_some()
}

/// The preferred Kotlin stdlib JAR directly inside `dir`, if any.
fn stdlib_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut candidates: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let version = p.file_name()?.to_str().and_then(parse_stdlib_version)?;
            Some((version, p))
        })
        .collect();
    candidates.sort_by(|(va, a), (vb, b)| vb.cmp(va).then_with(|| a.cmp(b)));
    candidates.into_iter().next().map(|(_, p)| p)
}

/// Recursively search `dir` (up to `depth` levels) for a Kotlin stdlib JAR.
fn search_stdlib(dir: &Path, depth: usize) -> Option<PathBuf> {
    if let Some(jar) = stdlib_in_dir(dir) {
        return Some(jar);
    }
    if depth == 0 {
        return None;
    }
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subdirs.sort();
    for path in subdirs {
        if let Some(jar) = search_stdlib(&path, depth - 1) {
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
