// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The uses that decide a Kotlin smart cast that isn't stable (SPC-1680).
//!
//! A read whose smart cast can break has its declared type, and a use that
//! takes that type needs no smart cast. Only one that the narrowed type alone
//! satisfies reports it. The report waits for the use in one of three
//! records of [`vlie_inference_context::context::InProgressResult`]:
//!
//! - `unstable_smartcasts`: a nullable member property. The read has the
//!   narrowed type, and is reported unless its use takes the declared one.
//! - `pending_local_smartcasts`: a local that a closure writes, whose
//!   stability is known once the whole body is typed. It waits in the same
//!   way. A use that takes the declared type drops the report alone, since
//!   an unstable read isn't recorded as a smart cast either.
//! - `unstable_type_tests`: an expression that has the declared type, and is
//!   reported only when its use takes the narrowed one alone. A branching
//!   expression, `x ?: y` and `x!!` are recorded so for the reads they take
//!   their value from, because kotlinc gives them the declared types of those
//!   (`fun <K> if(a: K, b: K): K`).

use smallvec::SmallVec;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::{
    InferenceContext, PendingLocalSmartcast, SmartcastDemand, UnstableTypeTest,
};
use vlie_inference_context::refinements::LocalRead;
use vlie_type_relations::SubtypeChecker;

use crate::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::Candidate;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;

/// Whether no smart cast of the body waits for its use.
pub fn is_settled(ctx: &InferenceContext<'_>) -> bool {
    let pending = &ctx.in_progress;
    vlie_inference_context::utils::is_java(ctx)
        || (pending.unstable_smartcasts.is_empty()
            && pending.pending_local_smartcasts.is_empty()
            && pending.unstable_type_tests.is_empty())
}

/// `expr` and the expressions inside it that have the same value whatever
/// runs, the innermost last: the tail of a block and what an annotation is
/// written on.
fn same_value<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> SmallVec<[ExprId<'db>; 2]> {
    let mut chain = smallvec::smallvec![expr];
    let mut at = expr;
    while let Expr::Block {
        tail: Some(inner), ..
    }
    | Expr::Annotated { expr: inner, .. } = &ctx.bwsm.body.exprs[at]
    {
        at = *inner;
        chain.push(at);
    }
    chain
}

/// The innermost expression of the same value as `expr`.
fn read_of<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    same_value(ctx, expr).last().copied().unwrap_or(expr)
}

/// The expressions that give `root` its value, one of them for each way
/// through its branches.
pub fn results<'db>(ctx: &InferenceContext<'db>, root: ExprId<'db>) -> Vec<ExprId<'db>> {
    let mut results = Vec::new();
    let mut work = vec![root];
    while let Some(expr) = work.pop() {
        let expr = read_of(ctx, expr);
        match &ctx.bwsm.body.exprs[expr] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([*then_branch, *else_branch]),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| arm.body)),
            Expr::Try { body, catches, .. } => {
                work.push(*body);
                work.extend(catches.iter().map(|catch| catch.body));
            }
            Expr::Elvis { expr, fallback } => work.extend([*expr, *fallback]),
            _ => results.push(expr),
        }
    }
    results
}

/// The declared types of the locals among the results of `root` whose smart
/// casts may not be stable, each with its read.
fn local_reads<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> SmallVec<[(ExprId<'db>, Type<'db>); 1]> {
    if ctx.in_progress.pending_local_smartcasts.is_empty() {
        return SmallVec::new();
    }
    results(ctx, root)
        .into_iter()
        .filter_map(|read| Some((read, local_declared_type(ctx, read)?)))
        .collect()
}

/// The declared type of the local that `read` reads, when its smart cast
/// waits for the use of the value and may not be stable.
fn local_declared_type<'db>(ctx: &InferenceContext<'db>, read: ExprId<'db>) -> Option<Type<'db>> {
    let local = waiting_local(ctx, read)?;
    is_broken(ctx, local, |_| false).then_some(local.declared)
}

/// The smart cast of the local that `read` reads, when it waits for the use
/// of the value.
fn waiting_local<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    read: ExprId<'db>,
) -> Option<&'a PendingLocalSmartcast<'db>> {
    let local = ctx.in_progress.pending_local_smartcasts.get(&read)?;
    (local.kind == DiagnosticKind::KCapturedVariableSmartcastImpossible
        && !local.suppress_diagnostic)
        .then_some(local)
}

