// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Part 1 of `solve`.

use super::*;

/// Fresh variables in `sess` for the type parameters `owner`'s placeholders
/// stand for, a nested call's or a referenced method's, each with its
/// `declared_bounds` (JLS 18.1.3) and the `throws` bound where `throws` names
/// it, as the types that stand for them.
pub(super) fn fresh_vars<'db>(
    ctx: &InferenceContext<'db>,
    policy: &dyn InferencePolicy<'db>,
    sess: &mut InferenceSession<'db>,
    owner: TypeId<'db>,
    declared_bounds: &[Vec<Type<'db>>],
    throws: &[u16],
    call: Option<vlie_hir_queries::ExprId<'db>>,
) -> Vec<Type<'db>> {
    let db = ctx.db;
    let ids: Vec<InferVarId> = (0..declared_bounds.len())
        .map(|index| vlie_inference_context::pcla::candidate_var(ctx, sess, call, index))
        .collect();
    let var_tys: Vec<Type<'db>> = ids.iter().map(|id| sess.var_type(db, *id)).collect();
    let to_vars = |t: Type<'db>| {
        vlie_inference_context::utils::substitute_type_params(ctx, owner, t, &var_tys)
    };
    let is_java = vlie_inference_context::utils::is_java(ctx);
    if is_java {
        for index in throws {
            if let Some(id) = ids.get(usize::from(*index)) {
                sess.mark_throws(*id);
            }
        }
    } else {
        for (index, tp) in vlie_hir_queries::class_type_params(db, ctx.view, owner)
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
    for (id, declared) in ids.iter().zip(declared_bounds) {
        let declared: &[Type<'db>] = if vlie_type_hierarchy::declared_bounds::bound_is_erroneous(
            db, ctx.view, owner, declared,
        ) {
            &[]
        } else {
            declared
        };
        let declared: Vec<Type<'db>> = declared
            .iter()
            .map(|b| to_vars(*b))
            .filter(|b| {
                if is_java {
                    !b.has_error(ctx.db)
                } else {
                    !contains_unresolved_type(ctx.db, *b)
                }
            })
            .collect();
        let initial = match sess.var(*id) {
            Some(var) => policy.initial_bounds(db, var, &declared),
            None => continue,
        };
        for b in initial {
            sess.push_bound(*id, b);
        }
    }
    var_tys
}

