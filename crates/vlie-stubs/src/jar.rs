// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JAR and multi-release JAR (MRJAR) reading.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use zip::ZipArchive;

use crate::class_parser::parse_class_from_bytes;
use crate::class_stub::ClassStub;

/// The character `ct.sym` spells Java release `release` with, or `None` for a
/// release it can't hold.
pub(crate) fn ct_sym_release_letter(release: u16) -> Option<char> {
    match release {
        6..=9 => char::from_digit(u32::from(release), 10),
        10..=35 => char::from_u32(u32::from(b'A') + u32::from(release - 10)),
        _ => None,
    }
}

/// Whether `path` names a JDK's `lib/ct.sym`.
pub fn is_ct_sym_path(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "ct.sym")
}

/// A jar's bytes as the archive reader reads them: the file itself, or a
/// repaired copy in memory (see [`open_archive`]).
pub enum JarBytes {
    /// The jar file, read as it is.
    File(BufReader<File>),
    /// A repaired copy of the jar's bytes.
    Repaired(Cursor<Vec<u8>>),
}

impl Read for JarBytes {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            JarBytes::File(r) => r.read(buf),
            JarBytes::Repaired(r) => r.read(buf),
        }
    }
}

impl Seek for JarBytes {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            JarBytes::File(r) => r.seek(pos),
            JarBytes::Repaired(r) => r.seek(pos),
        }
    }
}

/// Open the archive at `path` as `java.util.zip`, which javac reads jars
/// with, does.
///
/// `java.util.zip` takes an entry's name from its header and ignores the
/// Info-ZIP Unicode Path and Unicode Comment extra fields. The `zip` crate
/// skips such a field when its CRC is stale, as in JNA 5.6.0's jar, but
/// rejects the whole archive when its local and central headers disagree on
/// one. When the archive is rejected and it holds either field, it is read
/// from a copy in memory with both fields retagged as an id no reader
/// interprets.
pub fn open_archive(path: &Path) -> Result<ZipArchive<JarBytes>, JarReadError> {
    open_archive_file(File::open(path)?)
}

/// Read an archive from an already opened file, including repair of legacy
/// Unicode extra fields, using the same open object for every read.
///
/// # Errors
/// Returns the archive or I/O error when the file cannot be read.
pub fn open_archive_file(file: File) -> Result<ZipArchive<JarBytes>, JarReadError> {
    let mut repair = file.try_clone()?;
    let reader = BufReader::new(file);
    match ZipArchive::new(JarBytes::File(reader)) {
        Ok(archive) => Ok(archive),
        Err(error @ zip::result::ZipError::InvalidArchive(_)) => {
            repair.rewind()?;
            let mut bytes = Vec::new();
            repair.read_to_end(&mut bytes)?;
            if !retag_unicode_extra_fields(&mut bytes) {
                return Err(error.into());
            }
            Ok(ZipArchive::new(JarBytes::Repaired(Cursor::new(bytes)))?)
        }
        Err(error) => Err(error.into()),
    }
}

/// Read `META-INF/MANIFEST.MF` bytes, unwrap JAR 72-byte continuation lines
/// (`\r\n `, `\n `, `\r `) at the byte level before UTF-8 decoding (so multi-byte
/// UTF-8 code points split across a continuation boundary survive, matching
/// `java.util.jar.Manifest`), and decode lossily to a `String`.
fn read_manifest_unwrapped<R: Read>(reader: R) -> Option<String> {
    let raw = read_entry(reader, MAX_ENTRY_BYTES).ok()?;
    let mut unwrapped = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\r' && raw.get(i + 1) == Some(&b'\n') && raw.get(i + 2) == Some(&b' ') {
            i += 3;
        } else if (raw[i] == b'\n' || raw[i] == b'\r') && raw.get(i + 1) == Some(&b' ') {
            i += 2;
        } else {
            unwrapped.push(raw[i]);
            i += 1;
        }
    }
    Some(String::from_utf8_lossy(&unwrapped).into_owned())
}

