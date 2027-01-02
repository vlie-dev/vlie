// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The call-site entry point to the constraint engine (`SPC-0570`, "The
//! constraint system" and "Language policy"; `SPC-0580`).
//!
//! Every consumer that infers type arguments for one call goes through
//! [`crate::call_constraints::solve()`]: a source generic method, a bytecode
//! generic method, a diamond constructor, a Kotlin call's phase-1
//! expected types handed to callback arguments, and a method
//! reference's signature. Each builds a [`crate::call_constraints::Problem`]
//! from the types it already resolved — with the callee's type
//! parameters still standing as `TypeParam { owner, index }`
//! placeholders — and reads back a [`crate::call_constraints::Solution`]. The
//! policy is chosen by language: `JavaPolicy` or `KotlinPolicy`.
//!
//! A Java invocation's check phase (`walk::java_call`) solves once per
//! argument that waits on its input variables, and once in full. Kotlin
//! candidate completion joins nested calls and solves the accumulated bounds
//! before attributing each postponed atom, and completes the joint system
//! once its atoms have contributed their results and builder receiver bounds.

use crate::callable_reference_signatures::ReferencedMethodOps as _;
use vlie_salsa::TypeId;
use vlie_type_model::{CaptureSite, InferVarId, Type, TypeArg, TypeKind};

