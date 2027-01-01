// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module names of archives and exploded modules, as selected by javac.
//! Only absence permits trying a lower-priority source. An unreadable
//! descriptor or invalid manifest name leaves the module unidentified.
//!
//! `requires`-checking must recognize a classpath JAR under whichever name
//! its module system already gives it, in priority order:
//! 1. The `module-info.class` selected by the JAR's multi-release view,
//!    parsed for its own declared name (some libraries, e.g. `slf4j-api`, ship a real module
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
/// be identified or is a directory that is no module. See the module-level
/// doc comment for the resolution order of an archive. A directory is a
/// module only when it holds a `module-info.class`, an exploded module, as
/// javac's `Locations.ModulePathLocationHandler` reads one; it has no
/// automatic name.
pub fn jar_module(jar_path: &Path) -> Option<JarModule> {
    match crate::jar::open_archive(jar_path) {
        Ok(mut archive) => archive_module(&mut archive, None, Some(jar_path))
            .ok()
            .flatten(),
        Err(_) if jar_path.is_dir() => exploded_module(jar_path),
        Err(_) => None,
    }
}

/// Read a module and the identity of the archive that supplied its facts.
pub(crate) fn identified_jar_module(
    path: &Path,
    release: Option<u16>,
) -> (Option<JarModule>, Option<vlie_core::ContentHash>) {
    match crate::jar::open_archive_identified(path) {
        Ok((mut archive, identity)) => {
            // A verified absence can be reused. A failed read cannot.
            match archive_module(&mut archive, release, Some(path)) {
                Ok(module) => (module, identity),
                Err(_) => (None, None),
            }
        }
        Err(_) => (None, None),
    }
}

/// The module the class directory at `path` is, if it holds a descriptor.
pub(crate) fn exploded_module(path: &Path) -> Option<JarModule> {
    let file = vlie_runtime::filesystem::open_read(&path.join("module-info.class")).ok()?;
    let bytes = read_entry(file, MAX_ENTRY_BYTES).ok()?;
    module_descriptor_from_class_bytes(&bytes).map(explicit_module)
}

fn explicit_module(descriptor: ModuleDescriptor) -> JarModule {
    JarModule {
        name: descriptor.name.clone(),
        descriptor: Some(descriptor),
    }
}

/// Select the descriptor first, then the explicit manifest name. Only a
/// caller that accepts a filename-derived name supplies a fallback path.
fn archive_module(
    archive: &mut Archive,
    release: Option<u16>,
    fallback_path: Option<&Path>,
) -> Result<Option<JarModule>, crate::jar::JarReadError> {
    let manifest = match archive.index_for_name_raw(b"META-INF/MANIFEST.MF") {
        Some(index) => Some(crate::jar::read_manifest_unwrapped(
            archive.by_index(index)?,
        )?),
        None => None,
    };
    let multi_release = crate::jar::is_multi_release_manifest(manifest.as_deref());
    if let Some(index) = descriptor_index(archive, release, multi_release) {
        let entry = archive.by_index(index)?;
        let bytes = read_entry(entry, MAX_ENTRY_BYTES)?;
        return Ok(module_descriptor_from_class_bytes(&bytes).map(explicit_module));
    }
    if let Some(name) = manifest
        .as_deref()
        .and_then(|text| crate::jar::raw_main_manifest_attribute(text, "Automatic-Module-Name"))
    {
        return Ok(vlie_salsa::is_java_name(name).then(|| JarModule {
            name: SmolStr::new(name),
            descriptor: None,
        }));
    }
    Ok(fallback_path.and_then(file_name_module))
}

/// The automatic module the file name of `path` gives.
fn file_name_module(path: &Path) -> Option<JarModule> {
    let name = derive_from_filename(path.file_name()?.to_str()?);
    (!name.is_empty()).then_some(JarModule {
        name,
        descriptor: None,
    })
}