/// The declared type of the local that `read`, the whole value of a new
/// variable, reads. kotlinc's assignment analyzer makes the variable an alias
/// of the local only when no closure can write that at all, also when every
/// write keeps the narrowed type. `None` when the local is stable so, or its
/// smart cast doesn't wait for a use.
fn aliased_declared_type<'db>(ctx: &InferenceContext<'db>, read: ExprId<'db>) -> Option<Type<'db>> {
    let local = waiting_local(ctx, read)?;
    let identity = LocalRead {
        narrowed: None,
        ..local.read
    };
    ctx.local_read_unstable(local.owner, local.binding, &identity, |lambda| {
        ctx.in_place_closures.contains(&lambda)
    })
    .then_some(local.declared)
}

/// Whether a closure can break the smart cast of `local`, when of the lambdas
/// not known to run in place only those `may_run_in_place` accepts do. No
/// lambda known to run in place stops doing so, so a smart cast that is
/// stable at one point of the body stays stable.
fn is_broken<'db>(
    ctx: &InferenceContext<'db>,
    local: &PendingLocalSmartcast<'db>,
    may_run_in_place: impl Fn(ExprId<'db>) -> bool,
) -> bool {
    ctx.local_read_unstable(local.owner, local.binding, &local.read, |lambda| {
        ctx.in_place_closures.contains(&lambda) || may_run_in_place(lambda)
    })
}

/// Drop the report of the local that `read` reads.
fn settle_local<'db>(ctx: &mut InferenceContext<'db>, read: ExprId<'db>) {
    if let Some(local) = ctx.in_progress.pending_local_smartcasts.get_mut(&read) {
        local.suppress_diagnostic = true;
    }
}

/// Give the local that `read` reads its declared type, and drop its report.
fn take_local<'db>(ctx: &mut InferenceContext<'db>, read: ExprId<'db>, declared: Type<'db>) {
    settle_local(ctx, read);
    ctx.in_progress
        .record_expr(read, InferTy::Resolved(declared));
}

/// Give the member that `read` reads its declared type, and drop its report.
/// A read that has none keeps its type.
fn take_member<'db>(ctx: &mut InferenceContext<'db>, read: ExprId<'db>) {
    if let Some(cast) = ctx.in_progress.unstable_smartcasts.remove(&read) {
        ctx.in_progress
            .record_expr(read, InferTy::Resolved(cast.declared));
    }
}

/// Drop the reports of `root`, whose use takes any value: string
/// interpolation, equality, `is`, `as`, the subject of a `when`, or a
/// statement that discards it.
pub fn settle_in_any_value<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) {
    if is_settled(ctx) {
        return;
    }
    let read = read_of(ctx, root);
    ctx.in_progress.unstable_smartcasts.remove(&read);
    ctx.in_progress.unstable_type_tests.remove(&read);
    for (read, _) in local_reads(ctx, root) {
        settle_local(ctx, read);
    }
}

/// Revert an unstable smart-cast receiver of a Kotlin safe call (`x?.f()`,
/// `x?.p`) back to its declared type and drop its stability report before the
/// selector resolves members or extensions on it.
///
/// kotlinc rejects unstable smart casts on safe-call receivers by typing the
/// receiver at its declared nullable type: `if (p is String) p?.length` on
/// `var p: Any?` resolves `length` on `Any` (`UNRESOLVED_REFERENCE`), while
/// `var p: CharSequence?` resolves `CharSequence.length` cleanly with `p`
/// typed as `CharSequence?`.
pub fn take_safe_call_receiver<'db>(ctx: &mut InferenceContext<'db>, receiver: ExprId<'db>) {
    if is_settled(ctx) {
        return;
    }
    let chain = same_value(ctx, receiver);
    let read = chain.last().copied().unwrap_or(receiver);
    if let Some(cast) = ctx.in_progress.unstable_smartcasts.remove(&read) {
        ctx.smart_casts.remove(&read);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types.remove(&read);
        }
        for expr in chain {
            ctx.in_progress
                .record_expr(expr, InferTy::Resolved(cast.declared));
        }
        return;
    }
    if let Some(declared) = local_declared_type(ctx, read) {
        take_local(ctx, read, declared);
        ctx.smart_casts.remove(&read);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types.remove(&read);
        }
        for expr in chain {
            ctx.in_progress
                .record_expr(expr, InferTy::Resolved(declared));
        }
        return;
    }
    ctx.in_progress.unstable_type_tests.remove(&read);
}