/// Join call.
pub(super) fn join_call<'db>(
    ctx: &InferenceContext<'db>,
    policy: &dyn InferencePolicy<'db>,
    state: JoinState<'_, 'db>,
    call: &NestedCall<'db>,
    source: BoundSource,
) -> Type<'db> {
    let JoinState {
        sess,
        joined_vars,
        nested_owners,
        minimize,
        deferred,
    } = state;
    let db = ctx.db;
    // Drain bounds queued by the enclosing invocation under its own owner
    // before switching to the nested call's owner, so enclosing unchecked
    // conversions are never attributed to the nested call.
    if vlie_inference_context::utils::is_java(ctx) {
        sess.incorporate(db, policy);
    }
    let owner_slot = nested_owners.len();
    let owner_id = u32::try_from(owner_slot + 1).unwrap_or(u32::MAX);
    nested_owners.push((owner_id, call.call, false));
    let prev_owner = sess.current_owner;
    sess.current_owner = owner_id;
    let first = sess.var_count();
    let var_tys = fresh_vars(
        ctx,
        policy,
        sess,
        call.owner,
        &call.declared_bounds,
        &call.throws,
        (!vlie_inference_context::utils::is_java(ctx)).then_some(call.call),
    );
    let ids: Vec<InferVarId> = var_tys.iter().filter_map(|t| sess.var_of(db, *t)).collect();
    joined_vars.push((call.call, ids.clone()));
    // The inputs the enclosing check phase resolved before it attributed a
    // lambda of this call keep that instantiation (JLS 18.5.2.2).
    for &(index, ty) in &call.exact {
        if matches!(ty.kind(db), TypeKind::Error)
            || vlie_inference_context::utils::type_contains_any_postponed(ctx, ty)
        {
            continue;
        }
        if let Some(id) = ids.get(usize::from(index)) {
            sess.push_bound(*id, Bound::equal(ty, BoundSource::Explicit));
        }
    }
    let to_vars = |t: Type<'db>| {
        vlie_inference_context::utils::substitute_type_params(ctx, call.owner, t, &var_tys)
    };
    vlie_inference_context::pcla::import_bounds(ctx, sess, &ids, &call.recorded, Some(source));
    let mut own_deferred: Vec<InferVarId> = Vec::new();
    for &(k, _) in &call.pending {
        if let Some((param, _)) = call.pairs.get(k) {
            own_deferred.extend(sess.vars_in(db, to_vars(*param)));
        }
    }
    for (k, (param, arg)) in call.pairs.iter().enumerate() {
        if let Some(j) = call.joined.iter().find(|j| j.pair == k) {
            join_argument(
                ctx,
                policy,
                JoinState {
                    sess,
                    joined_vars,
                    nested_owners,
                    minimize,
                    deferred: &mut own_deferred,
                },
                j,
                *param,
                &to_vars,
                source,
            );
            continue;
        }
        let is_java = vlie_inference_context::utils::is_java(ctx);
        let arg_postponed = vlie_inference_context::utils::type_contains_any_postponed(ctx, *arg);
        let mut param = to_vars(as_function_type(ctx, *param, *arg));
        let pcla_pair = !is_java
            && (arg_postponed
                || vlie_inference_context::utils::type_contains_any_postponed(ctx, param));
        if pcla_pair {
            param = vlie_inference_context::pcla::translate_type(ctx, sess, param);
        }
        // An argument with an unknown part still says what it can, as in the
        // enclosing call's own pairs: a callback whose echoed parameters were
        // dropped bounds the call's variables by its result.
        if (!pcla_pair && !ids.iter().any(|id| sess.mentions(db, param, *id)))
            || matches!(arg.kind(db), TypeKind::Error)
            || (is_java && arg_postponed)
        {
            continue;
        }
        let arg = if is_java {
            capture_java_argument(ctx, *arg, param, k)
        } else {
            let site = sess.next_joined_capture_site();
            capture_kotlin_argument(ctx, *arg, param, site)
        };
        let arg = if pcla_pair {
            vlie_inference_context::pcla::translate_type(ctx, sess, arg)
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
                rel: Rel::Compatible,
                source,
            },
        );
    }
    // Incorporate this nested call's own constraints under its own owner ID
    // before returning to the enclosing invocation so unchecked conversions
    // inside the nested call are attributed to it, not to the enclosing call.
    if vlie_inference_context::utils::is_java(ctx) {
        sess.incorporate(db, policy);
    }
    let nested_is_unchecked =
        vlie_inference_context::utils::is_java(ctx) && sess.is_unchecked(owner_id);
    sess.current_owner = prev_owner;
    // JLS §18.5.2.1 / §15.12.2.6: a nested invocation applicable only via an
    // unchecked conversion does not propagate to the enclosing invocation;
    // the caller completes it on its own without a target and applies
    // `erased_invocation_type` before re-solving.
    if nested_is_unchecked {
        nested_owners[owner_slot].2 = true;
    }
    // javac captures a propagated return type outright (`Infer.
    // generateReturnConstraints`, whose result info's type holds the
    // enclosing call's variables), so `Collectors.toList()`'s
    // `Collector<T, ?, List<T>>` meets `Collector<? super T, A, R>` as
    // `Collector<α, CAP, List<α>>` and `A` is that capture.
    let site = argument_capture_site(source);
    let ret = to_vars(call.ret);
    if vlie_inference_context::utils::is_java(ctx) && minimize != Minimize::Whole {
        let mut roots = sess.vars_in(db, ret);
        if minimize == Minimize::ToCheck {
            roots.extend(&own_deferred);
            roots.extend(
                call.throws
                    .iter()
                    .filter_map(|&index| ids.get(usize::from(index)).copied()),
            );
        }
        if sess.has_var_outside(first, &roots) {
            sess.incorporate(db, policy);
            sess.minimize(db, first, &roots);
        }
    }
    deferred.extend(own_deferred);
    if vlie_inference_context::utils::is_java(ctx) {
        capture_propagated_return(ctx, sess, ret, site)
    } else {
        ret
    }
}

/// Capture a propagated nested call's return type before it meets the enclosing
/// call's parameter: ground wildcards (such as `Collectors.toList()`'s `?`) and
/// `? super` wildcards are captured via
/// [`vlie_inference_context::utils::capture_java_type`], while a covariant
/// wildcard whose bound mentions an inference variable
/// (`Class<? extends α>`) stays uncaptured so `reduce_type_argument` matches
/// javac's `Infer.generateReturnConstraints` (`g(toClass(c))` with
/// `<T> Class<? extends T> toClass(Class<T>)`).
pub(super) fn capture_propagated_return<'db>(
    ctx: &InferenceContext<'db>,
    sess: &InferenceSession<'db>,
    ret: Type<'db>,
    site: vlie_type_model::CaptureSite,
) -> Type<'db> {
    let db = ctx.db;
    let TypeKind::Applied { base, args, outer } = ret.kind(db) else {
        return ret;
    };
    let has_improper_covariant = args
        .iter()
        .any(|a| matches!(a, TypeArg::Covariant(t) if !sess.is_ground(db, *t)));
    if !has_improper_covariant {
        return vlie_inference_context::utils::capture_java_type(ctx, ret, site);
    }
    let captured = vlie_inference_context::utils::capture_java_type(ctx, ret, site);
    let TypeKind::Applied {
        args: captured_args,
        ..
    } = captured.kind(db)
    else {
        return captured;
    };
    let merged: Box<[TypeArg<'db>]> = args
        .iter()
        .zip(captured_args.iter())
        .map(|(orig, cap)| match orig {
            TypeArg::Covariant(t) if !sess.is_ground(db, *t) => orig.clone(),
            _ => cap.clone(),
        })
        .collect();
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args: merged,
            outer: *outer,
        },
        ret.nullability(db),
    )
}

