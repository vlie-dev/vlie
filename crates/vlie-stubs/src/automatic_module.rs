// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module name resolution for a JAR on the classpath — real module name if
//! the JAR is genuinely modular, automatic module name otherwise (JLS/JPMS:
//! `java.lang.module.ModuleFinder`'s "automatic module" support).
//!
//! `requires`-checking must recognize a classpath JAR under whichever name
//! its module system already gives it, in priority order:
//! 1. A real `module-info.class` — at the JAR root, or (multi-release JARs
//!    ship modern class files only under a versioned directory) the highest
//!    `META-INF/versions/N/module-info.class` present — parsed for its own
//!    declared name (some libraries, e.g. `slf4j-api`, ship a real module
//!    this way even though most of their classes stay Java 8-compatible).
//! 2. An explicit `Automatic-Module-Name` manifest attribute, for a
//!    non-modular JAR that still wants a stable name across releases.
//! 3. The filename-derived name the JDK itself computes as a last resort.

use smol_str::SmolStr;
use std::path::Path;

use crate::jar::{MAX_ENTRY_BYTES, read_entry};
use crate::jdk_modules::{ModuleDescriptor, module_descriptor_from_class_bytes};

type Archive = zip::ZipArchive<crate::jar::JarBytes>;

/// The module a JAR on the module path is: an explicit module, whose
/// `module-info.class` states its directives, or an automatic one, which
/// reads every module and exports every package it holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JarModule {
    /// The module's name.
    pub name: SmolStr,
    /// The explicit module's descriptor; `None` for an automatic module.
    pub descriptor: Option<ModuleDescriptor>,
}

/// The module a classpath JAR or class directory is, or `None` if it cannot
/// be read at all or is a directory that is no module. See the module-level
/// doc comment for the resolution order of an archive. A directory is a
/// module only when it holds a `module-info.class`, an exploded module, as
/// javac's `Locations.ModulePathLocationHandler` reads one; it has no
/// automatic name.
pub fn jar_module(jar_path: &Path) -> Option<JarModule> {
    // Opened as an archive first, which costs no `stat`; only a path that
    // does not open is asked whether it is a class directory.
    match crate::jar::open_archive(jar_path) {
        Ok(archive) => archive_module(jar_path, archive),
        Err(_) if jar_path.is_dir() => exploded_module(jar_path),
        Err(_) => file_name_module(jar_path),
    }
}

/// [`jar_module`] for a path whose kind the caller already knows.
pub(crate) fn jar_module_of(jar_path: &Path, is_dir: bool) -> Option<JarModule> {
    if is_dir {
        return exploded_module(jar_path);
    }
    match crate::jar::open_archive(jar_path) {
        Ok(archive) => archive_module(jar_path, archive),
        Err(_) => file_name_module(jar_path),
    }
}

/// The module the class directory at `path` is, if it holds a descriptor.
fn exploded_module(path: &Path) -> Option<JarModule> {
    let file = vlie_common::filesystem::open_read(&path.join("module-info.class")).ok()?;
    let bytes = read_entry(file, MAX_ENTRY_BYTES).ok()?;
    module_descriptor_from_class_bytes(&bytes).map(explicit_module)
}

fn explicit_module(descriptor: ModuleDescriptor) -> JarModule {
    JarModule {
        name: descriptor.name.clone(),
        descriptor: Some(descriptor),
    }
}

/// The module the opened archive at `path` is.
fn archive_module(path: &Path, mut archive: Archive) -> Option<JarModule> {
    if let Some(descriptor) = real_module_descriptor(&mut archive) {
        return Some(explicit_module(descriptor));
    }
    match manifest_automatic_module_name(&mut archive) {
        Some(name) => Some(JarModule {
            name,
            descriptor: None,
        }),
        None => file_name_module(path),
    }
}

/// The automatic module the file name of `path` gives.
fn file_name_module(path: &Path) -> Option<JarModule> {
    Some(JarModule {
        name: derive_from_filename(path.file_name()?.to_str()?),
        descriptor: None,
    })
}

/// The module an archive or class directory declares itself to be: one with
/// a `module-info.class`, or an archive whose manifest gives an
/// `Automatic-Module-Name`. `None` for an archive that is a module only by
/// the name its file name gives, which Gradle's module detector leaves on
/// the class path (ADR-0678).
pub fn declared_module(path: &Path) -> Option<JarModule> {
    let Ok(file) = vlie_common::filesystem::open_read(path) else {
        return exploded_module(path);
    };
    let mut archive = crate::jar::open_archive_file(file).ok()?;
    if let Some(descriptor) = real_module_descriptor(&mut archive) {
        return Some(explicit_module(descriptor));
    }
    Some(JarModule {
        name: manifest_automatic_module_name(&mut archive)?,
        descriptor: None,
    })
}

/// The module name a classpath JAR is known under, or `None` if it cannot be
/// read at all. See the module-level doc comment for the resolution order.
pub fn automatic_module_name(jar_path: &Path) -> Option<SmolStr> {
    jar_module(jar_path).map(|module| module.name)
}