/// The module an archive or class directory declares itself to be: one with
/// a `module-info.class`, or an archive whose manifest gives an
/// `Automatic-Module-Name`. `None` for an archive that is a module only by
/// the name its file name gives, which Gradle's module detector leaves on
/// the class path (ADR-0678).
pub fn declared_module(path: &Path) -> Option<JarModule> {
    let Ok(file) = vlie_runtime::filesystem::open_read(path) else {
        return exploded_module(path);
    };
    let mut archive = crate::jar::open_archive_file(file).ok()?;
    archive_module(&mut archive, None, None).ok().flatten()
}

/// The module name a classpath JAR is known under, or `None` if it cannot be
/// identified. See the module-level doc comment for the resolution order.
pub fn automatic_module_name(jar_path: &Path) -> Option<SmolStr> {
    jar_module(jar_path).map(|module| module.name)
}

/// Select an index before reading the descriptor so that a broken
/// descriptor cannot be mistaken for an absent one.
fn descriptor_index(archive: &Archive, release: Option<u16>, multi_release: bool) -> Option<usize> {
    if !multi_release {
        return archive.index_for_name_raw(b"module-info.class");
    }
    let mut selected = None;
    for (index, name) in archive.file_names_raw().enumerate() {
        let Ok(name) = std::str::from_utf8(name) else {
            continue;
        };
        let Some((version, "module-info.class")) = crate::jar::release_entry(name, true, release)
        else {
            continue;
        };
        if selected.is_none_or(|(best, _)| version > best) {
            selected = Some((version, index));
        }
    }
    selected.map(|(_, index)| index)
}

/// Javac strips the `.jar` extension and version suffix and joins
/// nonempty runs of ASCII letters and digits with single dots.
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

