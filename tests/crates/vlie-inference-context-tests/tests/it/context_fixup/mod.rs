// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The completion of a walk to its result: which facts it publishes, and that
//! no solver state is left in any of them.

use rowan::{TextRange, TextSize};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Expr, ExprId, FunctionLoc, PatId, file_functions, function_body,
};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{PrimitiveType, Type, TypeArg};

use crate::support::{call_of, class_id, class_of, java, kotlin};

mod definitions;
mod diagnostics;
mod facts;
mod flow;
mod generated;
mod initializer;
mod lambdas;
mod lowering;
mod smart_casts;
mod types;

fn int(db: &dyn Db) -> Type<'_> {
    Type::new_primitive(db, PrimitiveType::Int)
}

fn boolean(db: &dyn Db) -> Type<'_> {
    Type::new_primitive(db, PrimitiveType::Boolean)
}

/// `Box<argument>` of the body's top-level class `Box`.
fn boxed<'db>(ctx: &InferenceContext<'db>, argument: TypeArg<'db>) -> Type<'db> {
    class_of(ctx, "Box", &[argument])
}

/// Say that the first type argument of `call`, an open variable until the
/// walk ends, turned out to be `solution`.
fn solve<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>, solution: Type<'db>) {
    let arguments = (box_class(ctx), vec![solution]);
    ctx.in_progress.method_type_args.insert(call, arguments);
}

/// The body's top-level class `Box`.
fn box_class<'db>(ctx: &InferenceContext<'db>) -> TypeId<'db> {
    let file = ctx.db.lookup_file(ctx.file).expect("the file of the body");
    class_id(ctx.db, file, "Box")
}

/// The local of `body` named `name`.
fn local<'db>(db: &'db dyn Db, body: FunctionLoc<'db>, name: &str) -> BindingId<'db> {
    let body = function_body(db, body);
    let mut bindings = body.body.bindings.iter();
    bindings
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("the local")
}

/// The pattern that declares the local `name`.
fn pattern<'db>(ctx: &InferenceContext<'db>, name: &str) -> PatId<'db> {
    let body = &ctx.bwsm.body;
    let mut patterns = body.pats.iter();
    patterns
        .find_map(|(id, pat)| match pat {
            vlie_hir_queries::Pat::Bind { binding, .. } if body.bindings[*binding].name == name => {
                Some(id)
            }
            _ => None,
        })
        .expect("the pattern")
}

/// The first argument of the body's first call of `name`.
fn argument<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    match &ctx.bwsm.body.exprs[call_of(ctx, name)] {
        Expr::Call { args, .. } => args[0],
        _ => unreachable!("a call"),
    }
}

/// The body of `file` that calls `name`.
fn body_calling<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> FunctionLoc<'db> {
    let calls =
        |function: FunctionLoc<'db>| {
            function_body(db, function).body.exprs.iter().any(
                |(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == name),
            )
        };
    let functions = file_functions(db, file);
    *functions
        .iter()
        .find(|function| calls(**function))
        .expect("a body with the call")
}

/// A diagnostic of no consequence at the offset `at`.
fn report(at: u32) -> Diagnostic {
    let range = TextRange::at(TextSize::from(at), TextSize::from(1));
    Diagnostic::new(DiagnosticKind::KMutablePropertySmartcastImpossible, range)
}
