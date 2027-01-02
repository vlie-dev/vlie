// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Set-up of the tests: a sealed one-file Kotlin workspace, the inference
//! context of its last function, and look-ups in that body.

use vlie_hir_queries::{
    BindingId, Expr, ExprId, Literal, LiteralKind, file_functions, function_body,
};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb};

/// A sealed workspace of one Kotlin file.
pub fn kotlin(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    (db, file)
}

/// A fresh context of the last function that `file` declares outside a body.
pub fn context(db: &dyn Db, file: SourceFile) -> InferenceContext<'_> {
    let function = file_functions(db, file)
        .into_iter()
        .rfind(|function| function.inner(db).is_empty())
        .expect("a function");
    InferenceContext::new(
        db,
        function,
        function_body(db, function),
        file_import_map(db, file),
    )
}

/// The body's one call of `name`.
pub fn call<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    let label = format!("{name}()");
    let calls: Vec<_> = exprs(ctx)
        .into_iter()
        .filter(|&expr| label_of(ctx, expr) == label)
        .collect();
    assert_eq!(calls.len(), 1, "the body calls `{name}` once");
    calls[0]
}

/// Every expression of the body.
pub fn exprs<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect()
}

/// The body's binding of `name`.
pub fn binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("a binding of that name")
}

/// How the expression is written, short enough to list a scope by: a call as
/// `f()`, a member as `.p`, a name and an integer as they are, and everything
/// else by its form.
pub fn label_of(ctx: &InferenceContext<'_>, expr: ExprId<'_>) -> String {
    let body = &ctx.bwsm.body;
    match &body.exprs[expr] {
        Expr::Call { method_name, .. } => format!("{method_name}()"),
        Expr::FieldAccess { name, .. } => format!(".{name}"),
        Expr::LocalRef(binding) => body.bindings[*binding].name.to_string(),
        Expr::Path(path) => path.segments.join("."),
        Expr::Literal(Literal {
            kind: LiteralKind::Int(value),
        }) => value.to_string(),
        Expr::SafeCall { .. } => "?.".to_owned(),
        Expr::Elvis { .. } => "?:".to_owned(),
        Expr::Lambda { .. } => "fn".to_owned(),
        Expr::Block { .. } => "{}".to_owned(),
        Expr::If { .. } => "if".to_owned(),
        Expr::Match { .. } => "when".to_owned(),
        Expr::Try { .. } => "try".to_owned(),
        Expr::NewAnonymous { .. } => "object".to_owned(),
        _ => "other".to_owned(),
    }
}