/// Whether the Java invocation `call`, an argument whose parameter is
/// `target`, resolves its return variable before it meets `target` (JLS
/// 18.5.2.1), so it joins no enclosing inference: javac's `shouldPropagate`
/// refuses to propagate it. The test reads the bound set the call's own
/// arguments give ([`vlie_inference_constraints_java::needs_eager_resolution`]).
pub fn resolves_eagerly<'db>(
    ctx: &InferenceContext<'db>,
    call: &NestedCall<'db>,
    target: Type<'db>,
) -> bool {
    let db = ctx.db;
    if !vlie_inference_context::utils::is_java(ctx)
        || !matches!(call.ret.kind(db), TypeKind::TypeParam { owner, .. } if *owner == call.owner)
    {
        return false;
    }
    let mut sess = InferenceSession::new(ctx.view);
    let ret = join_call(
        ctx,
        &JavaPolicy,
        JoinState {
            sess: &mut sess,
            joined_vars: &mut Vec::new(),
            nested_owners: &mut Vec::new(),
            minimize: Minimize::Whole,
            deferred: &mut Vec::new(),
        },
        call,
        BoundSource::Argument(0),
    );
    sess.incorporate(db, &JavaPolicy);
    sess.var_of(db, ret).is_some_and(|var| {
        vlie_inference_constraints_java::needs_eager_resolution(db, &sess, var, target)
    })
}

/// JLS 18.5.2.1's third case for the invocation whose session is `sess`, its
/// return type the variable `ret` and its target `target`: when the bound
/// set calls for it, `ret` is resolved first, on a copy of the set, and its
/// instantiation fixed, and the constraint that remains is its capture
/// against `target`. `None` leaves the return type to meet `target` as it
/// is, `‹R θ → T›`.
pub(super) fn eager_return<'db>(
    ctx: &InferenceContext<'db>,
    policy: &dyn InferencePolicy<'db>,
    sess: &mut InferenceSession<'db>,
    ret: Type<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    let db = ctx.db;
    let var = sess.var_of(db, ret)?;
    sess.incorporate(db, policy);
    if sess.inconsistent
        || sess.unsettled
        || !vlie_inference_constraints_java::needs_eager_resolution(db, sess, var, target)
    {
        return None;
    }
    let mut early = sess.clone();
    early.solve(db, policy, CompletionMode::Full);
    if early.inconsistent || early.unsettled {
        return None;
    }
    let kept = Kept {
        object: vlie_inference_context::utils::object_type(db, ctx.view),
        captures: &[],
        expressions: true,
        all: false,
    };
    let instantiation = early
        .var(var)
        .and_then(|v| v.instantiation)
        .map(|t| close(db, &early, &kept, t, &mut Closing::default()))
        .filter(|t| !t.has_error(ctx.db))?;
    sess.fix(db, policy, var, instantiation);
    Some(vlie_inference_context::utils::capture_java_type(
        ctx,
        instantiation,
        vlie_type_model::CaptureSite::Resolution(var),
    ))
}

/// Whether `t`, an instantiation in `sess`, is a type a program could write
/// (javac's `Check.checkDenotable`): no capture (JLS 5.1.10) and no
/// intersection appears in it, read through each variable it is fixed to.
pub(super) fn is_denotable<'db>(
    db: &'db dyn vlie_salsa::Db,
    sess: &InferenceSession<'db>,
    t: Type<'db>,
) -> bool {
    let mut work = vec![t];
    let mut seen: rustc_hash::FxHashSet<Type<'db>> = rustc_hash::FxHashSet::default();
    while let Some(cur) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Captured { .. } | TypeKind::Intersection(_) => return false,
            TypeKind::InferVar { id, .. } => {
                if let Some(inst) = sess.var(*id).and_then(|v| v.instantiation) {
                    work.push(inst);
                }
            }
            TypeKind::Applied { args, outer, .. } => {
                if let Some(o) = outer {
                    work.push(*o);
                }
                for a in args.iter() {
                    if let Some(x) = a.inner() {
                        work.push(x);
                    }
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    work.push(*r);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            _ => {}
        }
    }
    true
}

