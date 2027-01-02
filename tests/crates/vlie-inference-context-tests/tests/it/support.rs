// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Set-up shared by the modules: a sealed one-file database, the inference
//! context of one of its bodies, and look-ups in that body.

use vlie_hir_queries::{
    Expr, ExprId, FunctionLoc, InferenceResult, body_base_offset, file_functions, function_body,
};
use vlie_inference_context::InferenceContext;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind,
};

/// A sealed workspace of one Java file.
pub fn java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

/// A sealed workspace of one Kotlin file.
pub fn kotlin(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    (db, file)
}

/// The fresh context of the body at `index` of [`file_functions`]: the file's
/// declared bodies in written order, then those of local and anonymous classes.
pub fn context(db: &dyn Db, file: SourceFile, index: usize) -> InferenceContext<'_> {
    context_of(db, file, file_functions(db, file)[index])
}

/// The fresh context of `function`, a body of `file`.
pub fn context_of<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    function: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let body = function_body(db, function);
    InferenceContext::new(db, function, body, file_import_map(db, file))
}

/// The first expression of the body, in allocation order, that `wanted`
/// accepts.
pub fn expr_where<'db>(
    ctx: &InferenceContext<'db>,
    wanted: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| wanted(expr).then_some(id))
        .expect("an expression of the wanted form")
}

/// The body's first call of `name`.
pub fn call_of<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    expr_where(
        ctx,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name == name),
    )
}

/// How `expr` is written in the file, empty for an expression with no source.
pub fn written(ctx: &InferenceContext<'_>, expr: ExprId<'_>) -> String {
    let file = ctx.db.lookup_file(ctx.file).expect("the file of the body");
    let base = body_base_offset(ctx.db, ctx.func);
    let range = ctx.bwsm.source_map.expr_range_at(expr, base);
    file.content(ctx.db)[range].trim().to_string()
}

/// How each of `exprs` is written, in the order of the alphabet.
pub fn sources<'db>(
    ctx: &InferenceContext<'db>,
    exprs: impl IntoIterator<Item = ExprId<'db>>,
) -> Vec<String> {
    let mut sources: Vec<_> = exprs.into_iter().map(|expr| written(ctx, expr)).collect();
    sources.sort();
    sources
}

/// The first expression of the body, in allocation order, written as `source`.
pub fn at<'db>(ctx: &InferenceContext<'db>, source: &str) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (written(ctx, id) == source).then_some(id))
        .unwrap_or_else(|| panic!("an expression written as {source}"))
}

/// The top-level class `name` that `file` declares in the root package.
pub fn class_id<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> TypeId<'db> {
    let origin = DeclOrigin::Source(file.file_id(db));
    TypeId::new(db, origin, FqName::from_segments("", &[name]))
}

/// The non-null type of the body's top-level class `name`, applied to `args`.
pub fn class_of<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    let file = ctx.db.lookup_file(ctx.file).expect("the file of the body");
    let kind = TypeKind::Applied {
        base: class_id(ctx.db, file, name),
        args: args.into(),
        outer: None,
    };
    Type::new(ctx.db, kind, Nullability::NotNull)
}

/// The open variable of the first type argument of `call`.
pub fn open_variable<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> Type<'db> {
    let kind = TypeKind::InferVar {
        id: ctx.pcla.variable(call, 0),
        flavour: InferVarFlavour::BuilderReceiver,
    };
    Type::new(ctx.db, kind, Nullability::NotNull)
}

/// The capture of `out upper` as the first argument of the class `owner`,
/// which lives no longer than the invocation it is a receiver of.
pub fn receiver_capture<'db>(db: &'db dyn Db, owner: TypeId<'db>, upper: Type<'db>) -> Type<'db> {
    let bounds = CaptureBounds {
        index: 0,
        upper,
        lower: None,
    };
    Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[bounds],
        Nullability::NotNull,
    )[0]
}

/// The result of the body with what the test recorded, without captured
/// subjects, discarded lambdas or lowering facts.
pub fn finished<'db>(ctx: InferenceContext<'db>) -> InferenceResult<'db> {
    let (result, facts) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| Vec::new(),
        |_| panic!("lowering facts were not asked for"),
    );
    assert!(facts.is_none());
    result
}
