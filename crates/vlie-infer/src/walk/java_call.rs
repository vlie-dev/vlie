// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java method invocation typing in the order JLS 15.12.2 and 18.5 give
//! (SPC-0580, "Applicability of a candidate" and "Postponed atoms and nested
//! poly expressions"; ADR-0707).
//!
//! Before a method is chosen, each argument is typed by its form alone: a
//! standalone expression gets its type, an explicitly typed lambda is
//! attributed with its declared parameters, a nested generic invocation or
//! diamond keeps its inference open for the enclosing call, and an
//! implicitly typed lambda or a method reference waits, with no target
//! guessed from any candidate. Overload selection then checks each candidate
//! against those forms in a bound set of its own (`overload::is_applicable`).
//! The chosen method's check phase attributes what waited, in the order its
//! input and output variables give, each lambda once, against the function
//! type its parameter has when those inputs are resolved.

use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::{Expected, InferenceContext};
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, OwnTypeParams, TypeArgFit};
use super::drive::{PostStep, Step, push_post, sched_child_with_expected};
use super::solve::{Joined, JoinedKind, JoinedLambda, JoinedReference, LambdaResult, NestedCall};

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
pub(super) fn schedule_call<'db>(
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    outer: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
) {
    crate::counters::record_call_site();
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

/// Closes any poly argument (generic invocation, diamond creation, or
/// conditional/switch holding one) passed to a signature-polymorphic
/// invocation against `java.lang.Object` so its inference finishes and
/// records its resolved type instead of staying open as `Error` (JLS 15.12.3).
pub(super) fn check_polymorphic_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    args: &[ExprId<'db>],
) {
    let object = super::entry::object_type(ctx.db, ctx.view);
    for &arg in args {
        let leaves = split_leaves(ctx, arg);
        let split = leaves.len() > 1 || leaves.first() != Some(&arg);
        for leaf in leaves {
            if is_poly(ctx, leaf) {
                super::call::retype_and_record_poly_argument(ctx, leaf, object);
            }
        }
        if split && super::overload::met_by_form(ctx, arg) && !object.has_error(ctx.db) {
            ctx.in_progress.record_expr(arg, InferTy::Resolved(object));
        }
    }
}

/// Only an Object result takes the descriptor its context supplies (JLS
/// 15.12.3): `void` in an expression statement, the erasure of the type of
/// a cast whose operand the call is, and `Object` anywhere else, an
/// assignment or `return` included.
pub(super) fn polymorphic_result<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    declared: InferTy<'db>,
) -> InferTy<'db> {
    let InferTy::Resolved(ty) = &declared else {
        return declared;
    };
    if !ty.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject) {
        return declared;
    }
    if ctx.bwsm.body.statement_exprs.contains(&call) {
        return InferTy::Resolved(ctx.unit_type());
    }
    match ctx.polymorphic_cast_targets.get(&call) {
        Some(&target) => InferTy::Resolved(super::overload::erasure(ctx, target)),
        None => declared,
    }
}

/// The arguments of a Java invocation of a generic method as its inference
/// meets them (JLS 18.5.1, 18.5.2): one pair per argument, or per result of
/// a conditional or `switch` argument whose results meet the parameter one
/// by one (JLS 18.2.1), in argument order, so each pair knows the
/// expression it stands for.
struct Arguments<'db> {
    /// Each pair's formal parameter, in the callee's placeholders.
    formals: Vec<Type<'db>>,
    /// The `(parameter, argument)` pairs the solve reads. A pair whose
    /// argument isn't attributed yet carries `Error`, and one whose formal is
    /// a bare type variable of the callee carries nothing at all, `Error` on
    /// both sides, until the variable is resolved (JLS 18.5.2.2).
    pairs: Vec<(Type<'db>, Type<'db>)>,
    /// The expression each pair stands for.
    exprs: Vec<ExprId<'db>>,
    /// The index of the argument each pair belongs to.
    positions: Vec<usize>,
    /// The pairs whose expression adds more than its type: a nested
    /// invocation's open context, an attributed lambda, or an attributed
    /// method reference.
    joined: Vec<Joined<'db>>,
    /// The callee's variables resolved before an argument that waited on
    /// them was attributed, each with its instantiation.
    exact: Vec<(u16, Type<'db>)>,
    /// The implicitly typed lambdas and inexact method references not
    /// attributed yet, each with its pair.
    pending: Vec<(usize, ExprId<'db>)>,
}

impl<'db> Arguments<'db> {
    /// The arguments `args`, of types `arg_types`, of an invocation of a
    /// method whose type parameters `owner` owns and whose formal parameters
    /// are `params`, variable arity when `varargs`.
    fn of(
        ctx: &InferenceContext<'db>,
        owner: TypeId<'db>,
        params: &[Type<'db>],
        varargs: bool,
        args: &[ExprId<'db>],
        arg_types: &[Type<'db>],
    ) -> Self {
        let db = ctx.db;
        let mut out = Arguments {
            formals: Vec::new(),
            pairs: Vec::new(),
            exprs: Vec::new(),
            positions: Vec::new(),
            joined: Vec::new(),
            exact: Vec::new(),
            pending: Vec::new(),
        };
        let error = Type::new_error(db);
        for (k, (&arg, &arg_ty)) in args.iter().zip(arg_types).enumerate() {
            let Some(formal) = formal_at(ctx, params, varargs, args.len(), k, arg_ty) else {
                continue;
            };
            let bare =
                matches!(formal.kind(db), TypeKind::TypeParam { owner: o, .. } if *o == owner);
            for leaf in split_leaves(ctx, arg) {
                let at = out.pairs.len();
                out.formals.push(formal);
                out.exprs.push(leaf);
                out.positions.push(k);
                let standalone = if leaf == arg {
                    arg_ty
                } else {
                    super::overload::arg_type(ctx, &ctx.expr_ty(leaf))
                };
                if let Some(call) = ctx.nested_calls.get(&leaf)
                    && !formal.has_error(ctx.db)
                    && !super::solve::resolves_eagerly(ctx, call, formal)
                {
                    out.joined.push(Joined {
                        pair: at,
                        kind: JoinedKind::Call(Box::new(call.clone())),
                    });
                    out.pairs.push((formal, standalone));
                    continue;
                }
                let pair = match &ctx.bwsm.body.exprs[leaf] {
                    // An explicitly typed lambda was attributed with its
                    // declared parameters before selection; its results
                    // meet the function type's result (JLS 18.2.1).
                    Expr::Lambda { .. }
                        if !super::func::lambda_is_implicitly_typed(ctx, leaf)
                            || lambda_takes_no_parameters(ctx, leaf) =>
                    {
                        match super::overload::explicit_lambda(ctx, leaf).filter(|_| !bare) {
                            Some(lambda) => {
                                out.joined.push(Joined {
                                    pair: at,
                                    kind: JoinedKind::Lambda(lambda),
                                });
                                (formal, error)
                            }
                            None => (error, error),
                        }
                    }
                    Expr::Lambda { .. } => {
                        out.pending.push((at, leaf));
                        if bare {
                            (error, error)
                        } else {
                            (formal, error)
                        }
                    }
                    // An exact reference's own parameter and result types
                    // meet the function type's whatever its target (JLS
                    // 15.13.1, 18.2.1).
                    Expr::MethodRef { .. } => {
                        match super::func::exact_method_ref_function_type(ctx, leaf)
                            .filter(|_| !bare)
                        {
                            Some(own) => (formal, own),
                            None => {
                                out.pending.push((at, leaf));
                                if bare {
                                    (error, error)
                                } else {
                                    (formal, error)
                                }
                            }
                        }
                    }
                    _ => (formal, standalone),
                };
                out.pairs.push(pair);
            }
        }
        out
    }

    /// The index of the argument the pair `pair` belongs to, for a report
    /// that names the argument.
    fn argument_of_pair(&self, pair: usize) -> Option<usize> {
        self.positions.get(pair).copied()
    }

    /// Whether every pair that stands for its argument's type alone has a
    /// known one: a contradiction found with one unknown could be about
    /// what that argument would have said (invariant 1). A formal parameter
    /// with an error type only disqualifies the call when it mentions a type
    /// parameter of `owner` (so inference for `owner` depends on that formal);
    /// unrelated erroneous formals leave the remaining pairs judgeable.
    fn standalone_known(&self, ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
        self.pairs.iter().enumerate().all(|(k, (param, arg))| {
            if let Some(formal) = self.formals.get(k)
                && formal.has_error(ctx.db)
            {
                return !formal.mentions_type_param_of(ctx.db, owner);
            }
            self.joined.iter().any(|j| j.pair == k)
                || self.pending.iter().any(|(p, _)| *p == k)
                || matches!(param.kind(ctx.db), TypeKind::Error)
                || (!arg.has_error(ctx.db) && !super::call::type_contains_any_postponed(ctx, *arg))
        })
    }
}

/// Whether the lambda `lambda` declares no parameters, which makes it
/// explicitly typed (JLS 15.27.1).
fn lambda_takes_no_parameters<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    matches!(&ctx.bwsm.body.exprs[lambda], Expr::Lambda { params, .. } if params.is_empty())
}

/// The formal parameter the argument at `index` of `count` meets, `arg_ty`
/// its type: past a variable-arity method's fixed parameters the element
/// type, unless a lone argument there is already an array, which is the
/// array passed whole (JLS 15.12.2.4, 15.12.4.2).
fn formal_at<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    varargs: bool,
    count: usize,
    index: usize,
    arg_ty: Type<'db>,
) -> Option<Type<'db>> {
    let db = ctx.db;
    if !varargs {
        return params.get(index).copied();
    }
    let fixed = params.len().checked_sub(1)?;
    if index < fixed {
        return params.get(index).copied();
    }
    let last = *params.last()?;
    if count == params.len() && super::solve::single_vararg_binds_array(db, arg_ty, last) {
        return Some(last);
    }
    match last.kind(db) {
        TypeKind::Array(element) => Some(*element),
        _ => Some(last),
    }
}

/// The expressions the argument `arg` meets its parameter through: each
/// result of a conditional or `switch` argument that holds a lambda, a
/// method reference or a generic invocation, or of a reference conditional
/// (JLS 15.25.3, 18.2.1); `arg` itself otherwise.
fn split_leaves<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> Vec<ExprId<'db>> {
    let splits = match &ctx.bwsm.body.exprs[arg] {
        Expr::If { .. } => {
            super::overload::met_by_form(ctx, arg)
                || super::call::conditional_operand_types(ctx, arg).is_some()
        }
        Expr::Match {
            is_expression: true,
            ..
        } => super::overload::met_by_form(ctx, arg),
        _ => false,
    };
    if splits {
        super::overload::result_leaves(ctx, arg)
    } else {
        vec![arg]
    }
}