/// JLS 18.5.2.1: a return type `G<A1, ..., An>` with a wildcard argument
/// meets its target as `G<β1, ..., βn>`, each wildcard's `β` a fresh variable
/// of the bound `G<β1, ..., βn> = capture(G<A1, ..., An>)`, so the target
/// bounds the capture and not the wildcard. Any other return type is `ret`.
pub(super) fn capture_bound<'db>(
    ctx: &InferenceContext<'db>,
    sess: &mut InferenceSession<'db>,
    ret: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    let TypeKind::Applied { base, args, outer } = ret.kind(db) else {
        return ret;
    };
    if args.iter().all(|a| matches!(a, TypeArg::Invariant(_))) {
        return ret;
    }
    let decl = ctx.type_decl(*base);
    let args: Box<[TypeArg<'db>]> = args
        .iter()
        .enumerate()
        .map(|(i, a)| {
            if matches!(a, TypeArg::Invariant(_)) {
                return a.clone();
            }
            let Ok(index) = u16::try_from(i) else {
                return a.clone();
            };
            // Only a bound naming a class that takes no type argument and
            // mentions no other type parameter is read, so it is exact.
            let declared = match decl.type_param_bounds(db, i).as_ref() {
                [bound]
                    if decl.type_param_bound_vars(db, i).is_empty()
                        && vlie_hir_queries::class_type_params(db, ctx.view, *bound).is_empty() =>
                {
                    Some(Type::new(
                        db,
                        TypeKind::Applied {
                            base: *bound,
                            args: Box::new([]),
                            outer: None,
                        },
                        vlie_type_model::Nullability::Unknown,
                    ))
                }
                _ => None,
            };
            let beta = sess.new_var(InferVarFlavour::Invocation);
            sess.mark_captured(
                beta,
                vlie_inference_constraints::CaptureOf {
                    owner: *base,
                    index,
                    wildcard: a.clone(),
                    declared,
                },
            );
            // JLS 18.3.2: the declared bound of the type parameter bounds
            // its capture variable, as JLS 18.1.3 bounds any variable.
            if let Some(declared) =
                declared.filter(|d| !d.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject))
            {
                sess.push_bound(beta, Bound::upper(declared, BoundSource::DeclaredBound));
            }
            TypeArg::Invariant(sess.var_type(db, beta))
        })
        .collect();
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args,
            outer: *outer,
        },
        ret.nullability(db),
    )
}

/// What `t` is fixed to, through any chain of variables fixed to variables;
/// a variable met again on the chain, which two variables fixed to each
/// other form, ends it at `t`.
fn fixed_through<'db>(
    db: &'db dyn vlie_salsa::Db,
    sess: &InferenceSession<'db>,
    t: Type<'db>,
) -> Type<'db> {
    let mut seen: Vec<InferVarId> = Vec::new();
    let mut t = t;
    while let TypeKind::InferVar { id, .. } = t.kind(db) {
        if seen.contains(id) {
            break;
        }
        seen.push(*id);
        match sess.var(*id).and_then(|v| v.instantiation) {
            Some(next) => t = next,
            None => break,
        }
    }
    t
}

/// The capture `t` is, or is fixed to.
fn resolved_capture<'db>(
    db: &'db dyn vlie_salsa::Db,
    sess: &InferenceSession<'db>,
    t: Type<'db>,
) -> Option<Type<'db>> {
    let t = fixed_through(db, sess, t);
    matches!(t.kind(db), TypeKind::Captured { .. }).then_some(t)
}

/// Every capture `t` mentions, at any depth. Iterative and DAG-memoized so
/// shared or deeply nested types never blow the stack or repeat subtrees.
pub(super) fn collect_captures<'db>(
    db: &'db dyn vlie_salsa::Db,
    t: Type<'db>,
    out: &mut Vec<Type<'db>>,
) {
    let mut work = vec![t];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(cur) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !visited.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            captured @ TypeKind::Captured { .. } => {
                if !out.contains(&cur) {
                    out.push(cur);
                }
                work.extend(captured.capture_bounds());
            }
            TypeKind::Applied { args, outer, .. } => {
                if let Some(o) = outer {
                    work.push(*o);
                }
                for a in args.iter() {
                    if let Some(inner) = a.inner() {
                        work.push(inner);
                    }
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    work.push(*r);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            _ => {}
        }
    }
}

/// Whether a capture minted at `site` outlives the invocation being solved:
/// an expression's own capture is part of that expression's type, which the
/// body's result keeps (ADR-0610).
fn outlives_invocation(site: vlie_type_model::CaptureSite) -> bool {
    matches!(site, vlie_type_model::CaptureSite::Expression(_))
}

/// What [`close`] is inside of while it reads `t`: each is met again where a
/// bound leads back to it.
pub struct Closing<'db> {
    /// The variables whose instantiation is being read.
    pub vars: Vec<InferVarId>,
    /// The captures whose upper bound is being read.
    pub captures: Vec<Type<'db>>,
    /// Per-active-context memo stack: index `0` is top-level (no active var or
    /// capture), and entering a var or capture pushes a fresh scoped memo so
    /// shared DAGs inside an instantiation or capture bound close in O(|DAG|)
    /// without cross-context cache pollution.
    pub memos: Vec<rustc_hash::FxHashMap<Type<'db>, Type<'db>>>,
}

impl<'db> Default for Closing<'db> {
    fn default() -> Self {
        Self {
            vars: Vec::new(),
            captures: Vec::new(),
            memos: vec![rustc_hash::FxHashMap::default()],
        }
    }
}

