// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

pub(crate) fn kotlin(body: &str) -> (TestDb, vlie_salsa::FileId) {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(body);
    fixture.seal_workspace();
    (fixture, file)
}

pub(crate) fn java(body: &str) -> (TestDb, vlie_salsa::FileId) {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(body);
    fixture.seal_workspace();
    (fixture, file)
}

pub(crate) fn context<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::FileId,
    item: u32,
    member: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(item), member);
    let sf = db.lookup_file(file).expect("source file in fixture");
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, sf),
    )
}

pub(crate) fn nominal<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, &[name]),
    )
}

pub(crate) fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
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

pub(crate) fn array<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::NotNull)
}

pub(crate) fn flexible<'db>(db: &'db dyn Db, lower: Type<'db>, upper: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    )
}

pub(crate) fn exprs<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&vlie_hir_queries::Expr<'db>) -> bool,
) -> Vec<vlie_hir_queries::ExprId<'db>> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| predicate(expr).then_some(id))
        .collect()
}

pub(crate) fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> vlie_inference_context::state::Candidate<'db> {
    vlie_inference_receiver_lookup::call_site::function_invoke_candidate(
        ctx,
        Type::new_error(ctx.db),
        params,
        ret,
    )
}
