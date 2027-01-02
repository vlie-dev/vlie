// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations an archive offers `workspace/symbol` (SPC-0270): its
//! nameable types and the public and protected members of its classes, as
//! one immutable FST from each lowercased simple name to the run of entries
//! that carry it. Beside them the index holds the archive's top-level Kotlin
//! declarations by exact name and by receiver ([`LibraryCallables`]).
//!
//! An archive's index depends only on the archive's content, its target
//! release and its source set, so the shared library cache keeps it in the
//! `decl_index` table beside the archive's class index and every process
//! that reads the same archive reads it from there (REQ-1322, REQ-7432).

use std::sync::Arc;

use fst::automaton::Automaton;
use fst::{IntoStreamer, Map, MapBuilder, Streamer};
use smol_str::SmolStr;

use crate::library_callables::LibraryCallables;
use vlie_binary_declarations::class_stub::{ClassKind, ClassStub, MemberKind, Visibility};

/// What a library declaration is.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum LibrarySymbolKind {
    /// A class.
    Class,
    /// An interface.
    Interface,
    /// An enum class.
    Enum,
    /// A record.
    Record,
    /// An annotation interface.
    Annotation,
    /// A Kotlin `object`.
    Object,
    /// A method.
    Method,
    /// A field.
    Field,
    /// A Kotlin property.
    Property,
    /// An enum constant.
    EnumConstant,
}

impl LibrarySymbolKind {
    /// Whether the declaration is a type, not a member of one.
    pub fn is_type(self) -> bool {
        !matches!(
            self,
            LibrarySymbolKind::Method
                | LibrarySymbolKind::Field
                | LibrarySymbolKind::Property
                | LibrarySymbolKind::EnumConstant
        )
    }
}

/// One declaration of an archive.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct LibrarySymbolEntry {
    /// The declared simple name.
    pub name: SmolStr,
    /// The names around it as source spells them, dotted: the package and
    /// enclosing classes of a type, the owning class of a member, and for a
    /// top-level Kotlin declaration of a multi-file facade the facade.
    pub container: SmolStr,
    /// What it declares.
    pub kind: LibrarySymbolKind,
}

impl LibrarySymbolEntry {
    /// The qualified name as source spells it.
    pub fn qualified_name(&self) -> SmolStr {
        if self.container.is_empty() {
            self.name.clone()
        } else {
            smol_str::format_smolstr!("{}.{}", self.container, self.name)
        }
    }
}

/// The names a classpath class goes by, from its dotted binary name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryClassName {
    /// The simple name.
    pub simple: SmolStr,
    /// The qualified name as source spells it, `p.Outer.Inner` for a member
    /// type.
    pub fqn: SmolStr,
    /// The package.
    pub package: SmolStr,
    /// Whether the name follows the conventional Kotlin file facade
    /// spelling, `FooKt`. A decoded stub supplies the authoritative class
    /// kind; the spelling is useful for unreadable classes.
    pub facade: bool,
}

impl LibraryClassName {
    /// Whether the observed class is a Kotlin file or multifile facade.
    /// Use the conventional spelling only when there is no decoded stub.
    pub fn is_facade(&self, stub: Option<&ClassStub>) -> bool {
        match stub {
            Some(stub) => stub.kotlin_info.as_ref().is_some_and(|info| {
                info.is_file_facade || info.multifile_facade.is_some() || info.container == 4
            }),
            None => self.facade,
        }
    }
}

/// The packages whose classes no source imports.
const INTERNAL_PACKAGES: [&str; 5] = [
    "sun.",
    "com.sun.",
    "jdk.",
    "java.lang.invoke.",
    "javax.annotation.processing.",
];

/// The conventional source spelling of a binary class for library search
/// when no class ownership metadata is available.
pub fn library_class_name(binary: &str) -> Option<LibraryClassName> {
    if !library_class_name_candidate(binary) {
        return None;
    }
    guessed_class_name(binary)
}

pub(crate) fn guessed_class_name(binary: &str) -> Option<LibraryClassName> {
    let (package, classes) = binary_class_parts(binary)?;
    let mut segments = classes.split('$');
    let top = segments.next()?;
    let mut simple = top;
    for segment in segments {
        // Empty and digit-prefixed segments describe synthetic,
        // anonymous or local classes.
        if segment.is_empty() || segment.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        simple = segment;
    }
    let fqn = if classes == top {
        SmolStr::new(binary)
    } else {
        let mut dotted = String::with_capacity(binary.len());
        dotted.push_str(&binary[..binary.len() - classes.len()]);
        dotted.extend(classes.chars().map(|c| if c == '$' { '.' } else { c }));
        SmolStr::from(dotted)
    };
    Some(LibraryClassName {
        simple: SmolStr::new(simple),
        fqn,
        package: SmolStr::new(package),
        facade: top.ends_with("Kt") && top.len() > 2,
    })
}

