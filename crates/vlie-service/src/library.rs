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

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::MemberItem;
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_stubs::{ClassStub, MemberKind, MemberStub};

mod docs;
mod facade;
mod render;
mod sources;
pub(crate) use docs::{library_documentation, set_memo_capacity};
use render::{render_java, render_kotlin};
use sources::Sources;
pub(crate) use sources::{SourceLayout, attached_sources};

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
        let extension = if self.language == Language::Kotlin {
            "kt"
        } else {
            "java"
        };
        format!("{}/{}.{extension}", self.archive, self.binary_name)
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
pub(crate) fn parse_document_path(path: &str) -> Option<(&str, String)> {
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
        let (document, stub) = document_of(db, *facade, &copy)?;
        let (full_range, focus_range) = if facade::is_facade(&stub) {
            facade::locate(
                &document,
                &stub,
                facade::Declared::TypeAlias(*index as usize),
            )?
        } else {
            let alias = stub
                .kotlin_info
                .as_ref()?
                .type_aliases
                .get(*index as usize)?;
            let parsed = Parsed::of(&document);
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
    let (document, stub) = document_of(db, owner, &copy)?;
    let (full_range, focus_range) = if facade::is_facade(&stub) {
        facade::locate(&document, &stub, facade::Declared::Member(member?))?
    } else {
        let wanted = member.and_then(|index| stub.members.get(index));
        locate(&document, &owner.fqn(db), wanted)?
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
/// `copy`, and the stub of that copy. The document is the top-level class's,
/// which holds its nested ones.
fn document_of(
    db: &dyn Db,
    owner: TypeId<'_>,
    copy: &vlie_def::ClassCopy,
) -> Option<(Arc<LibraryDocument>, Arc<ClassStub>)> {
    let fqn = owner.fqn(db);
    let top = fqn.class_path.first()?;
    let top = if fqn.package.is_empty() {
        top.to_string()
    } else {
        format!("{}.{top}", fqn.package)
    };
    let document = library_document(db, copy.jar_index, &top)?;
    let stub = class_stub(db, copy.jar_index, &copy.class_path)?;
    Some((document, stub))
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
    let classpath = db.classpath()?;
    let entry = classpath.jars(db).get(jar_index as usize)?;
    let index = vlie_stubs::jar_class_index(db, entry.jar_id(db));
    let class_path = index.class_path_for(binary_name)?;
    let stub = class_stub(db, jar_index, &SmolStr::new(class_path))?;
    if let Some(document) = source_document(entry, class_path, binary_name, &stub) {
        return Some(document);
    }
    let nested: Vec<Arc<ClassStub>> = nested_classes(db, jar_index, &index, binary_name);
    let binary_name = binary_name.replace('.', "/");
    let kotlin = stub.kotlin_info.is_some();
    let text = if kotlin {
        render_kotlin(&stub, &nested)
    } else {
        render_java(&stub, &nested)
    };
    Some(Arc::new(LibraryDocument {
        archive: document_archive(entry),
        binary_name,
        language: if kotlin {
            Language::Kotlin
        } else {
            Language::Java
        },
        text: text.into(),
        from_source: false,
    }))
}

/// The document of the top-level class `binary_name`, dotted, whose stub is
/// `stub`, when the archive `entry` has the class's source, read from its
/// source archive.
fn source_document(
    entry: &vlie_salsa::JarEntry,
    class_path: &str,
    binary_name: &str,
    stub: &ClassStub,
) -> Option<Arc<LibraryDocument>> {
    let internal = binary_name.replace('.', "/");
    let archive = document_archive(entry);
    let document = |(text, language): (String, Language)| LibraryDocument {
        archive: archive.clone(),
        binary_name: internal.clone(),
        language,
        text: text.into(),
        from_source: true,
    };
    let declares = |document: &LibraryDocument| {
        let parsed = Parsed::of(document);
        let (package, class) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
        parsed.package() == package
            && if facade::is_facade(stub) {
                facade::is_declared_in(document, &parsed.tree, stub)
            } else {
                let class = FqName::new(package.into(), [SmolStr::new(class)].into());
                vlie_def::class_item_for_fqn(&parsed.tree, &class).is_some()
            }
    };
    let mut sources = Sources::open(entry, class_path)?;
    let by_class = sources.of_class(&internal).map(document);
    by_class
        .or_else(|| {
            let mut named = sources.of_file(&internal, stub.source_file.as_deref()?);
            named.find_map(|source| Some(document(source)).filter(|d| declares(d)))
        })
        .map(Arc::new)
}

/// The stub of the class file at `class_path` in the `jar_index`-th archive.
pub(crate) fn class_stub(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<Arc<ClassStub>> {
    let classpath = db.classpath()?;
    let jar_id = classpath.jars(db).get(jar_index as usize)?.jar_id(db);
    let interned = vlie_salsa::InternedPath::new(db, class_path.clone());
    vlie_stubs::lookup_class_stub(db, jar_id, interned)
}

/// The stubs of the member classes nested directly in the class
/// `binary_name`, in binary-name order, skipping anonymous and local
/// classes, whose names start with a digit.
fn nested_classes(
    db: &dyn Db,
    jar_index: u32,
    index: &vlie_stubs::JarClassIndex,
    binary_name: &str,
) -> Vec<Arc<ClassStub>> {
    let prefix = format!("{binary_name}$");
    let mut nested: Vec<(&str, &str)> = index
        .iter()
        .filter(|(name, _)| {
            name.strip_prefix(&prefix).is_some_and(|simple| {
                !simple.contains('$') && !simple.starts_with(|c: char| c.is_ascii_digit())
            })
        })
        .map(|(name, entry)| (name.as_str(), entry.path()))
        .collect();
    nested.sort_unstable();
    nested
        .iter()
        .filter_map(|(_, path)| class_stub(db, jar_index, &SmolStr::new(*path)))
        .collect()
}

/// The parameter names a source archive gives each member of a class, by
/// the member's index in the class's stub.
pub(crate) type MemberParameterNames = Arc<[Option<Arc<[SmolStr]>>]>;

/// The parameter names of each member of the library class at `class_path`
/// in the `jar_index`-th archive, by member index, that the class's source
/// archive gives; `None` for a member the archive has no matching
/// declaration of, and for every member when the class has no source.
pub(crate) fn source_parameter_names(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<MemberParameterNames> {
    let classpath = db.classpath()?;
    let jar = classpath.jars(db).get(jar_index as usize)?.jar_id(db);
    let class_path = vlie_salsa::InternedPath::new(db, class_path.clone());
    Some(source_parameters(db, jar, class_path))
}

/// [`source_parameter_names`], memoized per class so a completion over a
/// class's methods reads and parses its source once.
#[salsa::tracked(lru = 512, returns(clone))]
fn source_parameters<'db>(
    db: &'db dyn Db,
    jar: vlie_salsa::JarId<'db>,
    class_path: vlie_salsa::InternedPath<'db>,
) -> MemberParameterNames {
    let none: MemberParameterNames = Arc::from([]);
    let Some(classpath) = db.classpath() else {
        return none;
    };
    let Some(jar_index) = classpath
        .jars(db)
        .iter()
        .position(|entry| entry.jar_id(db) == jar)
    else {
        return none;
    };
    let class_path = class_path.path(db);
    let Some(stub) = class_stub(db, jar_index as u32, &class_path) else {
        return none;
    };
    let (package, classes) = match stub.fqn.rsplit_once('.') {
        Some((package, classes)) => (package, classes),
        None => ("", stub.fqn.as_str()),
    };
    let classes: Box<[SmolStr]> = classes.split('$').map(SmolStr::new).collect();
    let top = if package.is_empty() {
        classes[0].to_string()
    } else {
        format!("{package}.{}", classes[0])
    };
    let Some(entry) = classpath.jars(db).get(jar_index) else {
        return none;
    };
    let index = vlie_stubs::jar_class_index(db, entry.jar_id(db));
    let Some(top_path) = index.class_path_for(&top) else {
        return none;
    };
    let document = class_stub(db, jar_index as u32, &SmolStr::new(top_path))
        .and_then(|stub| source_document(entry, top_path, &top, &stub));
    let Some(document) = document else {
        return none;
    };
    let parsed = Parsed::of(&document);
    let Some(class) =
        vlie_def::class_item_for_fqn(&parsed.tree, &FqName::new(package.into(), classes))
    else {
        return none;
    };
    stub.members
        .iter()
        .map(|member| matching_parameter_names(class, member, document.language))
        .collect()
}

/// The parameter names of the declaration in `class` that `member` is the
/// compiled form of: the one of its name and arity, and where several share
/// both, the one whose parameter types match `member`'s by simple name.
fn matching_parameter_names(
    class: &vlie_def::ClassItem,
    member: &MemberStub,
    language: Language,
) -> Option<Arc<[SmolStr]>> {
    let id = docs::member_id(&class.members, &class.type_params, member, None, language)?;
    let params = class.members.iter().find_map(|item| match item {
        MemberItem::Method(f) if f.ast_id == id => Some(&*f.params),
        MemberItem::Constructor(c) if c.ast_id == id => Some(&*c.params),
        _ => None,
    })?;
    Some(
        params
            .iter()
            .map(|p| SmolStr::new(p.name.as_str()))
            .collect(),
    )
}

type Callable<'a> = (
    vlie_def::FileAstId,
    &'a [vlie_def::ParamItem],
    &'a [vlie_def::TypeParam],
);

fn matching_callable<'a>(
    items: &'a [MemberItem],
    class_params: &[vlie_def::TypeParam],
    member: &MemberStub,
    rendered: Option<Language>,
    language: Language,
) -> Option<Callable<'a>> {
    let arity = member.signature.param_types.len();
    let mut candidates = items.iter().filter_map(|item| match (item, &member.kind) {
        (MemberItem::Method(f), MemberKind::Method { .. })
            if f.name.as_str() == member.name.as_str() && f.params.len() == arity =>
        {
            Some((f.ast_id, &*f.params, &*f.type_params))
        }
        (MemberItem::Constructor(c), MemberKind::Constructor { .. }) if c.params.len() == arity => {
            Some((c.ast_id, &*c.params, &*c.type_params))
        }
        _ => None,
    });
    let first = candidates.next()?;
    let Some(second) = candidates.next() else {
        return Some(first);
    };
    let overloads: Vec<_> = [first, second].into_iter().chain(candidates).collect();
    // The Signature attribute retains type variables; a descriptor alone erases them.
    let kotlin_source = language == Language::Kotlin && rendered.is_none();
    let fits = |loose: bool| {
        overloads
            .iter()
            .copied()
            .filter(|(_, params, own)| {
                params
                    .iter()
                    .zip(member.signature.param_types.iter())
                    .all(|(param, ty)| {
                        let mut written = if kotlin_source {
                            jvm_source_type_name(&param.type_ref, true)
                        } else {
                            source_type_name(&param.type_ref)
                        };
                        if kotlin_source
                            && param.modifiers.contains(vlie_def::Modifiers::VARARG)
                            && !written.ends_with("[]")
                        {
                            written.push_str("[]");
                        }
                        let variable = |name: &str| {
                            own.iter()
                                .chain(class_params.iter())
                                .any(|p| p.name.as_str() == name)
                        };
                        let same = if kotlin_source {
                            written == jvm_stub_type_name(ty, true)
                        } else {
                            match rendered {
                                Some(Language::Kotlin) => {
                                    render::matches_kotlin_type(&param.type_ref, ty)
                                }
                                _ => written == stub_type_name(ty),
                            }
                        };
                        same || (loose && variable(written.trim_end_matches("[]")))
                    })
            })
            .collect::<Vec<_>>()
    };
    let exact = fits(false);
    let found = if exact.is_empty() { fits(true) } else { exact };
    let [chosen] = found.as_slice() else {
        return None;
    };
    Some(*chosen)
}

/// The simple name of a stub type, erased, with `[]` for each array
/// dimension: `Supplier` for `java.util.function.Supplier<T>`.
fn stub_type_name(ty: &vlie_stubs::TypeRef) -> String {
    use vlie_stubs::TypeRef as T;
    let simple = |name: &str| name.rsplit(['.', '$']).next().unwrap_or(name).to_owned();
    match ty {
        T::Single(name) | T::TypeVariable(name) | T::Generic { base: name, .. } => simple(name),
        T::Array { inner, dims } => {
            format!(
                "{}{}",
                stub_type_name(inner),
                "[]".repeat(usize::from(*dims))
            )
        }
    }
}

/// The simple name of a declared type, erased, with `[]` for each array
/// dimension.
fn source_type_name(ty: &vlie_def::TypeRef) -> String {
    match ty.unannotated() {
        vlie_def::TypeRef::Named { name, .. } => name.to_string(),
        vlie_def::TypeRef::Array { element, .. } => {
            format!("{}[]", source_type_name(element))
        }
        primitive @ vlie_def::TypeRef::Primitive(_) => {
            crate::render::type_ref_text(primitive, false)
        }
        _ => String::new(),
    }
}

/// The JVM-shaped simple name of a type in a library signature.
fn jvm_stub_type_name(ty: &vlie_stubs::TypeRef, kotlin: bool) -> String {
    use vlie_stubs::{TypeArg, TypeRef as T};
    let simple = |name: &str| {
        let simple = name.rsplit(['.', '$']).next().unwrap_or(name);
        if kotlin && name.starts_with("kotlin.") {
            kotlin_type_name(simple, false)
        } else {
            simple.to_owned()
        }
    };
    match ty {
        T::Generic { base, args, .. } if base == "kotlin.Array" => {
            let element = args.first().and_then(|arg| match arg {
                TypeArg::Type(t) | TypeArg::Wildcard { bound: Some(t) } => Some(t),
                _ => None,
            });
            format!(
                "{}[]",
                element.map_or_else(
                    || "Object".to_owned(),
                    |ty| boxed_name(&jvm_stub_type_name(ty, kotlin)).to_owned()
                )
            )
        }
        T::Single(name) | T::TypeVariable(name) | T::Generic { base: name, .. } => simple(name),
        T::Array { inner, dims } => format!(
            "{}{}",
            jvm_stub_type_name(inner, kotlin),
            "[]".repeat(usize::from(*dims))
        ),
    }
}

/// The simple type name in attached source or a rendered library document,
/// normalized to the JVM spelling when the source is Kotlin.
fn jvm_source_type_name(ty: &vlie_def::TypeRef, kotlin: bool) -> String {
    use vlie_def::TypeRef as T;
    match ty.unannotated() {
        T::Named {
            name,
            type_args,
            nullable,
            ..
        } if kotlin && name.as_str() == "Array" => {
            let element = type_args.first().map_or_else(
                || "Object".to_owned(),
                |ty| jvm_source_type_name(ty, kotlin),
            );
            format!("{}[]", boxed_name(&element))
        }
        T::Named { name, nullable, .. } if kotlin => kotlin_type_name(
            name.as_str(),
            *nullable == vlie_types::Nullability::Nullable,
        ),
        T::Named { name, .. } | T::TypeVariable { name, .. } => name.to_string(),
        T::Array { element, .. } => format!("{}[]", jvm_source_type_name(element, kotlin)),
        T::DefinitelyNonNull(inner) => jvm_source_type_name(inner, kotlin),
        T::Wildcard {
            bound: Some((_, inner)),
        } => jvm_source_type_name(inner, kotlin),
        T::Wildcard { bound: None } => "Object".to_owned(),
        T::Function {
            context,
            receiver,
            params,
            suspend,
            ..
        } => format!(
            "Function{}",
            context.len() + usize::from(receiver.is_some()) + params.len() + usize::from(*suspend)
        ),
        primitive @ T::Primitive(_) => crate::render::type_ref_text(primitive, false),
        _ => String::new(),
    }
}

fn kotlin_type_name(name: &str, nullable: bool) -> String {
    if let Some(primitive) = name
        .strip_suffix("Array")
        .filter(|p| crate::moniker::kotlin_primitive(p).is_some())
    {
        return format!("{}[]", kotlin_type_name(primitive, false));
    }
    if let Some((_, boxed)) = crate::moniker::kotlin_primitive(name) {
        return if nullable {
            boxed.to_owned()
        } else {
            name.to_ascii_lowercase()
        };
    }
    match name {
        "Any" => "Object".to_owned(),
        "MutableList"
        | "MutableSet"
        | "MutableMap"
        | "MutableCollection"
        | "MutableIterable"
        | "MutableIterator"
        | "MutableListIterator" => name.trim_start_matches("Mutable").to_owned(),
        _ => name.to_owned(),
    }
}

fn boxed_name(name: &str) -> &str {
    match name {
        "boolean" => "Boolean",
        "byte" => "Byte",
        "short" => "Short",
        "int" => "Integer",
        "long" => "Long",
        "float" => "Float",
        "double" => "Double",
        "char" => "Character",
        _ => name,
    }
}

/// The ranges of the declaration of `fqn`, or of `member` in it, in the
/// document's text.
fn locate(
    document: &LibraryDocument,
    fqn: &FqName,
    member: Option<&MemberStub>,
) -> Option<(TextRange, TextRange)> {
    let parsed = Parsed::of(document);
    let class = vlie_def::class_item_for_fqn(&parsed.tree, fqn)?;
    let ast_id = match member {
        None => class.ast_id,
        Some(member) => member_ast_id(class, member, parsed.rendered, parsed.language)?,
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
    rendered: Option<Language>,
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
            rendered: (!document.from_source).then_some(document.language),
            language: document.language,
        }
    }

    /// The range of the declaration `ast_id` and of its name.
    fn ranges(&self, ast_id: vlie_def::FileAstId) -> Option<(TextRange, TextRange)> {
        let node = self.nodes.get(ast_id.0 as usize)?;
        let focus =
            crate::navigation::header_name(node).map_or(node.text_range(), |t| t.text_range());
        Some((crate::structure::declaration_range(node), focus))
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

/// The symbol the name at `offset` in a library document declares or
/// names, with the name's range: a declaration's own name is its type or
/// member, and a type name in a header or an import is the type it names.
///
/// Names inside a source document's bodies name nothing, because a library
/// body isn't analyzed.
pub fn library_symbol_at<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Option<(DefKind<'db>, TextRange)> {
    let jar_index = archive_index(db, &document.archive)?;
    let parsed = Parsed::of(document);
    let token = crate::navigation::identifier_at(&parsed.root, offset)?;
    let package = parsed.package();
    let symbol = declared_at(db, jar_index, document, &parsed, &token).or_else(|| {
        let kotlin = document.language == Language::Kotlin;
        named_at(db, jar_index, &package, &parsed, &token, kotlin).map(DefKind::Type)
    })?;
    Some((symbol, token.text_range()))
}

/// Declarations in a library document, with their name ranges. Parse the
/// document once for consumers that need every declaration, such as lenses.
pub(crate) fn declaration_symbols<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
) -> Vec<(DefKind<'db>, TextRange)> {
    let Some(jar_index) = archive_index(db, &document.archive) else {
        return Vec::new();
    };
    let parsed = Parsed::of(document);
    let package = parsed.package();
    let mut pending = Vec::new();
    for item in &parsed.tree.items {
        if let vlie_def::Item::Class(class) = item {
            pending.push((class.as_ref(), Vec::<SmolStr>::new()));
        }
    }
    let mut by_ast = rustc_hash::FxHashMap::default();
    while let Some((class, mut path)) = pending.pop() {
        let Some(name) = class.name.as_ref() else {
            continue;
        };
        path.push(name.as_str().into());
        if let Some(owner) = type_in_archive(db, jar_index, &package, &path) {
            by_ast.insert(class.ast_id, DefKind::Type(owner));
            if let Some(stub) = stub_of(db, jar_index, owner) {
                for (index, member) in stub.members.iter().enumerate() {
                    if let Some(ast) =
                        member_ast_id(class, member, parsed.rendered, parsed.language)
                    {
                        by_ast.entry(ast).or_insert_with(|| {
                            symbol_of(vlie_hir::MemberId::new(owner, index as u32), member)
                        });
                    }
                }
            }
        }
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                pending.push((nested.as_ref(), path.clone()));
            }
        }
    }
    by_ast
        .into_iter()
        .filter_map(|(ast, symbol)| {
            let token = crate::navigation::header_name(parsed.nodes.get(ast.0 as usize)?)?;
            Some((symbol, token.text_range()))
        })
        .collect()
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