impl<'db> Closing<'db> {
    /// Whether `t` mentions a capture whose bound is being read.
    fn mentioned_in(&self, db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> bool {
        let mut captures = Vec::new();
        collect_captures(db, t, &mut captures);
        captures.iter().any(|c| self.captures.contains(c))
    }

    fn memo_get(&self, t: Type<'db>) -> Option<Type<'db>> {
        self.memos.last().and_then(|m| m.get(&t).copied())
    }

    fn memo_insert(&mut self, t: Type<'db>, closed: Type<'db>) {
        if let Some(m) = self.memos.last_mut() {
            m.insert(t, closed);
        }
    }
}

/// The captures [`close`] keeps as themselves, and what it makes of the
/// others.
pub struct Kept<'a, 'db> {
    /// `Object`, which a capture met again within its own bound becomes
    /// outside a type argument (JLS 4.10.5).
    pub object: Type<'db>,
    /// The captures of the enclosing invocation a poly argument's re-typing
    /// meets (ADR-0541).
    pub captures: &'a [Type<'db>],
    /// Whether an expression's own capture stays itself (ADR-0610): in every
    /// solve but a nested call's applicability solve, whose variables the
    /// enclosing call would grow past the capture in javac's joint inference
    /// (JLS 18.5.2), which a separate solve can't do, so there it closes to
    /// its bound as an invocation's own capture does.
    pub expressions: bool,
    /// Whether every capture stays itself: what the check phase fixes a
    /// lambda's input variables to keeps an argument's capture until the
    /// invocation is resolved (JLS 18.5.2.2, REQ-5835).
    pub all: bool,
}

/// Whether `t` is a capture an expression's type carries.
fn is_expression_capture<'db>(db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> bool {
    matches!(t.kind(db), TypeKind::Captured { site, .. } if outlives_invocation(*site))
}

