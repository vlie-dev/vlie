// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The captures of mutually bounded type parameters, for unit tests.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg, TypeKind};

/// A workspace that declares the classes of a [`MutualCaptures`].
pub fn mutual_db() -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(
        "interface Shape<S extends Shape<S, P>, P extends Para<S, P>> {} \
         interface Para<S extends Shape<S, P>, P extends Para<S, P>> {} \
         interface Show<S extends Shape<S, P>, P extends Para<S, P>> {} \
         interface Box<T> {}",
    );
    db.seal_workspace();
    (db, file)
}

/// The captures of `Show<?, ?>` at one site.
pub struct MutualCaptures<'db> {
    db: &'db dyn Db,
    /// Class view for the file declaring `Shape`, `Para`, `Show`, and `Box`.
    pub view: ClassViewKey<'db>,
    file: SourceFile,
    /// The capture of `S`, below `Shape<S, P>`.
    pub s: Type<'db>,
    /// The capture of `P`, below `Para<S, P>`.
    pub p: Type<'db>,
}

impl<'db> MutualCaptures<'db> {
    /// Constructs mutually bounded captures of `Show<?, ?>` at `site`.
    pub fn at(db: &'db dyn Db, file: SourceFile, site: CaptureSite) -> Self {
        let class = |name| class(db, file, name);
        let show = class("Show");
        let names = || [0, 1].map(|i| Type::capture_self_placeholder(db, show, i));
        let bound = |index, base| CaptureBounds {
            index,
            upper: applied(db, base, names().map(TypeArg::Invariant)),
            lower: None,
        };
        let group = [bound(0, class("Shape")), bound(1, class("Para"))];
        let captures = Type::capture_group(db, show, site, &group, Nullability::Unknown);
        Self {
            db,
            view: ClassViewKey::of_file(db, file.file_id(db)),
            file,
            s: captures[0],
            p: captures[1],
        }
    }

    /// The class `name` of [`mutual_db`] with the type arguments `args`.
    pub fn applied<const N: usize>(&self, name: &str, args: [TypeArg<'db>; N]) -> Type<'db> {
        applied(self.db, class(self.db, self.file, name), args)
    }
}

fn class<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id_from(db, file.file_id(db), "", name)
        .expect("a declared class")
}

fn applied<'db, const N: usize>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: [TypeArg<'db>; N],
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new(args),
            outer: None,
        },
        Nullability::Unknown,
    )
}
