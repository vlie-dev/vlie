// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one identity of a symbol outside one request (SPC-0270, ADR-0455).
//!
//! A `DefKind` is interned and lives for one process; a `SymbolId` names a
//! declaration by its binary owner, member signature and optional archive
//! view. For bytecode members the signature is the complete class-file
//! name and descriptor, independent of the copy's member index. The
//! archive identifies the declaration's location, while the usage key
//! matches equivalent members across copies.

use smol_str::SmolStr;
use vlie_def::ClassViewKey;
use vlie_hir::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// What ends the usage key of a library type, whichever archive holds it.
const LIBRARY_TYPE: &str = "@library";

mod library_key;

/// A type's or member's identity across requests and processes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SymbolId {
    /// The binary owner and member identity. Bytecode members with JVM
    /// signatures include the complete descriptor (`p/Box#put:(I)V`).
    pub key: SmolStr,
    /// The library archive view (content hash, release and source set), or
    /// `None` for a workspace owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<SmolStr>,
    /// A shared usage key when it differs from the archive-local member key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<SmolStr>,
}

impl SymbolId {
    /// The identity of a type or member in the pool's declared view, or
    /// `None` for a local, which only its own body names.
    pub fn of(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Self> {
        Self::of_in(db, ClassViewKey::POOL, symbol)
    }

    /// The identity of a symbol in the class view that supplied its member index.
    pub fn of_in<'db>(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        symbol: &DefKind<'db>,
    ) -> Option<Self> {
        if let DefKind::TypeAlias(loc) = symbol {
            let name = crate::navigation::def_name(db, view, symbol)?;
            if let vlie_def::TypeAliasLoc::Library { facade, .. } = loc {
                let copy = vlie_def::class_copy_in(db, view, *facade)?;
                return Some(Self {
                    key: smol_str::format_smolstr!("{}#alias:{name}", binary_owner(db, *facade)),
                    archive: Some(crate::library::archive_hex(db, copy.jar_index)?),
                    usage: None,
                });
            }
            let (file, _) = vlie_def::source_alias_item(db, *loc)?;
            let path = db.lookup_file(file)?.path(db);
            let name = crate::target::source_alias_name(db, *loc)?;
            let key = smol_str::format_smolstr!("alias:{path}::{name}");
            let portable = crate::portable::portable(db).text(path);
            let usage = (portable != path.as_str())
                .then(|| smol_str::format_smolstr!("alias:{portable}::{name}"));
            return Some(Self {
                key,
                archive: None,
                usage,
            });
        }
        let owner = owner_of(symbol)?;
        if matches!(owner.origin(db), DeclOrigin::Bytecode) && !matches!(symbol, DefKind::Type(_)) {
            let member = match symbol {
                DefKind::Function(m)
                | DefKind::Field(m)
                | DefKind::Property(m)
                | DefKind::Constructor(m) => *m,
                _ => return None,
            };
            let copy = vlie_def::type_decl_in(db, view, owner).class_copy()?;
            let stub = crate::library::class_stub(db, copy.jar_index, &copy.class_path)?;
            let (key, usage) = library_key::keys(&stub, &binary_owner(db, owner), member.index)?;
            return Some(Self {
                key,
                archive: Some(crate::library::archive_hex(db, copy.jar_index)?),
                usage,
            });
        }
        let (key, _) = crate::moniker::identity(db, view, symbol)?;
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
                _ => view.target_platform(db),
            },
        );
        let archive = if mapped != dotted {
            Some(jvm_class_archive(db, view, mapped)?)
        } else {
            match owner.origin(db) {
                DeclOrigin::Bytecode => {
                    let copy = vlie_def::class_copy_in(db, view, owner)?;
                    Some(crate::library::archive_hex(db, copy.jar_index)?)
                }
                _ => None,
            }
        };
        Some(SymbolId {
            key: key.into(),
            archive,
            usage: None,
        })
    }

    /// The identity of the classpath class named `fqn`, as [`SymbolId::of`]
    /// gives it for the type, without making the type: a Kotlin built-in is
    /// keyed by the JVM class it maps to. Completion names its classpath
    /// candidates through it, so their ids resolve and match the usage
    /// index's keys.
    pub fn of_classpath_name(db: &dyn Db, fqn: &str) -> Option<Self> {
        Self::of_classpath_name_in(db, ClassViewKey::POOL, fqn)
    }

    /// The classpath type identity in the requesting compilation's view.
    pub fn of_classpath_name_in(db: &dyn Db, view: ClassViewKey<'_>, fqn: &str) -> Option<Self> {
        let mapped = vlie_def::jvm_mapped_name(fqn, view.target_platform(db));
        let location = vlie_def::class_copy_named(db, view, &class_index_name(mapped))?;
        Some(SymbolId {
            key: crate::moniker::jvm_binary_name(mapped).into(),
            archive: Some(crate::library::archive_hex(db, location.jar_index)?),
            usage: None,
        })
    }

    /// The usage key. Library types and JVM members match across archives;
    /// only ambiguous metadata overloads retain their archive qualification.
    pub fn index_key(&self) -> SmolStr {
        if let Some(usage) = &self.usage {
            return usage.clone();
        }
        match &self.archive {
            Some(_) if !self.key.contains('#') => {
                smol_str::format_smolstr!("{}{LIBRARY_TYPE}", self.key)
            }
            Some(archive) if !self.shared_member() => {
                smol_str::format_smolstr!("{}@{archive}", self.key)
            }
            _ => self.key.clone(),
        }
    }

    /// The binary name of the library type that usage key `index_key`
    /// counts, or `None` for the key of a member or a workspace type.
    pub(crate) fn library_type_key(index_key: &str) -> Option<&str> {
        index_key
            .strip_suffix(LIBRARY_TYPE)
            .filter(|key| !key.contains('#'))
    }

    /// The view in which the resolved member index is meaningful.
    pub fn view<'db>(&self, db: &'db dyn Db) -> Option<ClassViewKey<'db>> {
        match &self.archive {
            Some(archive) => {
                ClassViewKey::of_archive(db, crate::library::archive_index(db, archive)?)
            }
            None => Some(ClassViewKey::POOL),
        }
    }

    fn shared_member(&self) -> bool {
        self.archive.is_some()
            && self
                .key
                .split_once('#')
                .is_some_and(|(_, member)| member.contains(':'))
    }

    /// The declaration this names in its own archive, or `None` once it is gone.
    pub fn resolve<'db>(&self, db: &'db dyn Db) -> Option<DefKind<'db>> {
        if let Some(target) = self.key.strip_prefix("alias:") {
            return crate::target::resolve_alias(db, target);
        }
        let view = self.view(db)?;
        let owner_key = self
            .key
            .split_once('#')
            .map_or(self.key.as_str(), |(owner, _)| owner);
        self.owners(db, owner_key).into_iter().find_map(|owner| {
            // The archive lookup already establishes the exact binary type.
            if self.archive.is_some() && !self.key.contains('#') {
                return Some(DefKind::Type(owner));
            }
            self.member_in_owner(db, view, owner, true)
        })
    }

    /// The matching member in another view of the same class. The usage key
    /// establishes whether the declaration is equivalent across copies.
    pub(crate) fn in_owner<'db>(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        owner: TypeId<'db>,
    ) -> Option<DefKind<'db>> {
        self.member_in_owner(db, view, owner, false)
    }

    fn member_in_owner<'db>(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        owner: TypeId<'db>,
        exact: bool,
    ) -> Option<DefKind<'db>> {
        let Some((_, member)) = self.key.split_once('#') else {
            return Some(DefKind::Type(owner));
        };
        if let Some(name) = member.strip_prefix("alias:") {
            return vlie_def::declared_type_alias(db, view, owner, name).map(DefKind::TypeAlias);
        }
        let decl = vlie_def::type_decl_in(db, view, owner);
        let key = self.index_key();
        let matches = |found: &vlie_def::MemberDecl| {
            let symbol = member_symbol(owner, found);
            Self::of_in(db, view, &symbol)
                .is_some_and(|id| {
                    if exact {
                        id.key == self.key && id.archive == self.archive
                    } else {
                        id.index_key() == key
                    }
                })
                .then_some(symbol)
        };
        if let Some(slot) = member.strip_prefix('~').and_then(|s| s.parse::<u32>().ok()) {
            return matches(&decl.member(db, slot)?);
        }
        let name = member
            .split_once(':')
            .or_else(|| member.split_once('('))
            .map_or(member, |(name, _)| name);
        let named = decl.members_by_name(db, &vlie_def::Name::new(name));
        let found = named.iter().find_map(matches);
        if found.is_some()
            || exact
            || self.usage.is_none()
                && self
                    .key
                    .split_once('#')
                    .is_some_and(|(binary, _)| binary == binary_owner(db, owner))
        {
            return found;
        }
        // A mapped built-in can have another source name, such as removeAt
        // for List.remove(int), or a property standing for a Java method.
        decl.members(db).iter().find_map(matches)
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
pub(crate) fn index_key<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<SmolStr> {
    SymbolId::of_in(db, view, symbol).map(|id| id.index_key())
}