/// `t` with every fixed variable of `sess` replaced by its instantiation, and
/// no variable of `sess` left in it. A capture an invocation made becomes
/// the wildcard it captured in a type-argument position and its upper bound
/// elsewhere, the type a member access on it sees (JLS 4.9), because it is
/// fresh to that invocation and never outlives it; a capture an argument
/// expression's type carries stays itself (ADR-0610).
///
/// A variable can be instantiated to a type that mentions another variable —
/// or itself, for an F-bounded `B extends Builder<M, B>` resolved from its
/// declared bound. A variable still open, or one met again inside its own
/// expansion, becomes a wildcard in type-argument position (§18.4 would
/// instantiate it to a fresh capture bounded by its own bound, and a wildcard
/// is the nearest type this model has) and `Error` anywhere else. The
/// session's variables must never reach the walker, whose own inference
/// variables share the id space. A capture in `kept`, one the enclosing
/// invocation made, stays itself, also where the bound of another leads to
/// it. A capture whose bound leads back to it projects there as JLS 4.10.5
/// has it: to `?` as a type argument and to `Object` elsewhere.
enum AppliedArgPlan<'db> {
    Fixed(TypeArg<'db>),
    KeptCapture,
    ProjectedCapture {
        has_lower: bool,
        upper_is_object: bool,
    },
    Normal {
        was_infer_var: bool,
        rebuild: fn(Type<'db>) -> TypeArg<'db>,
    },
}

/// Closeframe.
enum CloseFrame<'db> {
    Enter(Type<'db>),
    FinishVar {
        orig: Type<'db>,
    },
    FinishKeptCapture {
        orig: Type<'db>,
        count: usize,
    },
    FinishCaptureUpper {
        orig: Type<'db>,
    },
    FinishApplied {
        orig: Type<'db>,
        base: TypeId<'db>,
        has_outer: bool,
        plans: Vec<AppliedArgPlan<'db>>,
    },
    FinishArray {
        orig: Type<'db>,
    },
    FinishIntersection {
        orig: Type<'db>,
        count: usize,
    },
    FinishFunction {
        orig: Type<'db>,
        has_receiver: bool,
        param_count: usize,
        suspend: bool,
    },
    FinishFlexible {
        orig: Type<'db>,
    },
}

/// Close.
pub fn close<'db>(
    db: &'db dyn vlie_salsa::Db,
    sess: &InferenceSession<'db>,
    kept: &Kept<'_, 'db>,
    root: Type<'db>,
    closing: &mut Closing<'db>,
) -> Type<'db> {
    let mut stack: Vec<CloseFrame<'db>> = vec![CloseFrame::Enter(root)];
    let mut results: Vec<Type<'db>> = Vec::new();

    while let Some(frame) = stack.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        match frame {
            CloseFrame::Enter(t) => {
                if let Some(cached) = closing.memo_get(t) {
                    results.push(cached);
                    continue;
                }
                match t.kind(db) {
                    captured @ TypeKind::Captured { site, .. }
                        if kept.all
                            || kept.captures.contains(&t)
                            || kept.expressions && outlives_invocation(*site) =>
                    {
                        if !t.has_infer_var(db) {
                            closing.memo_insert(t, t);
                            results.push(t);
                        } else if closing.captures.contains(&t) {
                            // Never leak an unclosed `InferVar` inside a cyclic
                            // kept capture: break the cycle to `Object`.
                            results.push(kept.object);
                        } else {
                            let bounds: Vec<Type<'db>> = captured.capture_bounds().collect();
                            closing.captures.push(t);
                            closing.memos.push(rustc_hash::FxHashMap::default());
                            stack.push(CloseFrame::FinishKeptCapture {
                                orig: t,
                                count: bounds.len(),
                            });
                            for b in bounds.into_iter().rev() {
                                stack.push(CloseFrame::Enter(b));
                            }
                        }
                    }
                    TypeKind::InferVar { id, .. } if sess.var(*id).is_some() => {
                        match sess.var(*id).and_then(|v| v.instantiation) {
                            Some(inst) if !closing.vars.contains(id) => {
                                closing.vars.push(*id);
                                closing.memos.push(rustc_hash::FxHashMap::default());
                                stack.push(CloseFrame::FinishVar { orig: t });
                                stack.push(CloseFrame::Enter(inst));
                            }
                            _ => {
                                let err = Type::new_error(db);
                                closing.memo_insert(t, err);
                                results.push(err);
                            }
                        }
                    }
                    TypeKind::Captured { .. } if closing.captures.contains(&t) => {
                        let result = if t.nullability(db) == vlie_type_model::Nullability::Nullable
                        {
                            kept.object.or_null(db)
                        } else {
                            kept.object
                        };
                        results.push(result);
                    }
                    TypeKind::Captured { upper, .. } => {
                        let upper = t.captured_upper(db).unwrap_or(*upper);
                        closing.captures.push(t);
                        closing.memos.push(rustc_hash::FxHashMap::default());
                        stack.push(CloseFrame::FinishCaptureUpper { orig: t });
                        stack.push(CloseFrame::Enter(upper));
                    }
                    TypeKind::Applied { base, args, outer } => {
                        let base = *base;
                        let outer = *outer;
                        let mut plans = Vec::with_capacity(args.len());
                        let mut children = Vec::new();
                        if let Some(o) = outer {
                            children.push(o);
                        }
                        for a in args.iter() {
                            let (inner, rebuild): (Type<'db>, fn(Type<'db>) -> TypeArg<'db>) =
                                match a {
                                    TypeArg::Invariant(x) => (*x, TypeArg::Invariant),
                                    TypeArg::Covariant(x) => (*x, TypeArg::Covariant),
                                    TypeArg::Contravariant(x) => (*x, TypeArg::Contravariant),
                                    TypeArg::Star => {
                                        plans.push(AppliedArgPlan::Fixed(TypeArg::Star));
                                        continue;
                                    }
                                };
                            if let TypeArg::Invariant(x) = a
                                && let Some(capture) = resolved_capture(db, sess, *x)
                                && let TypeKind::Captured { upper, lower, .. } = capture.kind(db)
                            {
                                if kept.all
                                    || kept.captures.contains(&capture)
                                    || kept.expressions && is_expression_capture(db, capture)
                                {
                                    if capture.has_infer_var(db) {
                                        plans.push(AppliedArgPlan::KeptCapture);
                                        children.push(capture);
                                    } else {
                                        plans.push(AppliedArgPlan::Fixed(TypeArg::Invariant(
                                            capture,
                                        )));
                                    }
                                    continue;
                                }
                                if closing.captures.contains(&capture) {
                                    plans.push(AppliedArgPlan::Fixed(TypeArg::Star));
                                    continue;
                                }
                                plans.push(AppliedArgPlan::ProjectedCapture {
                                    has_lower: lower.is_some(),
                                    upper_is_object: upper
                                        .is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
                                        || (upper
                                            .is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                                            && upper.nullability(db)
                                                == vlie_type_model::Nullability::Nullable),
                                });
                                children.push(lower.unwrap_or(capture));
                                continue;
                            }
                            let resolved_inner = fixed_through(db, sess, inner);
                            if matches!(a, TypeArg::Covariant(_))
                                && closing.captures.contains(&resolved_inner)
                                || matches!(a, TypeArg::Contravariant(_))
                                    && closing.mentioned_in(db, resolved_inner)
                            {
                                plans.push(AppliedArgPlan::Fixed(TypeArg::Star));
                                continue;
                            }
                            plans.push(AppliedArgPlan::Normal {
                                was_infer_var: matches!(inner.kind(db), TypeKind::InferVar { .. }),
                                rebuild,
                            });
                            children.push(inner);
                        }
                        stack.push(CloseFrame::FinishApplied {
                            orig: t,
                            base,
                            has_outer: outer.is_some(),
                            plans,
                        });
                        for child in children.into_iter().rev() {
                            stack.push(CloseFrame::Enter(child));
                        }
                    }
                    TypeKind::Array(elem) => {
                        let elem = *elem;
                        stack.push(CloseFrame::FinishArray { orig: t });
                        stack.push(CloseFrame::Enter(elem));
                    }
                    TypeKind::Intersection(parts) => {
                        stack.push(CloseFrame::FinishIntersection {
                            orig: t,
                            count: parts.len(),
                        });
                        for &p in parts.iter().rev() {
                            stack.push(CloseFrame::Enter(p));
                        }
                    }
                    TypeKind::Function {
                        receiver,
                        params,
                        ret,
                        suspend,
                    } => {
                        let receiver = *receiver;
                        let ret = *ret;
                        let suspend = *suspend;
                        stack.push(CloseFrame::FinishFunction {
                            orig: t,
                            has_receiver: receiver.is_some(),
                            param_count: params.len(),
                            suspend,
                        });
                        stack.push(CloseFrame::Enter(ret));
                        for &p in params.iter().rev() {
                            stack.push(CloseFrame::Enter(p));
                        }
                        if let Some(r) = receiver {
                            stack.push(CloseFrame::Enter(r));
                        }
                    }
                    TypeKind::Flexible { lower, upper } => {
                        let (lower, upper) = (*lower, *upper);
                        stack.push(CloseFrame::FinishFlexible { orig: t });
                        stack.push(CloseFrame::Enter(upper));
                        stack.push(CloseFrame::Enter(lower));
                    }
                    _ => {
                        closing.memo_insert(t, t);
                        results.push(t);
                    }
                }
            }
            CloseFrame::FinishVar { orig } => {
                closing.vars.pop();
                closing.memos.pop();
                let closed = results.pop().unwrap_or_else(|| Type::new_error(db));
                let result = InferenceSession::occurrence(db, orig, closed);
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishKeptCapture { orig, count } => {
                closing.captures.pop();
                closing.memos.pop();
                let start = results.len() - count;
                let mut drained = results.drain(start..);
                let kind = orig
                    .kind(db)
                    .map_capture_bounds(|b| drained.next().unwrap_or(b));
                drop(drained);
                let result = Type::new(db, kind, orig.nullability(db));
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishCaptureUpper { orig } => {
                closing.captures.pop();
                closing.memos.pop();
                let closed = results.pop().unwrap_or(kept.object);
                let result = if orig.nullability(db) == vlie_type_model::Nullability::Nullable {
                    closed.or_null(db)
                } else {
                    closed
                };
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishApplied {
                orig,
                base,
                has_outer,
                plans,
            } => {
                let child_count = usize::from(has_outer)
                    + plans
                        .iter()
                        .filter(|p| !matches!(p, AppliedArgPlan::Fixed(_)))
                        .count();
                let start = results.len() - child_count;
                let mut drained = results.drain(start..);
                let outer = has_outer.then(|| drained.next().unwrap_or(kept.object));
                let args: Box<[TypeArg<'db>]> = plans
                    .into_iter()
                    .map(|plan| match plan {
                        AppliedArgPlan::Fixed(arg) => arg,
                        AppliedArgPlan::KeptCapture => {
                            TypeArg::Invariant(drained.next().unwrap_or(kept.object))
                        }
                        AppliedArgPlan::ProjectedCapture {
                            has_lower,
                            upper_is_object,
                        } => {
                            let bound = drained.next().unwrap_or_else(|| Type::new_error(db));
                            if matches!(bound.kind(db), TypeKind::Error) {
                                TypeArg::Invariant(bound)
                            } else if has_lower {
                                TypeArg::Contravariant(bound)
                            } else if upper_is_object {
                                TypeArg::Star
                            } else {
                                TypeArg::Covariant(bound)
                            }
                        }
                        AppliedArgPlan::Normal {
                            was_infer_var,
                            rebuild,
                        } => {
                            let closed = drained.next().unwrap_or_else(|| Type::new_error(db));
                            if matches!(closed.kind(db), TypeKind::Error) && was_infer_var {
                                TypeArg::Star
                            } else {
                                rebuild(closed)
                            }
                        }
                    })
                    .collect();
                drop(drained);
                let result = Type::new(
                    db,
                    TypeKind::Applied { base, args, outer },
                    orig.nullability(db),
                );
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishArray { orig } => {
                let elem = results.pop().unwrap_or_else(|| Type::new_error(db));
                let result = Type::new(db, TypeKind::Array(elem), orig.nullability(db));
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishIntersection { orig, count } => {
                let start = results.len() - count;
                let parts: Box<[Type<'db>]> = results.drain(start..).collect();
                let result = Type::new(db, TypeKind::Intersection(parts), orig.nullability(db));
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishFunction {
                orig,
                has_receiver,
                param_count,
                suspend,
            } => {
                let start = results.len() - (usize::from(has_receiver) + param_count + 1);
                let mut drained = results.drain(start..);
                let receiver = has_receiver.then(|| drained.next().unwrap_or(kept.object));
                let params: Box<[Type<'db>]> = (&mut drained).take(param_count).collect();
                let ret = drained.next().unwrap_or_else(|| Type::new_error(db));
                drop(drained);
                let result = Type::new(
                    db,
                    TypeKind::Function {
                        receiver,
                        params,
                        ret,
                        suspend,
                    },
                    orig.nullability(db),
                );
                closing.memo_insert(orig, result);
                results.push(result);
            }
            CloseFrame::FinishFlexible { orig } => {
                let upper = results.pop().unwrap_or_else(|| Type::new_error(db));
                let lower = results.pop().unwrap_or_else(|| Type::new_error(db));
                let result = Type::new(
                    db,
                    TypeKind::Flexible { lower, upper },
                    orig.nullability(db),
                );
                closing.memo_insert(orig, result);
                results.push(result);
            }
        }
    }
    results.pop().unwrap_or(root)
}

/// `param` as a function type when `arg` is an already-typed lambda — Vlie's
/// native `TypeKind::Function` — and `param` a functional interface.
///
/// JLS §18.2.1 reduces a lambda against a functional interface through the
/// interface's function type; an explicitly typed Java lambda records its own
/// type as a `Function`, and so does a Kotlin lambda whose expected type is
/// no functional interface of its arity, so without this step the pair has no
/// common shape and the variables in the interface's return
/// position (`<R> map(MyFunc<T, R>)`'s `R`) get no bound at all. The
/// interface's own type arguments, placeholders included, are substituted into
/// the function type, so `reduce` sees the callee's variables where they were.
pub fn as_function_type<'db>(
    ctx: &InferenceContext<'db>,
    param: Type<'db>,
    arg: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    if !matches!(param.kind(db), TypeKind::Applied { .. }) {
        return param;
    }
    let (arg_has_receiver, arg_params_len) = match arg.kind(db) {
        TypeKind::Function {
            receiver, params, ..
        } => (receiver.is_some(), params.len()),
        _ => {
            match vlie_type_relations::subtype_checker::function_value_signature_in_view(
                db, ctx.view, arg, false,
            ) {
                Some((params, _, _)) => (false, params.len()),
                None => return param,
            }
        }
    };
    let arg_arity = usize::from(arg_has_receiver) + arg_params_len;
    match crate::functional_descriptors::function_type(param, ctx) {
        Some(sam) if usize::from(sam.receiver.is_some()) + sam.params.len() == arg_arity => {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: sam.receiver,
                    params: sam.params.into_boxed_slice(),
                    ret: sam.ret,
                    suspend: sam.suspend,
                },
                param.nullability(db),
            )
        }
        _ => param,
    }
}

/// Lift a Kotlin `FunctionN`/`KFunctionN` applied argument to its native
/// `TypeKind::Function` form when meeting a `TypeKind::Function` parameter so
/// SAM conversion of function/reflection values relates their parameter and
/// return types directly.
pub(super) fn lift_function_arg<'db>(
    ctx: &InferenceContext<'db>,
    param: Type<'db>,
    arg: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    if !matches!(param.kind(db), TypeKind::Function { .. })
        || !matches!(arg.kind(db), TypeKind::Applied { .. })
    {
        return arg;
    }
    let Some((params, ret, suspend)) =
        vlie_type_relations::subtype_checker::function_value_signature_in_view(
            db, ctx.view, arg, false,
        )
    else {
        return arg;
    };
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into_boxed_slice(),
            ret,
            suspend,
        },
        arg.nullability(db),
    )
}

/// `arg` as the argument of a parameter of type `param`: Kotlin converts a
/// plain function value (or a class / bounded type parameter implementing a
/// plain `kotlin.FunctionN`) passed to a `suspend` function type, only as the
/// argument itself, so a function type nested in either side keeps its own.
/// Java has no `suspend` function types.
pub(super) fn suspend_converted<'db>(
    ctx: &InferenceContext<'db>,
    param: Type<'db>,
    arg: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    let TypeKind::Function {
        receiver,
        params,
        suspend: true,
        ..
    } = param.kind(db)
    else {
        return arg;
    };
    if let TypeKind::Function { .. } = arg.kind(db) {
        let mut kind = arg.kind(db).clone();
        if let TypeKind::Function { suspend, .. } = &mut kind {
            *suspend = true;
        }
        return Type::new(db, kind, arg.nullability(db));
    }
    if vlie_inference_context::utils::is_java(ctx) {
        return arg;
    }
    let arity = receiver.iter().count() + params.len();
    let expected_name = format!("Function{arity}");
    let is_plain_fn = |ty: Type<'db>| -> Option<Type<'db>> {
        let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
            return None;
        };
        let fqn = base.fqn_ref(db);
        if fqn.package.as_str() != "kotlin"
            || fqn.class_path.len() != 1
            || fqn.class_path[0].as_str() != expected_name
            || args.len() != arity + 1
        {
            return None;
        }
        let parts: Vec<Type<'db>> = args
            .iter()
            .map(|a| match a {
                vlie_type_model::TypeArg::Invariant(t)
                | vlie_type_model::TypeArg::Covariant(t)
                | vlie_type_model::TypeArg::Contravariant(t) => Some(*t),
                vlie_type_model::TypeArg::Star => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let (fn_params, ret) = parts.split_at(arity);
        Some(Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: fn_params.to_vec().into_boxed_slice(),
                ret: ret[0],
                suspend: true,
            },
            arg.nullability(db),
        ))
    };
    let mut seeds = Vec::new();
    match arg.kind(db) {
        TypeKind::Applied { .. } => seeds.push(arg),
        TypeKind::TypeParam { owner, index } => {
            let mut visited = rustc_hash::FxHashSet::default();
            let mut work = vec![*index];
            while let Some(idx) = work.pop() {
                if !visited.insert(idx) {
                    continue;
                }
                if let Some(bounds) = vlie_type_hierarchy::declared_bounds::declared_bound_types(
                    db, ctx.view, *owner, idx,
                ) {
                    seeds.extend(bounds);
                }
                work.extend(
                    vlie_type_hierarchy::declared_bounds::type_param_bound_siblings(
                        db, ctx.view, *owner, idx,
                    )
                    .iter()
                    .copied(),
                );
            }
        }
        _ => return arg,
    }
    for seed in seeds {
        if let Some(converted) = is_plain_fn(seed) {
            return converted;
        }
        for sup in
            vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, seed).iter()
        {
            if let Some(converted) = is_plain_fn(*sup) {
                return converted;
            }
        }
    }
    arg
}