/// The type or member whose own name `token` is.
fn declared_at<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    document: &LibraryDocument,
    parsed: &Parsed,
    token: &vlie_parser::SyntaxToken,
) -> Option<DefKind<'db>> {
    let (index, node) = parsed
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.text_range().contains_range(token.text_range()))
        .min_by_key(|(_, n)| n.text_range().len())?;
    if crate::navigation::header_name(node)?.text_range() != token.text_range() {
        return None;
    }
    let ast_id = vlie_def::FileAstId(u32::try_from(index).ok()?);
    let package = parsed.package();
    parsed.tree.items.iter().find_map(|item| match item {
        vlie_def::Item::Class(class) => declared_in(
            db,
            jar_index,
            &package,
            class,
            ast_id,
            &mut Vec::new(),
            parsed,
        ),
        vlie_def::Item::Function(f) if f.ast_id == ast_id => {
            facade::member_at(db, jar_index, document, &parsed.tree, ast_id)
        }
        vlie_def::Item::Property(p) if p.ast_id == ast_id => {
            facade::member_at(db, jar_index, document, &parsed.tree, ast_id)
        }
        vlie_def::Item::TypeAlias(alias) if alias.ast_id == ast_id => {
            facade::member_at(db, jar_index, document, &parsed.tree, ast_id)
        }
        _ => None,
    })
}

