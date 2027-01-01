// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source archive of a classpath entry, the files in it, and which of
//! them each class's document shows.

use std::cell::OnceCell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{Db, FqName, JarEntry};
use vlie_binary_declarations::ClassStub;

use super::{LibraryDocument, Parsed, facade};

/// The longest source file read, the limit of a workspace file. An archive's
/// index can state any size, so the bytes themselves are counted.
const MAX_SOURCE_SIZE: u64 = 16 * 1024 * 1024;

/// A source file of an archive.
pub struct ArchivedSource {
    /// The entry that holds it.
    name: String,
    language: Language,
    text: Arc<str>,
    parsed: OnceCell<Rc<Parsed>>,
}

impl ArchivedSource {
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    pub(super) fn language(&self) -> Language {
        self.language
    }

    /// The file's declarations, parsed once.
    pub(super) fn parsed(&self) -> &Rc<Parsed> {
        self.parsed.get_or_init(|| {
            Rc::new(Parsed::of(&LibraryDocument {
                archive: String::new(),
                binary_name: self.name.clone(),
                language: self.language,
                text: self.text.clone(),
                from_source: true,
            }))
        })
    }
}

/// A top-level class whose source is looked for.
pub(super) struct SourceClass<'a> {
    /// What the archive's entries start with before their package.
    prefix: String,
    package: &'a str,
    simple_name: &'a str,
    stub: &'a ClassStub,
}

impl<'a> SourceClass<'a> {
    /// The class `binary_name`, dotted, whose class file `entry` holds at
    /// `class_path`, in an archive of sources laid out as `layout`.
    pub(super) fn new(
        entry: &JarEntry,
        layout: SourceLayout,
        class_path: &str,
        binary_name: &'a str,
        stub: &'a ClassStub,
    ) -> Self {
        let (package, simple_name) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
        Self {
            prefix: entry_prefix(entry, layout, class_path),
            package,
            simple_name,
            stub,
        }
    }

    /// Whether `source` declares the class's package and the class, or one of
    /// the declarations of a facade.
    fn is_declared_in(&self, source: &Parsed) -> bool {
        source.package() == self.package
            && if facade::is_facade(self.stub) {
                facade::is_declared_in(source, self.stub)
            } else {
                let fqn = FqName::new(self.package.into(), [SmolStr::new(self.simple_name)].into());
                vlie_declaration_index::class_item_for_fqn(&source.tree, &fqn).is_some()
            }
    }
}

/// An archive of sources, opened through a [`LibrarySourceReader`] port to
/// locate and read class source files.
pub struct Sources {
    archive: Box<dyn SourceArchive>,
    /// The indices of the source files by their name without directories, once
    /// one was looked for by it.
    by_file_name: Option<FxHashMap<Box<str>, Vec<usize>>>,
    /// The package of each file parsed so far, which spares the classes of
    /// other packages from parsing it again.
    packages: FxHashMap<usize, SmolStr>,
    /// The file read last, which is often the one asked for next.
    last: Option<(usize, Rc<ArchivedSource>)>,
}

impl Sources {
    /// Opens `archive` through the default OS ZIP adapter ([`ZipLibrarySourceReader`]).
    pub fn open(archive: &Path) -> Option<Self> {
        Self::open_with(archive, &ZipLibrarySourceReader)
    }

    /// Opens `archive` through an explicit [`LibrarySourceReader`] port.
    pub fn open_with(archive: &Path, reader: &dyn LibrarySourceReader) -> Option<Self> {
        let archive = reader.open_archive(archive)?;
        Some(Self {
            archive,
            by_file_name: None,
            packages: FxHashMap::default(),
            last: None,
        })
    }

    /// How many entries the archive has.
    pub fn len(&self) -> usize {
        self.archive.len()
    }

    /// Returns `true` when the archive contains no entries.
    pub fn is_empty(&self) -> bool {
        self.archive.len() == 0
    }

    /// The entry at `index`, when it is a source file that can be read.
    pub fn read(&mut self, index: usize) -> Option<Rc<ArchivedSource>> {
        if let Some((last, source)) = &self.last
            && *last == index
        {
            return Some(source.clone());
        }
        let name = self.archive.name_for_index(index)?;
        let language = source_language(&name)?;
        let text = self.archive.read_index(index)?;
        let source = Rc::new(ArchivedSource {
            language,
            text: text.into(),
            name,
            parsed: OnceCell::new(),
        });
        self.last = Some((index, source.clone()));
        Some(source)
    }