/// One step down the joined arguments of an invocation to a nested
/// invocation that joined it: the index of a joined argument, and, when that
/// argument is an attributed lambda, the index of the result that is the
/// invocation.
#[derive(Copy, Clone, Debug)]
struct Hop {
    joined: usize,
    result: Option<usize>,
}

/// One argument waiting in the check phase, where it sits: the hops from the
/// invocation down to the nested invocation it is an argument of, then its
/// pair there.
struct Waiting<'db> {
    path: Vec<Hop>,
    pair: usize,
    arg: ExprId<'db>,
}

/// The variables and formal of the invocation a [`Waiting`] argument
/// belongs to; `call` is the nested invocation, `None` for the one checked.
struct Owner<'db> {
    call: Option<ExprId<'db>>,
    owner: TypeId<'db>,
    count: usize,
    formal: Type<'db>,
    solved: Vec<Option<Type<'db>>>,
    /// The variables' instantiations whether or not anything informed them.
    resolved: Vec<Option<Type<'db>>>,
}

/// The check phase of a Java invocation of a generic method (JLS 18.5.2):
/// each implicitly typed lambda and inexact method reference among its
/// arguments, and among those of every nested invocation whose context
/// joined it, an argument's or a joined lambda's result, is attributed once
/// its input variables are resolved, in the order the input and output
/// variables of the whole inference context give (JLS 18.5.2.2): of those
/// whose inputs are resolved, one whose inputs reach no other waiting
/// argument's outputs through the bounds goes first, and in a cycle the
/// first goes. Its inputs keep the instantiation it was attributed with, and
/// its results join the bound set. `problem` builds the invocation's own
/// problem in full mode from its pairs and fixed variables, its target
/// included.
fn attribute_in_order<'db>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    count: usize,
    arguments: &mut Arguments<'db>,
    problem: &dyn Fn(&Arguments<'db>) -> super::solve::Problem<'db>,
) {
    let db = ctx.db;
    // Each argument is attributed once, whatever its attribution added.
    let mut handled: rustc_hash::FxHashSet<ExprId<'db>> = rustc_hash::FxHashSet::default();
    loop {
        let waiting: Vec<Waiting<'db>> = waiting_arguments(arguments)
            .into_iter()
            .filter(|w| !handled.contains(&w.arg))
            .collect();
        if waiting.is_empty() {
            return;
        }
        // Each argument is speculative work a newer revision makes moot.
        db.unwind_if_revision_cancelled();
        let sol = super::solve::solve_joint(
            ctx,
            &problem(arguments),
            &arguments.joined,
            super::solve::Retry::Never,
        );
        if sol.unsettled {
            return;
        }
        if !sol.nested_unchecked.is_empty()
            && complete_unchecked_nested_calls(ctx, arguments, &sol.nested_unchecked)
        {
            continue;
        }
        let owners: Vec<Owner<'db>> = waiting
            .iter()
            .map(|w| owner_of(db, arguments, w, owner, count, &sol))
            .collect();
        let inputs: Vec<Vec<u16>> = owners
            .iter()
            .map(|o| variables_in(ctx, o.owner, o.count, o.formal, true))
            .collect();
        let outputs: Vec<Vec<u16>> = owners
            .iter()
            .map(|o| variables_in(ctx, o.owner, o.count, o.formal, false))
            .collect();
        let ready: Vec<usize> = (0..waiting.len())
            .filter(|&i| {
                inputs[i].iter().all(|&v| {
                    owners[i]
                        .solved
                        .get(usize::from(v))
                        .copied()
                        .flatten()
                        .is_some()
                })
            })
            .collect();
        let decided: Vec<bool> = (0..waiting.len())
            .map(|i| {
                (0..waiting.len()).any(|j| {
                    j != i
                        && inputs[i].iter().any(|&input| {
                            outputs[j].iter().any(|&output| {
                                sol.influence
                                    .reaches((owners[i].call, input), (owners[j].call, output))
                            })
                        })
                })
            })
            .collect();
        // In a cycle, where each waiting argument's inputs reach another's
        // outputs, the first goes, its inputs resolved whatever informed them
        // (JLS 18.5.2.2), as javac picks the first of a strongly connected
        // component. Outside a cycle, return when an input variable is blind
        // rather than substituting its default resolution from `o.resolved`
        // (which would turn an unresolved argument's variable into `Object`
        // and cause cascading member-not-found errors).
        let self_cyclic = |i: usize| {
            inputs[i].iter().any(|&input| {
                outputs[i].iter().any(|&output| {
                    sol.influence
                        .reaches((owners[i].call, input), (owners[i].call, output))
                })
            })
        };
        let cycle = decided.iter().all(|&d| d);
        let (next, use_resolved) = if cycle {
            (0, true)
        } else if let Some(&next) = ready
            .iter()
            .find(|&&i| inputs[i].is_empty() && !decided[i])
            .or_else(|| ready.iter().find(|&&i| !decided[i]))
            .or_else(|| ready.first())
        {
            (next, false)
        } else if let Some(next) = (0..waiting.len()).find(|&i| !decided[i] && self_cyclic(i))
            && arguments.standalone_known(ctx, owners[next].owner)
        {
            (next, true)
        } else {
            return;
        };
        let w = &waiting[next];
        let o = &owners[next];
        if use_resolved
            && !inputs[next]
                .iter()
                .all(|&v| o.resolved.get(usize::from(v)).copied().flatten().is_some())
        {
            return;
        }
        let instantiation = if use_resolved { &o.resolved } else { &o.solved };
        let subst: Vec<Type<'db>> = (0..o.count)
            .map(|i| {
                let index = u16::try_from(i).unwrap_or(u16::MAX);
                match instantiation.get(i).copied().flatten() {
                    Some(t) if inputs[next].contains(&index) => t,
                    _ => placeholder(db, o.owner, index),
                }
            })
            .collect();
        let target = super::call::substitute_type_params(ctx, o.owner, o.formal, &subst);
        let open = target.mentions_type_param_of(db, o.owner);
        let fixed: Vec<(u16, Type<'db>)> = inputs[next]
            .iter()
            .filter_map(|&v| Some((v, instantiation.get(usize::from(v)).copied().flatten()?)))
            .collect();
        let added = attribute_waiting(ctx, w.arg, target, open, o.owner);
        let (path, pair, arg) = (w.path.clone(), w.pair, w.arg);
        handled.insert(arg);
        apply_attribution(arguments, &path, pair, arg, added, fixed);
    }
}

/// What attributing one waiting argument adds to its invocation's bound
/// set.
enum Added<'db> {
    /// Its joined form: an attributed lambda or a method reference whose
    /// compatibility constraints join the invocation's.
    Joined(JoinedKind<'db>),
    /// Its type, which meets the parameter as an argument's does.
    Type(Type<'db>),
    /// Nothing: it couldn't be attributed against its function type.
    Nothing,
}

/// Attributes the waiting argument `arg` against `target`, its formal with
/// its input variables resolved; `open` when `target`'s result still names
/// the callee's variables, which `owner` owns.
fn attribute_waiting<'db>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
    target: Type<'db>,
    open: bool,
    owner: TypeId<'db>,
) -> Added<'db> {
    match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda { body, .. } => {
            let body = *body;
            if !super::func::attribute_java_lambda_once(ctx, arg, target, open) {
                return Added::Nothing;
            }
            Added::Joined(JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: super::overload::lambda_results(ctx, body).unwrap_or_default(),
            }))
        }
        Expr::MethodRef { .. } => {
            let ty = type_method_ref(ctx, arg, target);
            if let Some(created) = raw_generic_constructor_reference(ctx, arg, target) {
                return Added::Joined(JoinedKind::Lambda(JoinedLambda {
                    params: None,
                    results: vec![super::solve::LambdaResult::Call(Box::new(created))],
                }));
            }
            if let Some(method) = ctx.nested_method_refs.get(&arg) {
                return Added::Joined(JoinedKind::MethodRef(JoinedReference::Generic(
                    method.clone(),
                )));
            }
            match ty {
                Some(t) if !t.has_error(ctx.db) && !t.mentions_type_param_of(ctx.db, owner) => {
                    match t.kind(ctx.db) {
                        TypeKind::Function { params, ret, .. } => {
                            Added::Joined(JoinedKind::MethodRef(JoinedReference::Signature {
                                params: params.clone(),
                                ret: *ret,
                            }))
                        }
                        _ if t == target => Added::Type(t),
                        _ => Added::Nothing,
                    }
                }
                _ => Added::Nothing,
            }
        }
        _ => Added::Nothing,
    }
}

