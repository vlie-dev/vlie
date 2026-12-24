// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one identity of a symbol outside one request (SPC-0270, ADR-0455).
//!
//! A `DefKind` is interned and lives for one process; a `SymbolId` is the
//! moniker key, the owner's binary name with the member's name and erased
//! descriptor, `p/Box#size` or `p/FileKt#f(I)`, and the archive a library
//! owner lives in. It serializes, survives a restart and an edit that
//! doesn't change the declaration, and tells two overloads of one top-level
//! function apart. `resolve` turns it back into the declaration by finding
//! the owner and the member whose own key is this one, so `of` and
//! `resolve` agree by construction.

use smol_str::SmolStr;
use vlie_hir::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// A type's or member's identity across requests and processes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SymbolId {
    /// The moniker key: `p/Outer$Inner`, `p/Box#size`, `p/Box#put(I)`.
    pub key: SmolStr,
    /// The content hash, in hex, of the library archive the owner lives in,
    /// or `None` for a workspace owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<SmolStr>,
}

impl SymbolId {
    /// The identity of a type or member, or `None` for a local, which only
    /// its own body names.
    pub fn of(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Self> {
        let owner = owner_of(symbol)?;
        // A symbol id is shared across documents and revisions, so it names
        // a member as the pool's first copy lists it (ADR-0571).
        let (key, _) = crate::moniker::identity(db, vlie_def::ClassViewKey::POOL, symbol)?;
        let fqn = owner.fqn(db);
        let dotted = if fqn.package.is_empty() {
            fqn.class_path.join(".")
        } else {
            format!("{}.{}", fqn.package, fqn.class_path.join("."))
        };
        // A Kotlin built-in, such as `kotlin.Any`, is keyed by the JVM class
        // it maps to, so its archive is that class's, where `resolve` finds
        // it again; any other owner is in its own archive or the workspace.
        let mapped = vlie_def::jvm_mapped_name(
            &dotted,
            match owner.origin(db) {
                DeclOrigin::Source(file) => vlie_salsa::target_platform_of(db, file),
                _ => vlie_salsa::TargetPlatform::Jvm,
            },
        );
        let archive = if mapped != dotted {
            Some(jvm_class_archive(db, mapped)?)
        } else {
            match owner.origin(db) {
                DeclOrigin::Bytecode => {
                    let copy = vlie_def::class_copies(db, owner).first()?.clone();
                    Some(crate::library::archive_hex(db, copy.jar_index)?)
                }
                _ => None,
            }
        };
        Some(SymbolId {
            key: key.into(),
            archive,
        })
    }

    /// The identity of the classpath class named `fqn`, as [`SymbolId::of`]
    /// gives it for the type, without making the type: a Kotlin built-in is
    /// keyed by the JVM class it maps to. Completion names its classpath
    /// candidates through it, so their ids resolve and match the usage
    /// index's keys.
    pub fn of_classpath_name(db: &dyn Db, fqn: &str) -> Option<Self> {
        let mapped = vlie_def::jvm_mapped_name(fqn, vlie_salsa::TargetPlatform::Jvm);
        let index = vlie_stubs::classpath_class_index(db, db.classpath()?);
        let location = index.location(&class_index_name(mapped))?;
        Some(SymbolId {
            key: crate::moniker::jvm_binary_name(mapped).into(),
            archive: Some(crate::library::archive_hex(db, location.jar_index)?),
        })
    }

    /// The key a stored index names the symbol by: the moniker key, and for
    /// a library symbol its archive after an `@`.
    pub fn index_key(&self) -> SmolStr {
        match &self.archive {
            Some(archive) => format!("{}@{archive}", self.key).into(),
            None => self.key.clone(),
        }
    }

    /// The declaration this names, or `None` once it is gone.
    pub fn resolve<'db>(&self, db: &'db dyn Db) -> Option<DefKind<'db>> {
        let (owner_key, member) = match self.key.split_once('#') {
            Some((owner, member)) => (owner, Some(member)),
            None => (self.key.as_str(), None),
        };
        for owner in self.owners(db, owner_key) {
            let Some(member) = member else {
                let symbol = DefKind::Type(owner);
                if SymbolId::of(db, &symbol).as_ref() == Some(self) {
                    return Some(symbol);
                }
                continue;
            };
            // The key spells the member's name, `<init>` for a constructor,
            // so only a member of that name is a candidate, found in one
            // lookup.
            let name = member.split_once('(').map_or(member, |(name, _)| name);
            let decl = vlie_def::type_decl_in(db, vlie_def::ClassViewKey::POOL, owner);
            for found in decl.members_by_name(db, &vlie_def::Name::new(name)).iter() {
                let constructor =
                    matches!(found.kind, vlie_def::MemberDeclKind::Constructor { .. });
                if constructor != (name == vlie_def::CONSTRUCTOR_NAME) {
                    continue;
                }
                let symbol = member_symbol(owner, found);
                if SymbolId::of(db, &symbol).as_ref() == Some(self) {
                    return Some(symbol);
                }
            }
        }
        None
    }

    /// The types the binary name `owner_key`, `p/Outer$Inner`, can name
    /// where this id says its owner lives.
    fn owners<'db>(&self, db: &'db dyn Db, owner_key: &str) -> Vec<TypeId<'db>> {
        let (package, classes) = match owner_key.rsplit_once('/') {
            Some((package, classes)) => (package.replace('/', "."), classes),
            None => (String::new(), owner_key),
        };
        let class_path: Vec<SmolStr> = classes.split('$').map(SmolStr::new).collect();
        let Some((top, nested)) = class_path.split_first() else {
            return Vec::new();
        };
        if let Some(archive) = &self.archive {
            return crate::library::archive_index(db, archive)
                .and_then(|jar| crate::library::type_in_archive(db, jar, &package, &class_path))
                .into_iter()
                .collect();
        }
        // A `$` can be part of a Java class's own name, so `Foo$Bar` is also
        // looked up as a top-level class; the caller keeps the type whose id
        // is this one.
        let index = vlie_def::workspace_type_index(db);
        let mut found: Vec<TypeId<'db>> = index
            .lookup(&package, top)
            .iter()
            .filter_map(|&top| {
                nested.iter().try_fold(top, |tid, name| {
                    vlie_def::declared_nested_type_id(db, tid, name)
                })
            })
            .collect();
        if !nested.is_empty() {
            found.extend(index.lookup(&package, classes).iter().copied());
        }
        found
    }
}