/// The value of a manifest attribute in an opened archive.
pub(crate) fn manifest_attribute_in(
    archive: &mut ZipArchive<JarBytes>,
    name: &str,
) -> Option<String> {
    let manifest = archive.by_name("META-INF/MANIFEST.MF").ok()?;
    let unwrapped = read_manifest_unwrapped(manifest)?;
    let prefix = format!("{name}:");
    unwrapped
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The entries the archive's manifest `Class-Path` attribute names, each
/// read against the archive's directory, as javac's `FSInfo.getJarClassPath`
/// adds them to the class path.
pub fn manifest_class_path(path: &Path) -> Vec<std::path::PathBuf> {
    let Ok(file) = vlie_common::filesystem::open_read(path) else {
        return Vec::new();
    };
    manifest_class_path_from_file(path, file)
}

/// The manifest class path of an already authorized archive file. Relative
/// entries resolve against the archive's original path.
pub fn manifest_class_path_from_file(path: &Path, file: File) -> Vec<std::path::PathBuf> {
    let Some(value) = open_archive_file(file)
        .ok()
        .and_then(|mut archive| manifest_attribute_in(&mut archive, "Class-Path"))
    else {
        return Vec::new();
    };
    let base = path.parent().unwrap_or(Path::new(""));
    value
        .split_whitespace()
        .map(|entry| base.join(entry))
        .collect()
}

/// An extra-field id no specification assigns, which every reader skips.
const IGNORED_EXTRA_FIELD_ID: u16 = 0x564c;

/// Retag the Info-ZIP Unicode Path (`0x7075`) and Unicode Comment (`0x6375`)
/// extra fields of every central-directory and local header in the archive
/// `bytes`, and report whether any was found. An archive whose end record
/// can't be read, a ZIP64 one included, is left as it is.
fn retag_unicode_extra_fields(bytes: &mut [u8]) -> bool {
    fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    }
    fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    }
    // Retag the fields of the extra area `[start, start + len)`.
    fn retag_area(bytes: &mut [u8], start: usize, len: usize) -> bool {
        let mut found = false;
        let mut at = start;
        while at + 4 <= start + len {
            let (Some(id), Some(size)) = (u16_at(bytes, at), u16_at(bytes, at + 2)) else {
                break;
            };
            if id == 0x7075 || id == 0x6375 {
                bytes[at..at + 2].copy_from_slice(&IGNORED_EXTRA_FIELD_ID.to_le_bytes());
                found = true;
            }
            at += 4 + usize::from(size);
        }
        found
    }

    const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
    const CENTRAL_HEADER: u32 = 0x0201_4b50;
    const LOCAL_HEADER: u32 = 0x0403_4b50;
    // The end record is 22 bytes plus a comment of at most 65535.
    let search_from = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let Some(end) = (search_from..bytes.len().saturating_sub(21))
        .rev()
        .find(|&at| u32_at(bytes, at) == Some(END_OF_CENTRAL_DIRECTORY))
    else {
        return false;
    };
    let (Some(entries), Some(directory)) = (u16_at(bytes, end + 10), u32_at(bytes, end + 16))
    else {
        return false;
    };
    let mut found = false;
    let mut at = directory as usize;
    for _ in 0..entries {
        if u32_at(bytes, at) != Some(CENTRAL_HEADER) {
            break;
        }
        let (Some(name_len), Some(extra_len), Some(comment_len), Some(local)) = (
            u16_at(bytes, at + 28),
            u16_at(bytes, at + 30),
            u16_at(bytes, at + 32),
            u32_at(bytes, at + 42),
        ) else {
            break;
        };
        let (name_len, extra_len) = (usize::from(name_len), usize::from(extra_len));
        found |= retag_area(bytes, at + 46 + name_len, extra_len);
        let local = local as usize;
        if u32_at(bytes, local) == Some(LOCAL_HEADER)
            && let (Some(local_name_len), Some(local_extra_len)) =
                (u16_at(bytes, local + 26), u16_at(bytes, local + 28))
        {
            found |= retag_area(
                bytes,
                local + 30 + usize::from(local_name_len),
                usize::from(local_extra_len),
            );
        }
        at += 46 + name_len + extra_len + usize::from(comment_len);
    }
    found
}

/// The most bytes one archive entry may unpack to. Class files, manifests and
/// Kotlin metadata are far smaller.
pub(crate) const MAX_ENTRY_BYTES: u64 = 64 << 20;

/// Archive-wide bounds on the number and decompressed size of Kotlin metadata entries.
pub(crate) struct MetadataBudget {
    entries: usize,
    bytes: u64,
}

impl Default for MetadataBudget {
    fn default() -> Self {
        Self {
            entries: 16_384,
            bytes: 256 << 20,
        }
    }
}

impl MetadataBudget {
    pub(crate) fn read(&mut self, reader: impl Read) -> Result<Vec<u8>, JarReadError> {
        self.entries = self
            .entries
            .checked_sub(1)
            .ok_or_else(|| JarReadError::ParseFailed("too many metadata entries".into()))?;
        let bytes = read_entry(reader, self.bytes.min(MAX_ENTRY_BYTES))?;
        self.bytes -= bytes.len() as u64;
        Ok(bytes)
    }
}

pub struct JarReader<R> {
    archive: ZipArchive<R>,
    metadata: MetadataBudget,
}

impl<R: Read + Seek> JarReader<R> {
    pub fn from_reader(reader: R) -> Result<Self, JarReadError> {
        let archive = ZipArchive::new(reader)?;
        Ok(JarReader {
            archive,
            metadata: MetadataBudget::default(),
        })
    }

    pub fn read_class_bytes(&mut self, class_path: &str) -> Result<Vec<u8>, JarReadError> {
        let file = self
            .archive
            .by_name(class_path)
            .map_err(|_| JarReadError::EntryNotFound(class_path.to_string()))?;
        read_entry(file, MAX_ENTRY_BYTES)
    }

    pub fn list_classes(&mut self) -> Result<Vec<String>, JarReadError> {
        let mut classes = Vec::new();
        for i in 0..self.archive.len() {
            let file = self.archive.by_index(i)?;
            let name = file.name()?.into_owned();
            if name.ends_with(".class") && !name.contains('$') {
                classes.push(name);
            }
        }
        Ok(classes)
    }

