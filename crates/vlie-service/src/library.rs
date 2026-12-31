// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library content (ADR-0448, SPC-0280): the read-only text a location in a
//! library or JDK class opens.
//!
//! The text is the class's source when a source archive sits beside its
//! binary archive, and else a stub rendered from its bytecode, with the
//! signatures and no bodies, in the class's own language. Both are located
//! the same way: the text is parsed, its item tree extracted, and a symbol's
//! position is its declaration's node in that tree, so a rendered stub's
//! positions are those of the text a client shows.

pub(crate) use vlie_analysis::symbol::class_stub;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::MemberItem;
use vlie_hir::DefKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_stubs::{ClassStub, MemberKind, MemberStub};

mod docs;
mod facade;
mod matching;
mod parameters;
mod positions;
mod render;
mod search;
mod sources;
pub(crate) use docs::{library_documentation, set_memo_capacity};
use matching::Declarations;
pub(crate) use parameters::{set_parameter_memo_capacity, source_parameter_names};
pub(crate) use positions::declaration_symbols;
pub use positions::library_symbol_at;
use render::{render_java, render_kotlin};
pub(crate) use search::source_archives;
use sources::{SourceClass, Sources, attached_sources};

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
    /// could leave that directory. The binary name comes from the class
    /// files of a classpath archive, which can spell any name, so a copy is
    /// written only at a path whose every segment is a name, the same check
    /// a `vlie-lib` path from a client passes.
    pub fn relative_path(&self) -> Option<PathBuf> {
        let path = self.path();
        parse_document_path(&path)?;
        Some(PathBuf::from(path))
    }
}

/// The path of the document of the class `binary_name`, in internal form, in
/// the archive view `archive`, whose text is of `language`.
fn document_path(archive: &str, binary_name: &str, language: Language) -> String {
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
    vlie_common::user_cache_dir().join("library")
}

