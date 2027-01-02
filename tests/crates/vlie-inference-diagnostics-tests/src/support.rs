// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::resolve_type_id;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{DiagnosticsConfig, SourceFile, TypeId};
use vlie_test_mocks::{TestDb, inference::body_context};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

pub(crate) fn context(
    db: &TestDb,
    file: SourceFile,
    item: u32,
    member: u32,
) -> InferenceContext<'_> {
    let func = FunctionLoc::of_member(
        db.db(),
        file.file_id(db.db()),
        ItemLoc::top_level(item),
        member,
    );
    body_context(db.db(), func)
}

pub(crate) fn enable(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        kinds
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

pub(crate) fn owner<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> TypeId<'db> {
    resolve_type_id(ctx.db, package, name).expect("test class declaration")
}

pub(crate) fn class<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner(ctx, package, name),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

pub(crate) fn primitive<'db>(ctx: &InferenceContext<'db>, kind: PrimitiveType) -> InferTy<'db> {
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Primitive(kind),
        Nullability::NotNull,
    ))
}

pub(crate) fn exprs<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> Vec<ExprId<'db>> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| predicate(expr).then_some(id))
        .collect()
}

pub(crate) fn calls<'db>(ctx: &InferenceContext<'db>, name: &str) -> Vec<ExprId<'db>> {
    exprs(
        ctx,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name == name),
    )
}

pub(crate) fn count(ctx: &InferenceContext<'_>, kind: DiagnosticKind) -> usize {
    ctx.in_progress
        .diagnostics
        .iter()
        .filter(|d| d.kind == kind)
        .count()
}

pub(crate) fn java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    (db, file)
}

pub(crate) fn snippets<'a>(
    ctx: &InferenceContext<'_>,
    source: &'a str,
    kind: DiagnosticKind,
) -> Vec<&'a str> {
    let base = u32::from(vlie_hir_queries::body_base_offset(ctx.db, ctx.func)) as usize;
    ctx.in_progress
        .diagnostics
        .iter()
        .filter(|d| d.kind == kind)
        .map(|d| {
            let start = base + u32::from(d.range.start()) as usize;
            let end = base + u32::from(d.range.end()) as usize;
            &source[start..end]
        })
        .collect()
}
