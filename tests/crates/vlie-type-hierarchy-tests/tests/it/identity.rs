// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    FunctionLoc, InnerClass, InnerMember, InnerStep, anonymous_class_type_id, function_body,
    local_class_type_id,
};
use vlie_item_tree::{Annotation, Name};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PUBLIC, ACC_SUPER, AnnSpec, ClassFileBuilder,
    ClassSpec, install_memory_classpath,
};
use vlie_type_hierarchy::declared_bounds::function_type_params;
use vlie_type_hierarchy::identity::{
    is_value_based, is_value_based_class, names_annotation, param_requires_identity,
    type_param_requires_identity, value_based_where_identity_expected,
};
use vlie_type_model::{
    CaptureBounds, CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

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

fn applied_args<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: impl Into<Box<[TypeArg<'db>]>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn make_annotation(qualifier: Option<&[&str]>, name: &str) -> Annotation {
    Annotation {
        name: Name::new(name),
        qualifier: qualifier.map(|segs| segs.iter().copied().map(Name::new).collect()),
        arguments: Box::new([]),
        use_site: None,
    }
}

fn install_identity_classpath(fixture: &mut TestDb) {
    let value_based = [AnnSpec::vis("Ljdk/internal/ValueBased;")];
    install_memory_classpath(
        fixture.db_mut(),
        &[
            (
                "java/lang/Object",
                ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").no_super()),
            ),
            (
                "java/lang/String",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/lang/String").access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER),
                ),
            ),
            (
                "java/lang/Integer",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/lang/Integer")
                        .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER)
                        .anns(&value_based),
                ),
            ),
            (
                "java/util/Optional",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/Optional")
                        .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER)
                        .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                        .anns(&value_based),
                ),
            ),
            (
                "java/util/List",
                ClassFileBuilder::build(
                    &ClassSpec::new("java/util/List")
                        .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                        .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;"),
                ),
            ),
        ],
    );
}

mod annotations;
mod expectations;
mod value_based;