use vlie_inference_constraints::{
    Bound, BoundSource, CompletionMode, Constraint, InferencePolicy, InferenceSession,
    KotlinCompletionMode, Rel, contains_unresolved_type,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_inference_constraints_kotlin::{KotlinPolicy, completion::compute_completion_mode};
use vlie_inference_context::context::InferenceContext;
pub use vlie_inference_context::state::{
    Joined, JoinedKind, JoinedReference, LambdaResult, NestedCall,
};

/// Capture propagation, eager resolution and closing expressions.
mod capture_and_completion;
pub use capture_and_completion::*;

/// One call's inference problem, in terms of the callee's placeholders.
pub struct Problem<'db> {
    /// The call identity used when its variables enter a postponed body.
    pub call: Option<vlie_hir_queries::ExprId<'db>>,
    /// The owner of the callee's type-parameter placeholders.
    pub owner: TypeId<'db>,
    /// Each type parameter's declared bounds, placeholders intact, so an
    /// F-bounded `B extends Builder<M, B>` bounds the variable by itself.
    pub declared_bounds: Vec<Vec<Type<'db>>>,
    /// `(parameter, argument)` pairs; each becomes `argument → parameter`.
    pub pairs: Vec<(Type<'db>, Type<'db>)>,
    /// `(declared return type, target)` when the call has a target; it
    /// becomes `return → target` (§18.5.2.1).
    pub return_target: Option<(Type<'db>, Type<'db>)>,
    /// Further bounds on particular variables: what a Kotlin builder lambda's
    /// body recorded against its receiver (PCLA), each in its direction.
    pub recorded: Vec<(InferVarId, Bound<'db>)>,
    /// Variables fixed by an explicit type argument (§15.12.2.1), which then
    /// only have to satisfy their declared bounds.
    pub exact: Vec<(u16, Type<'db>)>,
    /// How far resolution may go. `Applicability` stops before resolving a
    /// variable from its upper bounds alone: a call in argument position
    /// leaves such a variable to the enclosing call (§18.5.2), and phase-1
    /// expected types must not pin what only a lambda could still decide.
    pub mode: CompletionMode,
    /// What the call's exceptions say about its variables (JLS 18.1.3,
    /// 18.2.5).
    pub exceptions: Exceptions<'db>,
}

const _: () = assert!(std::mem::size_of::<LambdaResult<'_>>() <= 32);

const _: () = assert!(std::mem::size_of::<JoinedKind<'_>>() <= 96);

/// The exception facts of one call's inference problem.
#[derive(Default)]
pub struct Exceptions<'db> {
    /// The callee's type parameters its `throws` clause names, each of which
    /// takes the `throws α` bound (JLS 18.1.3).
    pub throws: Vec<u16>,
    /// Each lambda or method-reference argument's index and parameter type,
    /// callee placeholders intact, with the checked exceptions the argument
    /// can throw: a lambda body's, or the referenced method's (JLS 18.2.5).
    pub callbacks: Vec<(u16, Type<'db>, Vec<Type<'db>>)>,
}

/// What the engine concluded about a [`Problem`].
pub struct Solution<'db> {
    /// Each variable's instantiation; `None` when nothing resolved it.
    pub types: Vec<Option<Type<'db>>>,
    /// Whether each variable received a bound from the call's arguments or
    /// its target — `false` is K2's "no information" (K10003). Declared
    /// bounds and what a builder lambda's body recorded do not count: the
    /// first is not information about this call, and the second is what a
    /// variable with no information falls back on.
    pub informed: Vec<bool>,
    /// A contradiction was derived.
    pub inconsistent: bool,
    /// The contradiction is attributed to a declared bound (J10003 / K10005)
    /// rather than to the call's own arguments or target (J10002 / K10004).
    pub violates_declared_bound: bool,
    /// Zero-based indices of this call's own type parameters proven to violate
    /// at least one concrete resolved declared bound, in parameter order and
    /// each at most once (`REQ-6055`).
    pub declared_bound_violations: Vec<usize>,
    /// Per variable, whether its instantiation is denotable, as javac's
    /// `Check.checkDenotable` reads it: it mentions no capture and no
    /// intersection. [`Self::types`] has each capture replaced already, so
    /// only this says that one was there.
    pub denotable: Vec<bool>,
    /// The pair whose lambda or method reference, reduced once its input
    /// variables were resolved, made the system inconsistent (JLS 18.5.2.2):
    /// that argument doesn't fit its parameter, javac's argument mismatch.
    pub mismatched_argument: Option<u16>,
    /// Incorporation didn't settle (`InferenceSession::unsettled`): the
    /// solution says nothing, every type unresolved and no contradiction,
    /// and the call reports an internal error.
    pub unsettled: bool,
    /// Candidate bounds expressed in stable PCLA variable identities, before
    /// partial completion fixes any variables in the trial.
    pub pcla_bounds: Vec<(InferVarId, Bound<'db>)>,
    /// Instantiations of body variables joined from another invocation.
    pub pcla_substitutions: Vec<(InferVarId, Type<'db>)>,
    /// Each joined nested invocation's variables as the joint solve
    /// resolved them, by the nested invocation, `None` for one it left open;
    /// a capture of an argument stays a capture (JLS 18.5.2.2).
    pub nested: Vec<(vlie_hir_queries::ExprId<'db>, Vec<Option<Type<'db>>>)>,
    /// [`Self::types`] with every capture kept, what the check phase fixes
    /// a lambda's input variables to (JLS 18.5.2.2, REQ-5835).
    pub inputs: Vec<Option<Type<'db>>>,
    /// Each variable's instantiation with every capture kept, whether or not
    /// anything informed it: what JLS 18.5.2.2 resolves the input variables
    /// of an argument it selects to, as JLS 18.4 resolves any variable.
    pub resolutions: Vec<Option<Type<'db>>>,
    /// Which variable each variable of the whole inference context reaches
    /// through the bounds before resolution, read by the check phase to
    /// order its waiting arguments (JLS 18.5.2.2); empty outside the check
    /// phase.
    pub influence: Influence<'db>,
    /// The return type's compatibility with the target reduced to `false`
    /// by itself (JLS 18.5.2.1): no instantiation makes the return type fit
    /// the target, whatever the arguments say, javac's
    /// `infer.no.conforming.instance.exists`.
    pub target_irreducible: bool,
    /// The target's constraint reduced, but the bound set it joined is
    /// contradictory where the arguments alone are consistent, so this
    /// solution is the arguments' alone ([`Retry::WithoutTarget`]): javac's
    /// `incompatible.bounds` at an invocation in an assignment or return
    /// context.
    pub target_contradicted: bool,
    /// Whether the solve ran under a partial completion mode (`Applicability`
    /// for Java or `KotlinCompletionMode::Partial` for Kotlin), leaving
    /// return-type variables open for an enclosing call.
    pub completed_partially: bool,
    /// Whether Java constraint reduction or incorporation on this invocation's
    /// own arguments and declared bounds required an unchecked conversion to a
    /// non-reifiable type (JLS §18.2.2, §18.5.2.1).
    pub unchecked_conversion: bool,
    /// Joined nested invocations whose own constraints required an unchecked
    /// conversion before propagating into the enclosing invocation.
    pub nested_unchecked: Vec<vlie_hir_queries::ExprId<'db>>,
}

/// A variable of a joint inference context: `None` for the solved
/// invocation's own, or the nested invocation that owns it, with its index.
pub type VarKey<'db> = (Option<vlie_hir_queries::ExprId<'db>>, u16);

/// The closure of the inference graph of one joint inference context
/// (javac's `InferenceGraph`), by [`VarKey`]: whether one variable's bounds
/// reach another, directly or through further variables.
#[derive(Default)]
pub struct Influence<'db> {
    pub keys: Vec<VarKey<'db>>,
    pub reach: Vec<Vec<usize>>,
}

impl<'db> Influence<'db> {
    /// Whether `from`'s bounds reach `to`, which a variable does itself.
    pub fn reaches(&self, from: VarKey<'db>, to: VarKey<'db>) -> bool {
        if from == to {
            return true;
        }
        let at = |key: VarKey<'db>| self.keys.iter().position(|k| *k == key);
        match (at(from), at(to)) {
            (Some(f), Some(t)) => self.reach.get(f).is_some_and(|r| r.contains(&t)),
            _ => false,
        }
    }
}

/// How much of a nested invocation's context joins the enclosing one
/// (javac's `InferenceContext.min`): the variables a root reaches through
/// the bounds, so a variable no root reaches can't decide the enclosing
/// inference.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Minimize {
    /// The whole context: eager resolution's test reads it so.
    Whole,
    /// What the return type reaches: a candidate's applicability.
    ToReturn,
    /// What the return type, each argument still waiting or attributed in
    /// the check phase and each `throws` variable reach: the check phase.
    ToCheck,
}

impl<'db> Solution<'db> {
    /// Each variable's type, `Error` where nothing resolved it: a missing fact
    /// stays a missing fact (invariant 1).
    pub fn types_or_error(&self, db: &'db dyn vlie_salsa::Db) -> Vec<Type<'db>> {
        self.types
            .iter()
            .map(|t| t.unwrap_or_else(|| Type::new_error(db)))
            .collect()
    }
}

/// How far a Java call's own solve may go.
///
/// JLS §15.12 makes an invocation a poly expression only in an assignment or
/// invocation context, and §18.5.2 has one in argument position join the
/// enclosing call's system instead of resolving on its own. Vlie solves the
/// enclosing call separately, so a nested call stops at `Applicability` —
/// leaving a variable bounded only from above unresolved for the enclosing
/// call to decide — unless joining would change nothing: a qualifier is a
/// standalone expression (§18.4), a target that is already a proper type
/// is exactly what the enclosing system would have handed down, and a Java
/// invocation applicable only by an unchecked conversion has an erased
/// result the enclosing call can't refine (§18.5.2.1).
pub fn completion_mode<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    target: Option<Type<'db>>,
) -> CompletionMode {
    let unchecked =
        vlie_inference_receiver_lookup::call_site::invocation_is_unchecked(ctx, expr_id);
    // A lambda's result is in the same position as an argument: its target is
    // the function type's result, which the enclosing call is still
    // inferring until that call gives the lambda a proper target (JLS
    // 18.2.1).
    let in_argument_position = !unchecked
        && (ctx.call_arguments.contains(&expr_id) || ctx.lambda_results.contains(&expr_id))
        && !ctx.call_receivers.contains(&expr_id);
    let proper_target = target.is_some_and(|t| {
        !t.has_error(ctx.db) && !vlie_inference_context::utils::type_contains_any_postponed(ctx, t)
    });
    if in_argument_position && !proper_target {
        CompletionMode::Applicability
    } else {
        CompletionMode::Full
    }
}

/// The `(parameter, argument)` pairs of one invocation, variable arity
/// included (§15.12.2.4): each argument past the fixed parameters is paired
/// with the vararg's element type, unless a single argument in that position
/// is already an array (§15.12.4.2's direct array pass).
pub fn argument_pairs<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    args: &[Type<'db>],
    is_vararg: bool,
) -> Vec<(Type<'db>, Type<'db>)> {
    let db = ctx.db;
    let fixed = if is_vararg {
        params.len().saturating_sub(1)
    } else {
        params.len()
    };
    // Kotlin binds a *trailing lambda* to the callee's last parameter, with
    // omitted leading parameters taking their defaults. A classfile records
    // no default information (Kotlin puts it in a synthetic `$default`
    // bridge plus `@Metadata` flags, neither decoded), so a plain
    // positional zip pairs the lambda with parameter 0 —
    // `runBlocking { … }` matched its lambda against `CoroutineContext`
    // and so never constrained the callee's own type parameter
    // (mockito's `SuspendTest`, K11003). For valid code the arity gap is a
    // sufficient signal: the omitted parameters must have had defaults.
    if !vlie_inference_context::utils::is_java(ctx)
        && !is_vararg
        && args.len() < params.len()
        && args
            .last()
            .is_some_and(|a| matches!(a.kind(db), TypeKind::Function { .. }))
        && !args.is_empty()
    {
        let mut pairs: Vec<(Type<'db>, Type<'db>)> = params
            .iter()
            .take(args.len() - 1)
            .copied()
            .zip(args.iter().copied())
            .collect();
        pairs.push((params[params.len() - 1], args[args.len() - 1]));
        return pairs;
    }

    let mut pairs: Vec<(Type<'db>, Type<'db>)> = params
        .iter()
        .take(fixed)
        .copied()
        .zip(args.iter().copied())
        .collect();
    if is_vararg
        && let Some(vararg) = params.last()
        && let TypeKind::Array(elem) = vararg.kind(db)
    {
        match &args[fixed.min(args.len())..] {
            [single] if single_vararg_binds_array(db, *single, *vararg) => {
                pairs.push((*vararg, *single));
            }
            rest => pairs.extend(rest.iter().map(|a| (*elem, *a))),
        }
    }
    // A Java lambda or method reference is typed only against a functional
    // interface; against a bare inference variable its constraint waits until
    // the variable is resolved from elsewhere, the target among them (JLS
    // 18.2.1, 18.5.2). Its standalone function type says nothing about the
    // variable: `Set<Callable<String>> s = singleton(() -> "x")` takes `T`
    // from the target.
    if vlie_inference_context::utils::is_java(ctx) {
        pairs.retain(|(param, arg)| {
            !(matches!(param.kind(db), TypeKind::TypeParam { .. })
                && matches!(arg.kind(db), TypeKind::Function { .. }))
        });
    }
    pairs
}

/// Whether a lone argument `arg_ty` in a variable-arity parameter's slot binds
/// the whole array parameter `vararg_param` rather than its element type
/// (JLS 15.12.2.4, 15.12.4.2): true for an array whose element is not a
/// primitive incompatible with `vararg_param`'s element (e.g. `byte[]` cannot be
/// passed as `T[]` or `Object[]`, so it binds the element `T` / `Object`).
pub fn single_vararg_binds_array<'db>(
    db: &'db dyn vlie_salsa::Db,
    arg_ty: Type<'db>,
    vararg_param: Type<'db>,
) -> bool {
    let (TypeKind::Array(arg_elem), TypeKind::Array(param_elem)) =
        (arg_ty.kind(db), vararg_param.kind(db))
    else {
        return false;
    };
    let primitive_mismatch = (matches!(arg_elem.kind(db), TypeKind::Primitive(_))
        || matches!(param_elem.kind(db), TypeKind::Primitive(_)))
        && arg_elem.kind(db) != param_elem.kind(db);
    // A single array argument is only a fixed-arity pass if it has enough
    // dimensions to meet the parameter, even before its element is inferred.
    if matches!(param_elem.kind(db), TypeKind::Array(_)) {
        return match arg_elem.kind(db) {
            TypeKind::Array(_) => single_vararg_binds_array(db, *arg_elem, *param_elem),
            TypeKind::Error | TypeKind::InferVar { .. } | TypeKind::TypeParam { .. } => true,
            _ => false,
        };
    }
    !primitive_mismatch
}

/// Solve `p` with the engine, under the policy for the file's language.
///
/// When the system with the target is contradictory, the call is solved
/// again from its arguments alone. If they are consistent, the mismatch is
/// reported once: by the enclosing assignment's or invocation's own check,
/// with both types in hand, when the return type can't fit the target at all
/// ([`Solution::target_irreducible`]), and otherwise, for a Java invocation,
/// as the invocation's inference failure ([`Solution::target_contradicted`]).
/// If they are not, their own contradiction is the one reported: it is the
/// call's defect whatever the target says.
pub fn solve<'db>(ctx: &InferenceContext<'db>, p: &Problem<'db>) -> Solution<'db> {
    solve_joint(ctx, p, &[], Retry::WithoutTarget)
}

/// Whether a solve the target contradicts is solved again from the
/// arguments alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Retry {
    /// The target is an assignment's or a return's: when the arguments alone
    /// are consistent, the mismatch is reported once, as [`solve`] says
    /// (REQ-2464).
    WithoutTarget,
    /// The target is a parameter of an enclosing invocation, or a lambda's
    /// result there: the invocation's own inference meets it, and a
    /// contradiction is that inference's (JLS 18.5.2), never a reason to
    /// resolve the call from its arguments alone.
    Never,
}

