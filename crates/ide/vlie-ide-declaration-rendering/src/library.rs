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

pub use vlie_ide_symbol_queries::archive::{
    LibraryDocument, LibraryLocation, archive_hex, archive_index, class_stub, document_archive,
    document_path, document_view, extracted_document_path, extracted_root, parse_document_path,
    type_in_archive, valid_archive_name,
};

use std::rc::Rc;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_item_tree::MemberItem;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, FqName, TypeId};

mod docs;
pub mod facade;
mod matching;
pub mod parameters;
mod positions;
pub mod render;
mod search;
pub mod sources;
pub use docs::{library_documentation, set_memo_capacity};
use matching::Declarations;
pub use parameters::{set_parameter_memo_capacity, source_parameter_names};
pub use positions::{declaration_symbols, library_symbol_at};
use render::{render_java, render_kotlin};
pub use search::source_archives;
use sources::SourceClass;
pub use sources::{
    LibrarySourceReader, SourceArchive, SourceLayout, Sources, ZipLibrarySourceReader,
    attached_sources_with_reader,
};

/// The reader for the classpath's attached source view, defaulting to ZIP
/// files on disk when the host installs no other reader.
///
/// Tracked source queries depend on the classpath's reader handle so changing
/// a host's source view invalidates memoized documentation and parameters.
pub fn source_reader(db: &dyn Db) -> &dyn LibrarySourceReader {
    db.classpath()
        .and_then(|classpath| classpath.library_sources(db).as_ref())
        .map_or(
            &ZipLibrarySourceReader as &dyn LibrarySourceReader,
            vlie_salsa::LibrarySources::reader,
        )
}

/// The document a `vlie-lib` path names: the class whose binary name the
/// path spells, in the classpath archive view the path starts with.
pub fn library_document_at(db: &dyn Db, path: &str) -> Option<Arc<LibraryDocument>> {
    let (archive, binary_name) = parse_document_path(path)?;
    library_document(db, archive_index(db, archive)?, &binary_name)
}

/// The location of a library declaration in the copy the reader selects.
pub fn library_location_in<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<LibraryLocation> {
    location_in(db, symbol, |owner| {
        vlie_declaration_index::class_copy_in(db, view, owner)
    })
}