/// The key the usage index stores a type or member under, or `None` for a
/// local (ADR-0452, ADR-0455).
pub(crate) fn index_key(db: &dyn Db, symbol: &DefKind<'_>) -> Option<SmolStr> {
    SymbolId::of(db, symbol).map(|id| id.index_key())
}

/// The key the usage index stores a class under, as a call's receiver or an
/// expected type.
pub(crate) fn type_index_key(db: &dyn Db, tid: TypeId<'_>) -> Option<SmolStr> {
    index_key(db, &DefKind::Type(tid))
}

/// The symbol `symbol`, which a reader in `view` resolved, as the editor
/// features name it: the declaration in the declared view (ADR-0679).
///
/// A member index belongs to the view that produced it, and a Java file
/// reads Kotlin source through its JVM projection, where a getter, a setter,
/// a static copy, an overload, a facade member or an `INSTANCE` field has an
/// index the Kotlin class doesn't give it. Every symbol an editor feature
/// takes from what a file resolved passes through here once, so definition,
/// find references, the usage index, hover and rename all read the Kotlin
/// declaration, in [`crate::navigation::symbol_view`], and compare symbols
/// from Java and Kotlin files alike.
pub(crate) fn declared_symbol<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> DefKind<'db> {
    let member = match symbol {
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => *m,
        _ => return *symbol,
    };
    // Only the JVM view of a Kotlin class differs from the declared one, and
    // there even a member at its own slot can change kind, a getter
    // standing for its property.
    if view.source_view() != vlie_def::SourceView::Jvm
        || !declared_in_kotlin_source(db, member.owner)
    {
        return *symbol;
    }
    match vlie_def::declared_member(db, view, member.owner, member.index) {
        vlie_def::DeclaredMember::Type(tid) => DefKind::Type(tid),
        vlie_def::DeclaredMember::Member { owner, index } => {
            match vlie_def::type_decl_in(db, view.declared(), owner).member(db, index) {
                Some(found) => member_symbol(owner, &found),
                None => *symbol,
            }
        }
    }
}

