// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for `vlie_type_hierarchy::type_resolve`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, SourceView, declared_nested_type_id, declared_nested_type_id_in, resolve_type_id,
    resolve_type_id_in_view,
};
use vlie_hir_queries::{
    anonymous_class_type_id, file_functions, function_body, local_class_type_id,
};
use vlie_item_tree::{
    Annotation, Name, PrimitiveType as ItemPrimitiveType, TypeRef, WildcardBound,
};
use vlie_name_resolution::file_import_map;
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, Language, TestDb, TypeId,
};
use vlie_test_mocks::classpath::{
    ACC_PUBLIC, ClassFileBuilder, ClassSpec, InnerClassSpec, MemoryClasspathReader,
    install_memory_classpath,
};
use vlie_type_hierarchy::type_resolve::{
    BodyTypeName, class_type, enclosing_class_type_param, enclosing_type_of, enclosing_type_of_ref,
    primitive_type, resolve_classfile_type_ref, resolve_type_ref_impl,
    resolve_type_ref_with_optional_type_params_scoped, resolve_type_ref_with_owner,
    resolve_type_ref_with_type_params, resolve_type_ref_with_type_params_scoped,
    substitute_enclosing, type_args_as_types,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

mod classfile_refs;
mod enclosing;
mod enclosing_params_and_basics;
mod owner_and_lexical;
mod resolve_ref;
mod scoped_params;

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

fn named_ref(
    qualifier: &[&str],
    name: &str,
    type_args: Vec<TypeRef>,
    nullable: Nullability,
) -> TypeRef {
    TypeRef::Named {
        qualifier: qualifier.iter().copied().map(Name::new).collect(),
        name: Name::new(name),
        type_args: type_args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable,
    }
}

fn plain_class_bytes(internal_name: &str) -> Vec<u8> {
    ClassFileBuilder::build(&ClassSpec::new(internal_name).major(65))
}

fn outer_class_bytes(internal_name: &str, signature: &str) -> Vec<u8> {
    ClassFileBuilder::build(&ClassSpec::new(internal_name).major(65).sig(signature))
}

fn inner_class_bytes(inner_internal: &str, outer_internal: &str, simple: &str) -> Vec<u8> {
    ClassFileBuilder::build(&ClassSpec::new(inner_internal).major(65).inner_classes(&[
        InnerClassSpec {
            inner: inner_internal,
            outer: outer_internal,
            simple,
            access: ACC_PUBLIC,
        },
    ]))
}
