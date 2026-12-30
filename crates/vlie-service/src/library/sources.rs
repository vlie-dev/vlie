// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Read as _;
use std::path::{Path, PathBuf};

use vlie_common::Language;

/// The source archive of a classpath entry, opened to find classes' sources.
pub(super) struct Sources {
    zip: zip::ZipArchive<std::fs::File>,
    /// What the archive's entries start with before their package: a JDK's
    /// sit under their module.
    prefix: String,
}

impl Sources {
    /// The source archive of `entry`: the one the build model names, else
    /// `<name>-sources.jar` beside a jar, or the JDK's `lib/src.zip` for the
    /// runtime image and `ct.sym`, where the class at `class_path` is in the
    /// module its path names.
    pub(super) fn open(entry: &vlie_salsa::JarEntry, class_path: &str) -> Option<Self> {
        let (sources, prefix) = match &entry.sources {
            Some(sources) if sources.is_file() => (sources.clone(), String::new()),
            _ => source_archive(&entry.path, class_path)?,
        };
        let file = std::fs::File::open(sources).ok()?;
        let zip = zip::ZipArchive::new(file).ok()?;
        Some(Self { zip, prefix })
    }

    /// The source file named after the class `internal_name`,
    /// `java/util/Map`.
    pub(super) fn of_class(&mut self, internal_name: &str) -> Option<(String, Language)> {
        [("java", Language::Java), ("kt", Language::Kotlin)]
            .into_iter()
            .find_map(|(extension, language)| {
                let name = format!("{}{internal_name}.{extension}", self.prefix);
                Some((self.text(&name)?, language))
            })
    }

    /// The source files named `source_file`, as the class file of
    /// `internal_name` names its own: a Kotlin file facade and a second class
    /// of a file have another name than their file. The one in the class's
    /// package comes first and then any other, because a Kotlin source tree
    /// can leave directories of the package out and a multiplatform archive
    /// puts each source set in a directory. The caller checks what a file
    /// declares.
    pub(super) fn of_file(
        &mut self,
        internal_name: &str,
        source_file: &str,
    ) -> impl Iterator<Item = (String, Language)> + use<'_> {
        let language = match source_file.rsplit_once('.') {
            Some((_, "kt")) => Some(Language::Kotlin),
            Some((_, "java")) => Some(Language::Java),
            _ => None,
        };
        let package = internal_name.rsplit_once('/').map_or("", |(dir, _)| dir);
        let expected = match package {
            "" => format!("{}{source_file}", self.prefix),
            package => format!("{}{package}/{source_file}", self.prefix),
        };
        let mut names: Vec<String> = self
            .zip
            .file_names()
            .flatten()
            .filter(|name| {
                name.strip_prefix(&*self.prefix)
                    .is_some_and(|rest| rest.rsplit('/').next() == Some(source_file))
            })
            .map(std::borrow::Cow::into_owned)
            .collect();
        names.sort_unstable_by(|a, b| (*a != expected, a).cmp(&(*b != expected, b)));
        names
            .into_iter()
            .filter_map(move |name| Some((self.text(&name)?, language?)))
    }

    fn text(&mut self, name: &str) -> Option<String> {
        let mut text = String::new();
        let mut entry = self.zip.by_name(name).ok()?;
        entry.read_to_string(&mut text).ok()?;
        Some(text)
    }
}

/// How an archive of sources lays out its entries.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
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