fn declared_in_kotlin_source(db: &dyn Db, tid: TypeId<'_>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).is_some_and(|source| {
            matches!(
                source.language(db),
                vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
            )
        }),
        _ => false,
    }
}

/// The symbol of `owner`'s member `found`, by the kind its declaration has.
pub(crate) fn member_symbol<'db>(owner: TypeId<'db>, found: &vlie_def::MemberDecl) -> DefKind<'db> {
    let id = MemberId::new(owner, found.member_index);
    match found.kind {
        vlie_def::MemberDeclKind::Method { .. } => DefKind::Function(id),
        vlie_def::MemberDeclKind::Constructor { .. } => DefKind::Constructor(id),
        vlie_def::MemberDeclKind::Property { .. } => DefKind::Property(id),
        vlie_def::MemberDeclKind::Field { .. } | vlie_def::MemberDeclKind::EnumConstant { .. } => {
            DefKind::Field(id)
        }
    }
}

/// The archive, as a hex hash, that holds the JVM class `mapped`.
fn jvm_class_archive(db: &dyn Db, mapped: &str) -> Option<SmolStr> {
    let index = vlie_stubs::classpath_class_index(db, db.classpath()?);
    crate::library::archive_hex(db, index.location(&class_index_name(mapped))?.jar_index)
}

/// The name the classpath index files the JVM class `dotted` under: its
/// package dotted and its nested classes joined by `$`, as its class file
/// names it, so `java.util.Map.Entry` is `java.util.Map$Entry`.
fn class_index_name(dotted: &str) -> String {
    crate::moniker::jvm_binary_name(dotted).replace('/', ".")
}

