// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The writes of captured locals, and the results of the bodies around.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{
    BindingId, Expr, ExprId, ExprTypeMap, FunctionLoc, InferenceResult, file_functions,
    function_body,
};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::LexicalEnvironment;
use vlie_inference_context::refinements::{
    CapturedLocals, LocalRead, compute_captured_mutated_locals,
};
use vlie_inference_context::state::InferenceStage;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::{InferTy, PrimitiveType, Type};

use crate::hooks::infer_stages_with;
use crate::support::{at, call_of, context, context_of, finished, kotlin};

fn int(db: &dyn Db) -> Type<'_> {
    Type::new_primitive(db, PrimitiveType::Int)
}

fn known(db: &dyn Db) -> Option<InferTy<'_>> {
    Some(InferTy::Resolved(int(db)))
}

/// The local of `body` named `name`.
fn local<'db>(db: &'db dyn Db, body: FunctionLoc<'db>, name: &str) -> BindingId<'db> {
    let body = function_body(db, body);
    let mut bindings = body.body.bindings.iter();
    bindings
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("the local")
}

/// Only a write of a captured local decides what a smart cast of it is worth.
/// The value of any other assignment in the body is not kept.
#[test]
fn only_the_value_of_a_captured_write_is_kept() {
    let (db, file) = kotlin("fun f() { var x = 1; var y = 1; y = 3; val g = { x = 2 } }");
    let mut ctx = context(&*db, file, 0);
    let (captured, other) = (at(&ctx, "x = 2"), at(&ctx, "y = 3"));
    for write in [captured, other] {
        ctx.record_assignment_value(write, known(&*db));
    }
    let body = ctx.func;
    let result = finished(ctx);
    assert_eq!(result.assignment_value_type(captured), Some(int(&*db)));
    assert_eq!(result.assignment_value_type(other), None);
    assert_eq!(result.capture_value_types(), [(body, captured, int(&*db))]);
}

/// A value that is open when the walk leaves the assignment has the type that
/// the rest of the body gives it.
#[test]
fn an_open_value_has_its_type_at_the_end() {
    let (db, file) = kotlin("fun f() { var x = 1; val g = { x = 2 } }");
    let mut ctx = context(&*db, file, 0);
    let write = at(&ctx, "x = 2");
    let open = ctx.table.fresh_var();
    ctx.record_assignment_value(write, Some(open.clone()));
    let long = Type::new_primitive(&*db, PrimitiveType::Long);
    assert!(ctx.table.unify(&*db, open, InferTy::Resolved(long)));
    let body = ctx.func;
    let result = finished(ctx);
    assert_eq!(result.assignment_value_type(write), Some(long));
    assert_eq!(result.capture_value_types(), [(body, write, long)]);
}

/// An assignment typed again without a value, such as one that doesn't
/// resolve, proves nothing any more.
#[test]
fn a_write_without_a_value_forgets_the_one_before() {
    let (db, file) = kotlin("fun f() { var x = 1; val g = { x = 2 } }");
    let mut ctx = context(&*db, file, 0);
    let write = at(&ctx, "x = 2");
    ctx.record_assignment_value(write, known(&*db));
    ctx.record_assignment_value(write, None);
    let result = finished(ctx);
    assert_eq!(result.assignment_value_type(write), None);
    assert!(result.capture_value_types().is_empty());
}

const OBJECT: &str = "fun f() { var x: Any = 1; val o = object { fun g() { x = 2; r(x) } } }";

/// The body of `f`, and that of the member of its object.
fn object_bodies(db: &dyn Db, file: SourceFile) -> (FunctionLoc<'_>, FunctionLoc<'_>) {
    let functions = file_functions(db, file);
    let member = functions
        .iter()
        .copied()
        .find(|function| {
            function.inner_step(db).is_some()
                && function_body(db, *function).body.exprs.iter().any(|(_, expr)| {
                    matches!(expr, Expr::Call { method_name, .. } if method_name == "r")
                })
        })
        .expect("the member of the object");
    (functions[0], member)
}