/// The descriptor of a genuine `module-info.class` in the JAR — at its
/// root, or (for a multi-release JAR whose base classes predate JPMS) the
/// highest `META-INF/versions/N/module-info.class` present. `None` when the
/// JAR carries no module descriptor at all (a real automatic-module JAR).
fn real_module_descriptor(archive: &mut Archive) -> Option<ModuleDescriptor> {
    if let Ok(entry) = archive.by_name("module-info.class") {
        let bytes = read_entry(entry, MAX_ENTRY_BYTES).ok()?;
        if let Some(descriptor) = module_descriptor_from_class_bytes(&bytes) {
            return Some(descriptor);
        }
    }

    // Multi-release JAR versioned module descriptors, highest version first
    // (a later JDK's descriptor, if several are present, is the one that
    // would actually be selected at runtime on any JDK new enough to see
    // it at all).
    let mut versions: Vec<u32> = archive
        .file_names()
        .filter_map(|name| {
            name.ok()?
                .strip_prefix("META-INF/versions/")?
                .strip_suffix("/module-info.class")?
                .parse()
                .ok()
        })
        .collect();
    versions.sort_unstable_by(|a, b| b.cmp(a));
    for version in versions {
        let entry_name = format!("META-INF/versions/{version}/module-info.class");
        let Ok(entry) = archive.by_name(&entry_name) else {
            continue;
        };
        let Ok(bytes) = read_entry(entry, MAX_ENTRY_BYTES) else {
            continue;
        };
        if let Some(descriptor) = module_descriptor_from_class_bytes(&bytes) {
            return Some(descriptor);
        }
    }
    None
}

/// The `Automatic-Module-Name` attribute of the archive's manifest.
fn manifest_automatic_module_name(archive: &mut Archive) -> Option<SmolStr> {
    crate::jar::manifest_attribute_in(archive, "Automatic-Module-Name").map(SmolStr::from)
}

/// Derive an automatic module name from a JAR's filename, per the algorithm
/// `java.lang.module.ModuleFinder`'s automatic-module support uses: strip
/// the `.jar` extension and any trailing version suffix, then replace every
/// run of characters that are not a letter or digit with a single `.`,
/// trimming leading/trailing dots.
fn derive_from_filename(file_name: &str) -> SmolStr {
    let stem = file_name.strip_suffix(".jar").unwrap_or(file_name);
    let stem = strip_trailing_version(stem);

    let mut out = String::with_capacity(stem.len());
    let mut last_was_sep = true; // true so a leading separator run is dropped
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_was_sep = false;
        } else if !last_was_sep {
            out.push('.');
            last_was_sep = true;
        }
    }
    while out.ends_with('.') {
        out.pop();
    }
    SmolStr::new(out)
}

