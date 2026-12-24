// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Interned structs: Name, InternedPath, JarId, TypeId, Type, ScopeId, MemberId.

use smol_str::SmolStr;

use crate::FileId;
use crate::core_types::{DeclOrigin, FqName};

#[salsa::interned(debug)]
pub struct Name {
    #[returns(clone)]
    pub text: SmolStr,
}

#[salsa::interned]
pub struct InternedPath {
    #[returns(clone)]
    pub path: SmolStr,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MemberId {
    pub owner_id: u32,
    pub index: u32,
}

impl MemberId {
    pub fn new(owner_id: u32, index: u32) -> Self {
        Self { owner_id, index }
    }
}

#[salsa::interned]
pub struct ScopeId {
    #[returns(clone)]
    pub file: FileId,
    #[returns(clone)]
    pub scope_path: Box<[u32]>,
}