/// The class instance creation an inexact constructor reference to a
/// generic class written raw, `LinkedHashMap::new`, stands for, as the
/// result of its function type `target`: the class with fresh variables for
/// its type arguments, each with its declared bounds, which join the
/// invocation's context (JLS 15.13.1, 18.2.1), as a diamond's do, and the
/// constructor the reference found, whose parameters meet the function
/// type's, as a diamond's arguments meet its constructor's, so `Box::new`
/// for `Box<T extends Comparable<T>>(T)` against `Function<String, R>` makes
/// a `Box<String>`. `None` for any other reference.
fn raw_generic_constructor_reference<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    target: Type<'db>,
) -> Option<NestedCall<'db>> {
    let db = ctx.db;
    let site = super::func::reference_site(ctx, arg)?;
    if site.name != "new" || !crate::supertypes::is_raw_class_type(db, ctx.view, site.qualifier()) {
        return None;
    }
    let tid = site.tid;
    let count = vlie_hir::class_type_params(db, ctx.view, tid)
        .len()
        .min(usize::from(u16::MAX));
    if count == 0 {
        return None;
    }
    let declared_bounds = (0..count)
        .map(|i| {
            crate::declared_bounds::declared_bound_types(
                db,
                ctx.view,
                tid,
                u16::try_from(i).unwrap_or(u16::MAX),
            )
            .unwrap_or_default()
        })
        .collect();
    let ret = Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: (0..count)
                .map(|i| {
                    vlie_types::TypeArg::Invariant(placeholder(
                        db,
                        tid,
                        u16::try_from(i).unwrap_or(u16::MAX),
                    ))
                })
                .collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    Some(NestedCall {
        call: arg,
        owner: tid,
        declared_bounds,
        pairs: constructor_pairs(ctx, arg, tid, target),
        joined: Vec::new(),
        ret,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    })
}

/// The `(parameter, argument)` pairs the constructor of `class` that the
/// constructor reference `arg` found adds against `target`: each of its
/// formal parameters, in `class`'s placeholders, met by the function type's
/// parameter type at its position, element by element past a variable-arity
/// constructor's fixed parameters (JLS 15.12.2.4). Empty when the
/// constructor or the function type can't be read.
fn constructor_pairs<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    class: TypeId<'db>,
    target: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let Some(&Some((owner, member_index))) = ctx.in_progress.method_ref_resolutions.get(arg) else {
        return Vec::new();
    };
    let Some((sam_params, _)) = super::func::extract_sam_signature(target, ctx) else {
        return Vec::new();
    };
    let Some(read) =
        crate::member_parameters::member_parameters(ctx.db, ctx.fim(), class, owner, member_index)
    else {
        return Vec::new();
    };
    sam_params
        .iter()
        .enumerate()
        .filter_map(|(k, &actual)| {
            formal_at(ctx, &read.types, read.varargs, sam_params.len(), k, actual)
                .map(|formal| (formal, actual))
        })
        .collect()
}

/// The parts of one invocation, the outer one or a nested one, that an
/// attribution changes.
struct InvocationParts<'a, 'db> {
    joined: &'a mut Vec<Joined<'db>>,
    pairs: &'a mut Vec<(Type<'db>, Type<'db>)>,
    exact: &'a mut Vec<(u16, Type<'db>)>,
    pending: &'a mut Vec<(usize, ExprId<'db>)>,
}

/// Records what attributing the waiting argument `arg` at `pair` of the
/// invocation `path` reaches added, with the variables it fixed.
fn apply_attribution<'db>(
    arguments: &mut Arguments<'db>,
    path: &[Hop],
    pair: usize,
    arg: ExprId<'db>,
    added: Added<'db>,
    fixed: Vec<(u16, Type<'db>)>,
) {
    let InvocationParts {
        joined,
        pairs,
        exact,
        pending,
    } = if path.is_empty() {
        InvocationParts {
            joined: &mut arguments.joined,
            pairs: &mut arguments.pairs,
            exact: &mut arguments.exact,
            pending: &mut arguments.pending,
        }
    } else {
        let Some(call) = nested_at_mut(&mut arguments.joined, path) else {
            return;
        };
        InvocationParts {
            joined: &mut call.joined,
            pairs: &mut call.pairs,
            exact: &mut call.exact,
            pending: &mut call.pending,
        }
    };
    pending.retain(|(p, a)| !(*p == pair && *a == arg));
    for (v, t) in fixed {
        if !exact.iter().any(|(e, _)| *e == v) {
            exact.push((v, t));
        }
    }
    match added {
        Added::Joined(kind) => {
            joined.retain(|j| j.pair != pair);
            joined.push(Joined { pair, kind });
        }
        Added::Type(t) => {
            if let Some(p) = pairs.get_mut(pair) {
                p.1 = t;
            }
        }
        Added::Nothing => {}
    }
}

/// The nested invocation one hop `hop` from `joined` reaches.
fn hop_to<'a, 'db>(joined: &'a [Joined<'db>], hop: Hop) -> Option<&'a NestedCall<'db>> {
    match (&joined.get(hop.joined)?.kind, hop.result) {
        (JoinedKind::Call(call), None) => Some(call),
        (JoinedKind::Lambda(lambda), Some(r)) => match lambda.results.get(r)? {
            LambdaResult::Call(call) => Some(call),
            LambdaResult::Type(_) | LambdaResult::Branches(_) => None,
        },
        _ => None,
    }
}

/// [`hop_to`], for a change to the nested invocation.
fn hop_to_mut<'a, 'db>(joined: &'a mut [Joined<'db>], hop: Hop) -> Option<&'a mut NestedCall<'db>> {
    match (&mut joined.get_mut(hop.joined)?.kind, hop.result) {
        (JoinedKind::Call(call), None) => Some(call),
        (JoinedKind::Lambda(lambda), Some(r)) => match lambda.results.get_mut(r)? {
            LambdaResult::Call(call) => Some(call),
            LambdaResult::Type(_) | LambdaResult::Branches(_) => None,
        },
        _ => None,
    }
}

/// The nested invocation `path` reaches from `joined`.
fn nested_at<'a, 'db>(joined: &'a [Joined<'db>], path: &[Hop]) -> Option<&'a NestedCall<'db>> {
    let (&first, rest) = path.split_first()?;
    let call = hop_to(joined, first)?;
    if rest.is_empty() {
        Some(call)
    } else {
        nested_at(&call.joined, rest)
    }
}

/// [`nested_at`], for a change to the nested invocation.
fn nested_at_mut<'a, 'db>(
    joined: &'a mut [Joined<'db>],
    path: &[Hop],
) -> Option<&'a mut NestedCall<'db>> {
    let (&first, rest) = path.split_first()?;
    let call = hop_to_mut(joined, first)?;
    if rest.is_empty() {
        Some(call)
    } else {
        nested_at_mut(&mut call.joined, rest)
    }
}

/// Every argument still waiting in `arguments` and in the nested
/// invocations joined to it, at any depth, those a joined lambda returns
/// among them.
fn waiting_arguments<'db>(arguments: &Arguments<'db>) -> Vec<Waiting<'db>> {
    let mut out: Vec<Waiting<'db>> = arguments
        .pending
        .iter()
        .map(|&(pair, arg)| Waiting {
            path: Vec::new(),
            pair,
            arg,
        })
        .collect();
    collect_nested_waiting(&arguments.joined, &mut Vec::new(), &mut out);
    out
}

fn collect_nested_waiting<'db>(
    joined: &[Joined<'db>],
    path: &mut Vec<Hop>,
    out: &mut Vec<Waiting<'db>>,
) {
    for (index, j) in joined.iter().enumerate() {
        let hops: Vec<Hop> = match &j.kind {
            JoinedKind::Call(_) => vec![Hop {
                joined: index,
                result: None,
            }],
            JoinedKind::Lambda(lambda) => lambda
                .results
                .iter()
                .enumerate()
                .filter(|(_, r)| matches!(r, LambdaResult::Call(_)))
                .map(|(r, _)| Hop {
                    joined: index,
                    result: Some(r),
                })
                .collect(),
            JoinedKind::MethodRef(_) | JoinedKind::Branches(_) => Vec::new(),
        };
        for hop in hops {
            let Some(call) = hop_to(joined, hop) else {
                continue;
            };
            path.push(hop);
            out.extend(call.pending.iter().map(|&(pair, arg)| Waiting {
                path: path.clone(),
                pair,
                arg,
            }));
            collect_nested_waiting(&call.joined, path, out);
            path.pop();
        }
    }
}

/// The invocation the waiting argument `w` belongs to, with its variables
/// as `sol` resolved them.
fn owner_of<'db>(
    db: &'db dyn vlie_salsa::Db,
    arguments: &Arguments<'db>,
    w: &Waiting<'db>,
    owner: TypeId<'db>,
    count: usize,
    sol: &super::solve::Solution<'db>,
) -> Owner<'db> {
    let call = if w.path.is_empty() {
        None
    } else {
        nested_at(&arguments.joined, &w.path)
    };
    match call {
        None => Owner {
            call: None,
            owner,
            count,
            formal: arguments
                .formals
                .get(w.pair)
                .copied()
                .or_else(|| arguments.pairs.get(w.pair).map(|p| p.0))
                .unwrap_or_else(|| Type::new_error(db)),
            solved: sol.inputs.clone(),
            resolved: sol.resolutions.clone(),
        },
        Some(c) => {
            let solved: Vec<Option<Type<'db>>> = sol
                .nested
                .iter()
                .find(|(e, _)| *e == c.call)
                .map(|(_, types)| types.clone())
                .unwrap_or_default();
            Owner {
                call: Some(c.call),
                owner: c.owner,
                count: c.declared_bounds.len(),
                formal: c.pairs.get(w.pair).map_or(c.ret, |p| p.0),
                resolved: solved.clone(),
                solved,
            }
        }
    }
}

