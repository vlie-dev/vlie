// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The smart casts of captured locals, which are settled once every call of
//! the body says whether its closures run in place.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{LexicalEnvironment, PendingLocalSmartcast};
use vlie_inference_context::refinements::{LocalRead, compute_captured_mutated_locals};
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::{InferTy, Type, TypeArg};

use super::{argument, body_calling, boolean, boxed, int, kotlin, local, solve};
use crate::support::{at, call_of, context, context_of, finished, open_variable, written};

const CAPTURED: DiagnosticKind = DiagnosticKind::KCapturedVariableSmartcastImpossible;
const STORED: DiagnosticKind = DiagnosticKind::KMutablePropertySmartcastImpossible;

const SOURCE: &str = "fun f() { var x: Any? = 1; open(); run { x = 2 }; use(x); again(x) }
class Box<T>";

/// The declared type of `x` in these tests, which no narrowing here is.
fn declared_in<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    boxed(ctx, TypeArg::Star)
}

/// The pending smart cast to `narrowed` of the local `x` of `owner`, which the
/// call `of` has as its argument.
fn pending<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    of: &str,
    narrowed: Type<'db>,
) -> PendingLocalSmartcast<'db> {
    let expr = argument(ctx, of);
    PendingLocalSmartcast {
        read_expr: expr,
        owner,
        binding: local(ctx.db, owner, "x"),
        read: LocalRead {
            body: ctx.func,
            expr,
            scope: ctx.bwsm.scopes.scope_of(expr),
            at: ctx.expr_range(expr).start(),
            narrowed: Some(narrowed),
        },
        kind: CAPTURED,
        declared: declared_in(ctx),
        narrowed,
        recorded_smart_cast: true,
        suppress_diagnostic: false,
    }
}

/// Record the smart cast as the walk does: the read has the narrowed type
/// until the cast is settled.
fn wait_for<'db>(ctx: &mut InferenceContext<'db>, pending: PendingLocalSmartcast<'db>) {
    let read = pending.read_expr;
    ctx.smart_casts.insert(read);
    ctx.in_progress
        .record_expr(read, InferTy::Resolved(pending.narrowed));
    ctx.in_progress
        .pending_local_smartcasts
        .insert(read, pending);
}

/// What a test sees of a settled read: whether it is a smart cast, its type,
/// and the reported messages' arguments.
fn settled<'db>(
    ctx: InferenceContext<'db>,
    read: ExprId<'db>,
) -> (bool, Option<Type<'db>>, Vec<String>) {
    let result = finished(ctx);
    let reports = result
        .diagnostics
        .iter()
        .map(|report| report.args.join(" "))
        .collect();
    (
        result.smart_casts().contains(&read),
        result.expr_types.get(read),
        reports,
    )
}

/// A closure that runs in place has written before the read, and the narrowing
/// of the read knows. One that is stored may write at any time, so kotlinc
/// takes the declared type and reports the cast.
#[test]
fn a_stored_closure_that_writes_ends_the_smart_cast() {
    let (db, file) = kotlin(SOURCE);
    let declared = declared_in(&context(&*db, file, 0));
    for (in_place, expected) in [
        (true, (true, Some(int(&*db)), vec![])),
        (false, (false, Some(declared), vec!["Int x".to_string()])),
    ] {
        let mut ctx = context(&*db, file, 0);
        if in_place {
            let lambda = at(&ctx, "{ x = 2 }");
            ctx.in_place_closures.insert(lambda);
        }
        let cast = pending(&ctx, ctx.func, "use", int(&*db));
        let read = cast.read_expr;
        wait_for(&mut ctx, cast);
        assert_eq!(settled(ctx, read), expected, "in place: {in_place}");
    }
}

#[test]
fn a_broken_smart_cast_is_reported_at_the_read() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let cast = pending(&ctx, ctx.func, "use", int(&*db));
    let range = ctx.expr_range(cast.read_expr);
    assert_eq!(written(&ctx, cast.read_expr), "x");
    wait_for(&mut ctx, cast);
    let result = finished(ctx);
    let [report] = &result.diagnostics[..] else {
        panic!("one report");
    };
    assert_eq!((report.kind, report.range), (CAPTURED, range));
}

/// A call of the local itself, `x()`, reads the value and has a type of its
/// own: the type stays, and the demand is reported as another kind.
#[test]
fn only_the_read_itself_takes_the_declared_type() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let mut cast = pending(&ctx, ctx.func, "use", int(&*db));
    cast.kind = STORED;
    let read = cast.read_expr;
    wait_for(&mut ctx, cast);
    let expected = (false, Some(int(&*db)), vec!["Int x".to_string()]);
    assert_eq!(settled(ctx, read), expected);
}

/// Another smart cast of the same read, which the pending one didn't record,
/// isn't taken back with it.
#[test]
fn only_a_recorded_smart_cast_is_taken_back() {
    let (db, file) = kotlin(SOURCE);
    let declared = declared_in(&context(&*db, file, 0));
    let mut ctx = context(&*db, file, 0);
    let mut cast = pending(&ctx, ctx.func, "use", int(&*db));
    cast.recorded_smart_cast = false;
    let read = cast.read_expr;
    wait_for(&mut ctx, cast);
    let expected = (true, Some(declared), vec!["Int x".to_string()]);
    assert_eq!(settled(ctx, read), expected);
}