/// The type or member of `class`, or of a class nested in it, that
/// `ast_id` declares; `path` holds the names of the classes around
/// `class`.
fn declared_in<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    class: &vlie_def::ClassItem,
    ast_id: vlie_def::FileAstId,
    path: &mut Vec<SmolStr>,
    parsed: &Parsed,
) -> Option<DefKind<'db>> {
    path.push(SmolStr::new(class.name.as_ref()?.as_str()));
    let found = if class.ast_id == ast_id {
        type_in_archive(db, jar_index, package, path).map(DefKind::Type)
    } else {
        let mut found = None;
        for member in class.members.iter() {
            found = match member {
                MemberItem::Nested(nested) => {
                    declared_in(db, jar_index, package, nested, ast_id, path, parsed)
                }
                MemberItem::TypeAlias(alias) if alias.ast_id == ast_id => {
                    type_in_archive(db, jar_index, package, path).and_then(|owner| {
                        let view = vlie_def::ClassViewKey::of_archive(db, jar_index)?;
                        vlie_def::declared_type_alias(db, view, owner, alias.name.as_str())
                            .map(DefKind::TypeAlias)
                    })
                }
                _ if member_item_ast_id(member) == Some(ast_id) => {
                    type_in_archive(db, jar_index, package, path).and_then(|owner| {
                        stub_member(db, jar_index, owner, |member| {
                            member_ast_id(class, member, parsed.rendered, parsed.language)
                                == Some(ast_id)
                        })
                    })
                }
                _ => None,
            };
            if found.is_some() {
                break;
            }
        }
        found
    };
    path.pop();
    found
}