/// Drop the reports of `root`, whose use takes null: `x?.y`, `x ?: y` and a
/// branch beside one that is null.
pub fn settle_in_nullable_value<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) {
    if is_settled(ctx) {
        return;
    }
    let read = read_of(ctx, root);
    ctx.in_progress.unstable_smartcasts.remove(&read);
    for (read, declared) in local_reads(ctx, root) {
        let excludes_null_only = ctx
            .in_progress
            .pending_local_smartcasts
            .get(&read)
            .is_some_and(|local| local.narrowed.or_null(ctx.db) == declared.or_null(ctx.db));
        if excludes_null_only {
            settle_local(ctx, read);
        }
    }
}

/// What a place of a known type makes of the unstable smart cast of a value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Settled<'db> {
    /// The value has the type it is read by.
    AsRead,
    /// The value is given by this type, the declared one of what it reads.
    AsDeclared(Type<'db>),
    /// The place needs the smart cast, which is reported.
    Reported,
}

/// Whether a place of the type `target` takes a value of a type. A type that
/// didn't resolve fits, as it has a report of its own.
fn takes_of<'db>(
    ctx: &InferenceContext<'db>,
    target: Type<'db>,
) -> impl FnMut(Type<'db>) -> bool + use<'db> {
    let db = ctx.db;
    let mut checker = SubtypeChecker::new(db, ctx.view).with_sam_rule(ctx.sam_rule());
    move |ty| target.has_error(db) || ty.has_error(db) || checker.is_assignable(ty, target)
}

/// Settle `value`, which is given to a place of the type `target`: a
/// declaration with a written type, an assignment's target, or a function's
/// result.
///
/// A read keeps its report only when `target` takes its narrowed type and
/// not its declared one. A read neither satisfies is a mismatch of its own.
pub fn settle_for_target<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    target: Type<'db>,
) -> Settled<'db> {
    if is_settled(ctx) {
        return Settled::AsRead;
    }
    let mut takes = takes_of(ctx, target);
    let locals = local_reads(ctx, value);
    let mut given = (!locals.is_empty()).then(|| joined_declared_type(ctx, value));
    for (read, declared) in locals {
        let narrowed = ctx.in_progress.pending_local_smartcasts.get(&read);
        if narrowed.is_some_and(|local| !takes(declared) && takes(local.narrowed)) {
            given = None;
        } else {
            take_local(ctx, read, declared);
        }
    }
    let read = read_of(ctx, value);
    let ty = arg_type(ctx, &ctx.expr_ty(read));
    if let Some(cast) = ctx.in_progress.unstable_smartcasts.get(&read) {
        let declared = cast.declared;
        if !takes(declared) && takes(ty) {
            return Settled::AsRead;
        }
        take_member(ctx, read);
        return Settled::AsDeclared(declared);
    }
    if let Some(test) = ctx.in_progress.unstable_type_tests.remove(&read)
        && !takes(ty)
        && takes(test.narrowed)
    {
        report(ctx, test.demands, |read| !takes(read.declared()));
        return Settled::Reported;
    }
    given.map_or(Settled::AsRead, Settled::AsDeclared)
}

/// Report the smart casts of `value`, an operand whose use takes the narrowed
/// type alone.
pub fn report_needed<'db>(ctx: &mut InferenceContext<'db>, value: ExprId<'db>) {
    if is_settled(ctx) {
        return;
    }
    let read = read_of(ctx, value);
    if let Some(test) = ctx.in_progress.unstable_type_tests.remove(&read) {
        report(ctx, test.demands, |_| true);
    }
}

/// Demand those of the stability checks `demands` that the use `needs`.
fn report<'db>(
    ctx: &mut InferenceContext<'db>,
    demands: impl IntoIterator<Item = SmartcastDemand<'db>>,
    mut needs: impl FnMut(&SmartcastDemand<'db>) -> bool,
) {
    ctx.in_progress
        .require_smartcasts(demands.into_iter().filter(|demand| needs(demand)));
}