/// The key the usage index stores a class under, as a call's receiver or an
/// expected type.
pub(crate) fn type_index_key<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<SmolStr> {
    index_key(db, view, &DefKind::Type(tid))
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
    if matches!(member.owner.origin(db), DeclOrigin::Bytecode) {
        let decl = vlie_def::type_decl_in(db, view, member.owner);
        if matches!(
            decl.kotlin_member(member.index),
            Some(vlie_stubs::kotlin_model::KotlinMemberInfo::PropertyPart { .. })
        ) && let Some(copy) = decl.class_copy()
            && let Some(stub) = crate::library::class_stub(db, copy.jar_index, &copy.class_path)
            && let Some(found) = stub.members.get(member.index as usize)
            && let Some(property) = library_key::property_of(&stub, found)
            && let Some(index) = stub
                .members
                .iter()
                .position(|candidate| std::ptr::eq(candidate, property))
            && let Ok(index) = u32::try_from(index)
        {
            return DefKind::Property(MemberId::new(member.owner, index));
        }
    }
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
fn jvm_class_archive(db: &dyn Db, view: ClassViewKey<'_>, mapped: &str) -> Option<SmolStr> {
    let copy = vlie_def::class_copy_named(db, view, &class_index_name(mapped))?;
    crate::library::archive_hex(db, copy.jar_index)
}

/// The name the classpath index files the JVM class `dotted` under: its
/// package dotted and its nested classes joined by `$`, as its class file
/// names it, so `java.util.Map.Entry` is `java.util.Map$Entry`.
fn class_index_name(dotted: &str) -> String {
    crate::moniker::jvm_binary_name(dotted).replace('/', ".")
}

fn binary_owner(db: &dyn Db, owner: TypeId<'_>) -> String {
    let fqn = owner.fqn(db);
    let mut name = fqn.package.replace('.', "/");
    if !name.is_empty() {
        name.push('/');
    }
    name.push_str(&fqn.class_path.join("$"));
    name
}

/// The bytecode owners that share a JVM binary identity. Resolve each
/// owner as a classpath type; the reader still picks its own archive copy.
pub(crate) fn equivalent_owners<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Vec<TypeId<'db>> {
    let dotted = binary_owner(db, owner).replace(['/', '$'], ".");
    let mapped = vlie_def::jvm_mapped_name(&dotted, vlie_common::TargetPlatform::Jvm);
    let mut owners = vec![owner];
    for name in std::iter::once(mapped)
        .chain(vlie_def::kotlin_mapped_name(mapped))
        .chain(vlie_def::kotlin_inherited_name(mapped))
    {
        if name == dotted {
            continue;
        }
        let binary = crate::moniker::jvm_binary_name(name);
        let (package, classes) = binary
            .rsplit_once('/')
            .map_or((String::new(), binary.as_str()), |(package, classes)| {
                (package.replace('/', "."), classes)
            });
        let mut classes = classes.split('$');
        let Some(top) = classes.next() else {
            continue;
        };
        let Some(tid) = vlie_def::classpath_type_id(db, &package, top).and_then(|top| {
            classes.try_fold(top, |tid, name| {
                vlie_def::declared_nested_type_id(db, tid, &SmolStr::new(name))
            })
        }) else {
            continue;
        };
        if !owners.contains(&tid) {
            owners.push(tid);
        }
    }
    owners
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

    /// A source alias's serialized identity resolves to its own declaration.
    #[test]
    fn a_type_alias_symbol_id_selects_the_alias() {
        let text = "package q\ntypealias Side = Int\nfun use(s: Side) = s\n";
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_kotlin(text);
        fixture.seal_workspace();
        let db = fixture.db();
        let offset = TextSize::from(text.find("Side").unwrap() as u32);
        let symbol = crate::symbol_at(db, file, offset).unwrap();
        assert!(matches!(symbol, DefKind::TypeAlias(_)));
        let identity = SymbolId::of(db, &symbol).unwrap();
        let serialized = serde_json::to_string(&identity).unwrap();
        let restored: SymbolId = serde_json::from_str(&serialized).unwrap();
        assert!(restored.resolve(db) == Some(symbol));
    }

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

    /// Metadata-only overloads with equal erasures retain separate slots.
    #[test]
    fn klib_overloads_only_use_archive_slots_when_erasure_collides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.klib");
        std::fs::write(
            &path,
            include_bytes!("../tests/fixtures/library-copies/metadata.klib"),
        )
        .unwrap();
        let index = vlie_stubs::JarClassIndex::build_from_path(&path, None).unwrap();
        let stub = index
            .iter()
            .filter_map(|(name, _)| index.builtin_stub(name))
            .find(|stub| stub.members.iter().any(|member| member.name == "choose"))
            .unwrap();
        let owner = stub.fqn.replace('.', "/");
        let choices: Vec<_> = stub
            .members
            .iter()
            .enumerate()
            .filter(|(_, member)| member.name == "choose")
            .collect();
        let [(first, left), (second, right)] = choices.as_slice() else {
            panic!("expected both compiler-accepted overloads");
        };
        assert!(left.jvm_descriptor.is_empty() && right.jvm_descriptor.is_empty());
        assert_ne!(left.signature.param_types, right.signature.param_types);
        let id = |stub: &vlie_stubs::ClassStub, slot, archive: &str| {
            let (key, usage) = library_key::keys(stub, &owner, slot).unwrap();
            SymbolId {
                key,
                usage,
                archive: Some(archive.into()),
            }
        };
        let first = *first as u32;
        let second = *second as u32;
        assert_ne!(
            id(stub, first, "first").index_key(),
            id(stub, second, "first").index_key()
        );
        assert_ne!(
            id(stub, first, "first").index_key(),
            id(stub, first, "second").index_key()
        );
        let mut unique = stub.clone();
        unique.members = vec![(*left).clone()];
        assert_eq!(
            id(&unique, 0, "first").index_key(),
            id(&unique, 0, "second").index_key()
        );
    }

    #[test]
    fn library_usage_keys_distinguish_jvm_and_metadata_overloads() {
        let member = |name: &str, descriptor: &str| vlie_stubs::MemberStub {
            name: name.into(),
            jvm_descriptor: descriptor.into(),
            ..Default::default()
        };
        let choose = |arg: &str| vlie_stubs::MemberStub {
            signature: vlie_stubs::MemberSignature {
                param_types: vec![vlie_stubs::TypeRef::generic(
                    "kotlin.collections.List",
                    vec![vlie_stubs::TypeArg::Type(vlie_stubs::TypeRef::Single(
                        arg.into(),
                    ))],
                )],
                return_type: Some(vlie_stubs::TypeRef::Single("kotlin.Int".into())),
                ..Default::default()
            },
            ..member("choose", "")
        };
        let stub = vlie_stubs::ClassStub {
            fqn: "p.OverloadsKt".into(),
            members: vec![
                member("hit-pBEZErg", "(I)I"),
                member("hit-gwq2Ob4", "(I)I"),
                choose("kotlin.Int"),
                choose("kotlin.String"),
                member("unique", ""),
            ],
            ..Default::default()
        };
        let id = |index, archive: &str| {
            let (key, usage) = library_key::keys(&stub, "p/OverloadsKt", index).unwrap();
            SymbolId {
                key,
                usage,
                archive: Some(archive.into()),
            }
        };
        assert_eq!(id(0, "0a1b").index_key(), "p/OverloadsKt#hit-pBEZErg:(I)I");
        assert_ne!(id(0, "0a1b").index_key(), id(1, "0a1b").index_key());
        assert_eq!(id(0, "0a1b").index_key(), id(0, "0b1c").index_key());
        assert_ne!(id(2, "0a1b").index_key(), id(3, "0a1b").index_key());
        assert_ne!(id(2, "0a1b").index_key(), id(2, "0b1c").index_key());
        assert_eq!(id(4, "0a1b").index_key(), id(4, "0b1c").index_key());
    }
}