fn member_item_ast_id(member: &MemberItem) -> Option<vlie_def::FileAstId> {
    match member {
        MemberItem::Method(f) => Some(f.ast_id),
        MemberItem::Field(f) => Some(f.ast_id),
        MemberItem::Property(p) => Some(p.ast_id),
        MemberItem::Constructor(c) => Some(c.ast_id),
        MemberItem::EnumConstant(e) => Some(e.ast_id),
        MemberItem::Nested(_) | MemberItem::TypeAlias(_) | MemberItem::Initializer(_) => None,
    }
}

/// The first member of the stub of `owner` in the `jar_index`-th archive
/// that `is_it` accepts, which matches one as the text locates it.
fn stub_member<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    owner: TypeId<'db>,
    is_it: impl Fn(&MemberStub) -> bool,
) -> Option<DefKind<'db>> {
    let stub = stub_of(db, jar_index, owner)?;
    let index = stub.members.iter().position(is_it)?;
    let id = vlie_hir::MemberId::new(owner, u32::try_from(index).ok()?);
    Some(symbol_of(id, stub.members.get(index)?))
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

/// The type the qualified name around `token` names, up to `token`, in a
/// header or an import of the document.
fn named_at<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    parsed: &Parsed,
    token: &vlie_parser::SyntaxToken,
    kotlin: bool,
) -> Option<TypeId<'db>> {
    use crate::navigation::{is_name_reference, is_type_arguments, name_segments};
    let outer = token
        .parent_ancestors()
        .take_while(|n| !is_type_arguments(n.kind()))
        .filter(|n| is_name_reference(n.kind()))
        .last()?;
    let segments: Vec<SmolStr> = name_segments(&outer)
        .into_iter()
        .take_while(|t| t.text_range().start() <= token.text_range().start())
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        .collect();
    let scope = Scope {
        jar_index,
        package,
        tree: &parsed.tree,
        enclosing: crate::navigation::enclosing_class_path(token),
        kotlin,
    };
    let (first, rest) = segments.split_first()?;
    match scope.simple(db, first) {
        Some(tid) => nested(db, tid, rest),
        None => qualified(db, &segments),
    }
}