/// The unstable smart cast of `receiver`, a value of the type `ty`, for a
/// member that `ty` lacks and the narrowed type may have. Null alone is no
/// such difference: a call on a value that may be null has its own report.
pub fn take_receiver_test<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    ty: Type<'db>,
) -> Option<UnstableTypeTest<'db>> {
    let test = ctx.in_progress.unstable_type_tests.get(&receiver)?;
    if test.narrowed.or_null(ctx.db) == ty.or_null(ctx.db) {
        return None;
    }
    ctx.in_progress.unstable_type_tests.remove(&receiver)
}

/// Give `receiver` its declared type, and drop its report, when `takes` finds
/// that what the access names takes it so.
///
/// kotlinc looks for what the declared type of a receiver has, extensions
/// included, before it looks into an unstable smart cast. A local that a
/// closure writes keeps its narrowed type, because its smart cast may turn
/// out to be stable.
pub fn settle_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    takes: impl FnOnce(&InferenceContext<'db>, Type<'db>) -> bool,
) {
    settle_receiver_smartcast(ctx, receiver, takes);
    vlie_inference_context::pcla::semi_fix_receiver(ctx, receiver);
}

fn settle_receiver_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    takes: impl FnOnce(&InferenceContext<'db>, Type<'db>) -> bool,
) {
    if is_settled(ctx) {
        return;
    }
    let read = read_of(ctx, receiver);
    if let Some(declared) = local_declared_type(ctx, read) {
        if takes(ctx, declared) {
            settle_local(ctx, read);
        }
        return;
    }
    let Some(declared) = ctx
        .in_progress
        .unstable_smartcasts
        .get(&read)
        .map(|cast| cast.declared)
    else {
        return;
    };
    if !takes(ctx, declared) {
        return;
    }
    ctx.in_progress.unstable_smartcasts.remove(&read);
    for expr in same_value(ctx, receiver) {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(declared));
    }
}

/// Drop the report of `iterable`, what a `for` loop runs over, when its smart
/// cast says only that it isn't null. kotlinc writes the loop's `iterator()`
/// call itself, and reports no unstable smart cast in it. It compiles no
/// loop that needs a narrower class, so that report stays.
pub fn settle_iterable<'db>(ctx: &mut InferenceContext<'db>, iterable: ExprId<'db>) {
    vlie_inference_context::pcla::semi_fix_receiver(ctx, iterable);
    if is_settled(ctx) {
        return;
    }
    let read = read_of(ctx, iterable);
    let narrowed = arg_type(ctx, &ctx.expr_ty(read));
    let excludes_null_only = ctx
        .in_progress
        .unstable_smartcasts
        .get(&read)
        .is_some_and(|cast| narrowed.or_null(ctx.db) == cast.declared.or_null(ctx.db));
    if excludes_null_only {
        ctx.in_progress.unstable_smartcasts.remove(&read);
    }
}

/// Give the member read that `value` is, if any, its declared type, which is
/// the one a use without a type of its own takes it by: a variable that
/// writes none, a branching expression, `x ?: y` and `x!!`. Returns whether
/// it is such a read. [`take_copied`] and [`take_asserted`] do so for a local
/// that a closure writes.
pub fn take_declared<'db>(ctx: &mut InferenceContext<'db>, value: ExprId<'db>) -> bool {
    if is_settled(ctx) {
        return false;
    }
    let chain = same_value(ctx, value);
    let read = chain.last().copied().unwrap_or(value);
    let Some(cast) = ctx.in_progress.unstable_smartcasts.remove(&read) else {
        return false;
    };
    let narrowed = arg_type(ctx, &ctx.expr_ty(read));
    let declared = cast.declared;
    for expr in chain {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(declared));
    }
    ctx.in_progress.unstable_type_tests.insert(
        read,
        UnstableTypeTest {
            narrowed,
            demands: smallvec::smallvec![SmartcastDemand::Member(cast)],
        },
    );
    true
}

/// The type of a variable that writes none and is given `value`, whose reads
/// under unstable smart casts it takes by their declared types. `None` when
/// `value` has no such read.
pub fn take_copied<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
) -> Option<InferTy<'db>> {
    if take_declared(ctx, value) {
        return Some(ctx.expr_ty(value));
    }
    let read = read_of(ctx, value);
    let (copied, locals) = if let Some(declared) = aliased_declared_type(ctx, read) {
        (declared, smallvec::smallvec![(read, declared)])
    } else {
        let locals = local_reads(ctx, value);
        if locals.is_empty() {
            return None;
        }
        (joined_declared_type(ctx, value), locals)
    };
    for (read, declared) in locals {
        take_local(ctx, read, declared);
        // `fixup` keeps the smart cast of a read that every write preserves.
        ctx.smart_casts.remove(&read);
    }
    let copied = InferTy::Resolved(copied);
    for expr in same_value(ctx, value) {
        ctx.in_progress.record_expr(expr, copied.clone());
    }
    Some(copied)
}