/// How a Kotlin generic call selects its K2 completion mode before solving.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KotlinCallMode {
    /// Complete the whole call (`KotlinCompletionMode::Full`).
    Full,
    /// Keep return-type-related variables open (`KotlinCompletionMode::Partial`),
    /// e.g. when suspending a nested call that still has unattributed callbacks.
    Partial,
    /// Argument- or lambda-result-position nested call without a proper
    /// expected type: run K2's `CompletionModeCalculator` after incorporating
    /// argument constraints to pick `Full` or `Partial`.
    AutoPartial,
    /// Call inside a builder-inference (PCLA) lambda interacting with a
    /// postponed receiver variable (`KotlinCompletionMode::PclaPostponedCall`).
    PclaPostponedCall,
}

/// Solve a Kotlin generic call with its joined partially completed arguments,
/// choosing `Full`, `Partial`, or `PclaPostponedCall` according to `call_mode`
/// and K2's `CompletionModeCalculator`.
pub fn solve_kotlin_call<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
    return_type: Type<'db>,
    call_mode: KotlinCallMode,
) -> Solution<'db> {
    let config = SolveConfig {
        use_target: true,
        rel: Rel::Compatible,
        capture_star_arguments: false,
        minimize: Minimize::ToReturn,
        return_type: Some(return_type),
        postponed_outputs: &[],
        kotlin_call_mode: Some(call_mode),
    };
    let with_target = solve_with(ctx, p, joined, config);
    if with_target.inconsistent && !with_target.unsettled && p.return_target.is_some() {
        let mut alone = solve_with(
            ctx,
            p,
            joined,
            SolveConfig {
                use_target: false,
                ..config
            },
        );
        alone.target_contradicted = !alone.inconsistent && !with_target.target_irreducible;
        return alone;
    }
    with_target
}

/// Solve phase 1 of a Kotlin call under K2's `UntilFirstLambda` completion
/// mode, joining any partially completed nested arguments and holding
/// `postponed_outputs` open when bounded only by non-function upper bounds.
pub fn solve_until_first_lambda<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
    return_type: Type<'db>,
    postponed_outputs: &[u16],
) -> Solution<'db> {
    let config = SolveConfig {
        use_target: true,
        rel: Rel::Compatible,
        capture_star_arguments: false,
        minimize: Minimize::ToReturn,
        return_type: Some(return_type),
        postponed_outputs,
        kotlin_call_mode: None,
    };
    let with_target = solve_with(ctx, p, joined, config);
    if with_target.inconsistent && !with_target.unsettled && p.return_target.is_some() {
        return solve_with(
            ctx,
            p,
            joined,
            SolveConfig {
                use_target: false,
                ..config
            },
        );
    }
    with_target
}

/// [`solve`], with each argument in `joined` solved together with the call
/// (JLS 18.5.2, ADR-0611): the nested call's variables join this call's
/// bound set, its own arguments bound them, and its return type meets the
/// parameter its pair names in place of the argument's standalone type.
pub fn solve_joint<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
    retry: Retry,
) -> Solution<'db> {
    let config = SolveConfig {
        use_target: true,
        rel: Rel::Compatible,
        capture_star_arguments: false,
        minimize: Minimize::ToCheck,
        return_type: p.return_target.map(|(r, _)| r),
        postponed_outputs: &[],
        kotlin_call_mode: None,
    };
    let with_target = solve_with(ctx, p, joined, config);
    if retry == Retry::WithoutTarget
        && with_target.inconsistent
        && !with_target.unsettled
        && p.return_target.is_some()
    {
        let mut alone = solve_with(
            ctx,
            p,
            joined,
            SolveConfig {
                use_target: false,
                ..config
            },
        );
        alone.target_contradicted = !alone.inconsistent && !with_target.target_irreducible;
        return alone;
    }
    with_target
}

/// How a solve of the invocation `expr_id` treats a target it contradicts
/// ([`Retry`]): an argument and a lambda's result are in an invocation
/// context; anything else is not.
pub fn retry_for<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
) -> Retry {
    if vlie_inference_context::utils::is_java(ctx)
        && (ctx.call_arguments.contains(&expr_id) || ctx.lambda_results.contains(&expr_id))
        && !ctx.call_receivers.contains(&expr_id)
    {
        Retry::Never
    } else {
        Retry::WithoutTarget
    }
}

/// §15.12.2.2 to §15.12.2.4: solve `p` to decide whether a candidate is
/// applicable, reading a `?` argument as its capture, so that a `?` whose
/// declared bound never reaches a `? extends T` parameter's class rules the
/// candidate out (JLS 4.5.1). A final solve keeps `?` lenient instead,
/// because a poly argument's standalone type, such as the lub of the
/// elements of a nested generic call, can hold a `?` that javac's joint
/// inference never forms. Each argument in `joined`, a nested generic
/// invocation or an explicitly typed lambda, adds its own constraints for the
/// candidate under test (JLS 18.5.1), in a bound set of the candidate's own;
/// a nested invocation's context minimized to what its return type reaches.
pub fn solve_for_applicability<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
) -> Solution<'db> {
    solve_with(
        ctx,
        p,
        joined,
        SolveConfig {
            use_target: true,
            rel: Rel::Compatible,
            capture_star_arguments: true,
            minimize: Minimize::ToReturn,
            return_type: p.return_target.map(|(r, _)| r),
            postponed_outputs: &[],
            kotlin_call_mode: None,
        },
    )
}

/// Kotlin overload applicability solve in `KotlinCompletionMode::Partial`,
/// supplying the candidate's declared `return_type` so return-type-related
/// variables stay open instead of being solved prematurely during candidate
/// filtering.
pub fn solve_for_kotlin_applicability<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
    return_type: Type<'db>,
) -> Solution<'db> {
    solve_with(
        ctx,
        p,
        joined,
        SolveConfig {
            use_target: true,
            rel: Rel::Compatible,
            capture_star_arguments: false,
            minimize: Minimize::ToReturn,
            return_type: Some(return_type),
            postponed_outputs: &[],
            kotlin_call_mode: None,
        },
    )
}

/// §18.5.4, for §15.12.2.5: solve `p` with each argument a *subtype* of its
/// parameter, not merely compatible with it — whether one candidate's
/// parameter types can stand where another's are declared.
pub fn solve_as_subtyping<'db>(ctx: &InferenceContext<'db>, p: &Problem<'db>) -> Solution<'db> {
    solve_with(
        ctx,
        p,
        &[],
        SolveConfig {
            use_target: false,
            rel: Rel::Subtype,
            capture_star_arguments: false,
            minimize: Minimize::Whole,
            return_type: None,
            postponed_outputs: &[],
            kotlin_call_mode: None,
        },
    )
}

/// The checked exceptions each lambda or method-reference argument of a call
/// can throw, paired with the parameter it is passed to (JLS 18.2.5). A
/// lambda's are what escapes its body; a method reference's are its
/// referenced method's `throws`. An argument whose exceptions can't be read
/// yet, a lambda not typed so far among them, contributes none.
pub fn callback_exceptions<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    args: &[vlie_hir_queries::ExprId<'db>],
) -> Vec<(u16, Type<'db>, Vec<Type<'db>>)> {
    params
        .iter()
        .zip(args.iter())
        .enumerate()
        .filter_map(|(k, (param, &arg))| {
            let thrown =
                vlie_inference_receiver_lookup::checked_callback_thrown::callback_thrown(ctx, arg)?;
            Some((u16::try_from(k).unwrap_or(u16::MAX), *param, thrown))
        })
        .collect()
}

/// Solveconfig.
#[derive(Copy, Clone)]
pub struct SolveConfig<'a, 'db> {
    pub use_target: bool,
    pub rel: Rel,
    pub capture_star_arguments: bool,
    pub minimize: Minimize,
    pub return_type: Option<Type<'db>>,
    pub postponed_outputs: &'a [u16],
    pub kotlin_call_mode: Option<KotlinCallMode>,
}

