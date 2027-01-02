// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `vlie_type_hierarchy::kotlin_nullability`.

use vlie_core::FileId;
use vlie_declaration_index::{
    ClassViewKey, resolve_type_id_in_view, source_method_type_param_owner,
};
use vlie_declaration_types::ItemLoc;
use vlie_salsa::{Db, DeclOrigin, FqName, Language, TestDb, TypeId, WellKnownType};
use vlie_type_hierarchy::kotlin_nullability::{definitely_non_null, holds_null, non_null};
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancement, WarningEnhancementOrigin,
};
use vlie_type_views::kotlin_view::{builtin, top_class, value_type};

fn resolve_in<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected to resolve `{pkg}.{name}`"))
}

fn tp<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16, null: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::TypeParam { owner, index }, null)
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    null: Nullability,
) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: args.into_boxed_slice(),
        outer: None,
    };
    Type::new(db, kind, null)
}

fn inter<'db>(db: &'db dyn Db, parts: Vec<Type<'db>>, null: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::Intersection(parts.into_boxed_slice()), null)
}

fn flex<'db>(db: &'db dyn Db, lower: Type<'db>, upper: Type<'db>, null: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::Flexible { lower, upper }, null)
}

fn cap<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    site: u32,
    null: Nullability,
) -> Type<'db> {
    let kind = TypeKind::Captured {
        owner,
        index: 0,
        upper,
        lower,
        site: CaptureSite::Expression(site),
        siblings: Box::new([]),
    };
    Type::new(db, kind, null)
}

mod holds_null;
mod non_null;