    /// The file that the document of `class` shows, or `None` when the
    /// archive has none that declares it. Every reader of a class's document
    /// asks here, so an offset in the file is one in the document.
    ///
    /// The file named after the class comes first. A Kotlin file facade and a
    /// second class of a file have another name than their file, which the
    /// class file gives: the one in the class's package comes first and then
    /// any other, because a Kotlin source tree can leave directories of the
    /// package out and a multiplatform archive puts each source set in a
    /// directory.
    pub(super) fn shown(
        &mut self,
        db: &dyn Db,
        class: &SourceClass<'_>,
    ) -> Option<Rc<ArchivedSource>> {
        let mut directory = format!("{}{}", class.prefix, class.package.replace('.', "/"));
        if !class.package.is_empty() {
            directory.push('/');
        }
        let own = ["java", "kt"].map(|kind| {
            let name = format!("{directory}{}.{kind}", class.simple_name);
            self.archive.index_for_name(&name)
        });
        let source_file = class.stub.source_file.as_deref();
        let source_file = source_file.filter(|name| !name.contains('/'));
        let expected = source_file
            .and_then(|name| self.archive.index_for_name(&format!("{directory}{name}")))
            .filter(|index| !own.contains(&Some(*index)));
        let direct = [own[0], own[1], expected];
        for index in direct.into_iter().flatten() {
            if let Some(source) = self.declaring(db, index, class) {
                return Some(source);
            }
        }
        // Only a file in none of its expected places costs a look at every
        // name of the archive.
        let named = self.named(db, source_file?).to_vec();
        let mut others: Vec<(String, usize)> = named
            .into_iter()
            .filter(|index| !direct.contains(&Some(*index)))
            .filter_map(|index| {
                let name = self.archive.name_for_index(index)?;
                name.starts_with(&class.prefix).then_some((name, index))
            })
            .collect();
        others.sort_unstable();
        others
            .into_iter()
            .find_map(|(_, index)| self.declaring(db, index, class))
    }

    /// The file at `index` when it declares `class`.
    fn declaring(
        &mut self,
        db: &dyn Db,
        index: usize,
        class: &SourceClass<'_>,
    ) -> Option<Rc<ArchivedSource>> {
        db.unwind_if_revision_cancelled();
        let known = self.packages.get(&index);
        if known.is_some_and(|package| package != class.package) {
            return None;
        }
        let source = self.read(index)?;
        let parsed = source.parsed();
        self.packages.insert(index, parsed.package());
        class.is_declared_in(parsed).then_some(source)
    }

    /// The source files called `file_name` in any directory.
    fn named(&mut self, db: &dyn Db, file_name: &str) -> &[usize] {
        let archive = self.archive.as_ref();
        let by_file_name = self.by_file_name.get_or_insert_with(|| {
            let mut files: FxHashMap<Box<str>, Vec<usize>> = FxHashMap::default();
            for index in 0..archive.len() {
                db.unwind_if_revision_cancelled();
                let Some(name) = archive.name_for_index(index) else {
                    continue;
                };
                if source_language(&name).is_none() {
                    continue;
                }
                let file = name.rsplit('/').next().unwrap_or(&name);
                match files.get_mut(file) {
                    Some(indices) => indices.push(index),
                    None => {
                        files.insert(file.into(), vec![index]);
                    }
                }
            }
            files
        });
        by_file_name.get(file_name).map_or(&[], Vec::as_slice)
    }
}

/// The language of the source file `name`, or `None` for another file.
fn source_language(name: &str) -> Option<Language> {
    match name.rsplit_once('.')?.1 {
        "java" => Some(Language::Java),
        "kt" => Some(Language::Kotlin),
        _ => None,
    }
}