/// Solve with.
pub fn solve_with<'db>(
    ctx: &InferenceContext<'db>,
    p: &Problem<'db>,
    joined: &[Joined<'db>],
    config: SolveConfig<'_, 'db>,
) -> Solution<'db> {
    let SolveConfig {
        use_target,
        rel,
        capture_star_arguments,
        minimize,
        return_type,
        postponed_outputs,
        kotlin_call_mode,
    } = config;
    let db = ctx.db;
    let is_java = vlie_inference_context::utils::is_java(ctx);
    let is_unresolved = |ty: Type<'db>| {
        if is_java {
            ty.has_error(db)
        } else {
            contains_unresolved_type(db, ty)
        }
    };
    let policy: &dyn InferencePolicy<'db> = if is_java { &JavaPolicy } else { &KotlinPolicy };
    let mut sess = InferenceSession::new(ctx.view);
    sess.nullable_occurrences = !is_java;
    let mut joined_vars: JoinedVars<'db> = Vec::new();
    let mut nested_owners: Vec<(u32, vlie_hir_queries::ExprId<'db>, bool)> = Vec::new();
    sess.capture_star_arguments = capture_star_arguments;
    sess.uncaptured_wildcards = rel == Rel::Subtype;
    // The captures of the enclosing invocation a poly argument's target holds
    // outlive this solve while that invocation is checked (ADR-0541), so
    // `complete(nullRef())` on a `CompletableFuture<?>` solves `T` to the
    // receiver's capture, as javac's joint inference does.
    let mut kept: Vec<Type<'db>> = Vec::new();
    if ctx.keep_target_captures
        && use_target
        && let Some((_, target)) = p.return_target
    {
        collect_captures(db, target, &mut kept);
    }

    let ids: Vec<InferVarId> = (0..p.declared_bounds.len())
        .map(|index| vlie_inference_context::pcla::candidate_var(ctx, &mut sess, p.call, index))
        .collect();
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(call) = p.call
    {
        vlie_inference_context::pcla::register_body_variables(ctx, &mut sess, call);
    }
    let var_tys: Vec<Type<'db>> = ids.iter().map(|id| sess.var_type(db, *id)).collect();
    let to_vars = |t: Type<'db>| {
        vlie_inference_context::utils::substitute_type_params(ctx, p.owner, t, &var_tys)
    };
    // JLS 18.1.3: a type parameter the callee's `throws` clause names gets the
    // `throws α` bound; in Kotlin, mark `reified` parameters for K2 fixation
    // readiness.
    if vlie_inference_context::utils::is_java(ctx) {
        for index in &p.exceptions.throws {
            if let Some(id) = ids.get(usize::from(*index)) {
                sess.mark_throws(*id);
            }
        }
    } else {
        for (index, tp) in vlie_hir_queries::class_type_params(db, ctx.view, p.owner)
            .iter()
            .enumerate()
        {
            if let Some(&id) = ids.get(index) {
                if tp.is_reified {
                    sess.mark_reified(id);
                }
                if tp.is_only_input_types {
                    sess.mark_only_input_types(id);
                }
            }
        }
    }

    // §18.1.3 initial bounds. A bound that itself carries `Error` — a class
    // whose own type argument came from a receiver this system left
    // unresolved, say — is not a declared fact about this variable; treating
    // it as one would fail resolution outright the moment the variable takes
    // that bound, rather than leaving the variable uninformed the way a
    // missing bound already does (invariant 1). Neither is a bound javac
    // attributes as erroneous.
    for (id, declared) in ids.iter().zip(p.declared_bounds.iter()) {
        let declared: &[Type<'db>] = if vlie_type_hierarchy::declared_bounds::bound_is_erroneous(
            db, ctx.view, p.owner, declared,
        ) {
            &[]
        } else {
            declared
        };
        let declared: Vec<Type<'db>> = declared
            .iter()
            .map(|b| to_vars(*b))
            .filter(|b| !is_unresolved(*b))
            .collect();
        let initial = match sess.var(*id) {
            Some(var) => policy.initial_bounds(db, var, &declared),
            None => continue,
        };
        for b in initial {
            sess.push_bound(*id, b);
        }
    }

    // Invariant 1: a variable that an argument or the target would have
    // informed, had its type been known, is *blind*. A blind variable nothing
    // else informed stays unresolved rather than being resolved from its
    // declared bound alone — the bound would be a confident answer standing in
    // for a missing fact.
    let mut blind = vec![false; ids.len()];
    let mut mark_blind = |sess: &InferenceSession<'db>, t: Type<'db>| {
        for (j, id) in ids.iter().enumerate() {
            if sess.mentions(db, t, *id) {
                blind[j] = true;
            }
        }
    };

    // §18.5.1: each argument is compatible with its parameter. `Error`, and a
    // Kotlin builder receiver that is itself still being inferred, carry no
    // information yet; an argument with `Error` somewhere inside still says
    // what it can, but not everything it would.
    for (k, (param, arg)) in p.pairs.iter().enumerate() {
        let source = BoundSource::Argument(u16::try_from(k).unwrap_or(u16::MAX));
        // A nested generic call solves with this one (JLS 18.5.2): its
        // return type, in its own variables, meets the parameter.
        if let Some(j) = joined.iter().find(|j| j.pair == k) {
            join_argument(
                ctx,
                policy,
                JoinState {
                    sess: &mut sess,
                    joined_vars: &mut joined_vars,
                    nested_owners: &mut nested_owners,
                    minimize,
                    deferred: &mut Vec::new(),
                },
                j,
                *param,
                &to_vars,
                source,
            );
            continue;
        }
        let declared = to_vars(*param);
        let mut param = to_vars(as_function_type(ctx, *param, *arg));
        let outer_pcla_arg = !vlie_inference_context::utils::is_java(ctx)
            && (matches!(kotlin_call_mode, Some(KotlinCallMode::PclaPostponedCall))
                || (kotlin_call_mode.is_none()
                    && p.call.is_some()
                    && vlie_inference_context::utils::type_contains_any_postponed(ctx, *arg)));
        // A candidate whose parameters or arguments mention a body variable
        // must reduce the relation in the common constraint context.
        if outer_pcla_arg {
            param = vlie_inference_context::pcla::translate_type(ctx, &mut sess, param);
        }
        if !outer_pcla_arg && !ids.iter().any(|id| sess.mentions(db, param, *id)) {
            continue;
        }
        // A variable of an enclosing builder call says nothing yet outside the
        // common constraint context, but the class or function type around it
        // does: a `Sink<α>` is no `Holder<T>`. Only the variable is unknown.
        let erased = (!outer_pcla_arg && arg.has_infer_var(db)).then(|| {
            vlie_inference_context::utils::replace_infer_vars(db, *arg, &|_, _| Type::new_error(db))
        });
        let arg = erased.as_ref().unwrap_or(arg);
        let unknown = matches!(arg.kind(db), TypeKind::Error);
        // A lambda already typed against the parameter before this solve
        // carries `Error` for each input that named a variable still open,
        // and those inputs are the target's own, which bound nothing (JLS
        // 18.2.1): with a known result it is blind to nothing and bounds the
        // variables through its result alone, so spoon's `getElements(x ->
        // true)` for `<E extends CtElement> List<E> getElements(Filter<E>)`
        // resolves `E` to its bound as javac does (JLS 18.5.2.2). Only a
        // functional interface parameter is such a target; a class that
        // implements one is none (JLS 9.8).
        let java = vlie_inference_context::utils::is_java(ctx);
        if java
            && !unknown
            && let TypeKind::Function { ret, .. } = arg.kind(db)
            && arg.has_error(ctx.db)
            && !ret.has_error(ctx.db)
            && let Some(result) =
                crate::functional_descriptors::function_type(declared, ctx).map(|f| f.ret)
        {
            if !vlie_type_views::kotlin_view::is_unit(db, ctx.view, result) {
                let lhs = vlie_inference_receiver_lookup::overload_inputs::captured_argument(
                    ctx, *ret, result, k,
                );
                sess.add_constraint(
                    db,
                    policy,
                    Constraint {
                        lhs,
                        rhs: result,
                        rel: Rel::Compatible,
                        source: BoundSource::Argument(u16::try_from(k).unwrap_or(u16::MAX)),
                    },
                );
            }
            continue;
        }
        if unknown || is_unresolved(*arg) {
            // A Java argument still untyped at a functional interface
            // parameter is a lambda or method reference waiting for its
            // target: JLS 18.5.2.2 resolves the variables its function type's
            // parameters mention from their other bounds before it looks at
            // the expression, which can then say something only about the
            // result. So only the result's variables are blind, and guava's
            // `CacheBuilder<Integer, Integer>.weigher((k, v) -> 1)` resolves
            // `<K1 extends K>` to `Integer`.
            let blind_part = match crate::functional_descriptors::function_type(param, ctx) {
                Some(function) if java && unknown => function.ret,
                _ => param,
            };
            mark_blind(&sess, blind_part);
        }
        if unknown {
            continue;
        }
        // An argument expression's type is captured (JLS 6.5.6.1, 15.12.2.2),
        // so a `List<? extends S>` argument gives an invariant variable
        // position a fresh capture, not `S`. A comparison of two methods'
        // parameter types (§18.5.4) reads declared types and captures none.
        // Each argument's capture is its own, so `m(list, list)` against
        // `<T> m(List<T>, List<T>)` gives `T` two equality bounds that
        // disagree (ADR-0541).
        let arg = if rel == Rel::Compatible {
            if java {
                capture_java_argument(ctx, *arg, param, k)
            } else {
                let site = CaptureSite::Argument(u16::try_from(k).unwrap_or(u16::MAX));
                capture_kotlin_argument(ctx, *arg, param, site)
            }
        } else {
            *arg
        };
        let arg = if outer_pcla_arg {
            vlie_inference_context::pcla::translate_type(ctx, &mut sess, arg)
        } else {
            arg
        };
        let arg = lift_function_arg(ctx, param, arg);
        let arg = suspend_converted(ctx, param, arg);
        sess.add_constraint(
            db,
            policy,
            Constraint {
                lhs: arg,
                rhs: param,
                rel,
                source: BoundSource::Argument(u16::try_from(k).unwrap_or(u16::MAX)),
            },
        );
    }

    vlie_inference_context::pcla::import_bounds(ctx, &mut sess, &ids, &p.recorded, None);
    // JLS §18.5.2.1 / javac `Infer.instantiateMethod`: incorporate argument
    // and declared-bound constraints before deciding whether to incorporate
    // exact check-phase instantiations and the return target. If unchecked
    // conversion was already required, the return target does not constrain
    // the invocation and the return type is erased after resolution.
    if vlie_inference_context::utils::is_java(ctx) {
        sess.incorporate(db, policy);
    }
    for &(i, t) in &p.exact {
        if matches!(t.kind(db), TypeKind::Error)
            || vlie_inference_context::utils::type_contains_any_postponed(ctx, t)
        {
            continue;
        }
        if let Some(&id) = ids.get(usize::from(i)) {
            let is_fresh_recursive = sess.var(id).is_some_and(|v| {
                v.capture.is_none()
                    && v.bounds.equal.is_empty()
                    && v.bounds.lower.is_empty()
                    && policy.fresh_type_variable(db, &sess, v) == Some(t)
            });
            if is_fresh_recursive {
                sess.fix(db, policy, id, t);
            } else {
                sess.push_bound(id, Bound::equal(t, BoundSource::Explicit));
            }
        }
    }
    if vlie_inference_context::utils::is_java(ctx) && !p.exact.is_empty() {
        sess.incorporate(db, policy);
    }

    // §18.5.2.1: the return type is compatible with the call's target. A
    // target with an unresolved part leaves the variables it would have
    // informed blind even when its constraint is left out, because a solve
    // retried without the target still lacks what the target would have said
    // (REQ-2415).
    // A Java invocation whose target is `void` is a lambda's expression body
    // for a `void` function type: a statement expression, whose value any
    // type may be, so the target bounds nothing (javac's
    // `ExpressionLambdaReturnContext.compatible` accepts any type against
    // `void`, JLS 15.27.3).
    let void_target = vlie_inference_context::utils::is_java(ctx)
        && p.return_target
            .is_some_and(|(_, t)| vlie_type_views::kotlin_view::is_unit(db, ctx.view, t));
    let mut target_irreducible = false;
    if let Some((ret, target)) = p.return_target.filter(|_| !void_target) {
        let ret = to_vars(ret);
        // UntilFirstLambda must meet the return type with the enclosing
        // builder's open target in the same component as ordinary arguments.
        // Its prior bounds can already determine a callback's input type.
        let pcla = matches!(kotlin_call_mode, Some(KotlinCallMode::PclaPostponedCall))
            || (p.mode == CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda)
                && p.call.is_some()
                && vlie_inference_context::utils::type_contains_any_postponed(ctx, target));
        let target = if pcla {
            vlie_inference_context::pcla::translate_type(ctx, &mut sess, target)
        } else {
            target
        };
        let unknown = matches!(target.kind(db), TypeKind::Error)
            || (!pcla && vlie_inference_context::utils::type_contains_any_postponed(ctx, target));
        if unknown || is_unresolved(target) {
            mark_blind(&sess, ret);
        }
        if use_target
            && !unknown
            && !(vlie_inference_context::utils::is_java(ctx) && sess.unchecked_conversion())
        {
            // Target-only unchecked conversion (e.g. `List<String> a = id(raw)`)
            // belongs to the enclosing assignment, not the invocation itself
            // (javac `Infer.generateReturnConstraints` uses a separate Warner).
            if vlie_inference_context::utils::is_java(ctx) {
                sess.track_unchecked = false;
            }
            let ret = if vlie_inference_context::utils::is_java(ctx) {
                match eager_return(ctx, policy, &mut sess, ret, target) {
                    Some(captured) => captured,
                    None => {
                        vlie_inference_constraints_java::capture_return_bound(db, &mut sess, ret)
                    }
                }
            } else {
                ret
            };
            target_irreducible = !sess.add_constraint(
                db,
                policy,
                Constraint {
                    lhs: ret,
                    rhs: target,
                    rel: Rel::Compatible,
                    source: BoundSource::ExpectedType,
                },
            );
        }
    }

    // JLS 18.2.5: a lambda or method reference whose function type throws a
    // type that mentions a variable gives that variable the `throws` bound,
    // and each checked exception it throws that no proper type in the clause
    // covers is a lower bound of every such type.
    if vlie_inference_context::utils::is_java(ctx) {
        let mut checker = vlie_type_relations::SubtypeChecker::new(db, ctx.view);
        for (k, param, thrown) in &p.exceptions.callbacks {
            let Some(function) = crate::functional_descriptors::function_type(*param, ctx) else {
                continue;
            };
            let clause: Vec<Type<'db>> = function.thrown.iter().map(|t| to_vars(*t)).collect();
            let (open, proper): (Vec<Type<'db>>, Vec<Type<'db>>) = clause
                .iter()
                .partition(|t| ids.iter().any(|id| sess.mentions(db, **t, *id)));
            if open.is_empty() {
                continue;
            }
            for e in &open {
                if let Some(id) = sess.var_of(db, *e) {
                    sess.mark_throws(id);
                }
            }
            for x in thrown {
                if proper.iter().any(|p| checker.is_subtype(*x, *p)) {
                    continue;
                }
                for e in &open {
                    sess.add_constraint(
                        db,
                        policy,
                        Constraint {
                            lhs: *x,
                            rhs: *e,
                            rel: Rel::Subtype,
                            source: BoundSource::Argument(*k),
                        },
                    );
                }
            }
        }
    }

    let substituted_return_type = return_type.map(&to_vars);
    if let Some(ret) = substituted_return_type {
        sess.set_return_type(ret);
    }
    for &index in postponed_outputs {
        if let Some(&id) = ids.get(usize::from(index)) {
            sess.mark_postponed_output(id);
        }
    }
    // Which variables each one's declared bounds mention (`R extends
    // Collection<V>`), read from the declaration as written.
    let depends_on: Vec<Vec<usize>> = p
        .declared_bounds
        .iter()
        .enumerate()
        .map(|(j, bounds)| {
            (0..ids.len())
                .filter(|&k| {
                    k != j
                        && bounds.iter().any(|b| {
                            b.mentions_type_param(
                                ctx.db,
                                p.owner,
                                u16::try_from(k).unwrap_or(u16::MAX),
                            )
                        })
                })
                .collect()
        })
        .collect();
    // The check phase orders its waiting arguments by what each variable's
    // bounds reach before any is resolved (JLS 18.5.2.2).
    let influence = if minimize == Minimize::ToCheck && vlie_inference_context::utils::is_java(ctx)
    {
        sess.incorporate(db, policy);
        let keys: Vec<(VarKey<'db>, InferVarId)> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| ((None, u16::try_from(i).unwrap_or(u16::MAX)), *id))
            .chain(joined_vars.iter().flat_map(|(call, vars)| {
                vars.iter()
                    .enumerate()
                    .map(|(i, id)| ((Some(*call), u16::try_from(i).unwrap_or(u16::MAX)), *id))
            }))
            .filter(|(_, id)| sess.var(*id).is_some())
            .collect();
        let vars: Vec<InferVarId> = keys.iter().map(|(_, id)| *id).collect();
        Influence {
            reach: sess.reach(db, &vars),
            keys: keys.into_iter().map(|(key, _)| key).collect(),
        }
    } else {
        Influence::default()
    };
    let effective_mode = match kotlin_call_mode {
        Some(KotlinCallMode::Full) => CompletionMode::Kotlin(KotlinCompletionMode::Full),
        Some(KotlinCallMode::Partial) => CompletionMode::Kotlin(KotlinCompletionMode::Partial),
        Some(KotlinCallMode::PclaPostponedCall) => {
            CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall)
        }
        Some(KotlinCallMode::AutoPartial) => {
            sess.incorporate(db, policy);
            let mode = match substituted_return_type {
                Some(ret) => compute_completion_mode(db, &sess, ret),
                None => KotlinCompletionMode::Full,
            };
            CompletionMode::Kotlin(mode)
        }
        None => p.mode,
    };
    // A relation between two open Kotlin variables is not information by
    // itself. Capture the evidence before Full completion can replace one
    // side of that relation with a declared-bound default.
    let mut kotlin_evidence = if !vlie_inference_context::utils::is_java(ctx)
        && (!joined.is_empty()
            || !p.recorded.is_empty()
            || sess.postponed_aliases().count() > ids.len())
    {
        sess.incorporate(db, policy);
        Some(kotlin_joint_evidence(ctx, &sess, &ids, &joined_vars))
    } else {
        None
    };
    let pcla_bounds = if !vlie_inference_context::utils::is_java(ctx)
        && (matches!(kotlin_call_mode, Some(KotlinCallMode::PclaPostponedCall))
            || (effective_mode == CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda)
                && sess.postponed_aliases().count() > ids.len()))
    {
        sess.incorporate(db, policy);
        vlie_inference_context::pcla::export_bounds(ctx, &sess)
    } else {
        Vec::new()
    };
    // A proper common type chosen for an informed variable can constrain
    // several nested variables at once. Preserve the pre-completion bounds
    // in that case, so evidence can be propagated without default fixations.
    let evidence_session = kotlin_evidence
        .as_ref()
        .filter(|_| !joined.is_empty())
        .and_then(|informed| {
            informed
                .iter()
                .any(|id| {
                    sess.var(*id).is_some_and(|var| {
                        var.bounds.all().any(|bound| {
                            sess.vars_in(db, bound.ty)
                                .iter()
                                .filter(|dependency| !informed.contains(dependency))
                                .count()
                                > 1
                        })
                    })
                })
                .then(|| sess.clone())
        });
    sess.solve(db, policy, effective_mode);
    if let (Some(evidence), Some(mut proof)) = (&mut kotlin_evidence, evidence_session) {
        extend_kotlin_joint_evidence(ctx, policy, &sess, &mut proof, &ids, &joined_vars, evidence);
    }
    let completed_partially = effective_mode.is_partial();
    // The only capture variables are those of the return type's capture
    // (JLS 18.5.2.1), so one that fails is the return type not fitting the
    // target: javac holds that capture fixed, and its failure is
    // `infer.no.conforming.instance.exists`.
    let target_irreducible = target_irreducible || sess.capture_failed;
    let nested_unchecked: Vec<vlie_hir_queries::ExprId<'db>> = nested_owners
        .iter()
        .filter(|&&(_, _, unchecked_before_propagation)| unchecked_before_propagation)
        .map(|&(_, call, _)| call)
        .collect();
    if sess.unsettled {
        return Solution {
            types: vec![None; ids.len()],
            informed: vec![false; ids.len()],
            inconsistent: false,
            violates_declared_bound: false,
            declared_bound_violations: Vec::new(),
            denotable: vec![true; ids.len()],
            mismatched_argument: None,
            unsettled: true,
            nested: Vec::new(),
            pcla_bounds: Vec::new(),
            pcla_substitutions: Vec::new(),
            inputs: vec![None; ids.len()],
            resolutions: vec![None; ids.len()],
            influence,
            target_irreducible,
            target_contradicted: false,
            completed_partially,
            unchecked_conversion: sess.unchecked_conversion(),
            nested_unchecked,
        };
    }
    let kept_captures = Kept {
        object: vlie_inference_context::utils::object_type(db, ctx.view),
        captures: &kept,
        expressions: !completed_partially,
        all: false,
    };
    let every_capture = Kept {
        object: vlie_inference_context::utils::object_type(db, ctx.view),
        captures: &[],
        expressions: true,
        all: true,
    };
    let with_captures = |id: &InferVarId| {
        sess.var(*id)
            .and_then(|v| v.instantiation)
            .map(|t| close(db, &sess, &every_capture, t, &mut Closing::default()))
            .filter(|t| !is_unresolved(*t) && sess.vars_in(db, *t).is_empty())
    };
    let mut types = Vec::with_capacity(ids.len());
    let mut informed = Vec::with_capacity(ids.len());
    let mut denotable = Vec::with_capacity(ids.len());
    for (j, id) in ids.iter().enumerate() {
        let var = sess.var(*id);
        denotable.push(
            var.and_then(|v| v.instantiation)
                .is_none_or(|t| is_denotable(db, &sess, t)),
        );
        // Pure declared bounds (`DeclaredBound`, including pure declared-bound
        // transitivity and inter-variable `T :> U` from `U : T`) say nothing
        // about this call; bounds from arguments, target, or incorporation
        // with call-site information (`Incorporated` /
        // `IncorporatedFromDeclaredBound`) inform the variable.
        informed.push(var.is_some_and(|v| {
            v.bounds.all().any(|b| {
                !matches!(b.ty.kind(db), TypeKind::Error)
                    && (matches!(
                        b.source,
                        BoundSource::Argument(_)
                            | BoundSource::ExpectedType
                            | BoundSource::Incorporated
                            | BoundSource::IncorporatedFromDeclaredBound
                    ) || (!vlie_inference_context::utils::is_java(ctx)
                        && b.source == BoundSource::DeclaredBound
                        && vlie_inference_constraints_kotlin::is_self_typed_bound(
                            db, ctx.view, b.ty,
                        )))
            })
        }));
        if let Some(evidence) = &kotlin_evidence {
            informed[j] = evidence.contains(id);
        }
        if !vlie_inference_context::utils::is_java(ctx)
            && var.and_then(|v| v.instantiation).is_some_and(|ty| {
                matches!(ty.kind(db), TypeKind::Captured { .. })
                    && vlie_inference_constraints_kotlin::is_self_typed_bound(db, ctx.view, ty)
            })
        {
            informed[j] = true;
        }
        // What a builder lambda's body recorded is exactly the information a
        // postponed argument could not give yet, so it lifts the blindness.
        let recorded = var.is_some_and(|v| v.bounds.all().any(|b| b.source.is_builder_body()));
        let close_kept = if vlie_inference_context::utils::is_java(ctx) {
            &kept_captures
        } else {
            &every_capture
        };
        types.push(
            var.and_then(|v| v.instantiation)
                .filter(|_| informed[j] || recorded || !blind[j])
                .map(|t| close(db, &sess, close_kept, t, &mut Closing::default()))
                .filter(|t| !matches!(t.kind(db), TypeKind::Error)),
        );
    }
    // A variable bounded in terms of another is informed only as far as that
    // other one is: `R <: Set<?>` beside `R <: Collection<V>` with nothing
    // saying what `V` is resolves `R` through `V`'s default, a guess, and a
    // caller that pushes `R` to a nested call as a proper target would then
    // solve that call from the guess instead of letting it join this
    // inference (JLS 18.5.2): eclipse-collections' `flatCollect(f,
    // UnifiedSet.newSet())` for a `Set<?>` took `UnifiedSet<Object>`.
    loop {
        let mut changed = false;
        for j in 0..ids.len() {
            if !informed[j] {
                continue;
            }
            if depends_on[j].iter().any(|&k| !informed[k]) {
                informed[j] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let nested = joined_vars
        .into_iter()
        .map(|(call, vars)| {
            (
                call,
                vars.iter()
                    .map(|id| {
                        if kotlin_evidence
                            .as_ref()
                            .is_some_and(|evidence| !evidence.contains(id))
                        {
                            None
                        } else {
                            with_captures(id)
                        }
                    })
                    .collect(),
            )
        })
        .collect();
    let inputs = ids
        .iter()
        .zip(&types)
        .map(|(id, closed)| closed.and(with_captures(id)))
        .collect();
    let resolutions = ids.iter().map(&with_captures).collect();
    let declared_bound_violations: Vec<usize> = ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| sess.declared_bound_violations.contains(id).then_some(i))
        .collect();
    let violates_declared_bound = !declared_bound_violations.is_empty()
        || sess
            .failure
            .is_some_and(|c| c.source.is_from_declared_bound());
    Solution {
        types,
        resolutions,
        inputs,
        informed,
        inconsistent: sess.inconsistent,
        violates_declared_bound,
        declared_bound_violations,
        denotable,
        mismatched_argument: match sess.stuck_failure {
            Some(BoundSource::Argument(k)) => Some(k),
            _ => None,
        },
        unsettled: false,
        nested,
        pcla_bounds,
        pcla_substitutions: vlie_inference_context::pcla::substitutions(
            ctx,
            &sess,
            kotlin_evidence.as_ref(),
        ),
        influence,
        target_irreducible,
        target_contradicted: false,
        completed_partially,
        unchecked_conversion: sess.unchecked_conversion(),
        nested_unchecked,
    }
}

/// The variables a solve gave each nested invocation it joined, by the
/// nested invocation.
pub type JoinedVars<'db> = Vec<(vlie_hir_queries::ExprId<'db>, Vec<InferVarId>)>;