fn document_destination(
    db: &dyn Db,
    document: &LibraryDocument,
    symbol: &DefKind<'_>,
) -> Option<crate::Destination> {
    let archive = archive_index(db, &document.archive)?;
    location_in(db, symbol, |owner| {
        let copies = vlie_declaration_index::class_copies(db, owner);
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
    select: impl FnOnce(TypeId<'db>) -> Option<vlie_declaration_index::ClassCopy>,
) -> Option<LibraryLocation> {
    if let DefKind::TypeAlias(vlie_declaration_index::TypeAliasLoc::Library { facade, index }) =
        symbol
    {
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
            let class = vlie_declaration_index::class_item_for_fqn(&parsed.tree, &facade.fqn(db))?;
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
                vlie_declaration_index::ClassViewKey::of_archive(db, copy.jar_index)?,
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
            vlie_declaration_index::ClassViewKey::of_archive(db, copy.jar_index)?,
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
    copy: &vlie_declaration_index::ClassCopy,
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
    let index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let class_path = index.class_path_for(binary_name)?;
    let stub = class_stub(db, jar_index, &SmolStr::new(class_path))?;
    if let Some((document, parsed)) =
        source_document(db, entry, class_path, binary_name, &stub, source_reader(db))
    {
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
/// that declares the class. `reader` supplies access to the source archive.
pub fn source_document(
    db: &dyn Db,
    entry: &vlie_salsa::JarEntry,
    class_path: &str,
    binary_name: &str,
    stub: &ClassStub,
    reader: &dyn LibrarySourceReader,
) -> Option<(LibraryDocument, Rc<Parsed>)> {
    let (archive, layout) = attached_sources_with_reader(entry, reader)?;
    let class = SourceClass::new(entry, layout, class_path, binary_name, stub);
    let source = Sources::open_with(&archive, reader)?.shown(db, &class)?;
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
pub fn nested_classes(
    db: &dyn Db,
    jar_index: u32,
    index: &vlie_binary_archives::JarClassIndex,
    binary_name: &str,
    language: Language,
) -> Vec<(usize, Arc<ClassStub>)> {
    let Some(entry) = db
        .classpath()
        .and_then(|cp| cp.jars(db).get(jar_index as usize))
    else {
        return Vec::new();
    };
    let Some(root) = vlie_library_index::archive_class_name(db, entry.jar_id(db), binary_name)
    else {
        return Vec::new();
    };
    let prefix = format!("{}$", binary_name);
    let source_prefix = format!("{}.", root.fqn);
    let mut nested = Vec::new();
    for (name, class) in index.iter() {
        db.unwind_if_revision_cancelled();
        if !name.starts_with(&prefix) {
            continue;
        }
        let Some(written) = vlie_library_index::archive_class_name(db, entry.jar_id(db), name)
        else {
            continue;
        };
        let Some(path) = written.fqn.strip_prefix(&source_prefix) else {
            continue;
        };
        let path: Vec<SmolStr> = path.split('.').map(SmolStr::new).collect();
        if path.len() <= MAX_NESTING
            && path
                .iter()
                .all(|name| render::written_name(name, language).is_some())
        {
            nested.push((path, class.path()));
        }
    }
    nested.sort_unstable();
    let mut around: Vec<SmolStr> = Vec::new();
    let mut out = Vec::new();
    for (path, class_path) in nested {
        db.unwind_if_revision_cancelled();
        let shared = around.iter().zip(&path).take_while(|(a, b)| a == b).count();
        around.truncate(shared);
        if around.len() + 1 != path.len() {
            continue;
        }
        if let Some(stub) = class_stub(db, jar_index, &SmolStr::new(class_path))
            && !render::is_enum_entry(&stub)
        {
            around.extend(path.last().cloned());
            out.push((path.len(), stub));
        }
    }
    out
}

/// The ranges of the declaration of `fqn`, or of `member` in it, in the
/// document's text.
pub fn locate(
    parsed: &Parsed,
    fqn: &FqName,
    member: Option<&MemberStub>,
) -> Option<(TextRange, TextRange)> {
    let class = vlie_declaration_index::class_item_for_fqn(parsed.tree(), fqn)?;
    let ast_id = match member {
        None => class.ast_id,
        Some(member) => Declarations::of_class(
            class,
            parsed.from_source,
            parsed.language,
            (!parsed.from_source).then(|| parsed.package()),
        )
        .of(member)?
        .ast_id(),
    };
    parsed.ranges(ast_id)
}

/// A library document parsed: its syntax tree, its item tree and its
/// declaration nodes, which both a symbol's position and the symbol at a
/// position are read from.
pub struct Parsed {
    root: SyntaxNode,
    tree: vlie_item_tree::ItemTree,
    nodes: Vec<SyntaxNode>,
    from_source: bool,
    language: Language,
}

impl Parsed {
    pub fn of(document: &LibraryDocument) -> Self {
        let (tree, root) = crate::document::library_declarations(document);
        let nodes = vlie_item_tree::declaration_nodes(&root, document.language);
        Parsed {
            root,
            tree,
            nodes,
            from_source: document.from_source,
            language: document.language,
        }
    }

    /// The item tree of this parsed library document.
    pub fn tree(&self) -> &vlie_item_tree::ItemTree {
        &self.tree
    }

    /// The range of the declaration `ast_id` and of its name.
    fn ranges(&self, ast_id: vlie_item_tree::FileAstId) -> Option<(TextRange, TextRange)> {
        let node = self.nodes.get(ast_id.0 as usize)?;
        let focus = self
            .name(ast_id)
            .map_or(node.text_range(), |name| name.text_range());
        Some((crate::structure::declaration_range(node), focus))
    }

    /// The name of the declaration `ast_id`: its own where a Java
    /// declaration names several fields.
    fn name(&self, ast_id: vlie_item_tree::FileAstId) -> Option<SyntaxToken> {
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
            let copies = vlie_declaration_index::class_copies(db, m.owner);
            let Some(copy) = copies.iter().find(|copy| copy.jar_index == archive) else {
                return Vec::new();
            };
            let Some(tid) = crate::implementation::declared_type(db, m, || {
                vlie_declaration_index::class_copy_decl_of(db, m.owner, copy)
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
    let copies = vlie_declaration_index::class_copies(db, owner);
    let copy = copies.iter().find(|copy| copy.jar_index == jar_index)?;
    class_stub(db, jar_index, &copy.class_path)
}

/// The symbol of the member `id`, whose stub is `member`.
fn symbol_of<'db>(id: vlie_hir_queries::MemberId<'db>, member: &MemberStub) -> DefKind<'db> {
    match member.kind {
        MemberKind::Method { .. } => DefKind::Function(id),
        MemberKind::Constructor { .. } => DefKind::Constructor(id),
        MemberKind::Field { .. } | MemberKind::EnumConstant => DefKind::Field(id),
        MemberKind::Property { .. } => DefKind::Property(id),
    }
}

/// Where `kind` is declared: its source declaration, or else its
/// declaration in the document of the library class's copy the compilation
/// of `from`, the requesting file, reads (ADR-0571).
pub fn destination(
    db: &dyn Db,
    from: Option<vlie_salsa::FileId>,
    kind: &DefKind<'_>,
) -> Option<crate::Destination> {
    let view = from.map_or(ClassViewKey::POOL, |file| {
        ClassViewKey::of_file(db, file).declared()
    });
    destination_in(db, view, kind)
}

/// The destination of a symbol in the view that supplied its member index.
pub fn destination_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kind: &DefKind<'db>,
) -> Option<crate::Destination> {
    let found = crate::navigation::def_target(db, kind)
        .map(crate::Destination::Workspace)
        .or_else(|| library_location_in(db, view, kind).map(crate::Destination::Library));
    match (found, kind) {
        (None, DefKind::Constructor(member)) => {
            destination_in(db, view, &DefKind::Type(member.owner))
        }
        (found, _) => found,
    }
}