/// What a simple type name in a library document can name.
struct Scope<'a> {
    jar_index: u32,
    package: &'a str,
    tree: &'a vlie_def::ItemTree,
    /// The names of the classes around the name, outermost first.
    enclosing: Vec<SmolStr>,
    kotlin: bool,
}

impl Scope<'_> {
    /// The type `name` names: an enclosing class or a class nested in one,
    /// innermost first, then a single-type import, the document's package,
    /// an on-demand import and the language's default imports, in the order
    /// JLS §6.4.1 shadows them.
    fn simple<'db>(&self, db: &'db dyn Db, name: &str) -> Option<TypeId<'db>> {
        for depth in (1..=self.enclosing.len()).rev() {
            let path = &self.enclosing[..depth];
            let Some(outer) = type_in_archive(db, self.jar_index, self.package, path) else {
                continue;
            };
            if path.last().is_some_and(|last| last == name) {
                return Some(outer);
            }
            if let Some(inner) = vlie_def::declared_nested_type_id(db, outer, name) {
                return Some(inner);
            }
        }
        for import in self.tree.imports.iter() {
            if let vlie_def::ImportItem::Named { path, alias, .. } = import
                && alias
                    .as_ref()
                    .or(path.last())
                    .is_some_and(|n| n.as_str() == name)
            {
                let segments: Vec<SmolStr> =
                    path.iter().map(|n| SmolStr::new(n.as_str())).collect();
                return qualified(db, &segments);
            }
        }
        if let Some(tid) = vlie_def::classpath_type_id(db, self.package, name) {
            return Some(tid);
        }
        let on_demand = self.tree.imports.iter().filter_map(|import| match import {
            vlie_def::ImportItem::Star { path, .. } => Some(
                path.iter()
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            ),
            _ => None,
        });
        let defaults: &[&str] = if self.kotlin {
            vlie_salsa::target_platform_of(db, self.tree.file).kotlin_imports()
        } else {
            &["java.lang"]
        };
        on_demand
            .chain(defaults.iter().map(|p| (*p).to_owned()))
            .find_map(|package| vlie_def::classpath_type_id(db, &package, name))
    }
}

/// The type a fully qualified name names: the package is the longest
/// prefix that leads to a class, and the names after the class are nested
/// in it.
fn qualified<'db>(db: &'db dyn Db, segments: &[SmolStr]) -> Option<TypeId<'db>> {
    (1..segments.len()).rev().find_map(|split| {
        let package = segments[..split].join(".");
        let top = vlie_def::classpath_type_id(db, &package, &segments[split])?;
        nested(db, top, &segments[split + 1..])
    })
}

/// The type the names `path` lead to from `outer`, each nested in the last.
fn nested<'db>(db: &'db dyn Db, outer: TypeId<'db>, path: &[SmolStr]) -> Option<TypeId<'db>> {
    path.iter().try_fold(outer, |tid, name| {
        vlie_def::declared_nested_type_id(db, tid, name)
    })
}

/// The source declaration that corresponds to a compiled member.
fn member_ast_id(
    class: &vlie_def::ClassItem,
    member: &MemberStub,
    rendered: Option<Language>,
    language: Language,
) -> Option<vlie_def::FileAstId> {
    docs::member_id(
        &class.members,
        &class.type_params,
        member,
        rendered,
        language,
    )
}

#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod tests;
