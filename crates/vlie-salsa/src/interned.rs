// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Interned handles (`Name`, `InternedPath`, `JarId`, `TypeId`) and value struct `MemberId`.

use smol_str::SmolStr;

use crate::core_types::{DeclOrigin, FqName};

/// Interned identifier or rule-code text.
#[salsa::interned(debug)]
pub struct Name {
    #[returns(clone)]
    pub text: SmolStr,
}

/// Interned logical or class-entry path string.
#[salsa::interned]
pub struct InternedPath {
    #[returns(clone)]
    pub path: SmolStr,
}

/// Interned identity of one classpath archive view (path, content hash,
/// optional multi-release target, and optional KMP source set).
#[salsa::interned]
pub struct JarId {
    /// JAR path as a UTF-8 string. Using [`SmolStr`] avoids a `PathBuf` heap
    /// allocation per interning call; small paths are stored inline.
    #[returns(ref)]
    pub path: SmolStr,
    #[returns(clone)]
    pub hash: [u8; 16],
    /// The Java release the archive is read at, as [`crate::JarEntry::release`]
    /// says; part of the identity, so each release gets its own index.
    #[returns(clone)]
    pub release: Option<u16>,
    /// The source set of a Kotlin Multiplatform composite metadata archive
    /// the entry reads, as [`crate::JarEntry::source_set`] says; part of the
    /// identity, so each source set gets its own index.
    #[returns(ref)]
    pub source_set: Option<SmolStr>,
}

/// Interned identity of a declared type, pairing its [`DeclOrigin`] with its
/// [`FqName`].
#[salsa::interned(debug, constructor = new_raw)]
pub struct TypeId {
    /// Where the type is declared, borrowed from the interned value; see
    /// [`TypeId::origin`] for an owned copy.
    #[get(origin_ref)]
    #[returns(ref)]
    pub origin: DeclOrigin,
    /// The type's name, borrowed from the interned value; see
    /// [`TypeId::fqn`] for an owned copy.
    #[get(fqn_ref)]
    #[returns(ref)]
    pub fqn: FqName,
}

impl<'db> TypeId<'db> {
    /// Interns the type `origin` declares under `fqn`. A declaration in a
    /// refining view of a shared Kotlin multiplatform file is named by its
    /// declaring file ([`crate::declaring_file`]), so it has one identity in
    /// every compilation that reads the file and no view mints a second one.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one constructor allowed to intern, because it names the declaring file"
    )]
    pub fn new(db: &'db dyn crate::Db, origin: DeclOrigin, fqn: FqName) -> Self {
        Self::new_raw(db, origin.in_declaring_file(db), fqn)
    }

    /// An owned copy of [`TypeId::fqn_ref`], for a caller that keeps or takes
    /// apart the name.
    pub fn fqn(self, db: &'db dyn crate::Db) -> FqName {
        self.fqn_ref(db).clone()
    }

    /// An owned copy of [`TypeId::origin_ref`], for a caller that keeps or
    /// takes apart the origin. An anonymous or local class's origin holds
    /// boxed paths, so a hot path that only tests the origin, such as
    /// computing a type's flags, borrows it instead.
    pub fn origin(self, db: &'db dyn crate::Db) -> DeclOrigin {
        self.origin_ref(db).clone()
    }
}

/// Positional identifier of a member within an owner declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MemberId {
    /// Raw owner identifier.
    pub owner_id: u32,
    /// Document-order member index within the owner.
    pub index: u32,
}

impl MemberId {
    /// Creates a [`MemberId`] from its owner id and member index.
    pub fn new(owner_id: u32, index: u32) -> Self {
        Self { owner_id, index }
    }
}

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;
    use vlie_common::FileId;

    use super::*;
    use crate::VlieDatabase;

    #[test]
    fn interned_handles_deduplicate_by_identity() {
        let db = VlieDatabase::new();

        let n1 = Name::new(&db, SmolStr::new("foo"));
        let n2 = Name::new(&db, SmolStr::new("foo"));
        let n3 = Name::new(&db, SmolStr::new("bar"));
        assert_eq!(n1, n2);
        assert_ne!(n1, n3);
        assert_eq!(n1.text(&db), "foo");

        let p1 = InternedPath::new(&db, SmolStr::new("a/B.class"));
        let p2 = InternedPath::new(&db, SmolStr::new("a/B.class"));
        assert!(p1 == p2);
        assert_eq!(p1.path(&db), "a/B.class");

        let j_base = JarId::new(&db, SmolStr::new("lib.jar"), [1; 16], None, None);
        let j_rel17 = JarId::new(&db, SmolStr::new("lib.jar"), [1; 16], Some(17), None);
        let j_kmp = JarId::new(
            &db,
            SmolStr::new("lib.jar"),
            [1; 16],
            None,
            Some(SmolStr::new("commonMain")),
        );
        assert!(j_base != j_rel17);
        assert!(j_base != j_kmp);
        assert_eq!(j_rel17.release(&db), Some(17));
        assert_eq!(j_kmp.source_set(&db).as_deref(), Some("commonMain"));

        let fqn = FqName::from_segments("p", &["C"]);
        let t1 = TypeId::new(&db, DeclOrigin::Source(FileId::new(0)), fqn.clone());
        let t2 = TypeId::new(&db, DeclOrigin::Source(FileId::new(0)), fqn.clone());
        let t3 = TypeId::new(&db, DeclOrigin::Bytecode, fqn.clone());
        assert_eq!(t1, t2);
        assert_ne!(t1, t3);
        assert_eq!(t1.fqn(&db), fqn);
        assert_eq!(t1.fqn_ref(&db), &fqn);
        assert_eq!(t1.origin(&db), DeclOrigin::Source(FileId::new(0)));
        assert_eq!(t1.origin_ref(&db), &DeclOrigin::Source(FileId::new(0)));

        let m = MemberId::new(7, 2);
        assert_eq!((m.owner_id, m.index), (7, 2));
    }
}