/// The text of a source file of an archive, or `None` when it is longer than
/// a workspace file can be or can't be read. A file in another encoding than
/// UTF-8 keeps its declarations and loses only the characters that encoding
/// writes otherwise.
pub(super) fn read_source(file: impl Read) -> Option<String> {
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_SIZE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_SOURCE_SIZE {
        return None;
    }
    Some(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}

/// An opened source archive backed by either a ZIP file on disk or an
/// in-memory substitute for testing.
pub trait SourceArchive {
    /// Total number of entries in the archive.
    fn len(&self) -> usize;

    /// Returns `true` when the archive contains no entries.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Resolves `name` to its 0-based entry index when present.
    fn index_for_name(&self, name: &str) -> Option<usize>;

    /// Returns the archive-relative entry name at `index`.
    fn name_for_index(&self, index: usize) -> Option<String>;

    /// Reads the UTF-8 source text of entry `index`.
    fn read_index(&mut self, index: usize) -> Option<String>;
}

/// Port for opening and probing library source archives (such as
/// `-sources.jar` or `src.zip`).
pub trait LibrarySourceReader: Send + Sync {
    /// Opens `archive` for indexed lookup and entry reads.
    fn open_archive(&self, archive: &Path) -> Option<Box<dyn SourceArchive>>;

    /// Returns whether `archive` exists and is readable as a file.
    fn archive_exists(&self, archive: &Path) -> bool;
}

/// OS ZIP-file implementation of [`SourceArchive`].
struct ZipSourceArchive(zip::ZipArchive<std::fs::File>);

impl SourceArchive for ZipSourceArchive {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn index_for_name(&self, name: &str) -> Option<usize> {
        self.0.index_for_name(name)
    }

    fn name_for_index(&self, index: usize) -> Option<String> {
        Some(self.0.name_for_index(index)?.ok()?.into_owned())
    }

    fn read_index(&mut self, index: usize) -> Option<String> {
        let file = self.0.by_index(index).ok()?;
        read_source(file)
    }
}

/// Default [`LibrarySourceReader`] adapter backed by OS files and ZIP archives.
#[derive(Copy, Clone, Debug, Default)]
pub struct ZipLibrarySourceReader;

impl LibrarySourceReader for ZipLibrarySourceReader {
    fn open_archive(&self, archive: &Path) -> Option<Box<dyn SourceArchive>> {
        let zip = zip::ZipArchive::new(std::fs::File::open(archive).ok()?).ok()?;
        Some(Box::new(ZipSourceArchive(zip)))
    }

    fn archive_exists(&self, archive: &Path) -> bool {
        archive.is_file()
    }
}

/// How an archive of sources lays out its entries.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SourceLayout {
    /// By package, as a `-sources.jar` and a JDK 8's `src.zip` do:
    /// `java/util/Map.java`.
    Packages,
    /// By module, then package, as the `src.zip` of a JDK with modules does:
    /// `java.base/java/util/Map.java`.
    Modules,
}

/// The archive of sources classpath entry `entry` carries and how it lays
/// out its entries, probing archive existence via `reader`.
pub fn attached_sources_with_reader(
    entry: &JarEntry,
    reader: &dyn LibrarySourceReader,
) -> Option<(PathBuf, SourceLayout)> {
    if let Some(sources) = entry.sources.as_ref().filter(|s| reader.archive_exists(s)) {
        return Some((sources.clone(), SourceLayout::Packages));
    }
    let archive = &entry.path;
    if entry.jdk_platform {
        return archive.ancestors().find_map(|dir| {
            let modular = dir.join("lib").join("src.zip");
            if reader.archive_exists(&modular) {
                return Some((modular, SourceLayout::Modules));
            }
            // A JDK 8 has no modules and keeps the archive in its root.
            let flat = dir.join("src.zip");
            (!dir.ends_with("lib") && reader.archive_exists(&flat))
                .then_some((flat, SourceLayout::Packages))
        });
    }
    let stem = archive.file_stem()?.to_str()?;
    let sibling = archive.with_file_name(format!("{stem}-sources.jar"));
    reader
        .archive_exists(&sibling)
        .then_some((sibling, SourceLayout::Packages))
}

/// The archive of sources classpath entry `entry` carries and how it lays
/// out its entries: the one the build model names, else a `-sources.jar`
/// beside a jar, else, for a JDK's platform archive, the JDK's `src.zip`.
/// `None` when it carries none.
pub fn attached_sources(entry: &JarEntry) -> Option<(PathBuf, SourceLayout)> {
    attached_sources_with_reader(entry, &ZipLibrarySourceReader)
}

/// What the source archive of `entry`, laid out as `layout`, puts before the
/// package of the class at `class_path`: a JDK's, the class's module. A
/// runtime image's class path starts with it, `/java.base/...`, and a
/// `ct.sym` one has it after the release letters, `MNOP/java.base/...`.
fn entry_prefix(entry: &JarEntry, layout: SourceLayout, class_path: &str) -> String {
    let module = match layout {
        SourceLayout::Packages => None,
        SourceLayout::Modules if vlie_binary_archives::is_ct_sym_path(&entry.path) => {
            class_path.split('/').nth(1)
        }
        SourceLayout::Modules => class_path
            .strip_prefix('/')
            .and_then(|path| path.split_once('/'))
            .map(|(module, _)| module),
    };
    module.map_or_else(String::new, |module| format!("{module}/"))
}