/// The enclosing bound set and bookkeeping that a nested argument joins.
struct JoinState<'a, 'db> {
    sess: &'a mut InferenceSession<'db>,
    joined_vars: &'a mut JoinedVars<'db>,
    nested_owners: &'a mut Vec<(u32, vlie_hir_queries::ExprId<'db>, bool)>,
    minimize: Minimize,
    deferred: &'a mut Vec<InferVarId>,
}

/// Variables whose joint bounds are grounded in actual call evidence before
/// completion fixes upper-bound-only variables. An equality or subtype edge
/// between two uninformed variables cannot make either one informed. A
/// declared bound is no evidence of its own, and one that names another
/// variable, as `S : T?` does, passes on the evidence of either side.
pub fn kotlin_joint_evidence<'db>(
    ctx: &InferenceContext<'db>,
    session: &InferenceSession<'db>,
    roots: &[InferVarId],
    joined: &JoinedVars<'db>,
) -> rustc_hash::FxHashSet<InferVarId> {
    let db = ctx.db;
    let variables: Vec<_> = session.vars().iter().map(|var| var.id).collect();
    let mut informed = rustc_hash::FxHashSet::default();
    // An enclosing call can give a nested argument a proper upper bound
    // through its own declared constraint. A direct lower or equality
    // relation to a nested variable makes the nontrivial upper bound an
    // expected-type contribution for that variable. A plain Any? bound,
    // an unrelated variable, or a contravariant argument supplies none.
    let nested: rustc_hash::FxHashSet<_> = joined
        .iter()
        .flat_map(|(_, vars)| vars.iter().copied())
        .collect();
    for &id in roots {
        let Some(var) = session.var(id) else {
            continue;
        };
        let bounded = var.bounds.upper.iter().any(|bound| {
            bound.source == BoundSource::DeclaredBound
                && session.is_ground(db, bound.ty)
                && !contains_unresolved_type(db, bound.ty)
                && !(bound.ty.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                    && bound.ty.nullability(db) == vlie_type_model::Nullability::Nullable)
        });
        if bounded
            && var
                .bounds
                .lower
                .iter()
                .chain(&var.bounds.equal)
                .any(|bound| {
                    bound.source != BoundSource::DeclaredBound
                        && session
                            .var_of(db, bound.ty)
                            .is_some_and(|other| nested.contains(&other))
                })
        {
            informed.insert(id);
        }
    }
    loop {
        let before = informed.len();
        for &id in &variables {
            let Some(var) = session.var(id) else {
                continue;
            };
            for bound in var.bounds.all() {
                let dependencies = session.vars_in(db, bound.ty);
                if bound.source == BoundSource::DeclaredBound
                    && dependencies.is_empty()
                    && vlie_inference_constraints_kotlin::is_self_typed_bound(
                        db, ctx.view, bound.ty,
                    )
                {
                    informed.insert(id);
                    continue;
                }
                if (bound.source == BoundSource::DeclaredBound && dependencies.is_empty())
                    || contains_unresolved_type(db, bound.ty)
                    || (dependencies.is_empty()
                        && vlie_inference_context::utils::type_contains_any_postponed(
                            ctx, bound.ty,
                        ))
                {
                    continue;
                }
                let mut missing = dependencies
                    .iter()
                    .copied()
                    .filter(|v| !informed.contains(v));
                match (missing.next(), missing.next()) {
                    (None, _) => {
                        informed.insert(id);
                    }
                    (Some(dependency), None) if informed.contains(&id) => {
                        // A compound relational bound transfers call evidence
                        // to its remaining dependency once all others are informed.
                        informed.insert(dependency);
                    }
                    _ => {}
                }
            }
        }
        if informed.len() == before {
            return informed;
        }
    }
}

