// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_index::{
    ClassViewKey, kotlin_builtin_type_id_in_view, resolve_type_id_in_view, type_decl_in,
};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    BodyOwner, FunctionLoc, InnerClass, InnerMember, InnerStep, anonymous_class_type_id,
    function_body, local_class_type_id, method_type_param_owner,
};
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, DeclOrigin, FqName, SchemaLocation, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PUBLIC, ACC_STATIC, ACC_SUPER, ClassFileBuilder,
    ClassSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_hierarchy::declared_bounds::{
    applied_bound_parts_in_view, bound_is_cyclic, bound_is_erroneous, declared_bound_types,
    declared_bounds_as_written, function_type_params, leftmost_declared_bound,
    type_param_bound_classes, type_param_bound_siblings, type_parameter_upper_bounds,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn install_declared_bounds_classpath(fixture: &mut TestDb) {
    let collections_max = [MethodSpec::new("max", "(Ljava/util/Collection;)Ljava/lang/Object;")
        .access(ACC_PUBLIC | ACC_STATIC)
        .sig(
            "<T:Ljava/lang/Object;:Ljava/lang/Comparable<-TT;>;>(Ljava/util/Collection<+TT;>;)TT;",
        )];
    let optional_or_else_throw = [MethodSpec::new(
        "orElseThrow",
        "(Ljava/util/function/Supplier;)Ljava/lang/Object;",
    )
    .access(ACC_PUBLIC)
    .sig("<X:Ljava/lang/Throwable;>(Ljava/util/function/Supplier<+TX;>;)TT;^TX;")
    .exceptions(&["java/lang/Throwable"])];
    install_memory_classpath(
        fixture.db_mut(),
        &[
            (
                "java/lang/Object",
                ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").no_super()),
            ),
            (
                "java/lang/Throwable",
                ClassFileBuilder::build(&ClassSpec::new("java/lang/Throwable")),
            ),
            (
                "java/lang/Comparable",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/lang/Comparable")
                        .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                        .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                ),
            ),
            (
                "java/lang/Enum",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/lang/Enum")
                        .access(ACC_PUBLIC | ACC_ABSTRACT | ACC_SUPER)
                        .interfaces(&["java/lang/Comparable"])
                        .sig(
                            "<E:Ljava/lang/Enum<TE;>;>Ljava/lang/Object;Ljava/lang/Comparable<TE;>;",
                        ),
                ),
            ),
            (
                "java/util/Collection",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/Collection")
                        .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                        .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;"),
                ),
            ),
            (
                "java/util/Collections",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/Collections").methods(&collections_max),
                ),
            ),
            (
                "java/util/function/Supplier",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/function/Supplier")
                        .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                        .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                ),
            ),
            (
                "java/util/Optional",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/Optional")
                        .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER)
                        .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                        .methods(&optional_or_else_throw),
                ),
            ),
        ],
    );
}

mod function_and_parts;
mod validation;
mod written_and_bytecode;
