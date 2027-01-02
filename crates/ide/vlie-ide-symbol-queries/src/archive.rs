// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Archive metadata and document location types shared between core symbol
//! identity, navigation, documents, and library rendering.

pub use vlie_analysis::symbol::class_stub;

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

/// One library class's document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryDocument {
    /// The view of the archive that holds the class: its content hash in
    /// hex, then `-<release>` for a view read at a release, as a `ct.sym`
    /// release or a multi-release archive's view, whose classes differ by
    /// release while the file and so its hash stay one.
    pub archive: String,
    /// The top-level class's binary name in internal form, `java/util/Map`.
    pub binary_name: String,
    /// The language of the text.
    pub language: Language,
    /// The text, read-only.
    pub text: Arc<str>,
    /// Whether the text is the class's source rather than a rendered stub.
    pub from_source: bool,
}

impl LibraryDocument {
    /// The path the `vlie-lib` scheme names the document by:
    /// `<archive-hash>[-<release>]/<binary-name>.<java|kt>`.
    pub fn path(&self) -> String {
        document_path(&self.archive, &self.binary_name, self.language)
    }

    /// [`Self::path`] as a path relative to a directory, or `None` when it
    /// could leave that directory.
    pub fn relative_path(&self) -> Option<PathBuf> {
        let path = self.path();
        parse_document_path(&path)?;
        Some(PathBuf::from(path))
    }
}

/// The path of the document of the class `binary_name`, in internal form, in
/// the archive view `archive`, whose text is of `language`.
pub fn document_path(archive: &str, binary_name: &str, language: Language) -> String {
    let extension = if language == Language::Kotlin {
        "kt"
    } else {
        "java"
    };
    format!("{archive}/{binary_name}.{extension}")
}

/// Where the copies of library documents for a client that can't fetch
/// them are written: `vlie/library` under the user cache directory.
pub fn extracted_root() -> PathBuf {
    vlie_core::user_cache_dir().join("library")
}

/// The document path of the extracted copy at `path`, or `None` when
/// `path` isn't under `root`.
pub fn extracted_document_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let segments: Vec<&str> = relative
        .components()
        .map(|component| match component {
            Component::Normal(segment) => segment.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// The archive view and dotted binary name a document path names, or `None`
/// for a path [`LibraryDocument::path`] can't have written.
pub fn parse_document_path(path: &str) -> Option<(&str, String)> {
    let (archive, rest) = path.trim_start_matches('/').split_once('/')?;
    let internal = rest
        .strip_suffix(".java")
        .or_else(|| rest.strip_suffix(".kt"))?;
    let hex = valid_archive_name(archive);
    let names = internal.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && !segment.contains(['\\', '.', '\0'])
    });
    (hex && names).then(|| (archive, internal.replace('/', ".")))
}

/// Where a library symbol's declaration is in its document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryLocation {
    /// The document.
    pub document: Arc<LibraryDocument>,
    /// The whole declaration.
    pub full_range: TextRange,
    /// The declared name.
    pub focus_range: TextRange,
    /// The symbol's identity, when one exists.
    pub symbol: Option<crate::symbol::SymbolId>,
}

/// The view name of the `jar_index`-th classpath archive.
pub fn archive_hex(db: &dyn Db, jar_index: u32) -> Option<SmolStr> {
    archive_hexes(db).get(jar_index as usize).cloned()
}

/// Archive view names, memoized for the many keys a completion builds.
#[salsa::tracked(returns(clone))]
fn archive_hexes(db: &dyn Db) -> Arc<[SmolStr]> {
    let Some(classpath) = db.classpath() else {
        return Arc::from([]);
    };
    classpath
        .jars(db)
        .iter()
        .map(|entry| document_archive(entry).into())
        .collect()
}

fn hex(hash: &[u8]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn push_source_set(name: &mut String, entry: &vlie_salsa::JarEntry) {
    if let Some(source_set) = &entry.source_set {
        name.push('.');
        name.push_str(source_set);
    }
}

/// The view of `entry` a document names: its content hash in hex, then
/// `-<release>` for a view read at a release and `.<source set>` for a
/// source set of a composite metadata archive.
pub fn document_archive(entry: &vlie_salsa::JarEntry) -> String {
    let mut name = hex(&entry.hash);
    if let Some(release) = entry.release {
        name.push('-');
        name.push_str(&release.to_string());
    }
    push_source_set(&mut name, entry);
    name
}

/// Whether `archive` is a name [`document_archive`] can have written.
pub fn valid_archive_name(archive: &str) -> bool {
    let (view, source_set) = archive.split_once('.').unwrap_or((archive, "a"));
    let (hash, release) = view.split_once('-').unwrap_or((view, "0"));
    !hash.is_empty()
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && release.parse::<u16>().is_ok()
        && !source_set.is_empty()
        && source_set
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The exact archive view a symbol or library document names.
pub fn archive_index(db: &dyn Db, archive: &str) -> Option<u32> {
    u32::try_from(archive_hexes(db).iter().position(|name| name == archive)?).ok()
}

/// The class view of an open library document.
pub fn document_view<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
) -> Option<vlie_declaration_index::ClassViewKey<'db>> {
    vlie_declaration_index::ClassViewKey::of_archive(db, archive_index(db, &document.archive)?)
}

/// The type `package` and `class_path` name in the `jar_index`-th archive,
/// when that archive holds it.
pub fn type_in_archive<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    class_path: &[SmolStr],
) -> Option<TypeId<'db>> {
    let classpath = db.classpath()?;
    let entry = classpath.jars(db).get(jar_index as usize)?;
    let index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let simple = class_path.join("$");
    let binary = if package.is_empty() {
        simple
    } else {
        format!("{package}.{simple}")
    };
    index.class_path_for(&binary)?;
    let fqn = FqName::new(SmolStr::new(package), class_path.into());
    Some(TypeId::new(db, DeclOrigin::Bytecode, fqn))
}

/// The qualified name of a source alias, from the declaring file and owner.
pub fn source_alias_name<'db>(
    db: &'db dyn Db,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
) -> Option<String> {
    let (file, alias) = vlie_declarations_kotlin::source_alias_item(db, loc)?;
    let qualify = |owner: &str, name: &str| {
        if owner.is_empty() {
            name.to_owned()
        } else {
            format!("{owner}.{name}")
        }
    };
    let owner = match loc {
        vlie_declaration_index::TypeAliasLoc::Member { owner, .. } => {
            let fqn = owner.fqn(db);
            qualify(&fqn.package, &fqn.class_path.join("."))
        }
        _ => vlie_item_tree::queries::file_header(db, db.lookup_file(file)?)
            .package
            .as_ref()
            .map(|package| {
                package
                    .segments()
                    .iter()
                    .map(vlie_item_tree::Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default(),
    };
    Some(qualify(&owner, alias.name.as_str()))
}
