// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for `vlie_type_relations::subtype_checker`.

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use vlie_core::{KotlinCompilerVersion, KotlinVersion, Language, TargetPlatform, TargetVersions};
use vlie_declaration_index::{
    ClassViewKey, class_item_for_fqn, declarations_in, kotlin_builtin_type_id,
    kotlin_builtin_type_id_in_view, resolve_type_id_in_view, type_decl_in, workspace_type_index,
};
use vlie_item_tree::{MemberItem, Name, TypeRef, Variance};
use vlie_name_resolution::{file_import_map, resolved_interfaces_in, resolved_superclass_in};
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, TestDb, TypeId,
};
use vlie_test_mocks::capture_fixtures::{MutualCaptures, mutual_db};
use vlie_type_hierarchy::kotlin_nullability::{definitely_non_null, holds_null, non_null};
use vlie_type_hierarchy::supertypes;
use vlie_type_hierarchy::type_resolve::resolve_type_ref_impl;
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind, WarningEnhancementOrigin,
};
use vlie_type_relations::functional::{
    self, FunctionalShape, SamRule, functional_shape, is_functional_interface,
};
use vlie_type_relations::member_parameters::{
    erased_parameter_names, kotlin_member_type, parameter_erasure_name,
};
use vlie_type_relations::subtype_checker::{
    MAX_SUBTYPE_MEMO, SamDescriptorAdaptation, SubtypeChecker, promote_by_declared_variance,
    unbounded_wildcard_parameter, undeclared_jvm_interfaces, variance_owner,
};
use vlie_type_views::function_class::is_kotlin_function_type;
use vlie_type_views::kotlin_view::{
    builtin, kotlin_class, primitive_of_kotlin_class, top_class, unit_type, value_type,
};
use vlie_type_views::platform_reading::canonicalize_type_in_view;

fn new_db() -> TestDb {
    TestDb::new()
}

fn error_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_error(db)
}

fn postponed_ty<'db>(db: &'db dyn Db, raw: u32) -> Type<'db> {
    Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(raw),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    )
}

fn never_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_never(db, Nullability::NotNull)
}

fn never_nullable<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_never(db, Nullability::Nullable)
}

fn unit_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_unit(db)
}

fn int_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Int)
}

fn byte_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Byte)
}

fn char_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Char)
}

fn applied_ty<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn applied_with_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: Some(outer),
        },
        Nullability::NotNull,
    )
}

fn nullable_ty<'db>(ty: Type<'db>, db: &'db dyn Db) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Nullable)
}

fn unknown_ty<'db>(ty: Type<'db>, db: &'db dyn Db) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Unknown)
}

fn make_type_id<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments(package, &[name]),
    )
}

fn object_id<'db>(db: &'db dyn Db) -> TypeId<'db> {
    make_type_id(db, "java.lang", "Object")
}

fn object_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    applied_ty(db, object_id(db), &[])
}

mod assignability;
mod captures_and_sam;
mod core_rules;
mod generics_and_variance;
mod lub_and_edge_cases;
mod rigid_and_memo;
mod strict_and_assignable;
mod supertypes_and_bounds;