/// Give `operand`, the `x` of `x!!`, its declared type, since the operator
/// takes `x` as it is.
///
/// kotlinc then knows no more of the value than that it isn't null when a
/// closure does break the smart cast of a local: `x!!` under `x is String` is
/// an `Any`, which no use can narrow. While it isn't known whether a lambda
/// runs in place, a use that takes the narrowed type alone demands the smart
/// cast, which is then reported unless it is stable.
pub fn take_asserted<'db>(ctx: &mut InferenceContext<'db>, operand: ExprId<'db>) {
    if is_settled(ctx) || take_declared(ctx, operand) {
        return;
    }
    let chain = same_value(ctx, operand);
    let read = chain.last().copied().unwrap_or(operand);
    let Some(declared) = local_declared_type(ctx, read) else {
        settle_in_nullable_value(ctx, operand);
        return;
    };
    let Some(local) = ctx.in_progress.pending_local_smartcasts.remove(&read) else {
        return;
    };
    if !is_broken(ctx, &local, |lambda| {
        ctx.unclassified_closures.contains(&lambda)
    }) {
        let narrowed = local.narrowed;
        let expected = ctx
            .current_expected()
            .cloned()
            .map(|expected| ctx.table.shallow_resolve(expected));
        let asserted = SmartcastDemand::Local(local);
        if let Some(InferTy::Resolved(expected)) = expected {
            let mut takes = takes_of(ctx, expected);
            let non_null =
                |ty| vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, ty);
            if !takes(non_null(declared)) && takes(non_null(narrowed)) {
                let asserted = asserted.non_null(ctx.db, ctx.view);
                ctx.in_progress.require_smartcasts([asserted]);
                return;
            }
        }
        ctx.in_progress.unstable_type_tests.insert(
            read,
            UnstableTypeTest {
                narrowed,
                demands: smallvec::smallvec![asserted],
            },
        );
    }
    ctx.smart_casts.remove(&read);
    for expr in chain {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(declared));
    }
}

/// Record that the Kotlin expression `expr`, of the type its branches
/// `values` have together, would have a narrower one with the smart casts of
/// their reads, which [`take_declared`] and [`take_asserted`] took.
/// `without_null` says whether the first of them gives its value only when
/// that isn't null.
pub fn carry_to<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    values: impl IntoIterator<Item = ExprId<'db>>,
    without_null: bool,
) {
    if vlie_inference_context::utils::is_java(ctx) || ctx.in_progress.unstable_type_tests.is_empty()
    {
        return;
    }
    // A body typed again keeps what its last typing says.
    ctx.in_progress.unstable_type_tests.remove(&expr);
    let mut demands: SmallVec<[SmartcastDemand<'db>; 1]> = SmallVec::new();
    let mut narrowed = Vec::new();
    for (index, value) in values.into_iter().enumerate() {
        let non_null = without_null && index == 0;
        let read = read_of(ctx, value);
        let mut ty = match ctx.in_progress.unstable_type_tests.remove(&read) {
            Some(test) => {
                let (db, view) = (ctx.db, ctx.view);
                demands.extend(test.demands.into_iter().map(|demand| {
                    if non_null {
                        demand.non_null(db, view)
                    } else {
                        demand
                    }
                }));
                InferTy::Resolved(test.narrowed)
            }
            None => ctx.expr_ty(value),
        };
        if non_null {
            ty = vlie_inference_receiver_lookup::operand_types::strip_nullable_infer(ctx, ty);
        }
        narrowed.push(ty);
    }
    if demands.is_empty() {
        return;
    }
    if let InferTy::Resolved(narrowed) = crate::branch_type_facts::of_types(ctx, narrowed)
        && ctx.expr_ty(expr) != InferTy::Resolved(narrowed)
    {
        ctx.in_progress
            .unstable_type_tests
            .insert(expr, UnstableTypeTest { narrowed, demands });
    }
}

/// The types of a Kotlin argument whose value depends on an unstable smart
/// cast.
struct Argument<'db> {
    /// The one it has without the smart cast.
    declared: Type<'db>,
    /// The one it has with it.
    narrowed: InferTy<'db>,
}