/// The first dash followed by digits and then a dot or the end of
/// the stem starts the version. A component like `-3beta` stays in the name.
fn strip_trailing_version(stem: &str) -> &str {
    for (dash, _) in stem.match_indices('-') {
        let suffix = &stem[dash + 1..];
        let tail = suffix.trim_start_matches(|c: char| c.is_ascii_digit());
        if tail.len() < suffix.len() && (tail.is_empty() || tail.starts_with('.')) {
            return &stem[..dash];
        }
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

    /// The module name the manifest of the archive at `path` gives.
    fn manifest_module_name(path: &Path) -> Option<SmolStr> {
        let mut archive = crate::jar::open_archive(path).ok()?;
        crate::jar::manifest_attribute_from(&mut archive, "Automatic-Module-Name")
            .map(SmolStr::from)
    }

    #[test]
    fn manifest_automatic_module_name_missing_jar_returns_none() {
        assert_eq!(
            manifest_module_name(Path::new("/nonexistent/path.jar")),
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
    fn module_identity_requires_a_readable_archive_and_descriptor() {
        use std::io::Write;
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("valid.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", options).unwrap();
        zip.write_all(b"Manifest-Version: 1.0\nAutomatic-Module-Name: valid.module\n")
            .unwrap();
        zip.start_file("module-info.class", options).unwrap();
        zip.write_all(b"broken").unwrap();
        zip.finish().unwrap();
        assert_eq!(jar_module(&path), None);
        assert_eq!(declared_module(&path), None);
        assert_eq!(identified_jar_module(&path, None).0, None);

        std::fs::write(&path, b"broken zip").unwrap();
        assert_eq!(jar_module(&path), None);
        assert_eq!(identified_jar_module(&path, None), (None, None));
    }

    #[test]
    fn module_identity_rejects_invalid_manifest_names_without_filename_fallback() {
        let dir = tempfile::TempDir::new().unwrap();
        for name in ["a..b", "org.class", "3bad", "", " spaced", "spaced "] {
            let path = write_manifest_only_jar(
                dir.path(),
                &format!("Manifest-Version: 1.0\nAutomatic-Module-Name: {name}\n"),
            );
            assert_eq!(automatic_module_name(&path), None, "{name:?}");
            assert_eq!(declared_module(&path), None, "{name:?}");
        }
        let path = write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\nAutomatic-Module-Name: α.β\n",
        );
        assert_eq!(automatic_module_name(&path).as_deref(), Some("α.β"));
    }

    #[test]
    fn module_identity_uses_javac_filename_version_boundaries() {
        for (file, name) in [
            ("a-3beta.jar", "a.3beta"),
            ("a-12v-b-93.jar", "a.12v.b"),
            ("a-3-SNAPSHOT.jar", "a.3.SNAPSHOT"),
            ("a-3.0-SNAPSHOT.jar", "a"),
            ("3invalid.jar", "3invalid"),
        ] {
            assert_eq!(derive_from_filename(file), name, "{file}");
        }
        assert_eq!(file_name_module(Path::new("....jar")), None);
    }

    #[test]
    fn versioned_module_descriptors_require_manifest_opt_in_and_release() {
        use std::io::Write;
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("release-view.jar");
        let db = vlie_salsa::VlieDatabase::new();
        for (manifest, release, expected) in [
            ("Manifest-Version: 1.0\n", 17, "release.view"),
            (
                "Manifest-Version: 1.0\nMulti-Release: true\n",
                11,
                "release.view",
            ),
            ("Manifest-Version: 1.0\nMulti-Release: true\n", 17, "api"),
        ] {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("META-INF/MANIFEST.MF", options).unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
            zip.start_file("META-INF/versions/17/module-info.class", options)
                .unwrap();
            zip.write_all(include_bytes!(
                "../../../../tests/crates/vlie-stubs-tests/tests/fixtures/modules/api/module-info.class"
            ))
            .unwrap();
            zip.finish().unwrap();
            let hash = crate::archive_version_fingerprint(&path);
            let jar = vlie_salsa::JarEntry::at_release(path.clone(), hash, release).jar_id(&db);
            assert_eq!(crate::queries::jar_module(&db, jar).unwrap().name, expected);
        }
    }

    #[test]
    fn opened_archive_uses_its_own_manifest_after_path_replacement() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\nAutomatic-Module-Name: original.module\n",
        );
        let mut archive = crate::jar::open_archive(&path).unwrap();
        std::fs::rename(&path, dir.path().join("old.jar")).unwrap();
        write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\nAutomatic-Module-Name: replacement.module\n",
        );
        assert_eq!(
            archive_module(&mut archive, None, Some(&path))
                .unwrap()
                .unwrap()
                .name,
            "original.module"
        );
    }

    #[test]
    fn manifest_attributes_use_the_main_section_and_ignore_ascii_case() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write_manifest_only_jar(
            dir.path(),
            "Manifest-Version: 1.0\r\nautomatic-module-name: actual.module\r\n\r\nName: p/A.class\r\nAutomatic-Module-Name: ignored.module\r\nClass-Path: ignored.jar\r\n",
        );
        assert_eq!(automatic_module_name(&path).unwrap(), "actual.module");
        assert!(crate::manifest_class_path(&path).is_empty());
    }

    #[test]
    fn manifest_class_path_uses_the_open_archive_after_recreation() {
        let dir = tempfile::tempdir().unwrap();
        let jar =
            write_manifest_only_jar(dir.path(), "Manifest-Version: 1.0\nClass-Path: old.jar\n");
        let file = vlie_runtime::filesystem::open_read(&jar).unwrap();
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
        assert_eq!(manifest_module_name(&jar), Some(SmolStr::new("org.slf4j")));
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
        let modules = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-stubs-tests/tests/fixtures/modules");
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
        let modules = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-stubs-tests/tests/fixtures/modules");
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

        assert_eq!(manifest_module_name(&jar_path), None);
        assert_eq!(
            automatic_module_name(&jar_path),
            Some(SmolStr::new("guava"))
        );
    }
}
