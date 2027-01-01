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
use crate::module_descriptor::{ModuleDescriptor, module_descriptor_from_class_bytes};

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
pub fn identified_jar_module(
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
pub fn exploded_module(path: &Path) -> Option<JarModule> {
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

}