impl<'db> Argument<'db> {
    /// `None` when no unstable smart cast changes the argument `arg`, read as
    /// `ty`.
    fn of(ctx: &InferenceContext<'db>, arg: ExprId<'db>, ty: &InferTy<'db>) -> Option<Self> {
        if is_settled(ctx) {
            return None;
        }
        let read = read_of(ctx, arg);
        if let Some(cast) = ctx.in_progress.unstable_smartcasts.get(&read) {
            return Some(Self {
                declared: cast.declared,
                narrowed: ty.clone(),
            });
        }
        let test = ctx.in_progress.unstable_type_tests.get(&read);
        let declared = if local_reads(ctx, arg).is_empty() {
            test.is_some().then(|| arg_type(ctx, ty))
        } else {
            Some(joined_declared_type(ctx, arg))
        }?;
        Some(Self {
            declared,
            narrowed: test.map_or_else(|| ty.clone(), |test| InferTy::Resolved(test.narrowed)),
        })
    }
}

/// The type of `value` where each local that a closure writes has its
/// declared type.
fn joined_declared_type<'db>(ctx: &InferenceContext<'db>, value: ExprId<'db>) -> Type<'db> {
    let mut joined: Option<Type<'db>> = None;
    let mut has_null = false;
    for result in results(ctx, value) {
        let ty =
            local_declared_type(ctx, result).unwrap_or_else(|| arg_type(ctx, &ctx.expr_ty(result)));
        if vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, ty)
            .is_nothing(ctx.db)
        {
            has_null |= !ty.is_nothing(ctx.db);
            continue;
        }
        joined = Some(match joined {
            Some(joined) => crate::branch_type_facts::join(ctx, joined, ty),
            None => ty,
        });
    }
    let joined = joined.unwrap_or_else(|| Type::new_error(ctx.db));
    if has_null {
        joined.or_null(ctx.db)
    } else {
        joined
    }
}

/// Find what a Kotlin call with the arguments `args`, of the types `arg_tys`,
/// means with `search`, which asks the call's scopes from the nearest one out
/// for a declaration that takes arguments of the types it is given.
///
/// kotlinc offers each argument by its declared type first, and a candidate
/// that needs an unstable smart cast is none that ends the search
/// (`ArgumentCheckingProcessor.checkApplicabilityForArgumentType`). So the
/// whole tower is asked for one that needs none before any that does. `None`
/// when neither search finds one.
pub fn search<'db, R>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    search: impl Fn(&[InferTy<'db>]) -> Option<R>,
) -> Option<R> {
    match searches(ctx, args, arg_tys) {
        Some(types) => types.iter().find_map(|types| search(types)),
        None => search(arg_tys),
    }
}