/// A member of an object doesn't know which local of the body around it a name
/// means until resolution, so the value of each of its assignments is kept.
#[test]
fn a_member_of_an_object_keeps_every_written_value() {
    let (db, file) = kotlin(OBJECT);
    let (_, member) = object_bodies(&*db, file);
    let mut ctx = context_of(&*db, file, member);
    let write = at(&ctx, "x = 2");
    ctx.record_assignment_value(write, known(&*db));
    assert_eq!(finished(ctx).assignment_value_type(write), Some(int(&*db)));
}

/// The read `r(x)` of the member, for a smart cast to `narrowed`.
fn read<'db>(ctx: &InferenceContext<'db>, narrowed: Option<Type<'db>>) -> LocalRead<'db> {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_of(ctx, "r")] else {
        unreachable!("a call")
    };
    let expr = args[0];
    LocalRead {
        body: ctx.func,
        expr,
        scope: ctx.bwsm.scopes.scope_of(expr),
        at: ctx.expr_range(expr).start(),
        narrowed,
    }
}

fn relation<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Arc<CapturedLocals<'db>> {
    Arc::new(compute_captured_mutated_locals(
        db,
        body,
        &function_body(db, body),
    ))
}

/// What the member itself writes is known from its own walk, before the
/// relation of the body around it is. Until the member is inferred, that
/// relation leaves the value to a later stage.
#[test]
fn a_member_reads_its_own_writes_before_the_shared_relation() {
    let (db, file) = kotlin(OBJECT);
    let (owner, member) = object_bodies(&*db, file);
    let mut ctx = context_of(&*db, file, member);
    let write = at(&ctx, "x = 2");
    ctx.enclosing_captures.insert(owner, relation(&*db, owner));
    let unstable = |ctx: &InferenceContext<'_>| {
        let read = read(ctx, Some(int(ctx.db)));
        ctx.local_read_unstable(ctx.func.parent(ctx.db), x_of(ctx), &read, |_| false)
    };
    assert!(!unstable(&ctx), "the value is left to a later stage");
    ctx.record_assignment_value(write, None);
    assert!(unstable(&ctx), "the member gives no value");
    ctx.record_assignment_value(write, known(&*db));
    assert!(!unstable(&ctx), "the written value has the narrowed type");
    let boolean = Type::new_primitive(&*db, PrimitiveType::Boolean);
    ctx.record_assignment_value(write, Some(InferTy::Resolved(boolean)));
    assert!(unstable(&ctx), "the written value has another type");
}

/// With no relation of a body around it, the context keeps no writes of its
/// own for one.
#[test]
fn a_value_is_kept_for_the_relation_that_is_known() {
    let (db, file) = kotlin(OBJECT);
    let (owner, member) = object_bodies(&*db, file);
    let mut ctx = context_of(&*db, file, member);
    let write = at(&ctx, "x = 2");
    ctx.record_assignment_value(write, None);
    ctx.enclosing_captures.insert(owner, relation(&*db, owner));
    let read = read(&ctx, Some(int(&*db)));
    assert!(!ctx.local_read_unstable(owner, x_of(&ctx), &read, |_| false));
}

fn x_of<'db>(ctx: &InferenceContext<'db>) -> BindingId<'db> {
    local(ctx.db, ctx.func.parent(ctx.db), "x")
}