/// The variables of `owner`, `count` of them, a waiting argument at
/// `formal` takes as inputs, the function type's parameters, or as outputs,
/// its result (JLS 18.5.2.2); a bare variable is both.
fn variables_in<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    count: usize,
    formal: Type<'db>,
    inputs: bool,
) -> Vec<u16> {
    let parts: Vec<Type<'db>> = match formal.kind(ctx.db) {
        TypeKind::TypeParam { .. } => vec![formal],
        _ => match super::func::extract_sam_signature(formal, ctx) {
            Some((params, _)) if inputs => params,
            Some((_, ret)) => vec![ret],
            None => Vec::new(),
        },
    };
    (0..count)
        .map(|i| u16::try_from(i).unwrap_or(u16::MAX))
        .filter(|&i| {
            parts
                .iter()
                .any(|p| p.mentions_type_param(ctx.db, owner, i))
        })
        .collect()
}

/// The placeholder of `owner`'s type parameter `index`.
fn placeholder<'db>(db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

/// Types the method reference `arg` against `target`, a function type, as
/// its compile-time declaration for that function type gives it (JLS
/// 15.13.1, 15.13.2), and records it; `None` when it has no type.
fn type_method_ref<'db>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[arg]
    else {
        return None;
    };
    let (receiver, type_ref, method_name) = (*receiver, type_ref.clone(), method_name.clone());
    ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
    ctx.record_functional_target(arg);
    let ty =
        super::func::infer_method_ref_combine(ctx, arg, receiver, type_ref.as_ref(), &method_name);
    ctx.pop_expected();
    if let Some(target) = ctx.functional_targets.get_mut(&arg) {
        *target = super::resolve::project_callback_type(ctx.db, ctx.view, *target);
    }
    // Return the live type to the solver, but record its projected SAM type.
    let recorded = match ty {
        InferTy::Resolved(t) => {
            InferTy::Resolved(super::resolve::project_callback_type(ctx.db, ctx.view, t))
        }
        _ => ty.clone(),
    };
    ctx.in_progress.record_expr(arg, recorded);
    match ty {
        InferTy::Resolved(t) => Some(t),
        _ => None,
    }
}

/// What the inference of one Java invocation of a generic method, or of a
/// diamond creation's constructor, concluded.
pub(super) struct Inferred<'db> {
    /// The invocation type's result.
    pub(super) ty: InferTy<'db>,
    /// The type arguments, `Error` where nothing resolved one.
    pub(super) type_args: Vec<Type<'db>>,
    /// Whether each inferred type argument is denotable (`Check.checkDenotable`).
    pub(super) denotable: Vec<bool>,
}

/// The invocation type of the Java invocation `expr_id` of the generic method
/// `candidate`, with no explicit type arguments (JLS 18.5.2): its arguments,
/// typed `arg_types` before selection, meet the formals in one inference
/// context with the nested invocations whose context joined it and the
/// target; the check phase attributes what waited (`attribute_in_order`)
/// and `finish` types each argument against its instantiated formal. An
/// invocation in argument position with no proper target keeps its context
/// open for the enclosing one, with what still waits, and its type is no
/// answer until that one is inferred.
///
/// A diamond creation is such an invocation of its constructor, a generic
/// method over its class's type parameters (JLS 15.9.3): its failure is the
/// diamond's own, which its creation reports (J10001), and its class's type
/// arguments are recorded with its type.
///
/// `applicability` is what the call's diagnosis, when it ran before the
/// call's typing, found: a call it reported no method applies to is
/// inferred only to recover, and its inference failure isn't reported.
pub(super) fn infer_generic_invocation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    arg_types: &[Type<'db>],
    args: &[ExprId<'db>],
    applicability: super::overload::Applicability,
) -> Option<Inferred<'db>> {
    crate::counters::record_generic_call_site();
    let db = ctx.db;
    let is_ctor = candidate.method_name == vlie_def::CONSTRUCTOR_NAME;
    let diamond = is_ctor
        && (matches!(
            ctx.bwsm.body.exprs[expr_id],
            Expr::New { diamond: true, .. }
        ) || matches!(
            ctx.bwsm.body.exprs[expr_id],
            Expr::NewAnonymous {
                anonymous_type_id, ..
            } if crate::supertypes::is_diamond_anonymous(db, anonymous_type_id)
        ));
    let non_diamond_ctor = is_ctor && !diamond;
    let own = candidate.type_params.as_ref()?;
    let owner = own.owner;
    let count = own.names.len();
    let declared_bounds = own.bounds.clone();
    let params = candidate.params.clone();
    let ret = candidate.result.read(ctx);
    let mut arguments = Arguments::of(ctx, owner, &params, candidate.varargs, args, arg_types);
    // A non-diamond constructor invocation is always standalone (JLS 15.9): its
    // constructor-level type parameters are inferred solely from its arguments,
    // never from an enclosing assignment or call target.
    let target = (!non_diamond_ctor)
        .then(|| {
            ctx.current_expected()
                .cloned()
                .map(|e| ctx.table.resolve_completely(e, None, db))
        })
        .flatten();
    if !diamond {
        super::call::record_unchecked_inferred_args(
            ctx,
            expr_id,
            owner,
            &params,
            arg_types,
            args,
            candidate.varargs,
            &declared_bounds,
        );
    }
    // JLS 15.12: a generic method invocation is a poly expression only when
    // its declared return type mentions at least one of its own type
    // parameters (and it is not a non-diamond constructor creation). A generic
    // call returning a ground type such as `boolean` or `long` is standalone
    // and completes immediately so enclosing overload resolution sees its
    // concrete type directly (BUG-1014).
    let mode = if non_diamond_ctor
        || !ret.mentions_type_param_of(db, owner)
        || super::call::invocation_is_unchecked(ctx, expr_id)
    {
        crate::infer::CompletionMode::Full
    } else {
        super::solve::completion_mode(ctx, expr_id, target)
    };
    ctx.inferred_invocations.insert(expr_id);
    let problem = |arguments: &Arguments<'db>,
                   mode: crate::infer::CompletionMode,
                   exceptions: super::solve::Exceptions<'db>| {
        super::solve::Problem {
            call: None,
            owner,
            declared_bounds: declared_bounds.clone(),
            pairs: arguments.pairs.clone(),
            return_target: target.map(|t| (ret, t)),
            recorded: Vec::new(),
            exact: arguments.exact.clone(),
            mode,
            exceptions,
        }
    };
    if mode == crate::infer::CompletionMode::Full {
        let throws = candidate.throws.clone();
        attribute_in_order(ctx, owner, count, &mut arguments, &|arguments| {
            problem(
                arguments,
                crate::infer::CompletionMode::Full,
                super::solve::Exceptions {
                    throws: throws.clone(),
                    callbacks: Vec::new(),
                },
            )
        });
    }
    let exceptions = super::solve::Exceptions {
        throws: candidate.throws.clone(),
        callbacks: super::solve::callback_exceptions(ctx, &params, args),
    };
    let mut mode = mode;
    let mut sol = super::solve::solve_joint(
        ctx,
        &problem(&arguments, mode, exceptions),
        &arguments.joined,
        super::solve::retry_for(ctx, expr_id),
    );
    while !sol.nested_unchecked.is_empty() && !sol.unsettled {
        if !complete_unchecked_nested_calls(ctx, &mut arguments, &sol.nested_unchecked) {
            break;
        }
        let exceptions = super::solve::Exceptions {
            throws: candidate.throws.clone(),
            callbacks: super::solve::callback_exceptions(ctx, &params, args),
        };
        sol = super::solve::solve_joint(
            ctx,
            &problem(&arguments, mode, exceptions),
            &arguments.joined,
            super::solve::retry_for(ctx, expr_id),
        );
    }
    if sol.unchecked_conversion && !ctx.propagated_invocations.contains(&expr_id) {
        mark_invocation_unchecked(ctx, expr_id);
        if mode == crate::infer::CompletionMode::Applicability {
            // An invocation applicable only by unchecked conversion is no poly
            // expression (JLS §18.5.2.1): complete it in Full mode without a
            // target so its erased result meets the enclosing call.
            mode = crate::infer::CompletionMode::Full;
            ctx.nested_calls.remove(&expr_id);
            let throws = candidate.throws.clone();
            attribute_in_order(ctx, owner, count, &mut arguments, &|arguments| {
                super::solve::Problem {
                    call: None,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    return_target: None,
                    recorded: Vec::new(),
                    exact: arguments.exact.clone(),
                    mode: crate::infer::CompletionMode::Full,
                    exceptions: super::solve::Exceptions {
                        throws: throws.clone(),
                        callbacks: Vec::new(),
                    },
                }
            });
            let exceptions = super::solve::Exceptions {
                throws: candidate.throws.clone(),
                callbacks: super::solve::callback_exceptions(ctx, &params, args),
            };
            sol = super::solve::solve_joint(
                ctx,
                &super::solve::Problem {
                    call: None,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    return_target: None,
                    recorded: Vec::new(),
                    exact: arguments.exact.clone(),
                    mode: crate::infer::CompletionMode::Full,
                    exceptions,
                },
                &arguments.joined,
                super::solve::Retry::WithoutTarget,
            );
            while !sol.nested_unchecked.is_empty() && !sol.unsettled {
                if !complete_unchecked_nested_calls(ctx, &mut arguments, &sol.nested_unchecked) {
                    break;
                }
                let exceptions = super::solve::Exceptions {
                    throws: candidate.throws.clone(),
                    callbacks: super::solve::callback_exceptions(ctx, &params, args),
                };
                sol = super::solve::solve_joint(
                    ctx,
                    &super::solve::Problem {
                        call: None,
                        owner,
                        declared_bounds: declared_bounds.clone(),
                        pairs: arguments.pairs.clone(),
                        return_target: None,
                        recorded: Vec::new(),
                        exact: arguments.exact.clone(),
                        mode: crate::infer::CompletionMode::Full,
                        exceptions,
                    },
                    &arguments.joined,
                    super::solve::Retry::WithoutTarget,
                );
            }
        }
    }
    let first_bounds: Vec<Option<Type<'db>>> = declared_bounds
        .iter()
        .map(|bounds| bounds.first().copied())
        .collect();
    let mut solved = sol.types_or_error(db);
    super::call::resolve_unchecked_unbounded(
        ctx,
        expr_id,
        owner,
        &sol.types,
        &first_bounds,
        &mut solved,
    );
    if sol.unsettled {
        super::call::report_unsettled_inference(ctx, expr_id);
    }
    let known = arguments.standalone_known(ctx, owner);
    // What selection concluded from a context this call kept no longer
    // holds once the call is typed again.
    ctx.formal_fits
        .borrow_mut()
        .retain(|(arg, _, _), _| *arg != expr_id);
    if mode == crate::infer::CompletionMode::Applicability {
        if !sol.inconsistent && known {
            ctx.nested_calls.insert(
                expr_id,
                NestedCall {
                    call: expr_id,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    joined: arguments.joined.clone(),
                    ret,
                    throws: candidate.throws.clone(),
                    exact: arguments.exact.clone(),
                    recorded: Vec::new(),
                    pending: arguments.pending.clone(),
                },
            );
        } else {
            ctx.nested_calls.remove(&expr_id);
        }
    } else {
        // A call applicable only by an unchecked conversion is no poly
        // argument: its erased result, not its context, is what an enclosing
        // call meets (JLS 18.5.2.1).
        if super::call::invocation_is_unchecked(ctx, expr_id) {
            ctx.nested_calls.remove(&expr_id);
        }
        if !sol.inconsistent {
            for &(nested_call, _) in &sol.nested {
                ctx.propagated_invocations.insert(nested_call);
            }
            // The arguments are checked against the instantiation that
            // keeps each argument's capture, which a lambda's input variables
            // were fixed to (REQ-5835).
            let checked: Vec<Type<'db>> = sol
                .inputs
                .iter()
                .zip(&solved)
                .map(|(input, solved)| input.unwrap_or(*solved))
                .collect();
            finish(ctx, expr_id, owner, &arguments, &checked, args);
        }
    }

    // J10002 and J10003; an argument javac reduces once its inputs are
    // resolved and finds not to fit is its argument mismatch, J11003, at the
    // invocation's argument list, whose range holds javac's compact form at
    // the argument too. A standalone argument whose type isn't known could
    // be what the contradiction is about, so a call with one reports nothing
    // (invariant 1). A call whose diagnosis already reported that no method
    // applies is inferred only to recover.
    let mismatched = sol.mismatched_argument.and_then(|pair| {
        let pair = usize::from(pair);
        Some((pair, arguments.argument_of_pair(pair)?))
    });
    let recovering = applicability == super::overload::Applicability::NoneApplies;
    if sol.inconsistent && known && !diamond && !recovering {
        match mismatched {
            Some((pair, k)) if !sol.violates_declared_bound => {
                let want_ty = arguments
                    .formals
                    .get(pair)
                    .copied()
                    .or_else(|| params.get(k).copied());
                if let Some(want_ty) = want_ty
                    && !want_ty.has_error(ctx.db)
                {
                    let printer = ctx.type_printer();
                    let want = printer.display_type(want_ty);
                    // A lambda or method reference waited for the check phase,
                    // which typed it against its formal: that type is what failed.
                    let attributed = args.get(k).and_then(|&a| match ctx.expr_ty(a) {
                        InferTy::Resolved(t) => Some(t),
                        _ => None,
                    });
                    let got = arg_types
                        .get(k)
                        .copied()
                        .into_iter()
                        .chain(attributed)
                        .find(|t| !t.has_error(ctx.db))
                        .map(|t| printer.display_type(t))
                        .unwrap_or_else(|| "its function type".to_string());
                    let range = match &ctx.bwsm.body.exprs[expr_id] {
                        Expr::New { .. } | Expr::NewAnonymous { .. } => {
                            ctx.creation_head_range(expr_id)
                        }
                        _ => ctx.invocation_range(expr_id),
                    };
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::ArgumentTypeMismatch,
                            range,
                            [
                                smol_str::SmolStr::new((k + 1).to_string()),
                                candidate.method_name.clone(),
                                smol_str::SmolStr::new(want),
                                smol_str::SmolStr::new(got),
                            ],
                        ));
                }
            }
            _ => super::call::report_inference_failure(ctx, expr_id, sol.violates_declared_bound),
        }
    }
    // A target whose constraint reduced but whose bounds contradict the
    // arguments' is the invocation's inference failure (JLS 18.5.2.1), javac's
    // `incompatible.bounds`, reported here once: the invocation has no type
    // for the assignment to check again (REQ-2464). An invocation applicable
    // only by an unchecked conversion meets its target with its erased
    // result (JLS 18.5.2.1), and javac infers a method whose type parameter
    // has an erroneous bound without its target; the assignment checks the
    // result of either.
    let target_contradicted = sol.target_contradicted
        && known
        && !diamond
        && target.is_some_and(|t| !t.has_error(ctx.db))
        && !applies_unchecked(ctx, expr_id, owner, &arguments, &declared_bounds, &solved)
        && !declared_bounds
            .iter()
            .any(|b| crate::declared_bounds::bound_is_erroneous(db, ctx.view, owner, b));
    if target_contradicted && !recovering {
        super::call::report_target_contradiction(ctx, expr_id);
    }
    // Only a call inferred whole records its type arguments; one whose
    // context stays open is typed again when the enclosing call is.
    if !sol.inconsistent && mode != crate::infer::CompletionMode::Applicability && !diamond {
        let recorded = solved
            .iter()
            .map(|&ty| super::resolve::project_invocation_captures(db, ctx.view, ty))
            .collect();
        ctx.in_progress
            .method_type_args
            .insert(expr_id, (owner, recorded));
    }
    let error = InferTy::Resolved(Type::new_error(db));
    let result = super::call::substitute_type_params(ctx, owner, ret, &solved);
    // A recovery candidate whose inference fails supplies no consistent
    // invocation type. The overload diagnosis owns the failure, so an
    // arbitrary fallback instantiation must not reach the assignment or
    // the next call as its result (JLS 15.12.2, 18.5.2.1).
    let ty = if (sol.inconsistent
        && (recovering || mismatched.is_some() && !sol.violates_declared_bound))
        || target_contradicted
    {
        error
    } else if mode == crate::infer::CompletionMode::Applicability && result.has_infer_var(db) {
        // While its context stays open the call has no type of its own: one
        // that still holds an inference variable of a nested context is
        // unknown, and no such type is recorded (REQ-5831, SPC-0570
        // invariant 2).
        error
    } else {
        InferTy::Resolved(result)
    };
    Some(Inferred {
        ty,
        type_args: solved,
        denotable: sol.denotable,
    })
}