/// Whether the binary name can contribute a declaration to library search.
/// Dollar-bearing names need ownership metadata before their nameability
/// can be decided.
pub fn library_class_name_candidate(binary: &str) -> bool {
    !INTERNAL_PACKAGES
        .iter()
        .any(|prefix| binary.starts_with(prefix))
        && binary_class_parts(binary).is_some()
}

pub(crate) fn binary_class_parts(binary: &str) -> Option<(&str, &str)> {
    let (package, classes) = binary.rsplit_once('.').unwrap_or(("", binary));
    (!matches!(classes, "" | "package-info" | "module-info")).then_some((package, classes))
}

/// Name a decoded class through its declared member chain. A dollar in a
/// binary name is also a legal identifier character; it denotes a nesting
/// boundary only when the enclosing class declares that member.
pub fn decoded_class_name(
    binary: &str,
    stub: Option<&ClassStub>,
    mut enclosing_stub: impl FnMut(&str) -> Option<Arc<ClassStub>>,
) -> Option<LibraryClassName> {
    let (package, _) = binary_class_parts(binary)?;
    let Some(stub) = stub.filter(|stub| !stub.parse_failed()) else {
        return guessed_class_name(binary);
    };
    let mut current = binary;
    let mut owner = stub.enclosing_class.clone();
    let mut member = stub.member_name.clone();
    let mut outer_name = stub.member_outer_name.clone();
    let mut anonymous = stub.is_anonymous;
    let mut segments = Vec::new();
    let top = loop {
        if anonymous {
            return None;
        }
        let Some(outer) = owner else {
            let (top_package, top) = binary_class_parts(current)?;
            if top_package != package {
                return None;
            }
            break SmolStr::new(top);
        };
        let simple_name = member.take().filter(|name| !name.is_empty())?;
        let written_outer = outer_name.as_deref()?;
        // A member's binary ownership must make progress toward its owner.
        if current.strip_prefix(outer.as_str())?.strip_prefix('$')? != simple_name {
            return None;
        }
        segments.push(simple_name.clone());
        current = &binary[..outer.len()];
        let Some(parent) = enclosing_stub(current).filter(|stub| !stub.parse_failed()) else {
            // The child records its enclosing member chain even when the
            // archive contains only the child. A compilation with the
            // enclosing stub available will resolve it through its view.
            let classes = if package.is_empty() {
                written_outer
            } else {
                written_outer.strip_prefix(package)?.strip_prefix('.')?
            };
            let mut path = classes.split('.');
            let top = SmolStr::new(path.next()?);
            segments.extend(path.rev().map(SmolStr::new));
            break top;
        };
        if !parent.member_classes.contains(&simple_name) {
            return None;
        }
        owner = parent.enclosing_class.clone();
        member = parent.member_name.clone();
        outer_name = parent.member_outer_name.clone();
        anonymous = parent.is_anonymous;
    };
    let facade = top.ends_with("Kt") && top.len() > 2;
    segments.push(top);
    segments.reverse();
    let simple = segments.last()?.clone();
    let fqn = if package.is_empty() {
        SmolStr::from(segments.join("."))
    } else {
        smol_str::format_smolstr!("{package}.{}", segments.join("."))
    };
    Some(LibraryClassName {
        simple,
        fqn,
        package: SmolStr::new(package),
        facade,
    })
}

/// The kind of declaration `stub` is.
fn type_kind(stub: &ClassStub) -> LibrarySymbolKind {
    match stub.kind {
        ClassKind::Interface => LibrarySymbolKind::Interface,
        ClassKind::Enum => LibrarySymbolKind::Enum,
        ClassKind::Annotation => LibrarySymbolKind::Annotation,
        ClassKind::Object => LibrarySymbolKind::Object,
        ClassKind::Class => {
            let is_record = matches!(
                &stub.superclass,
                Some(vlie_binary_declarations::class_stub::TypeRef::Single(name)) if name == "java.lang.Record"
            );
            if is_record {
                LibrarySymbolKind::Record
            } else {
                LibrarySymbolKind::Class
            }
        }
    }
}

/// The entries one class contributes: itself, unless a facade, and its
/// public and protected members. A constructor is left out, since its class
/// names it, and so is a synthetic member.
pub(crate) fn class_entries(
    name: &LibraryClassName,
    stub: Option<&ClassStub>,
    out: &mut Vec<LibrarySymbolEntry>,
) {
    let container = SmolStr::new(
        name.fqn
            .strip_suffix(name.simple.as_str())
            .map_or("", |rest| rest.trim_end_matches('.')),
    );
    // A part of a multi-file facade holds the top-level declarations source
    // names through the facade, so a part is no type and its members have
    // the facade's name around them.
    let part_of = stub
        .and_then(|stub| stub.kotlin_info.as_ref())
        .and_then(|info| info.multifile_facade.clone());
    let facade = name.is_facade(stub);
    if !facade {
        out.push(LibrarySymbolEntry {
            name: name.simple.clone(),
            container,
            kind: stub.map_or(LibrarySymbolKind::Class, type_kind),
        });
    }
    let Some(stub) = stub else {
        return;
    };
    // The built-ins' synthetic facade is no class source names; its
    // declarations belong to the package.
    let owner = if name.simple.starts_with("__") {
        name.package.clone()
    } else {
        name.fqn.clone()
    };
    for member in &stub.members {
        if !matches!(
            member.visibility,
            Visibility::Public | Visibility::Protected
        ) || member.name.contains('<')
        {
            continue;
        }
        let kind = match member.kind {
            MemberKind::Method { .. } => LibrarySymbolKind::Method,
            MemberKind::Field { .. } => LibrarySymbolKind::Field,
            MemberKind::EnumConstant => LibrarySymbolKind::EnumConstant,
            MemberKind::Property { .. } => LibrarySymbolKind::Property,
            MemberKind::Constructor { .. } => continue,
        };
        out.push(LibrarySymbolEntry {
            name: member.name.clone(),
            container: part_of.clone().unwrap_or_else(|| owner.clone()),
            kind,
        });
    }
}