/// A report that another one covers is left out. The type is corrected all
/// the same.
#[test]
fn a_covered_report_is_left_out_and_the_type_corrected() {
    let (db, file) = kotlin(SOURCE);
    let declared = declared_in(&context(&*db, file, 0));
    let mut ctx = context(&*db, file, 0);
    let mut cast = pending(&ctx, ctx.func, "use", int(&*db));
    cast.suppress_diagnostic = true;
    let read = cast.read_expr;
    wait_for(&mut ctx, cast);
    assert_eq!(settled(ctx, read), (false, Some(declared), vec![]));
}

/// A message names the narrowed type with its variables solved. One that holds
/// an error has been reported where the error is.
#[test]
fn a_message_names_no_error_and_no_variable() {
    let (db, file) = kotlin(SOURCE);
    let declared = declared_in(&context(&*db, file, 0));
    for (solution, expected) in [
        (Some(int(&*db)), vec!["Box<Int> x".to_string()]),
        (None, vec![]),
        (Some(Type::new_error(&*db)), vec![]),
    ] {
        let mut ctx = context(&*db, file, 0);
        let call = call_of(&ctx, "open");
        if let Some(solution) = solution {
            solve(&mut ctx, call, solution);
        }
        let open = boxed(&ctx, TypeArg::Invariant(open_variable(&ctx, call)));
        let cast = pending(&ctx, ctx.func, "use", open);
        let read = cast.read_expr;
        wait_for(&mut ctx, cast);
        let found = settled(ctx, read);
        assert_eq!(found, (false, Some(declared), expected), "{solution:?}");
    }
}

/// kotlinc keeps the cast while every closure writes a value of the narrowed
/// type. Which type that is may only be known at the end.
#[test]
fn a_write_of_the_narrowed_type_keeps_the_smart_cast() {
    let (db, file) = kotlin(SOURCE);
    for (stored, stable) in [(int(&*db), true), (boolean(&*db), false)] {
        let mut ctx = context(&*db, file, 0);
        let call = call_of(&ctx, "open");
        solve(&mut ctx, call, int(&*db));
        let write = at(&ctx, "x = 2");
        ctx.record_assignment_value(write, Some(InferTy::Resolved(stored)));
        let open = open_variable(&ctx, call);
        let cast = pending(&ctx, ctx.func, "use", open);
        let read = cast.read_expr;
        wait_for(&mut ctx, cast);
        assert_eq!(settled(ctx, read).0, stable, "a write of {stored:?}");
    }
}

/// The declared type of the local is published like every other type.
#[test]
fn the_declared_type_names_the_solution_of_a_variable() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "open");
    solve(&mut ctx, call, boolean(&*db));
    let mut cast = pending(&ctx, ctx.func, "use", int(&*db));
    cast.declared = boxed(&ctx, TypeArg::Invariant(open_variable(&ctx, call)));
    let declared = boxed(&ctx, TypeArg::Invariant(boolean(&*db)));
    let read = cast.read_expr;
    wait_for(&mut ctx, cast);
    assert_eq!(settled(ctx, read).1, Some(declared));
}

/// Reports stand in the order of their reads, whatever order the walk left
/// them in.
#[test]
fn broken_smart_casts_are_reported_in_the_order_of_the_reads() {
    let (db, file) = kotlin(SOURCE);
    for order in [["use", "again"], ["again", "use"]] {
        let mut ctx = context(&*db, file, 0);
        for (index, of) in order.into_iter().enumerate() {
            let narrowed = if of == "use" {
                int(&*db)
            } else {
                boolean(&*db)
            };
            let cast = pending(&ctx, ctx.func, of, narrowed);
            wait_for(&mut ctx, cast);
            assert_eq!(ctx.in_progress.pending_local_smartcasts.len(), index + 1);
        }
        let result = finished(ctx);
        let names: Vec<_> = result
            .diagnostics
            .iter()
            .map(|report| &report.args[0])
            .collect();
        assert_eq!(names, ["Int", "Boolean"], "{order:?}");
    }
}

/// The context of the member of the object in `f`, which knows what the body
/// around it captures.
fn member_context(db: &dyn Db, file: SourceFile) -> InferenceContext<'_> {
    let mut ctx = context_of(db, file, body_calling(db, file, "use"));
    let owner = ctx.func.parent(db);
    let body = vlie_hir_queries::function_body(db, owner);
    let captures = std::sync::Arc::new(compute_captured_mutated_locals(db, owner, &body));
    ctx.enclosing_captures.insert(owner, captures.clone());
    let result = std::sync::Arc::new(vlie_hir_queries::InferenceResult::empty());
    let environment = LexicalEnvironment { result, captures };
    ctx.enclosing_overrides.insert(owner, environment);
    ctx
}

/// The local of a body around the class has the name it is declared with
/// there, not that of the local with its number here.
#[test]
fn a_captured_local_is_named_as_its_body_declares_it() {
    let (db, file) = kotlin(
        "fun f() {
            var x: Any? = 1
            val o = object { fun g(other: Any?) { use(x); run { x = 2 } } }
        }",
    );
    let mut ctx = member_context(&*db, file);
    let owner = ctx.func.parent(&*db);
    let write = at(&ctx, "x = 2");
    ctx.record_assignment_value(write, None);
    let cast = pending(&ctx, owner, "use", int(&*db));
    wait_for(&mut ctx, cast);
    let result = finished(ctx);
    let reports: Vec<_> = result
        .diagnostics
        .iter()
        .map(|report| report.args.join(" "))
        .collect();
    assert_eq!(reports, ["Int x"]);
}