/// The document path of the extracted copy at `path`, or `None` when
/// `path` isn't under `root`.
pub fn extracted_document_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let segments: Vec<&str> = relative
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<_>>()?;
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// The archive view and dotted binary name a document path names, or `None`
/// for a path [`LibraryDocument::path`] can't have written. The path comes
/// from a client, so every segment must be a name: no empty segment, no `.`
/// or `..`, and an archive name [`document_archive`] can have written.
fn parse_document_path(path: &str) -> Option<(&str, String)> {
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

/// The document a `vlie-lib` path names: the class whose binary name the
/// path spells, in the classpath archive view the path starts with.
pub fn library_document_at(db: &dyn Db, path: &str) -> Option<Arc<LibraryDocument>> {
    let (archive, binary_name) = parse_document_path(path)?;
    library_document(db, archive_index(db, archive)?, &binary_name)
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
    /// The declaration's identity, so a client's later request can name it
    /// again without a workspace file to find it in (ADR-0455).
    pub symbol: Option<crate::symbol::SymbolId>,
}

/// The location of a library declaration in the copy the reader selects.
pub fn library_location_in<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<LibraryLocation> {
    location_in(db, symbol, |owner| vlie_def::class_copy_in(db, view, owner))
}

fn document_destination(
    db: &dyn Db,
    document: &LibraryDocument,
    symbol: &DefKind<'_>,
) -> Option<crate::Destination> {
    let archive = archive_index(db, &document.archive)?;
    location_in(db, symbol, |owner| {
        let copies = vlie_def::class_copies(db, owner);
        copies
            .iter()
            .find(|c| c.jar_index == archive)
            .or_else(|| copies.first())
            .cloned()
    })
    .map(crate::Destination::Library)
    .or_else(|| crate::navigation::def_target(db, symbol).map(crate::Destination::Workspace))
}

fn location_in<'db>(
    db: &'db dyn Db,
    symbol: &DefKind<'db>,
    select: impl FnOnce(TypeId<'db>) -> Option<vlie_def::ClassCopy>,
) -> Option<LibraryLocation> {
    if let DefKind::TypeAlias(vlie_def::TypeAliasLoc::Library { facade, index }) = symbol {
        let copy = select(*facade)?;
        let (document, parsed, stub) = document_of(db, *facade, &copy)?;
        let (full_range, focus_range) = if facade::is_facade(&stub) {
            facade::locate(&parsed, &stub, facade::Declared::TypeAlias(*index as usize))?
        } else {
            let alias = stub
                .kotlin_info
                .as_ref()?
                .type_aliases
                .get(*index as usize)?;
            let class = vlie_def::class_item_for_fqn(&parsed.tree, &facade.fqn(db))?;
            let ast_id = class.members.iter().find_map(|member| match member {
                MemberItem::TypeAlias(written) if written.name.as_str() == alias.name => {
                    Some(written.ast_id)
                }
                _ => None,
            })?;
            parsed.ranges(ast_id)?
        };
        return Some(LibraryLocation {
            document,
            full_range,
            focus_range,
            symbol: crate::symbol::SymbolId::of_in(
                db,
                vlie_def::ClassViewKey::of_archive(db, copy.jar_index)?,
                symbol,
            ),
        });
    }
    let (owner, member) = match symbol {
        DefKind::Type(tid) => (*tid, None),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => (m.owner, Some(m.index as usize)),
        _ => return None,
    };
    let copy = select(owner)?;
    let (document, parsed, stub) = document_of(db, owner, &copy)?;
    let (full_range, focus_range) = if facade::is_facade(&stub) {
        facade::locate(&parsed, &stub, facade::Declared::Member(member?))?
    } else {
        let wanted = member.and_then(|index| stub.members.get(index));
        locate(&parsed, &owner.fqn(db), wanted)?
    };
    Some(LibraryLocation {
        document,
        full_range,
        focus_range,
        symbol: Some(crate::symbol::SymbolId::of_in(
            db,
            vlie_def::ClassViewKey::of_archive(db, copy.jar_index)?,
            symbol,
        )?),
    })
}

/// The document that declares the class `owner` in the archive that holds
/// `copy`, parsed, and the stub of that copy. The document is the top-level class's,
/// which holds its nested ones.
fn document_of(
    db: &dyn Db,
    owner: TypeId<'_>,
    copy: &vlie_def::ClassCopy,
) -> Option<(Arc<LibraryDocument>, Rc<Parsed>, Arc<ClassStub>)> {
    let top = top_level_name(&owner.fqn(db))?;
    let (document, parsed) = open_document(db, copy.jar_index, &top)?;
    let stub = class_stub(db, copy.jar_index, &copy.class_path)?;
    let parsed = parsed.unwrap_or_else(|| Rc::new(Parsed::of(&document)));
    Some((Arc::new(document), parsed, stub))
}

/// The dotted binary name of the top-level class that is or holds `fqn`.
fn top_level_name(fqn: &FqName) -> Option<String> {
    let top = fqn.class_path.first()?;
    Some(if fqn.package.is_empty() {
        top.to_string()
    } else {
        format!("{}.{top}", fqn.package)
    })
}

/// The document of the top-level class `binary_name`, dotted as
/// `java.util.Map`, in the classpath's `jar_index`-th archive.
///
/// The class is found by its binary name, because the entry path an archive
/// stores it under depends on the archive's form: `java/util/Map.class` in a
/// jar, `/java.base/java/util/Map.class` in a runtime image, and
/// `MNOP/java.base/java/util/Map.sig` in `ct.sym`, where a nested class can
/// carry other release letters than its top-level class.
pub fn library_document(
    db: &dyn Db,
    jar_index: u32,
    binary_name: &str,
) -> Option<Arc<LibraryDocument>> {
    open_document(db, jar_index, binary_name).map(|(document, _)| Arc::new(document))
}

/// [`library_document`], with its parsed form when finding it took one.
fn open_document(
    db: &dyn Db,
    jar_index: u32,
    binary_name: &str,
) -> Option<(LibraryDocument, Option<Rc<Parsed>>)> {
    let classpath = db.classpath()?;
    let entry = classpath.jars(db).get(jar_index as usize)?;
    let index = vlie_stubs::jar_class_index(db, entry.jar_id(db));
    let class_path = index.class_path_for(binary_name)?;
    let stub = class_stub(db, jar_index, &SmolStr::new(class_path))?;
    if let Some((document, parsed)) = source_document(db, entry, class_path, binary_name, &stub) {
        return Some((document, Some(parsed)));
    }
    let language = if stub.kotlin_info.is_some() {
        Language::Kotlin
    } else {
        Language::Java
    };
    let nested = nested_classes(db, jar_index, &index, binary_name, language);
    let text = if language == Language::Kotlin {
        render_kotlin(&stub, &nested)
    } else {
        render_java(&stub, &nested)
    };
    let document = LibraryDocument {
        archive: document_archive(entry),
        binary_name: binary_name.replace('.', "/"),
        language,
        text: text.into(),
        from_source: false,
    };
    Some((document, None))
}

/// The document of the top-level class `binary_name`, dotted, whose stub is
/// `stub`, and its parsed form, when the source archive of `entry` has a file
/// that declares the class.
fn source_document(
    db: &dyn Db,
    entry: &vlie_salsa::JarEntry,
    class_path: &str,
    binary_name: &str,
    stub: &ClassStub,
) -> Option<(LibraryDocument, Rc<Parsed>)> {
    let (archive, layout) = attached_sources(entry)?;
    let class = SourceClass::new(entry, layout, class_path, binary_name, stub);
    let source = Sources::open(&archive)?.shown(db, &class)?;
    let document = LibraryDocument {
        archive: document_archive(entry),
        binary_name: binary_name.replace('.', "/"),
        language: source.language(),
        text: source.text().clone(),
        from_source: true,
    };
    Some((document, source.parsed().clone()))
}

/// How deep in its top-level class a rendered document shows a class, which
/// bounds the text and the tree a crafted archive can ask for.
const MAX_NESTING: usize = 64;

/// The member classes of the class `binary_name`, each with its depth in it,
/// in binary-name order and so after the class around it. A class whose name
/// or that of a class around it `language` can't write, as an anonymous or
/// local class's, which starts with a digit, is left out.
fn nested_classes(
    db: &dyn Db,
    jar_index: u32,
    index: &vlie_stubs::JarClassIndex,
    binary_name: &str,
    language: Language,
) -> Vec<(usize, Arc<ClassStub>)> {
    let prefix = format!("{binary_name}$");
    let mut nested: Vec<(Vec<&str>, &str)> = index
        .iter()
        .filter_map(|(name, entry)| {
            db.unwind_if_revision_cancelled();
            let path: Vec<&str> = name.strip_prefix(&prefix)?.split('$').collect();
            let named = path.len() <= MAX_NESTING
                && path.iter().all(|name| {
                    !name.starts_with(|c: char| c.is_ascii_digit())
                        && render::written_name(name, language).is_some()
                });
            named.then_some((path, entry.path()))
        })
        .collect();
    nested.sort_unstable();
    // The classes around the last one shown, outermost first.
    let mut around: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for (path, class_path) in &nested {
        db.unwind_if_revision_cancelled();
        let shared = around.iter().zip(path).take_while(|(a, b)| a == b).count();
        around.truncate(shared);
        if around.len() + 1 != path.len() {
            continue;
        }
        if let Some(stub) = class_stub(db, jar_index, &SmolStr::new(*class_path))
            && !render::is_enum_entry(&stub)
        {
            around.extend(path.last());
            out.push((path.len(), stub));
        }
    }
    out
}

/// The ranges of the declaration of `fqn`, or of `member` in it, in the
/// document's text.
fn locate(
    parsed: &Parsed,
    fqn: &FqName,
    member: Option<&MemberStub>,
) -> Option<(TextRange, TextRange)> {
    let class = vlie_def::class_item_for_fqn(&parsed.tree, fqn)?;
    let ast_id = match member {
        None => class.ast_id,
        Some(member) => Declarations::of_class(class, parsed.from_source, parsed.language)
            .of(member)?
            .ast_id(),
    };
    parsed.ranges(ast_id)
}

/// A library document parsed: its syntax tree, its item tree and its
/// declaration nodes, which both a symbol's position and the symbol at a
/// position are read from.
struct Parsed {
    root: SyntaxNode,
    tree: vlie_def::ItemTree,
    nodes: Vec<SyntaxNode>,
    from_source: bool,
    language: Language,
}

impl Parsed {
    fn of(document: &LibraryDocument) -> Self {
        let (tree, root) = crate::document::library_declarations(document);
        let nodes = vlie_def::declaration_nodes(&root, document.language);
        Parsed {
            root,
            tree,
            nodes,
            from_source: document.from_source,
            language: document.language,
        }
    }

    /// The range of the declaration `ast_id` and of its name.
    fn ranges(&self, ast_id: vlie_def::FileAstId) -> Option<(TextRange, TextRange)> {
        let node = self.nodes.get(ast_id.0 as usize)?;
        let focus = self
            .name(ast_id)
            .map_or(node.text_range(), |name| name.text_range());
        Some((crate::structure::declaration_range(node), focus))
    }

    /// The name of the declaration `ast_id`: its own where a Java
    /// declaration names several fields.
    fn name(&self, ast_id: vlie_def::FileAstId) -> Option<SyntaxToken> {
        let index = ast_id.0 as usize;
        let node = self.nodes.get(index)?;
        let declarator = crate::navigation::field_declarator(node, &self.nodes, index);
        crate::navigation::header_name(declarator.as_ref().unwrap_or(node))
    }

    fn package(&self) -> SmolStr {
        match &self.tree.package {
            Some(package) => package
                .segments()
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(".")
                .into(),
            None => SmolStr::default(),
        }
    }
}

/// The name a `SymbolId` gives an exact classpath archive view.
pub(crate) fn archive_hex(db: &dyn Db, jar_index: u32) -> Option<SmolStr> {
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

/// Append `.<source set>` to the name of `entry` when it is a source set of
/// a composite metadata archive. A source set is a Kotlin identifier, so
/// the name holds no `.` before it.
fn push_source_set(name: &mut String, entry: &vlie_salsa::JarEntry) {
    if let Some(source_set) = &entry.source_set {
        name.push('.');
        name.push_str(source_set);
    }
}

/// The view of `entry` a document names: its content hash in hex, then
/// `-<release>` for a view read at a release and `.<source set>` for a
/// source set of a composite metadata archive.
fn document_archive(entry: &vlie_salsa::JarEntry) -> String {
    let mut name = hex(&entry.hash);
    if let Some(release) = entry.release {
        name.push('-');
        name.push_str(&release.to_string());
    }
    push_source_set(&mut name, entry);
    name
}

/// Whether `archive` is a name [`document_archive`] can have written: a
/// hash of hex digits, an optional `-<release>` and an optional
/// `.<source set>` of identifier characters.
fn valid_archive_name(archive: &str) -> bool {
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
pub(crate) fn archive_index(db: &dyn Db, archive: &str) -> Option<u32> {
    u32::try_from(archive_hexes(db).iter().position(|name| name == archive)?).ok()
}

/// The class view of an open library document.
pub fn document_view<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
) -> Option<vlie_def::ClassViewKey<'db>> {
    vlie_def::ClassViewKey::of_archive(db, archive_index(db, &document.archive)?)
}

/// The type `package` and `class_path` name in the `jar_index`-th archive,
/// when that archive holds it: the class's one identity, whichever archive
/// shows it (ADR-0571).
pub(crate) fn type_in_archive<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    class_path: &[SmolStr],
) -> Option<TypeId<'db>> {
    let classpath = db.classpath()?;
    let entry = classpath.jars(db).get(jar_index as usize)?;
    let index = vlie_stubs::jar_class_index(db, entry.jar_id(db));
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