/// The type that declares a member, or the type itself.
pub(crate) fn owner_of<'db>(symbol: &DefKind<'db>) -> Option<TypeId<'db>> {
    match symbol {
        DefKind::Type(tid) => Some(*tid),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => Some(m.owner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_salsa::{Language, TestDb};

    use super::*;

    /// A Kotlin built-in that maps to a nested JDK class, such as
    /// `kotlin.collections.Map.Entry` to `java.util.Map$Entry`, gets the
    /// nested class's id, found by its binary name in the classpath index.
    /// Skipped on a machine without a JDK.
    #[test]
    fn a_builtin_mapped_to_a_nested_jdk_class_gets_its_id() {
        let Some(image) = vlie_stubs::detect_jdk().path().map(|p| p.to_path_buf()) else {
            return;
        };
        let Some(ct_sym) = vlie_stubs::jdk_release_view(&image, 17) else {
            return;
        };
        let (mut db, _) = TestDb::single_java("class A {}");
        let entry = vlie_salsa::JarEntry::at_release(ct_sym, [7u8; 16], 17);
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let id = SymbolId::of_classpath_name(db.db(), "kotlin.collections.Map.Entry")
            .expect("the nested JDK class is on the classpath");
        assert_eq!(id.key, "java/util/Map$Entry");
        assert_eq!(
            class_index_name("java.util.Map.Entry"),
            "java.util.Map$Entry"
        );
    }

    /// A Kotlin built-in made without a class file, such as the `kotlin.Any`
    /// a Kotlin type names, gets an id only where the JVM class it maps to
    /// is found, so every id `of` gives resolves.
    #[test]
    fn a_kotlin_builtins_id_resolves_or_is_none() {
        let mut db = vlie_salsa::TestDb::new();
        db.add_kotlin("class A");
        db.seal_workspace();
        let fqn = vlie_salsa::FqName::new("kotlin".into(), Box::new(["Any".into()]));
        let any = TypeId::new(db.db(), DeclOrigin::Error, fqn);
        let id = SymbolId::of(db.db(), &DefKind::Type(any));
        assert!(
            id.as_ref().is_none_or(|id| id.resolve(db.db()).is_some()),
            "{id:?} doesn't resolve"
        );
    }

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    /// REQ-9920: two overloads of one Kotlin top-level function have two
    /// ids, each resolving back to its own declaration.
    #[test]
    fn kotlin_top_level_overloads_have_their_own_ids() {
        let text = "package p\nfun f(a: Int): Int = a\nfun f(a: String): String = a";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("/w/p/File.kt", text, Language::Kotlin);
        db.seal_workspace();
        let first = crate::symbol_at(db.db(), file, at(text, "f(", 0)).unwrap();
        let second = crate::symbol_at(db.db(), file, at(text, "f(", 1)).unwrap();
        let (a, b) = (
            SymbolId::of(db.db(), &first).unwrap(),
            SymbolId::of(db.db(), &second).unwrap(),
        );
        assert_ne!(a, b);
        assert_eq!(a.key, "p/FileKt#f(I)");
        assert!(a.resolve(db.db()) == Some(first));
        assert!(b.resolve(db.db()) == Some(second));
    }

    /// REQ-9920: the references of one Kotlin top-level overload hold its
    /// own calls, from Kotlin and Java, and none of the other overload's.
    #[test]
    fn references_of_a_top_level_overload_leave_out_the_other() {
        let kotlin = "package p\nclass A\nclass B\nfun f(a: A): A = a\nfun f(b: B): B = b\n\
                      fun g() { f(A()); f(B()) }";
        let java =
            "package q;\nclass J { void h() { p.FileKt.f(new p.A()); p.FileKt.f(new p.B()); } }";
        let mut db = TestDb::new();
        let (kt, _) = db.add_file_at("/w/p/File.kt", kotlin, Language::Kotlin);
        let (jv, _) = db.add_file_at("/w/q/J.java", java, Language::Java);
        db.seal_workspace();
        let a_overload = crate::symbol_at(db.db(), kt, at(kotlin, "f(", 0)).unwrap();
        // The Kotlin call resolves to the overload its argument selects.
        let b_call = crate::symbol_at(db.db(), kt, at(kotlin, "f(B()", 0));
        let b_decl = crate::symbol_at(db.db(), kt, at(kotlin, "f(", 1));
        let key = |s: Option<DefKind<'_>>| s.and_then(|s| SymbolId::of(db.db(), &s));
        assert_eq!(key(b_call), key(b_decl));
        let found = crate::find_references(db.db(), &a_overload, false);
        let mut got: Vec<_> = found
            .iter()
            .map(|r| (r.file, u32::from(r.range.start())))
            .collect();
        got.sort();
        let mut want = vec![
            (kt.file_id(db.db()), u32::from(at(kotlin, "f(A()", 0))),
            (jv.file_id(db.db()), u32::from(at(java, "f(new p.A", 0))),
        ];
        want.sort();
        assert_eq!(got, want);
    }

    /// REQ-9920: a Java member's id survives an edit above it and resolves
    /// to the same declaration.
    #[test]
    fn a_java_member_id_survives_an_unrelated_edit() {
        let text = "package p;\nclass Box { int size; void put(int v) {} void put(Box v) {} }";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let put = crate::symbol_at(db.db(), file, at(text, "put", 1)).unwrap();
        let id = SymbolId::of(db.db(), &put).unwrap();
        assert_eq!(id.key, "p/Box#put(Lp/Box;)");
        let edited = format!("// a comment\n{text}");
        db.set_file_text(file, &edited);
        let again = id.resolve(db.db()).unwrap();
        assert_eq!(SymbolId::of(db.db(), &again), Some(id));
        let size = crate::symbol_at(db.db(), file, at(&edited, "size", 0)).unwrap();
        let size_id = SymbolId::of(db.db(), &size).unwrap();
        assert_eq!(size_id.key, "p/Box#size");
        assert!(size_id.resolve(db.db()) == Some(size));
    }

    #[test]
    fn a_library_id_names_its_archive_in_its_index_key() {
        let id = SymbolId {
            key: "java/lang/String#length()".into(),
            archive: Some("0a1b".into()),
        };
        assert_eq!(id.index_key(), "java/lang/String#length()@0a1b");
        assert_eq!(
            SymbolId {
                archive: None,
                ..id
            }
            .index_key(),
            "java/lang/String#length()"
        );
    }
}
