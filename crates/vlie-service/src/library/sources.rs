// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Read as _;
use std::path::{Path, PathBuf};

use vlie_common::Language;

/// The source of the class `internal_name`, `java/util/Map`, from the source
/// archive of `entry`: the one the build model names, else
/// `<name>-sources.jar` beside a jar, or the JDK's `lib/src.zip` for the
/// runtime image and `ct.sym`, whose entries sit under their module.
pub(super) fn source_text(
    entry: &vlie_salsa::JarEntry,
    class_path: &str,
    internal_name: &str,
) -> Option<(String, Language)> {
    let (sources, module_prefix) = match &entry.sources {
        Some(sources) if sources.is_file() => (sources.clone(), String::new()),
        _ => source_archive(&entry.path, class_path)?,
    };
    let file = std::fs::File::open(sources).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    for (extension, language) in [("java", Language::Java), ("kt", Language::Kotlin)] {
        let name = format!("{module_prefix}{internal_name}.{extension}");
        if let Ok(mut entry) = zip.by_name(&name) {
            let mut text = String::new();
            entry.read_to_string(&mut text).ok()?;
            return Some((text, language));
        }
    }
    None
}

/// How an archive of sources lays out its entries.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SourceLayout {
    /// By package, as a `-sources.jar` does: `java/util/Map.java`.
    Packages,
    /// By module, then package, as a JDK's `src.zip` does:
    /// `java.base/java/util/Map.java`.
    Modules,
}

/// The archive of sources classpath entry `entry` carries and how it lays
/// out its entries: the one the build model names, else a `-sources.jar`
/// beside a jar, else, for a JDK's platform archive, the JDK's `src.zip`.
/// `None` when it carries none.
pub(crate) fn attached_sources(entry: &vlie_salsa::JarEntry) -> Option<(PathBuf, SourceLayout)> {
    if let Some(sources) = entry.sources.as_ref().filter(|s| s.is_file()) {
        return Some((sources.clone(), SourceLayout::Packages));
    }
    let archive = &entry.path;
    if entry.jdk_platform {
        let src = archive
            .ancestors()
            .map(|dir| dir.join("lib").join("src.zip"))
            .find(|src| src.is_file())?;
        return Some((src, SourceLayout::Modules));
    }
    let stem = archive.file_stem()?.to_str()?;
    let sibling = archive.with_file_name(format!("{stem}-sources.jar"));
    sibling
        .is_file()
        .then_some((sibling, SourceLayout::Packages))
}

/// The source archive for `archive` and the prefix its entries carry.
fn source_archive(archive: &Path, class_path: &str) -> Option<(PathBuf, String)> {
    // A runtime image class path names its module first, `/java.base/...`,
    // and a `ct.sym` one after its release letters, `MNOP/java.base/...`.
    let module = if vlie_stubs::is_ct_sym_path(archive) {
        class_path.split('/').nth(1)
    } else {
        class_path
            .strip_prefix('/')
            .and_then(|rest| rest.split_once('/'))
            .map(|(module, _)| module)
    };
    if let Some(module) = module {
        let src = archive.parent()?.join("src.zip");
        return src.exists().then(|| (src, format!("{module}/")));
    }
    let stem = archive.file_stem()?.to_str()?;
    let sibling = archive.with_file_name(format!("{stem}-sources.jar"));
    sibling.exists().then(|| (sibling, String::new()))
}
