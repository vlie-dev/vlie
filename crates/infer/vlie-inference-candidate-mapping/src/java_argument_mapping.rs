// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maps Java arguments to candidate parameters and completes unchecked nested invocations.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_context::state::{Joined, JoinedKind, NestedCall};

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_functional::java_poly_arguments::collect_nested_waiting;
use vlie_inference_functional::java_poly_arguments::nested_at;
use vlie_inference_functional::java_poly_arguments::nested_at_mut;
use vlie_inference_functional::java_poly_arguments::split_leaves;
use vlie_inference_receiver_lookup::java_invocation_parts::Added;
use vlie_inference_receiver_lookup::java_invocation_parts::Hop;
use vlie_inference_receiver_lookup::java_invocation_parts::InvocationParts;
use vlie_inference_receiver_lookup::java_invocation_parts::Owner;
use vlie_inference_receiver_lookup::java_invocation_parts::lambda_takes_no_parameters;
use vlie_inference_receiver_lookup::java_invocation_parts::mark_invocation_unchecked;
use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
use vlie_inference_receiver_lookup::java_invocation_parts::replace_nested_call_in_joined;
use vlie_inference_type_attribution::java_postponed_arguments::Waiting;

/// The arguments of a Java invocation of a generic method as its inference
/// meets them (JLS 18.5.1, 18.5.2): one pair per argument, or per result of
/// a conditional or `switch` argument whose results meet the parameter one
/// by one (JLS 18.2.1), in argument order, so each pair knows the
/// expression it stands for.
pub struct Arguments<'db> {
    /// Each pair's formal parameter, in the callee's placeholders.
    pub formals: Vec<Type<'db>>,
    /// The `(parameter, argument)` pairs the solve reads. A pair whose
    /// argument isn't attributed yet carries `Error`, and one whose formal is
    /// a bare type variable of the callee carries nothing at all, `Error` on
    /// both sides, until the variable is resolved (JLS 18.5.2.2).
    pub pairs: Vec<(Type<'db>, Type<'db>)>,
    /// The expression each pair stands for.
    pub exprs: Vec<ExprId<'db>>,
    /// The index of the argument each pair belongs to.
    pub positions: Vec<usize>,
    /// The pairs whose expression adds more than its type: a nested
    /// invocation's open context, an attributed lambda, or an attributed
    /// method reference.
    pub joined: Vec<Joined<'db>>,
    /// The callee's variables resolved before an argument that waited on
    /// them was attributed, each with its instantiation.
    pub exact: Vec<(u16, Type<'db>)>,
    /// The implicitly typed lambdas and inexact method references not
    /// attributed yet, each with its pair.
    pub pending: Vec<(usize, ExprId<'db>)>,
}

impl<'db> Arguments<'db> {
    /// The arguments `args`, of types `arg_types`, of an invocation of a
    /// method whose type parameters `owner` owns and whose formal parameters
    /// are `params`, variable arity when `varargs`.
    pub fn of(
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
                    vlie_inference_receiver_lookup::overload_inputs::arg_type(
                        ctx,
                        &ctx.expr_ty(leaf),
                    )
                };
                if let Some(call) = ctx.nested_calls.get(&leaf)
                    && !formal.has_error(ctx.db)
                    && !vlie_inference_overload_applicability::call_constraints::resolves_eagerly(
                        ctx, call, formal,
                    )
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
                        if !vlie_inference_receiver_lookup::callback_signatures::lambda_is_implicitly_typed(ctx, leaf)
                            || lambda_takes_no_parameters(ctx, leaf) =>
                    {
                        match vlie_inference_functional::functional_applicability::explicit_lambda(ctx, leaf)
                            .filter(|_| !bare)
                        {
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
                        match vlie_inference_overload_applicability::callable_reference_signatures::exact_method_ref_function_type(ctx, leaf)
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
    pub fn argument_of_pair(&self, pair: usize) -> Option<usize> {
        self.positions.get(pair).copied()
    }

    /// Whether every pair that stands for its argument's type alone has a
    /// known one: a contradiction found with one unknown could be about
    /// what that argument would have said (invariant 1). A formal parameter
    /// with an error type only disqualifies the call when it mentions a type
    /// parameter of `owner` (so inference for `owner` depends on that formal);
    /// unrelated erroneous formals leave the remaining pairs judgeable.
    pub fn standalone_known(&self, ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
        self.pairs.iter().enumerate().all(|(k, (param, arg))| {
            if let Some(formal) = self.formals.get(k)
                && formal.has_error(ctx.db)
            {
                return !formal.mentions_type_param_of(ctx.db, owner);
            }
            self.joined.iter().any(|j| j.pair == k)
                || self.pending.iter().any(|(p, _)| *p == k)
                || matches!(param.kind(ctx.db), TypeKind::Error)
                || (!arg.has_error(ctx.db)
                    && !vlie_inference_context::utils::type_contains_any_postponed(ctx, *arg))
        })
    }
}

/// Whether the invocation `expr_id`, its type arguments `solved` from its
/// arguments alone, applies only by an unchecked conversion (JLS 15.12.2.6,
/// 18.5.2.1): an argument reaches its instantiated formal, or an inferred
/// type its declared bound, only so. Selection records the same for the
/// lints once the invocation is typed, which is too late for its inference.
pub fn applies_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    arguments: &Arguments<'db>,
    declared_bounds: &[Vec<Type<'db>>],
    solved: &[Type<'db>],
) -> bool {
    vlie_inference_receiver_lookup::call_site::invocation_is_unchecked(ctx, expr_id)
        || arguments.pairs.iter().any(|&(formal, arg)| {
            !arg.has_error(ctx.db)
                && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(
                    ctx,
                    arg,
                    vlie_inference_context::utils::substitute_type_params(
                        ctx, owner, formal, solved,
                    ),
                )
        })
        || vlie_inference_candidate_preparation::candidate_preparation::bound_met_only_unchecked(
            ctx,
            owner,
            arguments.pairs.clone(),
            declared_bounds,
        )
}

/// Records what attributing the waiting argument `arg` at `pair` of the
/// invocation `path` reaches added, with the variables it fixed.
pub fn apply_attribution<'db>(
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

/// Completes each joined nested invocation that turned unchecked before
/// propagating on its own from its arguments without a target (JLS §18.5.2.1,
/// §15.12.2.6), passing its instantiated return type through
/// `walk/call.rs::erased_invocation_type` and replacing its joined context in
/// `arguments` with that erased result.
pub fn complete_unchecked_nested_calls<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    arguments: &mut Arguments<'db>,
    nested_unchecked: &[ExprId<'db>],
) -> bool {
    let db = ctx.db;
    let mut replaced = false;
    for &nested_call in nested_unchecked {
        mark_invocation_unchecked(ctx, nested_call);
        ctx.nested_calls.remove(&nested_call);
        if let Some(erased) = vlie_inference_invocation_checks::receiver_and_constructor_selection::retype_and_record_poly_argument::<Walk>(
            ctx,
            nested_call,
            Type::new_error(db),
        ) && replace_nested_call_in_joined(
            &mut arguments.joined,
            &mut arguments.pairs,
            nested_call,
            erased,
        ) {
            replaced = true;
        }
    }
    replaced
}

/// The `(parameter, argument)` pairs the constructor of `class` that the
/// constructor reference `arg` found adds against `target`: each of its
/// formal parameters, in `class`'s placeholders, met by the function type's
/// parameter type at its position, element by element past a variable-arity
/// constructor's fixed parameters (JLS 15.12.2.4). Empty when the
/// constructor or the function type can't be read.
pub fn constructor_pairs<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    class: TypeId<'db>,
    target: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let Some(&Some((owner, member_index))) = ctx.in_progress.method_ref_resolutions.get(arg) else {
        return Vec::new();
    };
    let Some((sam_params, _)) =
        vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(target, ctx)
    else {
        return Vec::new();
    };
    let Some(read) = vlie_type_relations::member_parameters::member_parameters(
        ctx.db,
        ctx.fim(),
        class,
        owner,
        member_index,
    ) else {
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

/// The formal parameter the argument at `index` of `count` meets, `arg_ty`
/// its type: past a variable-arity method's fixed parameters the element
/// type, unless a lone argument there is already an array, which is the
/// array passed whole (JLS 15.12.2.4, 15.12.4.2).
pub fn formal_at<'db>(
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
    if count == params.len()
        && vlie_inference_overload_applicability::call_constraints::single_vararg_binds_array(
            db, arg_ty, last,
        )
    {
        return Some(last);
    }
    match last.kind(db) {
        TypeKind::Array(element) => Some(*element),
        _ => Some(last),
    }
}

/// The type of the Java call `call` through a receiver, typed `typed`
/// through the method its recorded selection types it by
/// ([`CallSelectionOps::invocation_type`](vlie_inference_overload_applicability::overload_selection::CallSelectionOps::invocation_type)).
pub fn invocation_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    typed: InferTy<'db>,
) -> InferTy<'db> {
    match ctx.receiver_selections.get(&call) {
        Some(made) => made.selection.invocation_type(ctx, typed),
        None => typed,
    }
}

/// The invocation the waiting argument `w` belongs to, with its variables
/// as `sol` resolved them.
pub fn owner_of<'db>(
    db: &'db dyn vlie_salsa::Db,
    arguments: &Arguments<'db>,
    w: &Waiting<'db>,
    owner: TypeId<'db>,
    count: usize,
    sol: &vlie_inference_overload_applicability::call_constraints::Solution<'db>,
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

/// The class instance creation an inexact constructor reference to a
/// generic class written raw, `LinkedHashMap::new`, stands for, as the
/// result of its function type `target`: the class with fresh variables for
/// its type arguments, each with its declared bounds, which join the
/// invocation's context (JLS 15.13.1, 18.2.1), as a diamond's do, and the
/// constructor the reference found, whose parameters meet the function
/// type's, as a diamond's arguments meet its constructor's, so `Box::new`
/// for `Box<T extends Comparable<T>>(T)` against `Function<String, R>` makes
/// a `Box<String>`. `None` for any other reference.
pub fn raw_generic_constructor_reference<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    target: Type<'db>,
) -> Option<NestedCall<'db>> {
    let db = ctx.db;
    let site =
        vlie_inference_overload_applicability::callable_reference_signatures::reference_site(
            ctx, arg,
        )?;
    if site.name != "new"
        || !vlie_type_hierarchy::supertypes::is_raw_class_type(db, ctx.view, site.qualifier())
    {
        return None;
    }
    let tid = site.tid;
    let count = vlie_hir_queries::class_type_params(db, ctx.view, tid)
        .len()
        .min(usize::from(u16::MAX));
    if count == 0 {
        return None;
    }
    let declared_bounds = (0..count)
        .map(|i| {
            vlie_type_hierarchy::declared_bounds::declared_bound_types(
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
                    vlie_type_model::TypeArg::Invariant(placeholder(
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

/// Records each conditional or `switch` argument split into its results as
/// having the type its formal gives it, the type of a poly conditional or
/// switch expression in an invocation context (JLS 15.25.3, 15.28.1).
pub fn record_split_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    arguments: &Arguments<'db>,
    args: &[ExprId<'db>],
    formal_of: impl Fn(&InferenceContext<'db>, usize) -> Option<Type<'db>>,
) {
    for (k, &position) in arguments.positions.iter().enumerate() {
        let Some(&arg) = args.get(position) else {
            continue;
        };
        if arguments.exprs[k] == arg
            || !vlie_inference_type_attribution::application_diagnostics::met_by_form(ctx, arg)
        {
            continue;
        }
        if let Some(formal) = formal_of(ctx, k)
            && !formal.has_error(ctx.db)
        {
            let recorded =
                vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
                    ctx.db, ctx.view, formal,
                );
            ctx.in_progress
                .record_expr(arg, InferTy::Resolved(recorded));
        }
    }
}

/// Types the method reference `arg` against `target`, a function type, as
/// its compile-time declaration for that function type gives it (JLS
/// 15.13.1, 15.13.2), and records it; `None` when it has no type.
pub fn type_method_ref<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        vlie_inference_callback_attribution::method_reference_attribution::infer_method_ref_combine::<
            Walk,
        >(ctx, arg, receiver, type_ref.as_ref(), &method_name);
    ctx.pop_expected();
    if let Some(target) = ctx.functional_targets.get_mut(&arg) {
        *target = vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
            ctx.db, ctx.view, *target,
        );
    }
    // Return the live type to the solver, but record its projected SAM type.
    let recorded = match ty {
        InferTy::Resolved(t) => InferTy::Resolved(
            vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
                ctx.db, ctx.view, t,
            ),
        ),
        _ => ty.clone(),
    };
    ctx.in_progress.record_expr(arg, recorded);
    match ty {
        InferTy::Resolved(t) => Some(t),
        _ => None,
    }
}

/// Every argument still waiting in `arguments` and in the nested
/// invocations joined to it, at any depth, those a joined lambda returns
/// among them.
pub fn waiting_arguments<'db>(arguments: &Arguments<'db>) -> Vec<Waiting<'db>> {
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
