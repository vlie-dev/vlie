// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types that a piece of source declares.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

/// One source file and the types of its classes.
pub struct Declarations {
    fixture: TestDb,
    file: FileId,
}

impl Declarations {
    pub fn kotlin(source: &str) -> Self {
        let (mut fixture, file) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let file = file.file_id(fixture.db());
        Self { fixture, file }
    }

    /// A Kotlin source with the classes at the top of both hierarchies, which
    /// no file declares otherwise.
    pub fn kotlin_with_top_classes(source: &str) -> Self {
        let (mut fixture, file) = TestDb::single_kotlin(source);
        fixture.add_kotlin("package kotlin\nopen class Any");
        fixture.add_java("package java.lang; public class Object {}");
        fixture.seal_workspace();
        let file = file.file_id(fixture.db());
        Self { fixture, file }
    }

    pub fn java(source: &str) -> Self {
        let (mut fixture, file) = TestDb::single_java(source);
        fixture.seal_workspace();
        let file = file.file_id(fixture.db());
        Self { fixture, file }
    }

    pub fn db(&self) -> &dyn Db {
        self.fixture.db()
    }

    /// The view that a body of the file reads its classes through.
    pub fn view(&self) -> ClassViewKey<'_> {
        ClassViewKey::of_file(self.db(), self.file)
    }

    pub fn class(&self, name: &str) -> TypeId<'_> {
        TypeId::new(
            self.db(),
            DeclOrigin::Source(self.file),
            FqName::from_segments("", &[name]),
        )
    }

    /// The type that `text` writes: `A`, `A?`, or a platform type `A!`.
    pub fn ty(&self, text: &str) -> Type<'_> {
        self.generic(text, &[])
    }

    /// The class that `text` writes, as [`Self::ty`] reads it, with `args`.
    pub fn generic<'db>(&'db self, text: &str, args: &[Type<'db>]) -> Type<'db> {
        let (name, nullability) = if let Some(name) = text.strip_suffix('?') {
            (name, Nullability::Nullable)
        } else if let Some(name) = text.strip_suffix('!') {
            (name, Nullability::Unknown)
        } else {
            (text, Nullability::NotNull)
        };
        let kind = TypeKind::Applied {
            base: self.class(name),
            args: args.iter().map(|arg| TypeArg::Invariant(*arg)).collect(),
            outer: None,
        };
        Type::new(self.db(), kind, nullability)
    }

    /// The type variable with the given number that `owner` declares.
    pub fn variable(&self, owner: &str, index: u16) -> Type<'_> {
        let owner = self.class(owner);
        Type::new(
            self.db(),
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    }

    pub fn intersection<'db>(
        &'db self,
        parts: &[Type<'db>],
        nullability: Nullability,
    ) -> Type<'db> {
        Type::new(self.db(), TypeKind::Intersection(parts.into()), nullability)
    }

    /// A type that the call under inference hasn't solved yet.
    pub fn unsolved(&self) -> Type<'_> {
        let kind = TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        };
        Type::new(self.db(), kind, Nullability::NotNull)
    }
}