/// [`search`] while the types of some arguments aren't known yet.
pub fn search_known<'db, R>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known: &[Option<Type<'db>>],
    search: impl Fn(&[Option<Type<'db>>]) -> Option<R>,
) -> Option<R> {
    if is_settled(ctx) {
        return search(known);
    }
    let unstable =
        |index: usize, ty: Type<'db>| Argument::of(ctx, *args.get(index)?, &InferTy::Resolved(ty));
    let types = |of: &dyn Fn(Argument<'db>) -> Type<'db>| -> Vec<_> {
        let of = |(index, ty): (usize, &Option<Type<'db>>)| {
            ty.map(|ty| unstable(index, ty).map_or(ty, of))
        };
        known.iter().enumerate().map(of).collect()
    };
    let declared = types(&|argument| argument.declared);
    let narrowed = types(&|argument| arg_type(ctx, &argument.narrowed));
    if declared == narrowed {
        return search(&declared);
    }
    search(&declared).or_else(|| search(&narrowed))
}

/// The types `known` of the arguments typed before a call's callbacks, with
/// the declared type of each member read under an unstable smart cast, which
/// the callbacks' inputs come from when a function takes it. `None` when no
/// argument is such a read.
pub fn declared_members<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known: &[Option<Type<'db>>],
) -> Option<Vec<Option<Type<'db>>>> {
    if is_settled(ctx) {
        return None;
    }
    let mut types = known.to_vec();
    let mut unstable = false;
    for (&arg, ty) in args.iter().zip(&mut types) {
        if let Some(cast) = ctx.in_progress.unstable_smartcasts.get(&read_of(ctx, arg)) {
            *ty = Some(cast.declared);
            unstable = true;
        }
    }
    unstable.then_some(types)
}

/// The argument types of each search of the scope tower of a Kotlin call, in
/// their order: the declared ones, and then those an unstable smart cast
/// gives. `None` when the arguments have only the types `arg_tys`.
pub fn searches<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> Option<[Vec<InferTy<'db>>; 2]> {
    if is_settled(ctx) {
        return None;
    }
    let (mut declared, mut narrowed) = (arg_tys.to_vec(), arg_tys.to_vec());
    let mut unstable = false;
    for (index, (&arg, ty)) in args.iter().zip(arg_tys).enumerate() {
        if let Some(argument) = Argument::of(ctx, arg, ty) {
            unstable = true;
            declared[index] = InferTy::Resolved(argument.declared);
            narrowed[index] = argument.narrowed;
        }
    }
    unstable.then_some([declared, narrowed])
}

/// Whether the Kotlin function `candidate` takes arguments of the types
/// `types` in `call`, with the receiver the call gives it when it is an
/// extension.
fn takes_types<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    types: &[InferTy<'db>],
) -> bool {
    let witnesses =
        vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(ctx, call);
    let Some(mut candidate) =
        vlie_inference_candidate_mapping::kotlin_candidate_members::with_explicit_type_args(
            ctx,
            vec![candidate.clone()],
            call,
            &witnesses,
        )
        .into_iter()
        .next()
    else {
        return false;
    };
    let last_argument = vlie_inference_receiver_lookup::call_site::last_argument_of(ctx, call);
    if candidate.kotlin_mapping.is_none()
        && !vlie_inference_candidate_preparation::kotlin_call_mapping::map_arguments(
            ctx,
            &mut candidate,
            call,
            args,
            last_argument,
        )
    {
        return false;
    }
    let mut types: Vec<_> = types.iter().map(|ty| arg_type(ctx, ty)).collect();
    if let Some((formal, actual)) =
        vlie_inference_candidate_preparation::candidate_preparation::extension_constraint(
            ctx, &candidate, call,
        )
    {
        candidate.params.push(formal);
        types.push(actual);
    }
    KotlinSelection::among::<Walk>(ctx, vec![candidate], &types, args)
        .applicable_candidate()
        .is_some()
}

/// The types with which the arguments `args` of `call` constrain `candidate`,
/// the function it selects, where `arg_tys` are the ones selection read.
///
/// An argument under an unstable smart cast has its declared type where the
/// function takes it, and its report is then dropped. kotlinc decides so for
/// one argument after another, against the parameter as the receiver and the
/// type arguments make it: a `Box<String?>` takes null for its `T`, and a
/// `Box<String>` doesn't. Otherwise the argument has its narrowed type, and
/// each read whose declared type the function doesn't take is reported.
pub fn settle_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> Vec<InferTy<'db>> {
    let mut types = arg_tys.to_vec();
    for (index, &arg) in args.iter().enumerate().take(arg_tys.len()) {
        let given = vlie_inference_expression_disambiguation::integer_literal::given_type(ctx, arg);
        let Some(argument) = Argument::of(ctx, arg, &given) else {
            continue;
        };
        let takes = |ctx: &InferenceContext<'db>, types: &mut Vec<InferTy<'db>>, ty| {
            types[index] = InferTy::Resolved(ty);
            takes_types::<Walk>(ctx, call, candidate, args, types)
        };
        if takes(ctx, &mut types, argument.declared) {
            for (read, declared) in local_reads(ctx, arg) {
                take_local(ctx, read, declared);
            }
            take_member(ctx, read_of(ctx, arg));
            settle_in_any_value(ctx, arg);
            continue;
        }
        for (read, declared) in local_reads(ctx, arg) {
            if takes(ctx, &mut types, declared) {
                take_local(ctx, read, declared);
            }
        }
        let read = read_of(ctx, arg);
        if let InferTy::Resolved(narrowed) = argument.narrowed
            && takes(ctx, &mut types, narrowed)
            && let Some(test) = ctx.in_progress.unstable_type_tests.remove(&read)
        {
            let needed: Vec<_> = test
                .demands
                .into_iter()
                .filter(|read| !takes(ctx, &mut types, read.declared()))
                .collect();
            report(ctx, needed, |_| true);
        }
        types[index] = argument.narrowed;
    }
    types
}