/// Replay independently supported fixations through the original constraints.
/// In particular, two lower bounds `Pair<K, V>` and `Pair<A, B>` for an
/// enclosing vararg element variable can inform both `A` and `B` when the
/// chosen common type is `Pair<K, V>`. A default such as `Any?` cannot do so.
pub fn extend_kotlin_joint_evidence<'db>(
    ctx: &InferenceContext<'db>,
    policy: &dyn InferencePolicy<'db>,
    solved: &InferenceSession<'db>,
    proof: &mut InferenceSession<'db>,
    roots: &[InferVarId],
    joined: &JoinedVars<'db>,
    informed: &mut rustc_hash::FxHashSet<InferVarId>,
) {
    let db = ctx.db;
    loop {
        let mut candidates: Vec<_> = informed.iter().copied().collect();
        candidates.sort_unstable();
        let mut changed = false;
        for id in candidates {
            let Some(var) = proof.var(id).filter(|var| var.instantiation.is_none()) else {
                continue;
            };
            let Some(ty) = solved.var(id).and_then(|var| var.instantiation) else {
                continue;
            };
            let ty = solved.substitute(db, ty);
            if contains_unresolved_type(db, ty) || !proof.vars_in(db, ty).is_empty() {
                continue;
            }
            // Require a proper call-site bound supporting the chosen type.
            // This excludes fixations obtained only by defaulting another
            // variable, even when the completed session has a concrete type.
            let supported = var
                .bounds
                .equal
                .iter()
                .chain(&var.bounds.lower)
                .any(|bound| bound.source != BoundSource::DeclaredBound && bound.ty == ty);
            if supported {
                proof.fix(db, policy, id, ty);
                changed = true;
            }
        }
        if !changed {
            break;
        }
        informed.extend(kotlin_joint_evidence(ctx, proof, roots, joined));
    }
}