    pub fn class_names(&mut self) -> Result<Vec<String>, JarReadError> {
        let mut names = Vec::new();
        for i in 0..self.archive.len() {
            let file = self.archive.by_index(i)?;
            let name = file.name()?.into_owned();
            if name.ends_with(".class") {
                let class_path = name.trim_end_matches(".class").replace('/', ".");
                names.push(class_path);
            }
        }
        Ok(names)
    }

    /// Every class declared in the archive's `.kotlin_builtins` resources
    /// (Kotlin's core types — `Int`, `List`, `Any`, …, which carry no `.class`
    /// file), parsed into `ClassStub`s typed from their Kotlin metadata, with
    /// the function classes kotlinc synthesizes when the archive declares
    /// any built-ins. Empty for a non-Kotlin archive.
    pub fn builtins_classes(&mut self) -> Result<Vec<ClassStub>, JarReadError> {
        let mut classes = Vec::new();
        let mut found = false;
        for i in 0..self.archive.len() {
            let file = self.archive.by_index(i)?;
            if file.name()?.ends_with(".kotlin_builtins") {
                found = true;
                let bytes = self.metadata.read(file)?;
                classes.extend(crate::kotlin_builtins::parse_builtins_classes(&bytes));
            }
        }
        if found {
            classes.extend(crate::kotlin_builtins::synthetic_function_classes());
        }
        Ok(classes)
    }

    /// The archive's `META-INF/*.kotlin_module` files, merged, or `None`
    /// when it has none or none decodes.
    pub fn kotlin_module(
        &mut self,
    ) -> Result<Option<crate::kotlin_module::KotlinModuleMapping>, JarReadError> {
        let mut merged: Option<crate::kotlin_module::KotlinModuleMapping> = None;
        for i in 0..self.archive.len() {
            let file = self.archive.by_index(i)?;
            let name = file.name()?;
            if !name.starts_with("META-INF/") || !name.ends_with(".kotlin_module") {
                continue;
            }
            let bytes = self.metadata.read(file)?;
            let Ok(mapping) = crate::kotlin_module::parse_kotlin_module(&bytes) else {
                continue;
            };
            match &mut merged {
                Some(m) => m.merge(mapping),
                None => merged = Some(mapping),
            }
        }
        Ok(merged)
    }
}

/// Bound the decompressed bytes even if a ZIP entry understates its size.
pub(crate) fn read_entry(reader: impl Read, limit: u64) -> Result<Vec<u8>, JarReadError> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(JarReadError::ParseFailed(
            "an archive entry exceeds the size limit".into(),
        ));
    }
    Ok(bytes)
}

/// Whether the archive opts in to versioned entries under JEP 238.
pub fn is_multi_release_jar(path: &Path) -> bool {
    JarReader::from_path(path).is_ok_and(|mut jar| jar.is_multi_release())
}

/// Whether the already opened archive opts in to versioned entries.
pub fn is_multi_release_jar_file(file: File) -> bool {
    open_archive_file(file).is_ok_and(|archive| {
        let mut jar = JarReader {
            archive,
            metadata: MetadataBudget::default(),
        };
        jar.is_multi_release()
    })
}

impl JarReader<JarBytes> {
    /// Open the jar at `path`, as [`open_archive`] reads it.
    pub fn from_path(path: &Path) -> Result<Self, JarReadError> {
        Ok(JarReader {
            archive: open_archive(path)?,
            metadata: MetadataBudget::default(),
        })
    }

    pub fn read_class(&mut self, class_path: &str) -> Result<ClassStub, JarReadError> {
        let bytes = self.read_class_bytes(class_path)?;
        parse_class_from_bytes(&bytes).map_err(|e| JarReadError::ParseFailed(e.to_string()))
    }
}

impl<R: Read + Seek> JarReader<R> {
    /// Every class the archive serves at Java release `release`, as (FQN,
    /// entry name) pairs.
    ///
    /// A multi-release jar, one whose manifest says `Multi-Release: true`,
    /// serves each class from its highest `META-INF/versions/N/` entry with N
    /// from 9 through `release`, else from its base entry. A caller passing
    /// `None` requests the highest eligible version without a cap. Any
    /// other archive serves its base entries alone, and `META-INF/versions/`
    /// holds no class of it.
    pub fn class_entries(
        &mut self,
        release: Option<u16>,
    ) -> Result<Vec<(String, String)>, JarReadError> {
        let multi_release = self.is_multi_release();
        let mut chosen: FxHashMap<String, (u16, String)> = FxHashMap::default();
        for i in 0..self.archive.len() {
            let name = self.archive.by_index(i)?.name()?.into_owned();
            let Some(stem) = name.strip_suffix(".class") else {
                continue;
            };
            let (version, class) = match stem.strip_prefix("META-INF/versions/") {
                Some(rest) => {
                    let Some((version, class)) = rest.split_once('/') else {
                        continue;
                    };
                    let Ok(version) = version.parse::<u16>() else {
                        continue;
                    };
                    if !multi_release || version < 9 || release.is_some_and(|r| version > r) {
                        continue;
                    }
                    (version, class)
                }
                None => (0, stem),
            };
            let fqn = class.replace('/', ".");
            match chosen.get(&fqn) {
                Some((best, _)) if *best >= version => {}
                _ => {
                    chosen.insert(fqn, (version, name));
                }
            }
        }
        Ok(chosen
            .into_iter()
            .map(|(fqn, (_, entry))| (fqn, entry))
            .collect())
    }