/// A local belongs to the body that declares it. Its relation is the context's
/// own, or that of the body around. A body that gave none writes nothing.
#[test]
fn a_local_has_the_captures_of_the_body_that_declares_it() {
    let (db, file) = kotlin(OBJECT);
    let (owner, member) = object_bodies(&*db, file);
    let x = local(&*db, owner, "x");

    let outer = context_of(&*db, file, owner);
    assert!(outer.has_capture_candidates(owner, x));
    assert!(!outer.has_capture_candidates(owner, local(&*db, owner, "o")));
    assert!(
        !outer.has_capture_candidates(member, x),
        "no relation of the member is known"
    );

    let mut inner = context_of(&*db, file, member);
    let read = read(&inner, None);
    assert!(!inner.has_capture_candidates(owner, x));
    assert!(!inner.local_read_unstable(owner, x, &read, |_| false));
    inner
        .enclosing_captures
        .insert(owner, relation(&*db, owner));
    assert!(inner.has_capture_candidates(owner, x));
    assert!(inner.local_read_unstable(owner, x, &read, |_| false));
}

/// A lambda that runs in place writes before the code after the call, and one
/// that is stored writes at any later time.
#[test]
fn the_reader_says_which_closures_run_in_place() {
    let (db, file) = kotlin("fun f() { var x: Any = 1; h { x = 2 }; r(x) }");
    let ctx = context(&*db, file, 0);
    let x = local(&*db, ctx.func, "x");
    let read = read(&ctx, None);
    let lambda = at(&ctx, "{ x = 2 }");
    assert!(ctx.local_read_unstable(ctx.func, x, &read, |_| false));
    assert!(!ctx.local_read_unstable(ctx.func, x, &read, |expr| expr == lambda));
}

fn typed(first: Type<'_>) -> InferenceResult<'_> {
    let mut result = InferenceResult::empty();
    result.expr_types = ExprTypeMap::from_slots(vec![Some(first)]);
    result
}

fn first_type<'db>(result: &InferenceResult<'db>) -> Option<Type<'db>> {
    result
        .expr_types
        .get(ExprId::from_raw(la_arena::RawIdx::from_u32(0)))
}

/// A body of the first stage may depend on itself through the body around it,
/// so it reads the first stage of that body too. Each later stage reads the
/// completed result.
#[test]
fn a_stage_reads_the_same_stage_of_the_body_around() {
    infer_stages_with(
        |db, _| typed(int(db)),
        |db, _| typed(Type::new_primitive(db, PrimitiveType::Long)),
    );
    let (db, file) = kotlin(OBJECT);
    let (owner, member) = object_bodies(&*db, file);
    let mut ctx = context_of(&*db, file, member);
    let long = Type::new_primitive(&*db, PrimitiveType::Long);
    for (name, stage, read) in [
        ("types", InferenceStage::Types, int(&*db)),
        ("complete", InferenceStage::Complete, long),
        ("validate", InferenceStage::Validate, long),
    ] {
        ctx.stage = stage;
        assert_eq!(
            first_type(&ctx.enclosing_inference(owner)),
            Some(read),
            "{name}"
        );
    }
}

/// The body around a member that is typed as part of it gives its own result,
/// whichever stage it is in. Another body is not affected.
#[test]
fn a_result_at_hand_is_read_before_any_query() {
    infer_stages_with(|db, _| typed(int(db)), |db, _| typed(int(db)));
    let (db, file) = kotlin(OBJECT);
    let (owner, member) = object_bodies(&*db, file);
    let mut ctx = context_of(&*db, file, member);
    let boolean = Type::new_primitive(&*db, PrimitiveType::Boolean);
    let at_hand = Arc::new(typed(boolean));
    ctx.enclosing_overrides = FxHashMap::from_iter([(
        owner,
        LexicalEnvironment {
            result: at_hand.clone(),
            captures: relation(&*db, owner),
        },
    )]);
    for stage in [
        InferenceStage::Types,
        InferenceStage::Complete,
        InferenceStage::Validate,
    ] {
        ctx.stage = stage;
        assert!(Arc::ptr_eq(&ctx.enclosing_inference(owner), &at_hand));
        assert_eq!(
            first_type(&ctx.enclosing_inference(member)),
            Some(int(&*db))
        );
    }
}