/// Whether the invocation `expr_id`, its type arguments `solved` from its
/// arguments alone, applies only by an unchecked conversion (JLS 15.12.2.6,
/// 18.5.2.1): an argument reaches its instantiated formal, or an inferred
/// type its declared bound, only so. Selection records the same for the
/// lints once the invocation is typed, which is too late for its inference.
fn applies_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    arguments: &Arguments<'db>,
    declared_bounds: &[Vec<Type<'db>>],
    solved: &[Type<'db>],
) -> bool {
    super::call::invocation_is_unchecked(ctx, expr_id)
        || arguments.pairs.iter().any(|&(formal, arg)| {
            !arg.has_error(ctx.db)
                && super::overload::unchecked_conversion(
                    ctx,
                    arg,
                    super::call::substitute_type_params(ctx, owner, formal, solved),
                )
        })
        || super::call::bound_met_only_unchecked(
            ctx,
            owner,
            arguments.pairs.clone(),
            declared_bounds,
        )
}

/// The end of the check phase of the Java invocation `call` of a generic
/// method, once its type arguments are `solved` (JLS 18.5.2, 15.12.2.6):
/// each argument is checked against its formal instantiated by them. A
/// lambda still waiting is attributed; an attributed one takes the
/// instantiated function type as its target, and each generic invocation
/// among its results is typed against that type's result; a method
/// reference and each nested invocation or diamond are typed against their
/// formal, so the types recorded for them are this inference's, never a
/// provisional one's (REQ-5831).
fn finish<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
    arguments: &Arguments<'db>,
    solved: &[Type<'db>],
    args: &[ExprId<'db>],
) {
    let db = ctx.db;
    for (k, &leaf) in arguments.exprs.iter().enumerate() {
        let declared = arguments.formals[k];
        // A variable the joint solve resolved to the capture of this
        // argument's own return type is that capture, which no separate
        // typing of the argument can name: it meets the argument as `?`.
        let own_capture = |t: Type<'db>| {
            matches!(t.kind(db), TypeKind::Captured { site: vlie_types::CaptureSite::Argument(p), .. }
                if usize::from(*p) == k)
        };
        let declared = if ctx.nested_calls.contains_key(&leaf) {
            unknown_where(db, owner, declared, &|i| {
                solved.get(usize::from(i)).is_some_and(|t| own_capture(*t))
            })
        } else {
            declared
        };
        let formal = super::call::substitute_type_params(ctx, owner, declared, solved);
        let generic = declared.mentions_type_param_of(db, owner);
        check_against_formal(ctx, call, leaf, formal, generic);
    }
    record_split_arguments(ctx, arguments, args, |ctx, k| {
        Some(super::call::substitute_type_params(
            ctx,
            owner,
            arguments.formals[k],
            solved,
        ))
    });
}

/// `formal` with each type argument that is `owner`'s type variable `i`, for
/// an `i` that `unknown` holds, replaced by `?`.
fn unknown_where<'db>(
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

/// Records each conditional or `switch` argument split into its results as
/// having the type its formal gives it, the type of a poly conditional or
/// switch expression in an invocation context (JLS 15.25.3, 15.28.1).
fn record_split_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    arguments: &Arguments<'db>,
    args: &[ExprId<'db>],
    formal_of: impl Fn(&InferenceContext<'db>, usize) -> Option<Type<'db>>,
) {
    for (k, &position) in arguments.positions.iter().enumerate() {
        let Some(&arg) = args.get(position) else {
            continue;
        };
        if arguments.exprs[k] == arg || !super::overload::met_by_form(ctx, arg) {
            continue;
        }
        if let Some(formal) = formal_of(ctx, k)
            && !formal.has_error(ctx.db)
        {
            let recorded = super::resolve::project_callback_type(ctx.db, ctx.view, formal);
            ctx.in_progress
                .record_expr(arg, InferTy::Resolved(recorded));
        }
    }
}

/// Checks the argument expression `leaf` of the invocation `call` against
/// `formal`, its instantiated formal parameter; `generic` when the declared
/// formal names the callee's own type variables, so a lambda's fault there
/// is the invocation's inference failure (javac's
/// `infer.no.conforming.assignment.exists`).
fn check_against_formal<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    leaf: ExprId<'db>,
    formal: Type<'db>,
    generic: bool,
) {
    let proper =
        !formal.has_error(ctx.db) && !super::call::type_contains_any_postponed(ctx, formal);
    if ctx.record_lowering_facts && proper {
        let entry = ctx.call_arg_targets.entry(call).or_default();
        if let Some((_, existing)) = entry.iter_mut().find(|(e, _)| *e == leaf) {
            *existing = formal;
        } else {
            entry.push((leaf, formal));
        }
    }
    match &ctx.bwsm.body.exprs[leaf] {
        Expr::Lambda { .. } => finish_lambda(ctx, call, leaf, formal, generic),
        Expr::MethodRef { .. } if proper => {
            type_method_ref(ctx, leaf, formal);
            if !ctx.propagated_invocations.contains(&call)
                && let Some((_, ret)) = super::func::extract_sam_signature(formal, ctx)
                && !crate::kotlin_view::is_unit(ctx.db, ctx.view, ret)
                && let Some(own) = super::func::exact_method_ref_function_type(ctx, leaf)
                && let TypeKind::Function { ret: mref_ret, .. } = own.kind(ctx.db)
                && super::overload::unchecked_conversion(ctx, *mref_ret, ret)
            {
                mark_invocation_unchecked(ctx, call);
            }
        }
        _ if proper && is_poly(ctx, leaf) => {
            // The type the check gives the argument, read even where a capture
            // of the formal's keeps it from being recorded (ADR-0541).
            if let Some(ty) = super::call::retype_and_record_poly_argument(ctx, leaf, formal) {
                mark_if_unchecked(ctx, call, leaf, ty, formal);
            }
        }
        _ if proper => {
            // A standalone argument can require an unchecked conversion to
            // a formal instantiated by the enclosing target (JLS 18.5.2.1).
            // Its selection saw only the open formal, not this instantiation.
            if let InferTy::Resolved(ty) = ctx.expr_ty(leaf) {
                mark_if_unchecked(ctx, call, leaf, ty, formal);
            }
        }
        _ => {}
    }
}

/// Whether `expr` is a generic invocation or diamond whose type its target
/// decides: one that kept its context open, or any poly invocation (JLS
/// 15.12, 15.9.3).
fn is_poly<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    ctx.nested_calls.contains_key(&expr)
        || (matches!(
            ctx.bwsm.body.exprs[expr],
            Expr::Call { .. } | Expr::New { diamond: true, .. } | Expr::NewAnonymous { .. }
        ) && super::call::is_poly_argument(ctx, expr))
}

