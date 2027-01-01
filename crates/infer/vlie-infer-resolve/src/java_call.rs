// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `java_call` in `vlie-infer-resolve`.

use vlie_hir::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use vlie_infer_ctx::context::{Expected, InferenceContext};

use vlie_infer_ctx::drive::{PostStep, Step, push_post, sched_child_with_expected};
use vlie_infer_ctx::state::{Joined, JoinedKind, LambdaResult};

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.

/// What attributing one waiting argument adds to its invocation's bound
/// set.
pub enum Added<'db> {
    /// Its joined form: an attributed lambda or a method reference whose
    /// compatibility constraints join the invocation's.
    Joined(JoinedKind<'db>),
    /// Its type, which meets the parameter as an argument's does.
    Type(Type<'db>),
    /// Nothing: it couldn't be attributed against its function type.
    Nothing,
}


/// One step down the joined arguments of an invocation to a nested
/// invocation that joined it: the index of a joined argument, and, when that
/// argument is an attributed lambda, the index of the result that is the
/// invocation.
#[derive(Copy, Clone, Debug)]
pub struct Hop {
    pub joined: usize,
    pub result: Option<usize>,
}


/// What the inference of one Java invocation of a generic method, or of a
/// diamond creation's constructor, concluded.
pub struct Inferred<'db> {
    /// The invocation type's result.
    pub ty: InferTy<'db>,
    /// The type arguments, `Error` where nothing resolved one.
    pub type_args: Vec<Type<'db>>,
    /// Whether each inferred type argument is denotable (`Check.checkDenotable`).
    pub denotable: Vec<bool>,
}


/// The parts of one invocation, the outer one or a nested one, that an
/// attribution changes.
pub struct InvocationParts<'a, 'db> {
    pub joined: &'a mut Vec<Joined<'db>>,
    pub pairs: &'a mut Vec<(Type<'db>, Type<'db>)>,
    pub exact: &'a mut Vec<(u16, Type<'db>)>,
    pub pending: &'a mut Vec<(usize, ExprId<'db>)>,
}


/// The variables and formal of the invocation a [`Waiting`] argument
/// belongs to; `call` is the nested invocation, `None` for the one checked.
pub struct Owner<'db> {
    pub call: Option<ExprId<'db>>,
    pub owner: TypeId<'db>,
    pub count: usize,
    pub formal: Type<'db>,
    pub solved: Vec<Option<Type<'db>>>,
    /// The variables' instantiations whether or not anything informed them.
    pub resolved: Vec<Option<Type<'db>>>,
}


/// Whether the lambda `lambda` declares no parameters, which makes it
/// explicitly typed (JLS 15.27.1).
pub fn lambda_takes_no_parameters<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    matches!(&ctx.bwsm.body.exprs[lambda], Expr::Lambda { params, .. } if params.is_empty())
}


/// Marks the invocation `call` unchecked (JLS §15.12.2.6, §18.5.2.1) without
/// attaching a per-argument `J09011` site: used for unchecked conversion
/// discovered during constraint reduction, incorporation, or callback return
/// checking.
pub fn mark_invocation_unchecked<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    ctx.unchecked_reduction_invocations.insert(call);
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&call) {
        invocation.unchecked_bound = true;
    }
}


/// The placeholder of `owner`'s type parameter `index`.
pub fn placeholder<'db>(db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}


/// Replaces `target_call` inside `joined` (at any nesting depth, including
/// inside lambda results) with its concrete erased result `replacement`.
pub fn replace_nested_call_in_joined<'db>(
    joined: &mut Vec<Joined<'db>>,
    pairs: &mut [(Type<'db>, Type<'db>)],
    target_call: ExprId<'db>,
    replacement: Type<'db>,
) -> bool {
    if let Some(pos) = joined
        .iter()
        .position(|j| matches!(&j.kind, JoinedKind::Call(call) if call.call == target_call))
    {
        let pair = joined.remove(pos).pair;
        if let Some(slot) = pairs.get_mut(pair) {
            slot.1 = replacement;
        }
        return true;
    }
    let mut replaced = false;
    for j in joined.iter_mut() {
        match &mut j.kind {
            JoinedKind::Call(call) => {
                if replace_nested_call_in_joined(
                    &mut call.joined,
                    &mut call.pairs,
                    target_call,
                    replacement,
                ) {
                    replaced = true;
                }
            }
            JoinedKind::Lambda(lambda) => {
                for result in &mut lambda.results {
                    if let LambdaResult::Call(call) = result {
                        if call.call == target_call {
                            *result = LambdaResult::Type(replacement);
                            replaced = true;
                        } else if replace_nested_call_in_joined(
                            &mut call.joined,
                            &mut call.pairs,
                            target_call,
                            replacement,
                        ) {
                            replaced = true;
                        }
                    }
                }
            }
            JoinedKind::MethodRef(_) | JoinedKind::Branches(_) => {}
        }
    }
    replaced
}


/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
pub fn schedule_call<'db>(
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    outer: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
) {
    vlie_ty_base::counters::record_call_site();
    push_post(stack, PostStep::CallAfterArgs(expr_id));
    for &arg in args.iter().rev() {
        sched_child_with_expected(stack, arg, Expected::Nothing);
    }
    if let Some(r) = receiver {
        sched_child_with_expected(stack, r, Expected::Nothing);
    }
    if let Some(o) = outer {
        sched_child_with_expected(stack, o, Expected::Nothing);
    }
}


/// `formal` with each type argument that is `owner`'s type variable `i`, for
/// an `i` that `unknown` holds, replaced by `?`.
pub fn unknown_where<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    formal: Type<'db>,
    unknown: &dyn Fn(u16) -> bool,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = formal.kind(db) else {
        return formal;
    };
    let args: Box<[vlie_types::TypeArg<'db>]> = args
        .iter()
        .map(|a| match a {
            vlie_types::TypeArg::Invariant(t) => match t.kind(db) {
                TypeKind::TypeParam { owner: o, index } if *o == owner && unknown(*index) => {
                    vlie_types::TypeArg::Star
                }
                _ => vlie_types::TypeArg::Invariant(unknown_where(db, owner, *t, unknown)),
            },
            vlie_types::TypeArg::Covariant(t) => {
                vlie_types::TypeArg::Covariant(unknown_where(db, owner, *t, unknown))
            }
            vlie_types::TypeArg::Contravariant(t) => {
                vlie_types::TypeArg::Contravariant(unknown_where(db, owner, *t, unknown))
            }
            vlie_types::TypeArg::Star => vlie_types::TypeArg::Star,
        })
        .collect();
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args,
            outer: *outer,
        },
        formal.nullability(db),
    )
}