/// Join argument.
fn join_argument<'db>(
    ctx: &InferenceContext<'db>,
    policy: &dyn InferencePolicy<'db>,
    state: JoinState<'_, 'db>,
    j: &Joined<'db>,
    param: Type<'db>,
    to_vars: &dyn Fn(Type<'db>) -> Type<'db>,
    source: BoundSource,
) {
    let JoinState {
        sess,
        joined_vars,
        nested_owners,
        minimize,
        deferred,
    } = state;
    let db = ctx.db;
    let meet = |sess: &mut InferenceSession<'db>, lhs: Type<'db>, rhs: Type<'db>| {
        sess.add_constraint(
            db,
            policy,
            Constraint {
                lhs,
                rhs,
                rel: Rel::Compatible,
                source,
            },
        );
    };
    match &j.kind {
        JoinedKind::Call(call) => {
            let ret = join_call(
                ctx,
                policy,
                JoinState {
                    sess,
                    joined_vars,
                    nested_owners,
                    minimize,
                    deferred,
                },
                call,
                source,
            );
            meet(sess, ret, to_vars(param));
        }
        JoinedKind::Branches(branches) => {
            let target = to_vars(param);
            for branch in branches {
                let lhs = match &branch.value {
                    LambdaResult::Call(call) => join_call(
                        ctx,
                        policy,
                        JoinState {
                            sess,
                            joined_vars,
                            nested_owners,
                            minimize,
                            deferred,
                        },
                        call,
                        source,
                    ),
                    LambdaResult::Type(t) => *t,
                    LambdaResult::Branches(_) => continue,
                };
                let rhs = if branch.nullable_target {
                    target.or_null(db)
                } else {
                    target
                };
                meet(sess, lhs, rhs);
            }
        }
        JoinedKind::Lambda(lambda) => {
            let java = vlie_inference_context::utils::is_java(ctx);
            let (target, inferred) = match &lambda.params {
                Some(declared) if java => {
                    crate::functional_descriptors::explicit_lambda_target(ctx, param, declared)
                }
                _ => (param, None),
            };
            let (params, ret) = match target.kind(db) {
                TypeKind::Function { params, ret, .. } if !java => (params.to_vec(), *ret),
                _ => {
                    match vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                        target, ctx,
                    ) {
                        Some(signature) => signature,
                        None => return,
                    }
                }
            };
            let ret = to_vars(ret);
            let mut constraints = Vec::new();
            if let Some(inferred) = inferred {
                constraints.push(Constraint {
                    lhs: to_vars(inferred),
                    rhs: to_vars(param),
                    rel: Rel::Subtype,
                    source,
                });
            }
            if let Some(declared) = &lambda.params {
                if declared.len() != params.len() {
                    return;
                }
                for (declared, own) in declared.iter().zip(&params) {
                    if if java {
                        declared.has_error(ctx.db)
                    } else {
                        contains_unresolved_type(ctx.db, *declared)
                    } {
                        continue;
                    }
                    constraints.push(if java {
                        Constraint {
                            lhs: declared.with_nullability_stripped(db),
                            rhs: to_vars(*own),
                            rel: Rel::Equal,
                            source,
                        }
                    } else {
                        Constraint {
                            lhs: to_vars(*own),
                            rhs: *declared,
                            rel: Rel::Subtype,
                            source,
                        }
                    });
                }
            }
            if !vlie_type_views::kotlin_view::is_unit(db, ctx.view, ret) {
                for result in &lambda.results {
                    if let LambdaResult::Branches(branches) = result {
                        for branch in branches {
                            let lhs = match &branch.value {
                                LambdaResult::Call(call) => join_call(
                                    ctx,
                                    policy,
                                    JoinState {
                                        sess,
                                        joined_vars,
                                        nested_owners,
                                        minimize,
                                        deferred,
                                    },
                                    call,
                                    source,
                                ),
                                LambdaResult::Type(t) => *t,
                                LambdaResult::Branches(_) => continue,
                            };
                            let rhs = if branch.nullable_target {
                                ret.or_null(db)
                            } else {
                                ret
                            };
                            constraints.push(compatible(lhs, rhs, source));
                        }
                        continue;
                    }
                    let lhs = match result {
                        // A generic call among the results whose return
                        // variable JLS 18.5.2.1 resolves first meets the
                        // result with its instantiation's capture, as an
                        // argument does (javac's `shouldPropagate`).
                        LambdaResult::Call(call) => {
                            let joined = join_call(
                                ctx,
                                policy,
                                JoinState {
                                    sess,
                                    joined_vars,
                                    nested_owners,
                                    minimize,
                                    deferred,
                                },
                                call,
                                source,
                            );
                            if vlie_inference_context::utils::is_java(ctx)
                                && let Some(eager) = eager_return(ctx, policy, sess, joined, ret)
                            {
                                eager
                            } else {
                                joined
                            }
                        }
                        LambdaResult::Type(t) => {
                            if java {
                                let site = argument_capture_site(source);
                                vlie_inference_context::utils::capture_java_type(
                                    ctx,
                                    t.capture_upper_bound(db),
                                    site,
                                )
                            } else {
                                *t
                            }
                        }
                        LambdaResult::Branches(_) => continue,
                    };
                    constraints.push(compatible(lhs, ret, source));
                }
            }
            if lambda.params.is_some() || !java {
                for c in constraints {
                    sess.add_constraint(db, policy, c);
                }
                return;
            }
            let inputs: Vec<InferVarId> = params
                .iter()
                .flat_map(|p| sess.vars_in(db, to_vars(*p)))
                .collect();
            let outputs = sess.vars_in(db, ret);
            // While inputs are pending, a result call's variables occur
            // only in the deferred constraints. Keep them through minimization
            // so that releasing the callback can still constrain its output.
            for constraint in &constraints {
                deferred.extend(sess.vars_in(db, constraint.lhs));
            }
            deferred.extend(inputs.iter().chain(&outputs));
            sess.add_stuck(db, policy, inputs, outputs, constraints);
        }
        JoinedKind::MethodRef(method) => {
            let Some((sam_params, sam_ret)) =
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                    param, ctx,
                )
            else {
                return;
            };
            let (params, actuals, ret, vars) = match method {
                JoinedReference::Generic(method) => {
                    let vars = fresh_vars(
                        ctx,
                        policy,
                        sess,
                        method.owner,
                        &method.declared_bounds,
                        &[],
                        None,
                    );
                    let to_ref_vars = |t| {
                        vlie_inference_context::utils::substitute_type_params(
                            ctx,
                            method.owner,
                            t,
                            &vars,
                        )
                    };
                    let params = method.params.iter().copied().map(to_ref_vars).collect();
                    let ret = to_ref_vars(method.ret);
                    (params, method.actuals(&sam_params), ret, vars)
                }
                JoinedReference::Signature { params, ret } => {
                    (params.to_vec(), sam_params.as_slice(), *ret, Vec::new())
                }
            };
            // An inexact reference is stuck on the function type's
            // parameters (JLS 18.5.2.2): javac resolves them first and
            // searches the reference's method with their instantiations, so
            // `call(S::gen)` for `<T, R> R call(Function<T, R>)` and `<X>
            // List<X> gen(String)` resolves `T` to `Object`, which `gen`
            // doesn't take.
            // In particular, Integer -> long is checked after the input
            // becomes proper, so reduction checks unboxing and widening
            // instead of bounding an inference variable by Long (JLS 18.2.2).
            let mut constraints: Vec<Constraint<'db>> = params
                .into_iter()
                .zip(actuals)
                .map(|(declared, actual)| compatible(to_vars(*actual), declared, source))
                .collect();
            let sam_ret = to_vars(sam_ret);
            let mut outputs = sess.vars_in(db, sam_ret);
            if !vlie_type_views::kotlin_view::is_unit(db, ctx.view, sam_ret) {
                let ret = match (method, source) {
                    (JoinedReference::Signature { .. }, BoundSource::Argument(k)) => {
                        captured_reference_result(ctx, ret, sam_ret, k)
                    }
                    _ => {
                        let site = argument_capture_site(source);
                        capture_propagated_return(ctx, sess, ret, site)
                    }
                };
                outputs.extend(sess.vars_in(db, ret));
                constraints.push(compatible(ret, sam_ret, source));
            }
            outputs.extend(vars.iter().filter_map(|v| sess.var_of(db, *v)));
            let inputs: Vec<InferVarId> = sam_params
                .iter()
                .flat_map(|p| sess.vars_in(db, to_vars(*p)))
                .collect();
            deferred.extend(inputs.iter().chain(&outputs));
            sess.add_stuck(db, policy, inputs, outputs, constraints);
        }
    }
}