/// The end of the check phase for the lambda `lambda`, an argument of
/// `call` whose instantiated formal is `formal`: an implicitly typed lambda
/// still waiting is attributed against it, its parameters keep the types it
/// was attributed with, and its target is the function type's result, which
/// each generic invocation among its results is typed against (JLS 15.27.3,
/// 18.5.2.2). An explicitly typed lambda keeps its declared parameters
/// (JLS 15.27.1). A result that converts to that result only by unchecked
/// conversion makes the invocation unchecked (JLS 15.12.2.6).
fn finish_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
    generic: bool,
) {
    let mut worklist = vec![(lambda, formal, generic)];
    while let Some((lambda, formal, generic)) = worklist.pop() {
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            continue;
        };
        let Some((params, ret)) = super::func::extract_sam_signature(formal, ctx) else {
            continue;
        };
        let implicit = super::func::lambda_is_implicitly_typed(ctx, lambda)
            && !lambda_takes_no_parameters(ctx, lambda);
        if implicit {
            if params.iter().any(|p| p.has_error(ctx.db))
                && !ctx.attributed_lambdas.contains_key(&lambda)
            {
                continue;
            }
            if !super::func::attribute_java_lambda_once(ctx, lambda, formal, false) {
                continue;
            }
        }
        let ret = super::resolve::project_invocation_captures(ctx.db, ctx.view, ret);
        let formal = super::resolve::project_callback_type(ctx.db, ctx.view, formal);
        ctx.lambda_targets.insert(lambda, ret);
        ctx.functional_targets.insert(lambda, formal);
        if ctx.record_lowering_facts {
            let fn_ty = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: params
                        .iter()
                        .map(|p| super::resolve::project_invocation_captures(ctx.db, ctx.view, *p))
                        .collect(),
                    ret,
                    suspend: false,
                },
                vlie_types::Nullability::NotNull,
            );
            ctx.sam_conversions.insert(lambda, (fn_ty, formal));
        }
        if implicit {
            ctx.in_progress
                .record_expr(lambda, InferTy::Resolved(formal));
        } else if let InferTy::Resolved(ty) = ctx.recorded_ty(lambda) {
            // Explicit and zero-parameter lambdas have a native function type.
            // Keep their parameter types, but use the result the joint solve
            // established in place of the provisional body result.
            let ty = match ty.kind(ctx.db) {
                TypeKind::Function {
                    receiver,
                    params,
                    suspend,
                    ..
                } if !ret.has_error(ctx.db)
                    && !super::call::type_contains_any_postponed(ctx, ret) =>
                {
                    Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: *receiver,
                            params: params.clone(),
                            ret,
                            suspend: *suspend,
                        },
                        ty.nullability(ctx.db),
                    )
                }
                _ => ty,
            };
            let ty = super::resolve::project_callback_type(ctx.db, ctx.view, ty);
            ctx.in_progress.record_expr(lambda, InferTy::Resolved(ty));
        }
        if generic {
            ctx.lambda_inference_sites.insert(lambda, call);
        }
        if crate::kotlin_view::is_unit(ctx.db, ctx.view, ret)
            || ret.has_error(ctx.db)
            || super::call::type_contains_any_postponed(ctx, ret)
        {
            continue;
        }
        let results = super::func::lambda_result_expressions(ctx, body).unwrap_or_default();
        let mut nested_lambdas = Vec::new();
        for result in results {
            ctx.invocation_lambda_results.insert(result, call);
            for leaf in super::overload::result_leaves(ctx, result) {
                ctx.invocation_lambda_results.insert(leaf, call);
                // A result is in an assignment context whose target is the
                // function type's result (JLS 15.27.3): a lambda or method
                // reference there takes that type as its target, and a generic
                // invocation is typed against it.
                match &ctx.bwsm.body.exprs[leaf] {
                    Expr::Lambda { .. } => {
                        nested_lambdas.push((leaf, ret, false));
                        continue;
                    }
                    Expr::MethodRef { .. } => {
                        type_method_ref(ctx, leaf, ret);
                        if !ctx.propagated_invocations.contains(&call)
                            && let Some((_, inner_ret)) =
                                super::func::extract_sam_signature(ret, ctx)
                            && !crate::kotlin_view::is_unit(ctx.db, ctx.view, inner_ret)
                            && let Some(own) =
                                super::func::exact_method_ref_function_type(ctx, leaf)
                            && let TypeKind::Function { ret: mref_ret, .. } = own.kind(ctx.db)
                            && super::overload::unchecked_conversion(ctx, *mref_ret, inner_ret)
                        {
                            mark_invocation_unchecked(ctx, call);
                        }
                        continue;
                    }
                    _ => {}
                }
                if is_poly(ctx, leaf) {
                    if let Some(t) = super::call::retype_and_record_poly_argument(ctx, leaf, ret)
                        && !ctx.propagated_invocations.contains(&call)
                        && super::overload::unchecked_conversion(ctx, t, ret)
                    {
                        mark_invocation_unchecked(ctx, call);
                    }
                    continue;
                }
                if let InferTy::Resolved(t) = ctx.expr_ty(leaf)
                    && !ctx.propagated_invocations.contains(&call)
                    && super::overload::unchecked_conversion(ctx, t, ret)
                {
                    // A lambda argument's result that converts only via unchecked
                    // conversion makes the enclosing invocation unchecked
                    // (`J09017`, JLS §15.12.2.6) rather than reporting `J09011` on
                    // the result expression inside the lambda.
                    mark_invocation_unchecked(ctx, call);
                }
            }
            // A reference conditional or switch expression in the lambda's
            // assignment context has the type of its final target (JLS 15.25.3,
            // 15.28.1). Its earlier attribution could only see open variables.
            let poly_result = match ctx.bwsm.body.exprs[result] {
                Expr::If { .. } => super::call::conditional_operand_types(ctx, result).is_some(),
                Expr::Match {
                    is_expression: true,
                    ..
                } => true,
                _ => false,
            };
            if poly_result {
                ctx.in_progress.record_expr(result, InferTy::Resolved(ret));
            }
        }
        worklist.extend(nested_lambdas.into_iter().rev());
    }
}