/// Strip a trailing `-<version>` suffix (`-1.2.3`, `-32.1.0-jre`, `-9`),
/// where `<version>` is everything from the *first* `-` immediately
/// followed by a digit through the end of the stem — the same heuristic
/// `ModuleFinder` uses to separate a library's name from its version
/// (including any further-qualifier segment, `-jre`/`-rc1`/`-GA`, that
/// itself doesn't start with a digit) in a conventional `name-version.jar`
/// filename.
fn strip_trailing_version(stem: &str) -> &str {
    let mut search_from = 0;
    while let Some(rel_dash) = stem[search_from..].find('-') {
        let dash = search_from + rel_dash;
        if stem[dash + 1..].starts_with(|c: char| c.is_ascii_digit()) {
            return &stem[..dash];
        }
        search_from = dash + 1;
    }
    stem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_name_from_simple_versioned_filename() {
        assert_eq!(
            derive_from_filename("simpleclient-0.16.0.jar"),
            "simpleclient"
        );
    }

    #[test]
    fn derives_name_replacing_dashes_with_dots() {
        assert_eq!(
            derive_from_filename("micrometer-core-1.12.0.jar"),
            "micrometer.core"
        );
        assert_eq!(
            derive_from_filename("metrics-healthchecks-4.2.19.jar"),
            "metrics.healthchecks"
        );
    }

    #[test]
    fn derives_name_with_no_version_suffix() {
        assert_eq!(derive_from_filename("guava.jar"), "guava");
    }

    #[test]
    fn derives_name_collapsing_multiple_separators() {
        assert_eq!(derive_from_filename("some_lib--v2-1.0.jar"), "some.lib.v2");
    }

    #[test]
    fn manifest_automatic_module_name_missing_jar_returns_none() {
        assert_eq!(
            crate::jar::open_archive(Path::new("/nonexistent/path.jar"))
                .ok()
                .and_then(|mut archive| manifest_automatic_module_name(&mut archive)),
            None
        );
    }

    /// Build a real (in-memory-then-on-disk) JAR containing only a
    /// `META-INF/MANIFEST.MF` with the given contents, for testing manifest
    /// reading against an actual zip archive rather than hand-parsing.
    fn write_manifest_only_jar(dir: &std::path::Path, manifest: &str) -> std::path::PathBuf {
        let jar_path = dir.join("test.jar");
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file::<_, ()>("META-INF/MANIFEST.MF", Default::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, manifest.as_bytes()).unwrap();
        writer.finish().unwrap();
        jar_path
    }

    #[test]
    fn reads_a_manifest_class_path_against_the_archives_directory() {
        // REQ-6966: javac adds each entry of `Class-Path`, a continuation
        // line included, read against the archive's directory.
        let dir = tempfile::TempDir::new().unwrap();
        let jar = write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\nClass-Path: mchange-commons-java-0.2.15.jar lib/der\n by.jar\n",
        );
        assert_eq!(
            crate::manifest_class_path(&jar),
            [
                dir.path().join("mchange-commons-java-0.2.15.jar"),
                dir.path().join("lib/derby.jar"),
            ]
        );
    }

    #[test]
    fn manifest_class_path_uses_the_open_archive_after_recreation() {
        let dir = tempfile::tempdir().unwrap();
        let jar =
            write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\nClass-Path: old.jar\n");
        let file = vlie_common::filesystem::open_read(&jar).unwrap();
        std::fs::rename(&jar, dir.path().join("old-archive.jar")).unwrap();
        write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\nClass-Path: new.jar\n");
        assert_eq!(
            crate::manifest_class_path_from_file(&jar, file),
            [dir.path().join("old.jar")]
        );
    }

    #[test]
    fn reads_automatic_module_name_from_a_real_manifest() {
        let dir = tempfile::TempDir::new().unwrap();
        let jar = write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\nAutomatic-Module-Name: org.slf4j\n",
        );
        assert_eq!(
            manifest_automatic_module_name(&mut crate::jar::open_archive(&jar).unwrap()),
            Some(SmolStr::new("org.slf4j"))
        );
        assert_eq!(automatic_module_name(&jar), Some(SmolStr::new("org.slf4j")));
    }

    #[test]
    fn a_declared_module_needs_a_descriptor_or_a_manifest_name() {
        // ADR-0678: Gradle's module detector takes an archive named by its
        // manifest, or a directory with a descriptor, and leaves an archive
        // whose module name only its file name gives on the class path.
        let named = tempfile::TempDir::new().unwrap();
        let jar = write_manifest_only_jar(
            named.path(),
            "Manifest-Version: 1.0\nAutomatic-Module-Name: de.siegmar.fastcsv\n",
        );
        assert_eq!(
            declared_module(&jar).map(|m| m.name),
            Some(SmolStr::new("de.siegmar.fastcsv"))
        );
        let plain = tempfile::TempDir::new().unwrap();
        let jar = write_manifest_only_jar(plain.path(), "Manifest-Version: 1.0\n");
        assert_eq!(declared_module(&jar), None);
        assert!(declared_module(&plain.path().join("missing.jar")).is_none());
        let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modules");
        assert_eq!(
            declared_module(&modules.join("api")).map(|m| m.name),
            Some(SmolStr::new("api"))
        );
        assert_eq!(declared_module(&modules.join("classes-only")), None);
        assert_eq!(
            declared_module(&modules.join("api")),
            jar_module(&modules.join("api"))
        );
    }

    #[test]
    fn a_class_directory_is_a_module_only_with_a_descriptor() {
        // `tests/fixtures/modules/api` is javac 25's output for `module api {}`
        // with one class of package `api`; `classes-only` holds the class
        // alone.
        let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modules");
        let exploded = jar_module(&modules.join("api")).unwrap();
        assert_eq!(exploded.name, "api");
        let descriptor = exploded.descriptor.unwrap();
        assert!(descriptor.exports.is_empty());
        assert_eq!(jar_module(&modules.join("classes-only")), None);

        let dir = tempfile::tempdir().unwrap();
        let copied = dir.path().join("module-info.class");
        std::fs::copy(modules.join("api/module-info.class"), &copied).unwrap();
        assert_eq!(declared_module(dir.path()).unwrap().name, "api");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&copied)
            .unwrap()
            .set_len(MAX_ENTRY_BYTES + 1)
            .unwrap();
        assert!(jar_module(dir.path()).is_none());
    }

    #[test]
    fn falls_back_to_filename_when_manifest_has_no_automatic_module_name() {
        let dir = tempfile::TempDir::new().unwrap();
        let jar_path = dir.path().join("guava-32.1.0-jre.jar");
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file::<_, ()>("META-INF/MANIFEST.MF", Default::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, b"Manifest-Version: 1.0\n").unwrap();
        writer.finish().unwrap();

        assert_eq!(
            manifest_automatic_module_name(&mut crate::jar::open_archive(&jar_path).unwrap()),
            None
        );
        assert_eq!(
            automatic_module_name(&jar_path),
            Some(SmolStr::new("guava"))
        );
    }
}