/// Capture a Kotlin argument or extension receiver's top-level projections
/// (`*`, `out`, `in`) into fresh [`TypeKind::Captured`] variables at `site` so
/// the constraint solver can relate and approximate them as K2 does.
pub fn capture_kotlin_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: Type<'db>,
    param: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    if arg == param {
        return arg;
    }
    vlie_inference_context::utils::capture_kotlin_type(ctx, arg, site)
}

/// Capture a Java argument for a compatibility constraint, including the
/// return type of an exact method reference, the one argument met by a
/// function type (JLS 18.2.1): `handler::apply` returning `Future<?>` meets
/// `Function<T, Future<α>>` with `capture(Future<?>)`.
pub fn capture_java_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: Type<'db>,
    param: Type<'db>,
    index: usize,
) -> Type<'db> {
    let db = ctx.db;
    let arg =
        vlie_inference_receiver_lookup::overload_inputs::captured_argument(ctx, arg, param, index);
    match (arg.kind(db), param.kind(db)) {
        (
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            },
            TypeKind::Function { ret: param_ret, .. },
        ) if !vlie_type_views::kotlin_view::is_unit(db, ctx.view, *param_ret) => {
            let index = u16::try_from(index).unwrap_or(u16::MAX);
            let captured_ret = captured_reference_result(ctx, *ret, *param_ret, index);
            if captured_ret == *ret {
                arg
            } else {
                Type::new(
                    db,
                    TypeKind::Function {
                        receiver: *receiver,
                        params: params.clone(),
                        ret: captured_ret,
                        suspend: *suspend,
                    },
                    arg.nullability(db),
                )
            }
        }
        _ => arg,
    }
}

/// The return type `ret` of the method reference that is the argument at
/// `index`, captured before it meets the function type's result `result`
/// (JLS 18.2.1). Below Java 26 javac leaves it uncaptured, where a
/// wildcard-parameterized one makes the variable it bounds resolve before
/// the invocation's target is read (JLS 18.5.2.1), so there the capture's
/// site keeps that it stands for a wildcard.
pub fn captured_reference_result<'db>(
    ctx: &InferenceContext<'db>,
    ret: Type<'db>,
    result: Type<'db>,
    index: u16,
) -> Type<'db> {
    if !vlie_inference_context::utils::is_java(ctx) || ret == result {
        return ret;
    }
    let versions = vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db));
    let site = if versions.java < vlie_core::JavaVersion::V26 {
        CaptureSite::MethodReference(index)
    } else {
        CaptureSite::Argument(index)
    };
    vlie_inference_context::utils::capture_java_type(ctx, ret.capture_upper_bound(ctx.db), site)
}

/// The capture conversion site associated with an invocation's argument.
pub fn argument_capture_site(source: BoundSource) -> CaptureSite {
    match source {
        BoundSource::Argument(k) => CaptureSite::Argument(k),
        _ => CaptureSite::Argument(u16::MAX),
    }
}

/// `‹lhs → rhs›` (JLS 18.2.2), attributed to `source`.
pub fn compatible<'db>(lhs: Type<'db>, rhs: Type<'db>, source: BoundSource) -> Constraint<'db> {
    Constraint {
        lhs,
        rhs,
        rel: Rel::Compatible,
        source,
    }
}