/// Completes each joined nested invocation that turned unchecked before
/// propagating on its own from its arguments without a target (JLS §18.5.2.1,
/// §15.12.2.6), passing its instantiated return type through
/// `walk/call.rs::erased_invocation_type` and replacing its joined context in
/// `arguments` with that erased result.
fn complete_unchecked_nested_calls<'db>(
    ctx: &mut InferenceContext<'db>,
    arguments: &mut Arguments<'db>,
    nested_unchecked: &[ExprId<'db>],
) -> bool {
    let db = ctx.db;
    let mut replaced = false;
    for &nested_call in nested_unchecked {
        mark_invocation_unchecked(ctx, nested_call);
        ctx.nested_calls.remove(&nested_call);
        if let Some(erased) =
            super::call::retype_and_record_poly_argument(ctx, nested_call, Type::new_error(db))
            && replace_nested_call_in_joined(
                &mut arguments.joined,
                &mut arguments.pairs,
                nested_call,
                erased,
            )
        {
            replaced = true;
        }
    }
    replaced
}

/// Replaces `target_call` inside `joined` (at any nesting depth, including
/// inside lambda results) with its concrete erased result `replacement`.
fn replace_nested_call_in_joined<'db>(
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

/// Marks the invocation `call` unchecked (JLS §15.12.2.6, §18.5.2.1) without
/// attaching a per-argument `J09011` site: used for unchecked conversion
/// discovered during constraint reduction, incorporation, or callback return
/// checking.
fn mark_invocation_unchecked<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    ctx.unchecked_reduction_invocations.insert(call);
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&call) {
        invocation.unchecked_bound = true;
    }
}

/// Marks the invocation `call` unchecked when `expr`, of type `ty` as its
/// check phase typed it against `target`, converts to `target` only by an
/// unchecked conversion, as a standalone argument's selection would (JLS
/// 15.12.2.6): a lambda result `(Fx) ev()` against `Pub<T>`, or a poly
/// argument that is itself an unchecked invocation and so erased, which
/// reaches its formal only raw.
fn mark_if_unchecked<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
    target: Type<'db>,
) {
    if !super::overload::unchecked_conversion(ctx, ty, target) {
        return;
    }
    // An argument selection already found unchecked is one finding, against
    // whichever form of its formal it was read.
    let unchecked = ctx.unchecked_checked_args.entry(call).or_default();
    if !unchecked.iter().any(|(e, _)| *e == expr) {
        unchecked.push((expr, target));
    }
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&call)
        && !invocation.unchecked_args.iter().any(|(e, _)| *e == expr)
    {
        invocation.unchecked_args.push((expr, target));
    }
}

/// The check phase of the Java invocation `call` of `selected`, a method or
/// constructor whose formal parameters, `formals` as the call's site gives
/// them, `owner`'s type variables may name: an invocation of a generic
/// method is checked by its own inference (`resolve_generic_method`), so
/// here each argument at a formal naming none of them is checked against
/// it, the way the inference's `finish` checks the rest (JLS 15.12.2.6):
/// a lambda is attributed, a method reference typed and a nested generic
/// invocation or diamond typed against it. A variable-arity invocation
/// passes each trailing argument as an element (JLS 15.12.4.2).
pub(super) fn check_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    formals: &[Type<'db>],
    varargs: bool,
    owner: Option<TypeId<'db>>,
    args: &[ExprId<'db>],
) {
    let db = ctx.db;
    for (k, &arg) in args.iter().enumerate() {
        let arg_ty = super::overload::arg_type(ctx, &ctx.expr_ty(arg));
        let Some(formal) = formal_at(ctx, formals, varargs, args.len(), k, arg_ty) else {
            continue;
        };
        if owner.is_some_and(|o| formal.mentions_type_param_of(db, o)) {
            continue;
        }
        let leaves = split_leaves(ctx, arg);
        let split = leaves.len() > 1 || leaves.first() != Some(&arg);
        for leaf in leaves {
            check_against_formal(ctx, call, leaf, formal, false);
        }
        if split && super::overload::met_by_form(ctx, arg) && !formal.has_error(ctx.db) {
            let recorded = super::resolve::project_callback_type(ctx.db, ctx.view, formal);
            ctx.in_progress
                .record_expr(arg, InferTy::Resolved(recorded));
        }
    }
}

/// The type of the Java call `lookup` through its receiver, selected once
/// among every method of the name the receiver's class has (JLS 15.12.2.1)
/// and typed as a member of the supertype that declares it. The selection
/// is kept for the call's diagnosis. `None` when the receiver's class has no
/// method of the name.
pub(super) fn type_receiver_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &super::call::SelectionLookup<'_, 'db>,
) -> Option<InferTy<'db>> {
    let call = lookup.call;
    let candidates = super::call::receiver_call_candidates(ctx, lookup.tid, call.method_name);
    if candidates.is_empty() {
        return None;
    }
    let made = super::call::select_through_receiver(ctx, call, lookup.site, &candidates);
    // A call no method applies to, which its diagnosis reports, is typed
    // through the method recovery takes among the same candidates, and one
    // no method of whose arity takes has no type.
    let selected = made
        .selection
        .typed_candidate(call.arg_tys.len())
        .map(|c| c.name.clone());
    ctx.receiver_selections.insert(call.expr_id, made);
    let typed = match selected {
        Some(ResolvedName::Member {
            owner,
            member_index,
        }) => type_member_through(ctx, lookup, owner, member_index)?,
        _ => ctx.error_ty(),
    };
    Some(invocation_type(ctx, call.expr_id, typed))
}

/// The type of the Java call `call` through a receiver, typed `typed`
/// through the method its recorded selection types it by
/// ([`super::overload::CallSelection::invocation_type`]).
fn invocation_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    typed: InferTy<'db>,
) -> InferTy<'db> {
    match ctx.receiver_selections.get(&call) {
        Some(made) => made.selection.invocation_type(ctx, typed),
        None => typed,
    }
}

/// The type of the Java call `call` through a receiver whose members are
/// those of every class type in `classes`, an intersection's parts or a type
/// variable's bounds (JLS 4.4, 4.9), with the one of them the method it
/// selects is a member of, which its diagnosis names. The call selects once
/// among the methods of the name all of them have, deduplicating only
/// identical declarations and retaining distinct methods with equal erasures.
/// Thus `t.m(1, 2)` through
/// `<T extends A & B>` selects `B.m(int, int)` beside `A.m(int)`. The
/// selection is kept for the call's diagnosis. `None` when none of them has
/// a method of the name.
pub(super) fn type_selection_among<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &super::call::ReceiverCall<'_, 'db>,
    classes: &[Type<'db>],
) -> Option<(Type<'db>, InferTy<'db>)> {
    let lookups: Vec<super::call::SelectionLookup<'_, 'db>> = classes
        .iter()
        .filter_map(|&class| super::call::SelectionLookup::at_site(ctx, call, class))
        .collect();
    if let [lookup] = lookups.as_slice() {
        return type_receiver_selection(ctx, lookup).map(|result| (lookup.site, result));
    }
    #[derive(Copy, Clone, PartialEq, Eq, Hash)]
    enum CandidateKey<'db> {
        Member(TypeId<'db>, u32),
        Extension(TypeId<'db>, u32),
        TopLevelFn(vlie_common::FileId, u32),
    }

    // Each candidate with the index of the lookup that reaches it.
    let mut seen: rustc_hash::FxHashSet<CandidateKey<'db>> = rustc_hash::FxHashSet::default();
    let mut met: Vec<(usize, Candidate<'db>)> = Vec::new();
    for (i, lookup) in lookups.iter().enumerate() {
        for name in super::call::receiver_call_candidates(ctx, lookup.tid, call.method_name) {
            let key = match name {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => Some(CandidateKey::Member(owner, member_index)),
                ResolvedName::Extension {
                    receiver,
                    member_index,
                } => Some(CandidateKey::Extension(receiver, member_index)),
                ResolvedName::TopLevelFn { file, item_index } => {
                    Some(CandidateKey::TopLevelFn(file, item_index))
                }
                _ => None,
            };
            if key.is_some_and(|k| seen.contains(&k))
                || (key.is_none() && met.iter().any(|(_, c)| c.name == name))
            {
                continue;
            }
            let site =
                super::candidate::Site::Receiver(super::candidate::Receiver::written(lookup.site));
            let Some(candidate) = Candidate::of(ctx, &name, site) else {
                continue;
            };
            if let Some(k) = key {
                seen.insert(k);
            }
            // Equal parameter erasures do not identify a declaration;
            // most-specific selection considers covariant abstract results
            // across the bounds (JLS 15.12.2.5).
            met.push((i, candidate));
        }
    }
    if met.is_empty() {
        return None;
    }
    let (reached_by, lists): (Vec<usize>, Vec<Candidate<'db>>) = met.into_iter().unzip();
    let candidates: Vec<ResolvedName<'db>> = lists.iter().map(|c| c.name.clone()).collect();
    let type_args = super::overload::explicit_type_args_at(ctx, call.expr_id);
    let selection = super::overload::CallSelection::of_candidates(
        ctx,
        lists,
        call.arg_tys,
        call.args,
        &type_args,
    );
    let selected = selection.typed_candidate(call.arg_tys.len()).map(|c| {
        let at = candidates.iter().position(|n| *n == c.name).unwrap_or(0);
        (c.name.clone(), reached_by[at])
    });
    let through = selected.as_ref().map_or(reached_by[0], |(_, i)| *i);
    let lookup = &lookups[through];
    let made = super::overload::ReceiverSelection::diagnosed(
        ctx,
        call,
        lookup.site,
        &candidates,
        selection,
    );
    ctx.receiver_selections.insert(call.expr_id, made);
    let result = match selected {
        Some((
            ResolvedName::Member {
                owner,
                member_index,
            },
            _,
        )) => type_member_through(ctx, lookup, owner, member_index)?,
        _ => ctx.error_ty(),
    };
    let result = invocation_type(ctx, call.expr_id, result);
    Some((lookup.site, result))
}

/// The type of the Java call `lookup` of the method at `member_index` of
/// `owner`, which its selection chose, as a member of the class the
/// receiver reaches it through: the receiver's own, the supertype that
/// declares it, whose arguments and enclosing type the receiver's
/// supertypes give, or the one whose Kotlin multi-file facade parts include
/// the part declaring it; or as a member of its own class type when no
/// supertype reaches it, as an interface has `Object`'s public methods (JLS
/// 9.2).
pub(super) fn type_member_through<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &super::call::SelectionLookup<'_, 'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<InferTy<'db>> {
    let db = ctx.db;
    let call = lookup.call;
    let reached = |class: TypeId<'db>| {
        class == owner || vlie_def::source_facade_parts(db, class).contains(&owner)
    };
    // The enclosing type goes with it: inference reads a bound that names an
    // enclosing class's type variable through it.
    let applied = |args: Box<[vlie_types::TypeArg<'db>]>, outer: Option<Type<'db>>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args,
                outer,
            },
            Nullability::NotNull,
        )
    };
    let (owner_type, owner_outer) = if reached(lookup.tid) {
        (applied(lookup.receiver_args.clone(), lookup.outer), None)
    } else {
        lookup
            .supers
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, outer } if reached(*base) => {
                    Some((applied(args.clone(), *outer), *outer))
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                (
                    crate::supertypes::erased_class_type(db, ctx.view, owner, Nullability::NotNull),
                    None,
                )
            })
    };
    let receiver = super::candidate::Receiver {
        ty: owner_type,
        whole: lookup.receiver_type(ctx),
        written: lookup.written,
    };
    let candidate = Candidate::of(
        ctx,
        &ResolvedName::Member {
            owner,
            member_index,
        },
        super::candidate::Site::Receiver(receiver),
    )?;
    let result = super::call::type_selected_member(
        ctx,
        call.expr_id,
        &candidate,
        call.arg_tys,
        call.args,
        call.type_args,
        lookup.written,
    )?;
    Some(match result {
        InferTy::Resolved(t) => {
            InferTy::Resolved(crate::context::substitute_enclosing(db, owner_outer, t))
        }
        result => result,
    })
}

