// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The writes that end a fact about a place: those a guard or a loop holds,
//! and those a closure can run between a smart cast and the read that needs
//! it.
//!
//! The capture tests read a small convention from their Kotlin sources. A
//! call named `r1`, `r2`, … reads the local its argument names where the
//! table asks for a verdict. A lambda argument of a function whose name
//! starts with `run` runs in place, and any other closure can run later. An
//! assigned literal has its own type, `broken` the error type, an increment
//! stores an `Int`, and any other value has no type.

mod assigned_targets;
mod captured_writes;
mod concurrent_lambdas;
mod deep_bodies;
mod facts;
mod initializer_flow;
mod later_writes;
mod lowering_entries;
mod object_bodies;
mod qualified_places;
mod resolution_order;
mod stored_types;
mod writing_members;

use vlie_hir_queries::{
    BindingId, Body, Expr, ExprId, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult,
    InitializerFlow, InnerClass, LiteralKind, SparseMap, SparseSet, file_functions, function_body,
    inner_class_bodies,
};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::refinements::{
    CapturedLocals, LocalRead, completed_capture_relation, compute_captured_mutated_locals,
};
use vlie_inference_flow_facts::resolve_local;
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_type_model::{PrimitiveType, Type};

use crate::hooks::infer_bodies_with;
use crate::support::{context_of, kotlin};

/// The type a smart cast gives the read local.
#[derive(Copy, Clone, Debug)]
pub enum Needs {
    /// The value it had: any write breaks that.
    SameValue,
    /// A value of this type: a write of a subtype keeps it.
    Value(PrimitiveType),
}

impl Needs {
    fn narrowed<'db>(self, db: &'db dyn Db) -> Option<Type<'db>> {
        match self {
            Self::SameValue => None,
            Self::Value(primitive) => Some(Type::new_primitive(db, primitive)),
        }
    }
}

/// A local of a body, and the body that declares it.
pub fn local_named<'db>(
    db: &'db dyn Db,
    body: FunctionLoc<'db>,
    name: &str,
) -> (FunctionLoc<'db>, BindingId<'db>) {
    let (binding, _) = function_body(db, body)
        .body
        .bindings
        .iter()
        .find(|(_, binding)| binding.name == name)
        .unwrap_or_else(|| panic!("a local named {name}"));
    (body, binding)
}

/// Whether the callee `name` runs its lambda arguments in place.
fn runs_arguments(name: &str) -> bool {
    name.starts_with("run")
}

/// The lambdas of `body` that run in place.
pub fn in_place_lambdas<'db>(body: &Body<'db>) -> Vec<ExprId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if runs_arguments(method_name) => Some(args),
            _ => None,
        })
        .flatten()
        .filter(|&&arg| matches!(body.exprs[arg], Expr::Lambda { .. }))
        .copied()
        .collect()
}

/// The type of the value `expr` stores.
fn stored_type<'db>(db: &'db dyn Db, body: &Body<'db>, expr: &Expr<'db>) -> Option<Type<'db>> {
    let value = match expr {
        Expr::Assign { value, .. } | Expr::CompoundAssign { value, .. } => value,
        Expr::PreIncrement { .. } | Expr::PostIncrement { .. } => {
            return Some(Type::new_primitive(db, PrimitiveType::Int));
        }
        _ => return None,
    };
    match &body.exprs[*value] {
        Expr::Literal(literal) => match literal.kind {
            LiteralKind::Int(_) => Some(Type::new_primitive(db, PrimitiveType::Int)),
            LiteralKind::Long(_) => Some(Type::new_primitive(db, PrimitiveType::Long)),
            LiteralKind::Null => Some(Type::null_type(db)),
            _ => None,
        },
        Expr::Path(path) if path.segments[..] == ["broken"] => Some(Type::new_error(db)),
        _ => None,
    }
}

/// The writes of `body` whose values have a type.
fn stored_types<'db>(db: &'db dyn Db, body: &Body<'db>) -> Vec<(ExprId<'db>, Type<'db>)> {
    body.exprs
        .iter()
        .filter_map(|(id, expr)| Some((id, stored_type(db, body, expr)?)))
        .collect()
}

/// `function` and every body inside it, `function` first.
fn bodies_inside<'db>(db: &'db dyn Db, function: FunctionLoc<'db>) -> Vec<FunctionLoc<'db>> {
    let hir = function_body(db, function);
    let anonymous = (0..hir.body.anonymous_classes.len() as u32).map(InnerClass::Anonymous);
    let local = (0..hir.body.local_classes.len() as u32).map(InnerClass::Local);
    std::iter::once(function)
        .chain(
            anonymous
                .chain(local)
                .flat_map(|class| inner_class_bodies(db, function, class)),
        )
        .collect()
}

