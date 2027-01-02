// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for `vlie_type_hierarchy::supertypes::raw`.

use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, SourceView, classpath_type_id, declared_nested_type_id, resolve_type_id,
    resolve_type_id_in_view,
};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_hir_queries::{
    anonymous_class_type_id, file_functions, function_body, local_class_type_id,
};
use vlie_item_tree::PrimitiveType as ItemPrimitiveType;
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ClassFileBuilder, ClassSpec, InnerClassSpec, install_memory_classpath,
};
use vlie_type_hierarchy::supertypes::raw::{
    SupertypeView, erased_class_type, erased_enclosing, is_generic_class, is_raw_class_type,
    object_type, supertype_view, type_arg_from_supertype_arg,
};
use vlie_type_model::{IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

mod classification;
mod function_and_primitive_args;
mod supertype_args;
mod supertype_views;

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer,
        },
        nullability,
    )
}

fn bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, Vec::new(), None, Nullability::NotNull)
}

fn class_bytes(internal_name: &str, superclass: &str) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(internal_name)
            .major(52)
            .super_class(superclass),
    )
}

fn class_bytes_with_signature(internal_name: &str, superclass: &str, signature: &str) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(internal_name)
            .major(65)
            .super_class(superclass)
            .sig(signature),
    )
}

fn inner_class_bytes(
    inner_internal: &str,
    outer_internal: &str,
    simple: &str,
    inner_flags: u16,
) -> Vec<u8> {
    ClassFileBuilder::build(&ClassSpec::new(inner_internal).major(65).inner_classes(&[
        InnerClassSpec {
            inner: inner_internal,
            outer: outer_internal,
            simple,
            access: inner_flags,
        },
    ]))
}