/// Where the name at `offset` in a library document leads.
pub fn library_definition(
    db: &dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Vec<crate::Destination> {
    library_symbol_at(db, document, offset)
        .and_then(|(symbol, _)| document_destination(db, document, &symbol))
        .into_iter()
        .collect()
}

/// Workspace implementations of the declaration in a library document.
pub fn library_implementations(
    db: &dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Vec<crate::Destination> {
    let Some(((symbol, _), view)) =
        library_symbol_at(db, document, offset).zip(document_view(db, document))
    else {
        return Vec::new();
    };
    crate::implementation::implementations(db, view, &symbol)
        .into_iter()
        .map(crate::Destination::Workspace)
        .collect()
}

/// The declaration of the type of the name at `offset` in a library
/// document (REQ-8607): a type is its own, and a field's, property's or
/// method's is the class its signature names.
pub fn library_type_definition(
    db: &dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Vec<crate::Destination> {
    let tid = match library_symbol_at(db, document, offset) {
        Some((DefKind::Type(tid), _)) => tid,
        Some((DefKind::Field(m) | DefKind::Property(m) | DefKind::Function(m), _)) => {
            let Some(archive) = archive_index(db, &document.archive) else {
                return Vec::new();
            };
            let copies = vlie_def::class_copies(db, m.owner);
            let Some(copy) = copies.iter().find(|copy| copy.jar_index == archive) else {
                return Vec::new();
            };
            let Some(tid) = crate::implementation::declared_type(db, m, || {
                vlie_def::class_copy_decl_of(db, m.owner, copy)
            }) else {
                return Vec::new();
            };
            tid
        }
        _ => return Vec::new(),
    };
    document_destination(db, document, &DefKind::Type(tid))
        .into_iter()
        .collect()
}

/// The hover for the name at `offset` in a library document, as the same
/// symbol shows anywhere else.
pub fn library_hover(
    db: &dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Option<crate::HoverResult> {
    let (symbol, range) = library_symbol_at(db, document, offset)?;
    crate::hover::declaration_hover(
        db,
        document_view(db, document)?,
        &symbol,
        document.language,
        range,
        None,
    )
}

/// The stub of the class `owner` in the `jar_index`-th archive.
fn stub_of(db: &dyn Db, jar_index: u32, owner: TypeId<'_>) -> Option<Arc<ClassStub>> {
    let copies = vlie_def::class_copies(db, owner);
    let copy = copies.iter().find(|copy| copy.jar_index == jar_index)?;
    class_stub(db, jar_index, &copy.class_path)
}

/// The symbol of the member `id`, whose stub is `member`.
fn symbol_of<'db>(id: vlie_hir::MemberId<'db>, member: &MemberStub) -> DefKind<'db> {
    match member.kind {
        MemberKind::Method { .. } => DefKind::Function(id),
        MemberKind::Constructor { .. } => DefKind::Constructor(id),
        MemberKind::Field { .. } | MemberKind::EnumConstant => DefKind::Field(id),
        MemberKind::Property { .. } => DefKind::Property(id),
    }
}

#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod name_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;
