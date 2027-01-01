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

use fst::automaton::Automaton;
use fst::{IntoStreamer, Map, MapBuilder, Streamer};
use smol_str::SmolStr;

use crate::class_stub::{ClassKind, ClassStub, MemberKind, Visibility};
use crate::library_callables::LibraryCallables;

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
    /// Whether the name is a Kotlin file facade's, `FooKt`, which holds a
    /// file's top-level declarations and which no source imports.
    pub facade: bool,
}

/// The packages whose classes no source imports.
const INTERNAL_PACKAGES: [&str; 5] = [
    "sun.",
    "com.sun.",
    "jdk.",
    "java.lang.invoke.",
    "javax.annotation.processing.",
];

/// The names of the class with dotted binary name `binary`, or `None` for
/// one no source names: an anonymous or local class, `package-info`,
/// `module-info` and a class of the JDK's internal packages.
pub fn library_class_name(binary: &str) -> Option<LibraryClassName> {
    if INTERNAL_PACKAGES.iter().any(|p| binary.starts_with(p)) {
        return None;
    }
    let (package, classes) = binary.rsplit_once('.').unwrap_or(("", binary));
    let mut segments = classes.split('$');
    let top = segments.next()?;
    if matches!(top, "" | "package-info" | "module-info") {
        return None;
    }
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
                Some(crate::class_stub::TypeRef::Single(name)) if name == "java.lang.Record"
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
    let facade = name.facade
        || part_of.is_some()
        || stub
            .and_then(|stub| stub.kotlin_info.as_ref())
            .is_some_and(|info| info.is_file_facade);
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
        ) || member.name.contains(['$', '<'])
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
    Default,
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
    #[cfg(test)]
    pub(crate) fn build<'a>(
        classes: impl IntoIterator<Item = (LibraryClassName, Option<&'a ClassStub>)>,
    ) -> Self {
        let mut entries = Vec::new();
        for (name, stub) in classes {
            class_entries(&name, stub, &mut entries);
        }
        Self::from_parts(entries, LibraryCallables::default())
    }

    pub(crate) fn from_parts(
        entries: Vec<LibrarySymbolEntry>,
        callables: LibraryCallables,
    ) -> Self {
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
    pub(crate) fn verified(self) -> Option<Self> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class_stub::{MemberStub, TypeRef};
    use fst::automaton::Subsequence;

    fn names(index: &LibrarySymbolIndex, query: &str) -> Vec<String> {
        let mut found: Vec<String> = index
            .search(Subsequence::new(query))
            .map(|e| e.qualified_name().to_string())
            .collect();
        found.sort();
        found
    }

    fn member(name: &str, kind: MemberKind, visibility: Visibility) -> MemberStub {
        MemberStub {
            name: name.into(),
            kind,
            visibility,
            ..MemberStub::default()
        }
    }

    #[test]
    fn a_class_name_leaves_out_what_no_source_names() {
        let name = library_class_name("p.Outer$Inner").unwrap();
        assert_eq!(
            library_class_name("p$kg.Outer$Outer").unwrap().fqn,
            "p$kg.Outer.Outer"
        );
        assert!(library_class_name("p.Outer$$Inner").is_none());
        assert_eq!(name.fqn, "p.Outer.Inner");
        assert_eq!(name.simple, "Inner");
        assert_eq!(name.package, "p");
        assert!(!name.facade);
        assert!(library_class_name("p.Outer$1").is_none());
        assert!(library_class_name("p.Outer$Inner$2").is_none());
        assert!(library_class_name("p.package-info").is_none());
        assert!(library_class_name("sun.misc.Unsafe").is_none());
        assert!(library_class_name("module-info").is_none());
        assert!(library_class_name("p.FileKt").unwrap().facade);
        assert!(!library_class_name("Kt").unwrap().facade);
        assert_eq!(library_class_name("Top").unwrap().fqn, "Top");
    }

    #[test]
    fn an_index_holds_types_and_their_visible_members() {
        let mut stub = ClassStub::new("p.Box".into());
        stub.members = vec![
            member(
                "put",
                MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                Visibility::Public,
            ),
            member(
                "hidden",
                MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                Visibility::Private,
            ),
            member(
                "<init>",
                MemberKind::Constructor { is_vararg: false },
                Visibility::Public,
            ),
            member(
                "lambda$0",
                MemberKind::Field {
                    is_static: true,
                    is_volatile: false,
                },
                Visibility::Public,
            ),
        ];
        let mut record = ClassStub::new("p.Point".into());
        record.superclass = Some(TypeRef::Single("java.lang.Record".into()));
        let facade = library_class_name("p.UtilKt").unwrap();
        let mut facade_stub = ClassStub::new("p.UtilKt".into());
        facade_stub.members = vec![member(
            "helper",
            MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            Visibility::Public,
        )];
        let index = LibrarySymbolIndex::build([
            (library_class_name("p.Box").unwrap(), Some(&stub)),
            (library_class_name("p.Point").unwrap(), Some(&record)),
            (library_class_name("p.Box$Inner").unwrap(), None),
            (facade, Some(&facade_stub)),
        ]);
        assert_eq!(
            names(&index, ""),
            [
                "p.Box",
                "p.Box.Inner",
                "p.Box.put",
                "p.Point",
                "p.UtilKt.helper"
            ]
        );
        assert_eq!(names(&index, "pu"), ["p.Box.put"]);
        let kinds: Vec<_> = index
            .entries()
            .iter()
            .map(|e| (e.name.as_str(), e.kind))
            .collect();
        assert!(kinds.contains(&("Point", LibrarySymbolKind::Record)));
        assert!(kinds.contains(&("put", LibrarySymbolKind::Method)));
        assert!(LibrarySymbolKind::Class.is_type());
        assert!(!LibrarySymbolKind::Method.is_type());
    }

    /// A protected member takes part with a public one, the kinds of a
    /// class stub give the kinds of its entry, and a part of a multi-file
    /// facade is no type, its members named through the facade.
    #[test]
    fn protected_members_and_every_type_kind_take_part() {
        use crate::class_stub::KotlinClassInfo;
        let mut owner = ClassStub::new("p.Owner".into());
        owner.members = vec![
            member(
                "guard",
                MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                Visibility::Protected,
            ),
            member(
                "flag",
                MemberKind::Field {
                    is_static: false,
                    is_volatile: false,
                },
                Visibility::Public,
            ),
            member("RED", MemberKind::EnumConstant, Visibility::Public),
        ];
        let kinded = |fqn: &str, kind: ClassKind| {
            let mut stub = ClassStub::new(fqn.into());
            stub.kind = kind;
            stub
        };
        let (interface, enumeration, annotation, object) = (
            kinded("p.I", ClassKind::Interface),
            kinded("p.E", ClassKind::Enum),
            kinded("p.A", ClassKind::Annotation),
            kinded("p.O", ClassKind::Object),
        );
        let mut part = ClassStub::new("p.ListsKt__ListsKt".into());
        part.kotlin_info = Some(KotlinClassInfo {
            multifile_facade: Some("p.ListsKt".into()),
            ..Default::default()
        });
        part.members = vec![member(
            "listOf",
            MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            Visibility::Public,
        )];
        let index = LibrarySymbolIndex::build([
            (library_class_name("p.Owner").unwrap(), Some(&owner)),
            (library_class_name("p.I").unwrap(), Some(&interface)),
            (library_class_name("p.E").unwrap(), Some(&enumeration)),
            (library_class_name("p.A").unwrap(), Some(&annotation)),
            (library_class_name("p.O").unwrap(), Some(&object)),
            (
                library_class_name("p.ListsKt__ListsKt").unwrap(),
                Some(&part),
            ),
        ]);
        let found: Vec<_> = index
            .entries()
            .iter()
            .map(|e| (e.qualified_name().to_string(), e.kind))
            .collect();
        use LibrarySymbolKind as K;
        for (name, kind) in [
            ("p.Owner.guard", K::Method),
            ("p.Owner.flag", K::Field),
            ("p.Owner.RED", K::EnumConstant),
            ("p.I", K::Interface),
            ("p.E", K::Enum),
            ("p.A", K::Annotation),
            ("p.O", K::Object),
            ("p.ListsKt.listOf", K::Method),
        ] {
            assert!(
                found.contains(&(name.to_string(), kind)),
                "{name}: {found:?}"
            );
        }
        assert!(found.iter().all(|(name, _)| !name.contains("__")));
    }

    #[test]
    fn a_stored_index_is_verified_before_it_is_served() {
        let stub = ClassStub::new("p.A".into());
        let index = LibrarySymbolIndex::build([(library_class_name("p.A").unwrap(), Some(&stub))]);
        assert_eq!(index.clone().verified().as_ref(), Some(&index));
        let mut torn = index.clone();
        torn.names.truncate(torn.names.len() / 2);
        assert!(torn.verified().is_none());
        let mut overrun = index;
        overrun.entries.clear();
        assert!(overrun.verified().is_none());
    }
}
