// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

pub(crate) fn context<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    item: u32,
    member: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(item), member);
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    )
}

pub(crate) fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, "", name).expect("source type resolves")
}

pub(crate) fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

pub(crate) fn function<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend: false,
        },
        nullability,
    )
}

// Receiver lookup's link-time port is wired to the member attribution owner
// in this test binary. Flow narrowing is outside the tested unit.
inventory::submit! {
    vlie_inference_context::walk_query_hooks::ResolveHooksProvider {
        resolve_type_ref_in_body_scope: vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope,
        kotlin_member_hidden: vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden,
        resolve_narrow_target: |_, _| None,
    }
}

// Script implicit-return reads through the shared in-memory port.
inventory::submit! { vlie_test_mocks::body_inference::PROVIDER }