/// The candidates of a Java call with the explicit type arguments
/// `witnesses`, each as those arguments make it
/// ([`super::overload::with_type_args_applied`]); a method that isn't
/// generic ignores them.
///
/// A generic method whose explicit type arguments don't fit it is
/// applicable in no phase (JLS 15.12.2.1), javac checking their number and
/// then their bounds before the arguments (`Infer.rawInstantiate`), so it
/// stays a candidate marked by its [`TypeArgFit`]: the call's diagnosis
/// reports it by that reason when it is the only candidate, or the only one
/// beside candidates of another arity, J11007 as javac's
/// `wrong.number.type.args` and J11011 as its
/// `explicit.param.do.not.conform.to.bounds`, and among the inapplicable
/// candidates of J11002 when it isn't, and a call typed with no applicable
/// candidate prefers one that fits
/// ([`super::overload::CallSelection::typed_candidate`]).
pub(super) fn with_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    lists: Vec<Candidate<'db>>,
    witnesses: &[Type<'db>],
) -> Vec<Candidate<'db>> {
    if witnesses.is_empty() {
        return lists;
    }
    lists
        .iter()
        .map(|sig| {
            let Some(own) = sig.type_params.as_ref() else {
                return sig.clone();
            };
            if own.names.len() != witnesses.len() {
                return Candidate {
                    type_arg_fit: TypeArgFit::WrongCount,
                    ..sig.clone()
                };
            }
            let mut applied = super::overload::with_type_args_applied(ctx, sig, own, witnesses);
            if !explicit_type_args_within_bounds(ctx, own, witnesses) {
                applied.type_arg_fit = TypeArgFit::OutsideBounds;
            }
            applied
        })
        .collect()
}

/// Whether each explicit type argument `witnesses` gives a Java method's
/// type parameter `own` is within that parameter's declared bounds, the
/// witnesses substituted for the method's type parameters in each bound
/// (JLS 15.12.2.2-4). The test is subtyping (JLS 4.10) or unchecked
/// conversion (JLS 5.1.9), as javac's `Infer.rawInstantiate` applies
/// `Types.isSubtypeUnchecked`, so a class implementing raw
/// `Comparable` meets `<T extends Comparable<T>>`. A witness or bound with
/// an error passes.
fn explicit_type_args_within_bounds<'db>(
    ctx: &InferenceContext<'db>,
    own: &OwnTypeParams<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    if witnesses.iter().any(|w| w.has_error(ctx.db)) {
        return true;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view).strict();
    witnesses.iter().zip(&own.bounds).all(|(&witness, bounds)| {
        // Java type-argument bound checking follows JLS §4.10 where nullness
        // does not participate; Kotlin's JVM-projected declarations still
        // carry `NotNull` on their bounds while Java witnesses are `Unknown`.
        let witness_plain = witness.with_nullability_stripped(ctx.db);
        bounds.iter().all(|&raw_bound| {
            let bound = super::call::substitute_type_params(ctx, own.owner, raw_bound, witnesses);
            let bound_plain = bound.with_nullability_stripped(ctx.db);
            bound.has_error(ctx.db)
                || checker.is_subtype(witness_plain, bound_plain)
                || super::overload::permits_unchecked_conversion(ctx, witness_plain, bound_plain)
        })
    })
}

#[cfg(test)]
mod tests {
    use vlie_common::{DiagnosticKind, depth};
    use vlie_salsa::TestDb;
    use vlie_types::TypeKind;

    fn add_java_lang_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public interface CharSequence {}");
        db.add_java("package java.lang; public final class String implements CharSequence {}");
        db.add_java("package java.lang; public abstract class Number {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
    }

    #[test]
    fn self_cyclic_unary_operator_callback_is_attributed() {
        let (mut db, sf) = TestDb::single_java(
            "interface UnaryOperator<T> {
                 T apply(T t);
             }
             class Use {
                 static <T> T apply(UnaryOperator<T> op) { return null; }
                 void f() {
                     var r = apply(x -> \"hi\");
                 }
             }",
        );
        add_java_lang_stubs(&mut db);
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let body = vlie_hir::function_body(db.db(), func);
        let inference = crate::inference_cyclic(db.db(), func);
        assert!(
            inference.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inference.diagnostics
        );
        let object_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "Object")[0];
        for name in ["r", "x"] {
            let binding = body
                .body
                .bindings
                .iter()
                .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
                .expect("binding");
            let ty = inference.binding_types.get(binding).expect("binding type");
            assert!(
                matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == object_id),
                "expected {name} to have type Object, got {ty:?}"
            );
        }
    }

    #[test]
    fn generic_varargs_mismatch_reports_non_empty_want() {
        let (mut db, sf) = TestDb::single_java(
            "interface Fn<A, B> {
                 B apply(A a);
             }
             class Use {
                 static <T> void run(T first, Fn<T, String>... fns) {}
                 void f() {
                     run(\"hi\", x -> x, x -> 1);
                 }
             }",
        );
        add_java_lang_stubs(&mut db);
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let inference = crate::inference_cyclic(db.db(), func);
        let mismatch = inference
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::ArgumentTypeMismatch)
            .expect("expected J11003 ArgumentTypeMismatch for mismatched varargs callback");
        let want = mismatch.args.get(2).map(|s| s.as_str()).unwrap_or("");
        assert!(
            !want.is_empty(),
            "expected non-empty formal type in J11003, got {:?}",
            mismatch.args
        );
        assert!(
            !mismatch.message().contains("<error>"),
            "diagnostic leaked <error>: {}",
            mismatch.message()
        );
    }

    #[test]
    fn deeply_nested_lambdas_do_not_overflow_stack_in_finish_lambda() {
        let nesting = 200;
        let chain = format!("{}null", "() -> ".repeat(nesting));
        let source = format!(
            "interface F {{
                 F get();
             }}
             class Use {{
                 static <T> T id(T x) {{ return x; }}
                 void f() {{
                     F r = id({chain});
                 }}
             }}"
        );
        let (db, sf) = std::thread::Builder::new()
            .stack_size(depth::stack_size())
            .spawn(move || {
                let (mut db, sf) = TestDb::single_java(&source);
                add_java_lang_stubs(&mut db);
                db.seal_workspace();
                let func = vlie_hir::file_functions(db.db(), sf)
                    .last()
                    .copied()
                    .expect("Use.f");
                let _ = vlie_hir::function_body(db.db(), func);
                (db, sf)
            })
            .expect("spawn warm thread")
            .join()
            .expect("join warm thread");

        std::thread::Builder::new()
            .name("deep-nested-lambdas-inference".into())
            .spawn(move || {
                let func = vlie_hir::file_functions(db.db(), sf)
                    .last()
                    .copied()
                    .expect("Use.f");
                let inference = crate::inference_cyclic(db.db(), func);
                assert!(
                    inference.diagnostics.is_empty(),
                    "unexpected diagnostics: {:?}",
                    inference.diagnostics
                );
            })
            .expect("spawn inference thread")
            .join()
            .expect("join inference thread");
    }
}