/// What the inference of `function` tells the capture relation, by the
/// convention of this module.
pub fn inferred<'db>(db: &'db dyn Db, function: FunctionLoc<'db>) -> InferenceResult<'db> {
    let hir = function_body(db, function);
    let body = &hir.body;
    let in_place = in_place_lambdas(body);
    let writes = stored_types(db, body);
    InferenceResult::new(
        ExprTypeMap::default(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras {
            capture_value_types: bodies_inside(db, function)
                .into_iter()
                .flat_map(|body| {
                    let hir = function_body(db, body);
                    stored_types(db, &hir.body)
                        .into_iter()
                        .map(move |(id, ty)| (body, id, ty))
                })
                .collect(),
            assignment_value_types: SparseMap::from_entries(writes),
            lambda_invocations: SparseMap::from_entries(
                in_place.iter().map(|&lambda| (lambda, None)).collect(),
            ),
            capture_in_place_closures: SparseSet::from_keys(in_place),
            initializer_flow: Some(Box::new(InitializerFlow::default())),
            ..InferenceExtras::default()
        },
    )
}

/// The Kotlin function `f` whose closures and reads a test describes.
pub struct Scene {
    db: TestDb,
    file: SourceFile,
}

impl Scene {
    /// A scene of the whole file `source`, whose first function is `f`.
    pub fn of_file(source: &str) -> Self {
        infer_bodies_with(inferred);
        let (db, file) = kotlin(source);
        Self { db, file }
    }

    /// The scene of `f`, whose body is `statements`.
    pub fn new(statements: &str) -> Self {
        Self::of_file(&format!("fun f(c: Boolean) {{\n{statements}\n}}\n"))
    }

    pub fn db(&self) -> &dyn Db {
        self.db.db()
    }

    pub fn function(&self) -> FunctionLoc<'_> {
        file_functions(self.db(), self.file)[0]
    }

    /// `f` and every body inside it, `f` first.
    pub fn bodies(&self) -> Vec<FunctionLoc<'_>> {
        bodies_inside(self.db(), self.function())
    }

    /// The relation of `f` before any value has a type.
    pub fn untyped(&self) -> CapturedLocals<'_> {
        let function = self.function();
        compute_captured_mutated_locals(self.db(), function, &function_body(self.db(), function))
    }

    /// The context of `body`, which knows the relation of every body around
    /// it and the values of its own writes.
    pub fn context<'db>(&'db self, body: FunctionLoc<'db>) -> InferenceContext<'db> {
        let db = self.db();
        let mut ctx = context_of(db, self.file, body);
        let result = inferred(db, body);
        ctx.captured_mutable_locals.load_types(db, &result);
        let mut inner = body;
        while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
            ctx.enclosing_captures
                .insert(site.owner, completed_capture_relation(db, site.owner));
            inner = site.owner;
        }
        ctx
    }

    /// The names of the reads that are unstable, in order of name.
    pub fn unstable(&self, needs: Needs) -> Vec<String> {
        let mut unstable = Vec::new();
        for body in self.bodies() {
            let ctx = self.context(body);
            let in_place = in_place_lambdas(&ctx.bwsm.body);
            for (name, read) in reads(&ctx, needs) {
                let (owner, binding) = named_local(&ctx, read.expr);
                if ctx
                    .local_read_unstable(owner, binding, &read, |lambda| in_place.contains(&lambda))
                {
                    unstable.push(name);
                }
            }
        }
        unstable.sort_unstable();
        unstable
    }
}

/// The local `expr` names, and the body that declares it.
fn named_local<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> (FunctionLoc<'db>, BindingId<'db>) {
    if let Some(binding) = resolve_local(expr, &ctx.bwsm.body, &ctx.bwsm.scopes) {
        return (ctx.func, binding);
    }
    let Expr::Path(path) = &ctx.bwsm.body.exprs[expr] else {
        panic!("the argument of a read names a local");
    };
    let local = vlie_name_resolution::captured_local(ctx.db, ctx.func, &path.segments[0])
        .expect("a local of a body around the read");
    (local.owner, local.binding)
}

/// Every marked read of the body of `ctx` with its name.
fn reads<'db>(ctx: &InferenceContext<'db>, needs: Needs) -> Vec<(String, LocalRead<'db>)> {
    let hir = &ctx.bwsm;
    let marked = |name: &str| {
        name.strip_prefix('r')
            .is_some_and(|number| number.parse::<u32>().is_ok())
    };
    hir.body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if marked(method_name) => Some((method_name.to_string(), args[0])),
            _ => None,
        })
        .map(|(name, expr)| (name, local_read(ctx, expr, needs)))
        .collect()
}

/// The read of a local by `expr`.
pub fn local_read<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    needs: Needs,
) -> LocalRead<'db> {
    LocalRead {
        body: ctx.func,
        expr,
        scope: ctx.bwsm.scopes.scope_of(expr),
        at: ctx.bwsm.source_map.expr_range_in_body(expr).start(),
        narrowed: needs.narrowed(ctx.db),
    }
}

/// Assert, for each named case, which of the reads in the body of `f` lose a
/// smart cast that needs the value the local had. Each case lists them
/// separated by spaces after its statements.
pub fn assert_unstable(cases: &[(&str, &str, &str)]) {
    assert_unstable_for(Needs::SameValue, cases);
}

/// As [`assert_unstable`], for smart casts that need `needs`.
pub fn assert_unstable_for(needs: Needs, cases: &[(&str, &str, &str)]) {
    for (name, statements, unstable) in cases {
        let found = Scene::new(statements).unstable(needs).join(" ");
        assert_eq!(found, *unstable, "{name}:\n{statements}");
    }
}