/// An archive's declarations and the FST over their names.
#[derive(
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct LibrarySymbolIndex {
    /// The FST bytes: each lowercased name to `(start << 32) | len`, the run
    /// of `entries` with that name.
    names: Vec<u8>,
    /// The declarations, sorted by lowercased name.
    entries: Vec<LibrarySymbolEntry>,
    /// The top-level Kotlin declarations.
    callables: LibraryCallables,
}

impl Default for LibrarySymbolIndex {
    fn default() -> Self {
        Self {
            names: MapBuilder::memory().into_inner().unwrap_or_default(),
            entries: Vec::new(),
            callables: LibraryCallables::default(),
        }
    }
}

impl std::fmt::Debug for LibrarySymbolIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibrarySymbolIndex")
            .field("entries", &self.entries.len())
            .field("callables", &self.callables)
            .finish_non_exhaustive()
    }
}

impl LibrarySymbolIndex {
    /// The index of `classes`, each a class's names with its stub when one
    /// could be read.
    pub fn build<'a>(
        classes: impl IntoIterator<Item = (LibraryClassName, Option<&'a ClassStub>)>,
    ) -> Self {
        let mut entries = Vec::new();
        for (name, stub) in classes {
            class_entries(&name, stub, &mut entries);
        }
        Self::from_parts(entries, LibraryCallables::default())
    }

    pub fn from_parts(entries: Vec<LibrarySymbolEntry>, callables: LibraryCallables) -> Self {
        let mut keyed: Vec<(String, LibrarySymbolEntry)> = entries
            .into_iter()
            .map(|entry| (entry.name.to_lowercase(), entry))
            .collect();
        keyed.sort_unstable();
        keyed.dedup();
        let mut builder = MapBuilder::memory();
        let mut start = 0;
        while start < keyed.len() {
            let len = keyed[start..]
                .iter()
                .take_while(|(key, _)| *key == keyed[start].0)
                .count();
            // Keys arrive sorted and once each, which is all `insert` asks.
            let run = ((start as u64) << 32) | len as u64;
            if builder.insert(keyed[start].0.as_bytes(), run).is_err() {
                return Self::default();
            }
            start += len;
        }
        LibrarySymbolIndex {
            names: builder.into_inner().unwrap_or_default(),
            entries: keyed.into_iter().map(|(_, entry)| entry).collect(),
            callables,
        }
    }

    /// The index as read back from the cache, or `None` when its FST, a run
    /// it names or the callables table is not intact.
    pub fn verified(self) -> Option<Self> {
        if !self.callables.is_intact() {
            return None;
        }
        let map = Map::new(self.names.as_slice()).ok()?;
        map.as_fst().verify().ok()?;
        let mut stream = map.stream();
        while let Some((_, run)) = stream.next() {
            let (start, len) = ((run >> 32) as usize, (run & 0xFFFF_FFFF) as usize);
            if start.checked_add(len)? > self.entries.len() {
                return None;
            }
        }
        Some(self)
    }

    /// The declarations whose lowercased names `automaton` accepts, each
    /// once, in no fixed order.
    pub fn search<A: Automaton>(&self, automaton: A) -> impl Iterator<Item = &LibrarySymbolEntry> {
        let mut runs = Vec::new();
        if let Ok(map) = Map::new(self.names.as_slice()) {
            let mut stream = map.search(automaton).into_stream();
            while let Some((_, run)) = stream.next() {
                runs.push(run);
            }
        }
        runs.into_iter().flat_map(|run| {
            let (start, len) = ((run >> 32) as usize, (run & 0xFFFF_FFFF) as usize);
            self.entries.get(start..start + len).unwrap_or_default()
        })
    }

    /// Every declaration, sorted by lowercased name.
    pub fn entries(&self) -> &[LibrarySymbolEntry] {
        &self.entries
    }

    /// The archive's top-level Kotlin functions, properties and typealiases.
    pub fn callables(&self) -> &LibraryCallables {
        &self.callables
    }

    /// Whether the archive offers no declaration.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.callables.is_empty()
    }
}