    /// Whether the manifest declares `Multi-Release: true`; attribute names
    /// and this value compare without case (JAR File Specification).
    fn is_multi_release(&mut self) -> bool {
        let Ok(manifest) = self.archive.by_name("META-INF/MANIFEST.MF") else {
            return false;
        };
        let Some(text) = read_manifest_unwrapped(manifest) else {
            return false;
        };
        text.lines()
            .take_while(|line| !line.is_empty())
            .any(|line| {
                line.split_once(':').is_some_and(|(key, value)| {
                    key.trim().eq_ignore_ascii_case("Multi-Release")
                        && value.trim().eq_ignore_ascii_case("true")
                })
            })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum JarReadError {
    #[error("failed to open JAR: {0}")]
    OpenFailed(String),
    #[error("entry not found: {0}")]
    EntryNotFound(String),
    #[error("I/O error: {0}")]
    IoError(String),
    #[error("ZIP error: {0}")]
    ZipError(#[from] zip::result::ZipError),
    #[error("parse error: {0}")]
    ParseFailed(String),
}

impl From<std::io::Error> for JarReadError {
    fn from(e: std::io::Error) -> Self {
        JarReadError::IoError(e.to_string())
    }
}

/// Prefix of a `ClassEntry::path` marking a class declared in a `.kotlin_builtins`
/// resource rather than a `.class` file. The FQN follows the prefix, so a stub
/// read can recover the class and serve its parsed [`ClassStub`] from
/// [`JarClassIndex::builtin_stub`].
pub const BUILTINS_SENTINEL_PREFIX: &str = "<kotlin-builtins>:";

/// The class whose declaration marks a klib component as the one holding
/// the Kotlin built-ins, beside which kotlinc synthesizes the function
/// classes.
const BUILTINS_MARKER: &str = "kotlin.Function";

/// The metadata stubs a klib component serves: its classes and package
/// facades, with the function classes kotlinc synthesizes when the
/// component declares the built-ins ([`BUILTINS_MARKER`]), as a platform
/// standard library's klib (`unique_name=kotlin`) and every source set of
/// the standard library's common metadata that holds them
/// (`unique_name=kotlin-stdlib-common`) do.
fn klib_stubs(contents: crate::klib::KlibContents) -> Vec<ClassStub> {
    let mut stubs = contents.classes;
    if stubs.iter().any(|stub| stub.fqn == BUILTINS_MARKER) {
        stubs.extend(crate::kotlin_builtins::synthetic_function_classes());
    }
    stubs
}

#[derive(
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct JarClassIndex {
    index: FxHashMap<String, ClassEntry>,
    /// Parsed stubs for `.kotlin_builtins`-declared classes, keyed by FQN. Held
    /// alongside `index` (which carries their names + sentinel paths) so a stub
    /// lookup can return real kind/supertype data for a core Kotlin type.
    #[serde(default)]
    builtins: FxHashMap<String, ClassStub>,
    /// The archive's `.kotlin_module` package parts, or `None` when it has
    /// no module file, in which case its facades are found by reading its
    /// classes.
    #[serde(default)]
    kotlin_module: Option<crate::kotlin_module::KotlinModuleMapping>,
    /// The source sets of a Kotlin Multiplatform composite metadata archive,
    /// most specific first, each with the metadata stubs its klib component
    /// declares. Empty for any other archive. A composite archive's classes
    /// are read one source set at a time, through [`Self::source_set`], so
    /// `index` holds none of them.
    #[serde(default)]
    source_sets: Vec<SourceSetStubs>,
}

/// Whether an archive holds Kotlin file facades, as its class index knows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum KotlinFacades {
    Present,
    Absent,
    /// Only the archive's class files tell.
    Unknown,
}

/// One source set of a composite metadata archive and the metadata stubs
/// of its klib component.
#[derive(
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct SourceSetStubs {
    name: SmolStr,
    stubs: Vec<ClassStub>,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ClassEntry {
    path: String,
    size: u32,
}

impl ClassEntry {
    /// Path of this class's entry inside its archive.
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl JarClassIndex {
    /// Index a jar's classes as it serves them at Java release `release`; see
    /// [`JarReader::class_entries`].
    pub fn build_from_jar<R: Read + Seek>(
        reader: R,
        release: Option<u16>,
    ) -> Result<Self, JarReadError> {
        Self::build_from_reader(JarReader::from_reader(reader)?, release)
    }

    /// [`Self::build_from_jar`] for the jar at `path`, opened as
    /// [`open_archive`] reads it.
    ///
    /// A Kotlin Multiplatform composite metadata archive, a jar with
    /// `META-INF/kotlin-project-structure-metadata.json`, is indexed by
    /// source set: each `<sourceSet>/` klib component is kept apart, for
    /// [`Self::source_set`] to serve.
    pub fn build_from_path(path: &Path, release: Option<u16>) -> Result<Self, JarReadError> {
        let mut archive = open_archive(path)?;
        if crate::klib::is_klib_path(path) {
            return Self::build_from_klib(archive);
        }
        if let Some(composite) = crate::klib::read_composite(&mut archive)? {
            return Ok(Self::from_composite(composite));
        }
        Self::build_from_reader(
            JarReader {
                archive,
                metadata: MetadataBudget::default(),
            },
            release,
        )
    }

    /// Index a Kotlin library's metadata: each class and package facade its
    /// `.knm` fragments declare, served as metadata stubs like
    /// `.kotlin_builtins` ones.
    fn build_from_klib<R: Read + Seek>(mut archive: ZipArchive<R>) -> Result<Self, JarReadError> {
        let contents = crate::klib::read_klib(&mut archive)?;
        let mut index = JarClassIndex::default();
        for stub in klib_stubs(contents) {
            index.insert_metadata_stub(stub);
        }
        Ok(index)
    }

    /// Index a composite metadata archive's source sets, each apart.
    fn from_composite(composite: crate::klib::CompositeContents) -> Self {
        JarClassIndex {
            source_sets: composite
                .source_sets
                .into_iter()
                .map(|(name, contents)| SourceSetStubs {
                    name,
                    stubs: klib_stubs(contents),
                })
                .collect(),
            ..JarClassIndex::default()
        }
    }

    /// The index of source set `name` of this composite metadata archive:
    /// the classes and package facades its klib component declares, served
    /// as a `.klib`'s are served. Empty when the archive holds no such source
    /// set, as for any archive that is not a composite one.
    pub fn source_set(&self, name: &str) -> JarClassIndex {
        let mut index = JarClassIndex::default();
        if let Some(set) = self.source_sets.iter().find(|set| set.name == name) {
            for stub in &set.stubs {
                // The view owns its stubs, as every index does; the
                // archive's index keeps its own for the other views.
                index.insert_metadata_stub(stub.clone());
            }
        }
        index
    }

    /// The source sets of a composite metadata archive this index holds,
    /// most specific first; empty for any other archive.
    pub fn source_set_names(&self) -> impl Iterator<Item = &str> {
        self.source_sets.iter().map(|set| set.name.as_str())
    }

    /// Index `stub`, a class with no class file, under the sentinel path
    /// that carries its FQN back to `lookup_class_stub`. The first stub of
    /// a name wins.
    fn insert_metadata_stub(&mut self, stub: ClassStub) {
        let fqn = stub.fqn.to_string();
        self.index.entry(fqn.clone()).or_insert_with(|| ClassEntry {
            path: format!("{BUILTINS_SENTINEL_PREFIX}{fqn}"),
            size: 0,
        });
        self.builtins.entry(fqn).or_insert(stub);
    }

    fn build_from_reader<R: Read + Seek>(
        mut jar: JarReader<R>,
        release: Option<u16>,
    ) -> Result<Self, JarReadError> {
        let mut index = FxHashMap::default();
        for (fqn, path) in jar.class_entries(release)? {
            index.insert(fqn, ClassEntry { path, size: 0 });
        }

        // Kotlin core types (`Int`, `List`, `Any`, …) are declared in
        // `.kotlin_builtins` resources, not `.class` files. Index their names so
        // they resolve on the classpath, and keep their parsed stubs so a stub
        // lookup returns a usable hierarchy and members.
        let mut out = JarClassIndex {
            index,
            builtins: FxHashMap::default(),
            kotlin_module: jar.kotlin_module()?,
            source_sets: Vec::new(),
        };
        for stub in jar.builtins_classes()? {
            out.insert_metadata_stub(stub);
        }
        Ok(out)
    }

    pub fn get(&self, fqn: &str) -> Option<&ClassEntry> {
        self.index.get(fqn)
    }

    pub fn class_path_for(&self, fqn: &str) -> Option<&str> {
        self.index.get(fqn).map(|e| e.path.as_str())
    }

    pub fn contains(&self, fqn: &str) -> bool {
        self.index.contains_key(fqn)
    }

    /// The parsed [`ClassStub`] for a `.kotlin_builtins`-declared class, if this
    /// index has one for `fqn`.
    pub fn builtin_stub(&self, fqn: &str) -> Option<&ClassStub> {
        self.builtins.get(fqn)
    }

    /// Metadata-only package declarations have no entry in JVM module files.
    pub(crate) fn builtin_facades(&self) -> impl Iterator<Item = &str> {
        self.builtins
            .values()
            .filter(|stub| stub.kotlin_info.as_ref().is_some_and(|k| k.is_file_facade))
            .map(|stub| stub.fqn.as_str())
    }

    /// The classes the archive's `.kotlin_module` files name as holding
    /// top-level declarations, or `None` when it has no module file.
    pub(crate) fn module_facades(&self) -> Option<FxHashSet<&str>> {
        let module = self.kotlin_module()?;
        Some(
            module
                .packages
                .values()
                .flatten()
                .map(|part| part.class.as_str())
                .collect(),
        )
    }

    /// What the index says about Kotlin file facades in the archive. A module
    /// file lists every one, and a metadata-only package is one. Without
    /// either, `@file:JvmName` can give a facade any name, so class files
    /// alone leave it open.
    pub(crate) fn kotlin_facades(&self) -> KotlinFacades {
        let listed = self
            .kotlin_module()
            .map(|module| module.packages.values().any(|parts| !parts.is_empty()));
        if listed == Some(true) || self.builtin_facades().next().is_some() {
            return KotlinFacades::Present;
        }
        let class_files = self
            .index
            .values()
            .any(|entry| !entry.path().starts_with(BUILTINS_SENTINEL_PREFIX));
        if listed.is_none() && class_files {
            KotlinFacades::Unknown
        } else {
            KotlinFacades::Absent
        }
    }

    /// The archive's `.kotlin_module` package parts, or `None` when it has
    /// no module file.
    pub fn kotlin_module(&self) -> Option<&crate::kotlin_module::KotlinModuleMapping> {
        self.kotlin_module.as_ref()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the index holds no class, either directly or in a source set
    /// of a composite metadata archive.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty() && self.source_sets.iter().all(|set| set.stubs.is_empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &ClassEntry)> {
        self.index.iter()
    }

    /// Insert a class entry into the index.
    pub fn insert(&mut self, fqn: String, path: String) {
        self.index.insert(fqn, ClassEntry { path, size: 0 });
    }

    /// Index the classes a JDK's `lib/ct.sym` serves at Java release
    /// `release`, as `javac --release` reads them.
    ///
    /// Each entry is `<releases>/<module>/<package path>/<Name>.sig`, a class
    /// file stripped to the API, where `<releases>` spells the releases that
    /// share those bytes, one character each: `8` and `9`, then `A` for 10
    /// on to `P` for 25. `MNOP/java.base/java/lang/String.sig` serves releases
    /// 22 to 25.
    pub fn build_from_ct_sym<R: Read + Seek>(
        reader: R,
        release: u16,
    ) -> Result<Self, JarReadError> {
        let mut archive = ZipArchive::new(reader)?;
        let mut index = JarClassIndex::default();
        let Some(letter) = ct_sym_release_letter(release) else {
            return Ok(index);
        };
        // JDK 12+ `ct.sym` always prefixes entries with `<module>/`
        // (`678/java.base/java/io/File.sig`), whereas JDK 9–11 `ct.sym` omits
        // `<module>/` for pre-module releases 6–8 (`678/java/io/File.sig`).
        // Collect module directories declared via `<releases>/<mod>/module-info.sig`
        // for this release so both layouts index accurately.
        let mut entries = Vec::new();
        let mut module_dirs = FxHashSet::default();
        for i in 0..archive.len() {
            let name = archive.by_index(i)?.name()?.into_owned();
            let Some((releases, rest)) = name.split_once('/') else {
                continue;
            };
            if !releases.contains(letter) {
                continue;
            }
            if let Some((first, tail)) = rest.split_once('/')
                && tail == "module-info.sig"
            {
                module_dirs.insert(first.to_owned());
                continue;
            }
            if rest.ends_with(".sig") {
                entries.push(name);
            }
        }
        for name in entries {
            let Some((_, rest)) = name.split_once('/') else {
                continue;
            };
            let class = match rest.split_once('/') {
                Some((first, tail)) if module_dirs.contains(first) || first.contains('.') => tail,
                _ => rest,
            };
            let Some(stem) = class.strip_suffix(".sig") else {
                continue;
            };
            let simple = stem.rsplit('/').next().unwrap_or(stem);
            // `module-info` and `package-info` are no classes, and a digit
            // after the last `$` marks an anonymous or local class no source
            // can name.
            let anonymous = simple.rsplit('$').next().is_some_and(|last| {
                simple.contains('$') && last.starts_with(|c: char| c.is_ascii_digit())
            });
            if simple == "module-info" || simple == "package-info" || anonymous {
                continue;
            }
            index.insert(stem.replace('/', "."), name);
        }
        Ok(index)
    }

    /// Whether any indexed class lives in `package` or one of its subpackages —
    /// i.e. some FQN begins with `package.`. Used to decide whether a package
    /// physically exists on the classpath (`import p.*` → J03002).
    pub fn has_package(&self, package: &str) -> bool {
        if package.is_empty() {
            return !self.index.is_empty();
        }
        let prefix = format!("{package}.");
        self.index.keys().any(|fqn| fqn.starts_with(&prefix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn klib(unique_name: &str, classes: &[&str]) -> crate::klib::KlibContents {
        crate::klib::KlibContents {
            unique_name: Some(unique_name.into()),
            classes: classes
                .iter()
                .map(|fqn| ClassStub::new((*fqn).into()))
                .collect(),
        }
    }

    fn declares(stubs: &[ClassStub], fqn: &str) -> bool {
        stubs.iter().any(|stub| stub.fqn == fqn)
    }

    /// The component that declares the built-ins serves the function
    /// classes whatever its module name, as the source sets of the
    /// standard library's common metadata (`kotlin-stdlib-common`) do; a
    /// component without them, even the standard library's, serves none.
    #[test]
    fn the_component_declaring_the_built_ins_serves_the_function_classes() {
        for name in ["kotlin", "kotlin-stdlib-common"] {
            let stubs = klib_stubs(klib(name, &["kotlin.Function", "kotlin.Any"]));
            assert!(declares(&stubs, "kotlin.Function1"), "{name}");
            assert!(
                declares(&stubs, "kotlin.coroutines.SuspendFunction1"),
                "{name}"
            );
        }
        let stubs = klib_stubs(klib("kotlin", &["kotlin.collections.List"]));
        assert!(!declares(&stubs, "kotlin.Function1"));
    }

    /// A jar holding `a/A.class` at its base and at versions 11 and 17, and
    /// `a/B.class` at version 11 only, with `manifest` as its manifest.
    fn versioned_jar(manifest: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in [
            ("META-INF/MANIFEST.MF", manifest),
            ("a/A.class", ""),
            ("META-INF/versions/8/a/A.class", ""),
            ("META-INF/versions/11/a/A.class", ""),
            ("META-INF/versions/17/a/A.class", ""),
            ("META-INF/versions/11/a/B.class", ""),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn served(jar: &[u8], release: Option<u16>) -> Vec<(String, String)> {
        let index = JarClassIndex::build_from_jar(Cursor::new(jar.to_vec()), release).unwrap();
        let mut entries: Vec<(String, String)> = index
            .iter()
            .map(|(fqn, e)| (fqn.to_string(), e.path().to_string()))
            .collect();
        entries.sort();
        entries
    }

    /// A multi-release jar serves each class from its highest version at or
    /// below the release (REQ-3110).
    #[test]
    fn multi_release_jar_serves_the_highest_version_at_or_below_the_release() {
        let jar = versioned_jar("Manifest-Version: 1.0\r\nmulti-release: TRUE\r\n");
        let pair = |fqn: &str, path: &str| (fqn.to_string(), path.to_string());
        assert_eq!(served(&jar, Some(8)), [pair("a.A", "a/A.class")]);
        assert_eq!(
            served(&jar, Some(11)),
            [
                pair("a.A", "META-INF/versions/11/a/A.class"),
                pair("a.B", "META-INF/versions/11/a/B.class")
            ]
        );
        assert_eq!(
            served(&jar, Some(21))[0],
            pair("a.A", "META-INF/versions/17/a/A.class")
        );
        assert_eq!(served(&jar, None), served(&jar, Some(21)));
    }

    /// Without `Multi-Release: true`, `META-INF/versions/` is no class
    /// directory, so neither its versions nor their paths become classes.
    #[test]
    fn plain_jar_ignores_versioned_entries() {
        for manifest in [
            "Manifest-Version: 1.0\r\n",
            "Manifest-Version: 1.0\r\n\r\nName: a/A.class\r\nMulti-Release: true\r\n",
        ] {
            assert_eq!(
                served(&versioned_jar(manifest), Some(17)),
                [("a.A".to_string(), "a/A.class".to_string())],
                "{manifest:?}"
            );
        }
    }

    #[test]
    fn metadata_limit_rejects_truncation() {
        let mut budget = MetadataBudget {
            entries: 3,
            bytes: 3,
        };
        budget.read(&b"ab"[..]).unwrap();
        assert!(budget.read(&b"cd"[..]).is_err());
        let mut budget = MetadataBudget {
            entries: 1,
            bytes: 3,
        };
        budget.read(&b"a"[..]).unwrap();
        assert!(budget.read(&b"b"[..]).is_err());
        assert_eq!(read_entry(&b"abc"[..], 3).unwrap(), b"abc");
        assert!(read_entry(std::io::repeat(0), 3).is_err());
    }

    /// A small archive can hold an entry that unpacks to any size, so no
    /// entry is read past the limit.
    #[test]
    fn an_entry_that_unpacks_past_the_limit_is_refused() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let block = vec![0; 1 << 20];
        for name in ["Huge.class", "META-INF/MANIFEST.MF"] {
            zip.start_file(name, options).unwrap();
            for _ in 0..=MAX_ENTRY_BYTES >> 20 {
                std::io::Write::write_all(&mut zip, &block).unwrap();
            }
        }
        let jar = zip.finish().unwrap().into_inner();
        assert!((jar.len() as u64) < MAX_ENTRY_BYTES / 100);
        let mut reader = JarReader::from_reader(Cursor::new(jar.as_slice())).unwrap();
        let read = reader.read_class_bytes("Huge.class");
        let error = read.map(|bytes| bytes.len()).unwrap_err();
        assert!(error.to_string().contains("size limit"), "{error}");
        let mut archive = ZipArchive::new(Cursor::new(jar.as_slice())).unwrap();
        let manifest = archive.by_name("META-INF/MANIFEST.MF").unwrap();
        assert!(read_manifest_unwrapped(manifest).is_none());
    }

    #[test]
    fn jar_class_index_default() {
        let index = JarClassIndex::default();
        assert!(index.is_empty());
        assert!(!index.contains("java.lang.Object"));
    }

    #[test]
    fn jar_class_index_empty() {
        let index = JarClassIndex::default();
        assert_eq!(index.len(), 0);
    }

    #[test]
    fn jar_read_error_display() {
        let err = JarReadError::EntryNotFound("foo/bar.class".to_string());
        assert!(err.to_string().contains("foo/bar.class"));
    }

    /// A jar whose `a/A.class` carries an Info-ZIP Unicode Path field with a
    /// stale CRC, as JNA 5.6.0's jar does, naming `b/B.class` so a reader
    /// that applied the field would read another class. The writer refuses
    /// that field id, so it is written under a placeholder id and patched
    /// afterwards.
    fn jar_with_stale_unicode_path() -> Vec<u8> {
        const PLACEHOLDER: u16 = 0x4242;
        let mut field = vec![1u8, 0, 0, 0, 0];
        field.extend_from_slice(b"b/B.class");
        let mut options = zip::write::FullFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        options.add_extra_field(PLACEHOLDER, &field, false).unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("a/A.class", options).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let size = u16::try_from(field.len()).unwrap().to_le_bytes();
        let marker = [
            PLACEHOLDER.to_le_bytes()[0],
            PLACEHOLDER.to_le_bytes()[1],
            size[0],
            size[1],
        ];
        let mut patched = 0;
        for at in 0..bytes.len() - 3 {
            if bytes[at..at + 4] == marker {
                bytes[at..at + 2].copy_from_slice(&0x7075u16.to_le_bytes());
                patched += 1;
            }
        }
        assert!(patched > 0, "the placeholder field was written");
        bytes
    }

    #[test]
    fn stale_unicode_path_field_is_ignored_as_java_util_zip_ignores_it() {
        let bytes = jar_with_stale_unicode_path();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stale.jar");
        std::fs::write(&path, &bytes).unwrap();
        let index = JarClassIndex::build_from_path(&path, None).unwrap();
        assert!(index.contains("a.A"));
        assert!(!index.contains("b.B"));
    }

    /// Each continuation form the JAR specification allows joins its line,
    /// and a UTF-8 code point split across a line break survives.
    #[test]
    fn manifest_continuation_lines_unwrap_at_the_byte_level() {
        let unwrap = |bytes: &[u8]| read_manifest_unwrapped(bytes).unwrap();
        assert_eq!(
            unwrap(b"Class-Path: a.jar\r\n  b.jar\r\n"),
            "Class-Path: a.jar b.jar\r\n"
        );
        assert_eq!(
            unwrap(b"Class-Path: a.jar\n  b.jar\n"),
            "Class-Path: a.jar b.jar\n"
        );
        assert_eq!(
            unwrap(b"Class-Path: a.jar\r  b.jar\r"),
            "Class-Path: a.jar b.jar\r"
        );
        // `é` is 0xC3 0xA9, split across the break.
        assert_eq!(unwrap(b"Name: caf\xC3\r\n \xA9\r\n"), "Name: café\r\n");
    }

    /// A `ct.sym` holding `entries` as empty files.
    fn ct_sym(entries: &[&str]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for name in entries {
            zip.start_file(*name, options).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// JDK 9 to 11 write the releases before modules with no module
    /// directory, and the later ones under one.
    #[test]
    fn ct_sym_reads_both_the_moduleless_and_the_module_layout() {
        let bytes = ct_sym(&[
            "678/java/io/File.sig",
            "9A/java.base/module-info.sig",
            "9A/java.base/java/io/File.sig",
            "9A/jdk.unsupported/sun/misc/Unsafe.sig",
        ]);
        let at = |release| JarClassIndex::build_from_ct_sym(Cursor::new(bytes.clone()), release);
        let seven = at(7).unwrap();
        assert_eq!(
            seven.class_path_for("java.io.File"),
            Some("678/java/io/File.sig")
        );
        assert_eq!(seven.len(), 1);
        let ten = at(10).unwrap();
        assert_eq!(
            ten.class_path_for("java.io.File"),
            Some("9A/java.base/java/io/File.sig")
        );
        // A module directory with no `module-info.sig` at the release is
        // known by the dot in its name.
        assert!(ten.contains("sun.misc.Unsafe"));
        assert!(!ten.contains("java.base.java.io.File"));
        assert_eq!(ten.len(), 2);
    }

    #[test]
    fn ct_sym_release_letter_supports_6_and_7() {
        assert_eq!(ct_sym_release_letter(6), Some('6'));
        assert_eq!(ct_sym_release_letter(7), Some('7'));
        assert_eq!(ct_sym_release_letter(8), Some('8'));
        assert_eq!(ct_sym_release_letter(25), Some('P'));
    }
}
