// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves functional targets and method-reference parameter and return types.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_lookup::call_site::type_arg_inner;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_receiver_lookup::callback_signatures::CandidateOverrideInfo;
use vlie_inference_receiver_lookup::callback_signatures::RefMember;
use vlie_inference_receiver_lookup::callback_signatures::ReferenceMembers;
use vlie_inference_receiver_lookup::callback_signatures::agreed_return_type;
use vlie_inference_receiver_lookup::callback_signatures::collect_reachable_return_values;
use vlie_inference_receiver_lookup::callback_signatures::may_be_subclass_of;
use vlie_inference_receiver_lookup::callback_signatures::member_indices;
use vlie_inference_receiver_lookup::callback_signatures::owner_chain;
use vlie_inference_type_attribution::functional_targets::lambda_block_divergent_type;
use vlie_inference_type_attribution::functional_targets::member_signature_direct;
use vlie_inference_type_attribution::functional_targets::only_enclosing_variables;
use vlie_inference_type_attribution::functional_targets::overridden_in;
use vlie_inference_type_attribution::functional_targets::same_candidate_type_within;

/// Whether `t` is a primitive, or a class, array, or rigid enclosing type
/// variable with no open/target-dependent type variable in it — a type no
/// function type a reference meets can change (JLS 15.13.1).
pub fn concrete<'db>(ctx: &InferenceContext<'db>, t: Type<'db>) -> bool {
    match t.kind(ctx.db) {
        TypeKind::Primitive(_) => true,
        TypeKind::TypeParam { owner, .. } => {
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .contains(owner)
        }
        TypeKind::Applied { args, outer, .. } => {
            outer.is_none_or(|o| concrete(ctx, o))
                && args
                    .iter()
                    .filter_map(vlie_inference_receiver_lookup::call_site::type_arg_inner)
                    .all(|a| concrete(ctx, a))
        }
        TypeKind::Array(e) => concrete(ctx, *e),
        _ => false,
    }
}

/// A block-bodied Java lambda's own actual return type, when its raw
/// `Expr::Block` type (its tail expression's type, or `Unit` when it has
/// none) says nothing about what it returns: Java lambda syntax carries no
/// return-type annotation, so a `return` statement is the *only* place a
/// value-returning block body's type exists. `Expr::Block`'s own type is
/// correctly `Unit` for a block that ends in statements rather than a tail
/// expression (JLS: a block is not itself a value) — but that same `Unit`
/// silently discarded every `return`'s value here, so a candidate whose
/// return-position type parameter can only be solved from this lambda's body
/// (vavr's `Stream.iterate(seed, (Tuple4<...> t) -> { if (...) { return
/// Tuple.of(...); } else { return Tuple.of(...); } })`) never received it —
/// `T` fell back to its own bound-derived value instead of the tuple type,
/// contradicting the `seed` argument's own binding (J10002).
///
/// Collects every reachable `return` value (stopping at nested lambdas),
/// ignores `null` when non-null results are present, and returns the common
/// resolved type (with nullability stripped, directly or after boxing
/// primitives). When all results are non-poly, error-free reference types
/// that differ, computes their JLS least upper bound (`jls_lub`).
///
/// A body with no `return Expression;` at all has no result to join and is
/// [`lambda_block_divergent_type`]'s case — `Unit` is the right answer there
/// only when the body can complete normally.
pub fn lambda_block_return_value_type<'db>(
    ctx: &mut InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<InferTy<'db>> {
    // Java-only: a Kotlin lambda literal's `return` is a *non-local* return
    // from the enclosing function (needs a label otherwise), not the
    // lambda's own value — Kotlin's own last-expression-is-the-value rule
    // already gives `Expr::Block`'s tail the right answer.
    if !vlie_inference_context::utils::is_java(ctx)
        || !matches!(ctx.bwsm.body.exprs[body], Expr::Block { .. })
    {
        return None;
    }
    let mut values: Vec<ExprId<'db>> = Vec::new();
    let mut saw_valueless_return = false;
    collect_reachable_return_values(ctx, body, &mut values, &mut saw_valueless_return);
    if values.is_empty() {
        // JLS §15.27.2 asks for *every* return to carry an expression before a
        // body counts as value-compatible, so a single bare `return;` makes it
        // void-compatible however the block ends — `() -> { return; }` is a
        // `Runnable`, not a function that never returns.
        if saw_valueless_return {
            return None;
        }
        return lambda_block_divergent_type(ctx, body);
    }
    // A generic call among the results has no type of its own yet: its
    // variables take what the lambda's target asks (JLS 18.5.2), so its
    // standalone type is no bound to join with the others.
    let poly_result = values
        .iter()
        .any(|v| vlie_inference_type_attribution::invocation_types::is_poly_argument(ctx, *v));
    let mut types: Vec<Type<'db>> = Vec::with_capacity(values.len());
    for v in values {
        // A literal's type is still a literal marker here, `21` an
        // `IntLiteral`; resolving it gives the type the literal has, `int`.
        types.push(match ctx.expr_ty(v) {
            InferTy::Resolved(t) => t,
            InferTy::Var(_) => return None,
            literal => ctx.table.resolve_completely(literal, None, ctx.db),
        });
    }
    // The null type lies below every reference type (JLS 4.1), so a
    // `return null;` beside `return (Registrar) value;` constrains the result
    // no further: the body returns a `Registrar`. Read as a disagreement, it
    // left the body its block's `void`, and `map(v -> { ... })` typed the
    // stream's element `void` (micronaut's `TimeConverterRegistrarTest`).
    let is_null = |t: &Type<'db>| matches!(t.kind(ctx.db), TypeKind::Never);
    if types.iter().any(|t| !is_null(t)) {
        types.retain(|t| !is_null(t));
    }
    agreed_return_type(ctx, &types).or_else(|| {
        // JLS 18.2.1: each result expression constrains the return type on
        // its own, so `return row;` and `return row + 1;` bound it by
        // `Integer` both, a primitive result through boxing. Results that
        // agree once boxed take the boxed type.
        let boxed: Vec<Type<'db>> = types
            .iter()
            .map(|t| match t.kind(ctx.db) {
                TypeKind::Primitive(p) => {
                    vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, ctx.db, ctx.view,
                    )
                }
                _ => *t,
            })
            .collect();
        agreed_return_type(ctx, &boxed).or_else(|| {
            // Results of different reference types bound the return type
            // each from below, so it is at least their least upper bound
            // (JLS 4.10.4), not the block's `void`.
            let references = !poly_result
                && boxed.iter().all(|t| {
                    matches!(
                        t.kind(ctx.db),
                        TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::TypeParam { .. }
                    ) && !t.has_error(ctx.db)
                });
            if !references {
                return None;
            }
            if boxed.is_empty() {
                return None;
            }
            let lub = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view).jls_lub(&boxed);
            Some(InferTy::Resolved(lub))
        })
    })
}

/// Member signature.
pub fn member_signature<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Option<RefMember<'db>> {
    let found = |owner, (params, result, is_static, member_index)| RefMember {
        owner,
        params,
        result,
        is_static,
        member_index,
    };
    if let Some(sig) = member_signature_direct(ctx, tid, method_name) {
        return Some(found(tid, sig));
    }
    if method_name == "new" {
        return None;
    }
    for owner in owner_chain(ctx, tid).into_iter().skip(1) {
        if let Some(sig) = member_signature_direct(ctx, owner, method_name) {
            return Some(found(owner, sig));
        }
    }
    None
}

/// Every member a reference qualified by `tid` could denote: the methods
/// named `method_name` on `tid` and those it inherits from its supertypes,
/// or, for `new`, `tid`'s own constructors, which are not inherited. A
/// supertype's private method is no member of `tid` (JLS 8.2).
pub fn method_ref_candidates<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<vlie_name_resolution::ResolvedName<'db>> {
    let owners = if method_name == "new" {
        vec![tid]
    } else {
        owner_chain(ctx, tid)
    };
    let found: Vec<(TypeId<'db>, u32)> = owners
        .into_iter()
        .flat_map(|owner| {
            member_indices(ctx, owner, method_name)
                .into_iter()
                .filter(move |&member_index| {
                    owner == tid
                        || ctx
                            .type_decl(owner)
                            .member(ctx.db, member_index)
                            .is_none_or(|m| m.visibility != vlie_item_tree::Visibility::Private)
                })
                .map(move |member_index| (owner, member_index))
        })
        .collect();
    if found.len() <= 1 {
        return found
            .into_iter()
            .map(
                |(owner, member_index)| vlie_name_resolution::ResolvedName::Member {
                    owner,
                    member_index,
                },
            )
            .collect();
    }
    let mut supertypes_by_owner: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> =
        FxHashMap::default();
    let mut interface_by_owner: FxHashMap<TypeId<'db>, bool> = FxHashMap::default();
    for &(owner, _) in &found {
        interface_by_owner.entry(owner).or_insert_with(|| {
            matches!(
                ctx.type_decl(owner).kind(ctx.db),
                vlie_declaration_types::DeclKind::Interface
                    | vlie_declaration_types::DeclKind::FunInterface
                    | vlie_declaration_types::DeclKind::AnnotationDecl
            )
        });
        supertypes_by_owner.entry(owner).or_insert_with(|| {
            let sub_ty = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: owner,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, sub_ty)
                .iter()
                .filter_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                })
                .collect()
        });
    }
    let candidates: Vec<CandidateOverrideInfo<'db>> = found
        .into_iter()
        .map(|(owner, index)| {
            let member = ctx.type_decl(owner).member(ctx.db, index);
            let is_static = member
                .as_ref()
                .is_none_or(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC));
            let is_concrete_instance = member.as_ref().is_some_and(|m| {
                !m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                    && !m.modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT)
            });
            let is_interface = interface_by_owner.get(&owner).copied().unwrap_or(false);
            let erasures = (!is_static).then(|| {
                vlie_type_relations::member_parameters::erased_parameter_names(
                    ctx.db, ctx.view, tid, owner, index,
                )
            });
            CandidateOverrideInfo {
                owner,
                index,
                is_static,
                is_concrete_instance,
                is_interface,
                erasures: erasures.flatten(),
            }
        })
        .collect();
    candidates
        .iter()
        .filter(|candidate| !overridden_in(candidate, &candidates, &supertypes_by_owner))
        .map(|candidate| vlie_name_resolution::ResolvedName::Member {
            owner: candidate.owner,
            member_index: candidate.index,
        })
        .collect()
}

/// The result the method `owner` declares as `declared` has at a reference
/// `Q::method_name` or `q::method_name` whose qualifier's class is
/// `site_tid`: `declared` itself, except that `Object.getClass()` is
/// `Class<? extends |Q|>` there (JLS 4.3.2, 15.13.2), as javac's
/// `Attr.visitReference` adjusts a reference's result with
/// `adjustMethodReturnType`, the rule that types a `getClass()` call. Every
/// read of a reference's declared result goes through here, so inference,
/// overload selection and the result check see one type.
pub fn method_ref_declared_result<'db>(
    ctx: &InferenceContext<'db>,
    site_tid: TypeId<'db>,
    owner: TypeId<'db>,
    method_name: &str,
    declared: Type<'db>,
) -> Type<'db> {
    let is_object = owner.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject);
    if method_name != "getClass" || !is_object || !vlie_inference_context::utils::is_java(ctx) {
        return declared;
    }
    let site = vlie_type_hierarchy::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        site_tid,
        Nullability::NotNull,
    );
    vlie_inference_receiver_constraints::receiver_call_constraints::get_class_at(
        ctx, declared, site,
    )
}

/// A sole nominal lower or equal bound supplies a callback's member shape
/// even when its arguments belong to the enclosing builder. Fixing those
/// arguments independently would discard the constraints the callback body
/// still has to contribute (for example `Controller<T>.apply { yield(x) }`).
pub fn open_compound_input<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    bounds: &[(InferVarId, Bound<'db>)],
    root: InferVarId,
) -> Option<Type<'db>> {
    let mut lower = bounds.iter().filter_map(|(id, bound)| {
        (*id == root && matches!(bound.kind, BoundKind::Lower | BoundKind::Equal))
            .then_some(bound.ty)
    });
    let ty = lower.next()?;
    if lower.any(|other| other != ty)
        || !matches!(
            ty.kind(ctx.db),
            TypeKind::Applied { .. } | TypeKind::Function { .. } | TypeKind::Array(_)
        )
        || !vlie_inference_context::utils::type_contains_any_postponed(ctx, ty)
    {
        return None;
    }
    only_enclosing_variables(ctx, call, ty).then_some(ty)
}

/// Whether `first`, a function type parameter that the compile-time
/// declaration search of a reference reads, may be a subtype of the class
/// `class` (JLS 15.13.1). That search runs once the variables the
/// parameters name are resolved (JLS 18.5.2.2), so a type variable rigid in
/// the body under inference and a capture are proper types there. Their
/// bounds decide them (JLS 4.10.2): a capture through its upper bound, an
/// intersection through any of its components, and a rigid type variable
/// through each of its declared bounds as written. A variable that declares
/// none has the bound `Object` (JLS 4.4), so `Object::toString` over a
/// `Stream<T>` finds `Object.toString()` on a `T` receiver, while an
/// unbounded `S` is no `Objects`, so `Objects::equals` against
/// `(S, Object) -> C` finds the static `equals(Object, Object)` alone,
/// without also finding `Object.equals(Object)` on an `S` receiver.
///
/// [`may_be_subclass_of`] decides any other part, so a bound that didn't
/// resolve, such as a local class's bound naming a local class or the
/// enclosing method's type variable, or a class an import misses, rules
/// nothing out, and neither does a type variable whose declaration can't be
/// read.
pub fn proper_may_be_subclass_of<'db>(
    ctx: &InferenceContext<'db>,
    first: Type<'db>,
    class: TypeId<'db>,
) -> bool {
    let db = ctx.db;
    let mut pending = vec![first];
    let mut seen: FxHashSet<Type<'db>> = FxHashSet::default();
    while let Some(t) = pending.pop() {
        if !seen.insert(t) {
            continue;
        }
        let reaches = match t.kind(db) {
            TypeKind::Captured { upper, .. } => {
                pending.push(t.captured_upper(db).unwrap_or(*upper));
                false
            }
            TypeKind::Intersection(parts) => {
                pending.extend(parts.iter().copied());
                false
            }
            TypeKind::TypeParam { owner, index }
                if vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(
                    ctx,
                )
                .contains(owner) =>
            {
                match vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                    db, ctx.view, *owner, *index,
                ) {
                    Some(bounds) if bounds.is_empty() => {
                        class.is(db, vlie_salsa::WellKnownType::JavaLangObject)
                    }
                    Some(bounds) => {
                        pending.extend(bounds);
                        false
                    }
                    None => true,
                }
            }
            _ => may_be_subclass_of(ctx, t, class),
        };
        if reaches {
            return true;
        }
    }
    false
}

/// Keep each bound's type arguments together with its owner. Only bounds
/// contributing methods participate in substitution. The combined candidate
/// set lets the ordinary overload search compare methods across bounds.
pub fn reference_members<'db>(
    ctx: &InferenceContext<'db>,
    self_ty: Type<'db>,
    name: &str,
) -> Option<ReferenceMembers<'db>> {
    let upper = self_ty.capture_upper_bound(ctx.db);
    let bounds = match upper.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            return Some(ReferenceMembers {
                tid: *base,
                qualifier: upper,
                candidates: method_ref_candidates(ctx, *base, name),
            });
        }
        TypeKind::TypeParam { owner, index } => {
            vlie_inference_receiver_lookup::call_site::type_param_member_bounds(ctx, *owner, *index)
        }
        TypeKind::Intersection(_) => {
            vlie_type_hierarchy::declared_bounds::applied_bound_parts_in_view(
                ctx.db, ctx.view, upper,
            )
        }
        _ => return None,
    };
    let mut candidates = Vec::new();
    let mut seen_members: FxHashSet<(TypeId<'db>, u32)> = FxHashSet::default();
    let mut contributing = Vec::new();
    for &part in &bounds {
        let TypeKind::Applied { base, .. } = part.kind(ctx.db) else {
            continue;
        };
        let before = candidates.len();
        for candidate in method_ref_candidates(ctx, *base, name) {
            // A shared ancestor contributes its declaration only once.
            let is_new = match candidate {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => seen_members.insert((owner, member_index)),
                _ => !candidates.contains(&candidate),
            };
            if is_new {
                candidates.push(candidate);
            }
        }
        if candidates.len() != before {
            contributing.push(part);
        }
    }
    let first = contributing.first().or_else(|| bounds.first())?;
    let TypeKind::Applied { base, .. } = first.kind(ctx.db) else {
        return None;
    };
    let qualifier = if contributing.len() > 1 {
        Type::new(
            ctx.db,
            TypeKind::Intersection(contributing.into()),
            Nullability::NotNull,
        )
    } else {
        *first
    };
    Some(ReferenceMembers {
        tid: *base,
        qualifier,
        candidates,
    })
}

/// When the SAM interface's declared return type is a bare occurrence of one
/// of the interface's own type parameters (the common shape for every
/// single-method functional interface with a return value: `Function<T,
/// R>.apply(T): R`, `Supplier<T>.get(): T`, ...), the call context alone
/// often leaves that slot unresolved — e.g. `Stream<T>.map`'s own method
/// type parameter `R` is not tracked when pushing the lambda argument's
/// expected type (only the *class*'s type parameters, `Stream`'s own `T`,
/// are substituted there), so `sam_ret` comes back `Error` or still a bare
/// symbolic type parameter. Left as-is, every downstream use of the lambda's
/// recorded type (itself `expected_ty`, unchanged) — including the call's
/// own return-type substitution — inherits that same poisoned argument.
///
/// `sam_ret`, when it names one of `expected_ty`'s own type arguments
/// verbatim (`extract_sam_signature`'s substitution step swaps a bare
/// interface type-parameter occurrence for the matching entry in
/// `expected_ty`'s own argument list, so on this specific shape the two
/// values are the exact same interned `Type`), identifies which argument
/// slot that is — refined here from `body_ty`, the lambda body's own
/// concretely-inferred return type, exactly as the sibling
/// `extract_function_type` branch already does for a plain `Function`-typed
/// expected context. Returns `expected_ty` unchanged whenever that slot
/// cannot be identified, is already a real concrete type, or `body_ty` has
/// no resolved type of its own.
pub fn refine_sam_return_type_arg<'db>(
    ctx: &InferenceContext<'db>,
    expected_ty: Type<'db>,
    sam_ret: Type<'db>,
    body_ty: &InferTy<'db>,
) -> Type<'db> {
    let &InferTy::Resolved(body_ty) = body_ty else {
        return expected_ty;
    };
    // Two Java results are no type argument. A lambda or method reference
    // typed only by its own shape, the result of a lambda that returns a
    // lambda: javac keeps it stuck on the slot's variable until something
    // else resolves the variable (`DeferredAttr`, JLS 18.5.2.2), and then
    // checks it against that. And the null type of `return null;`, or of a
    // body that only throws, which is compatible with every reference type
    // and bounds no variable (JLS 18.2.2, 15.27.3), where filling the slot
    // made it the variable's equality bound.
    if vlie_inference_context::utils::is_java(ctx)
        && matches!(
            body_ty.kind(ctx.db),
            TypeKind::Function { .. } | TypeKind::Never
        )
    {
        return expected_ty;
    }
    // Refine when `sam_ret` is itself a bare, unresolved marker (`Error` or
    // `TypeParam`), or — the return-position PCLA shape, `<K2, V2>
    // map(BiFunction<..., Tuple2<K2, V2>> f)` — structurally *contains* a
    // `TypeKind::InferVar` (`BuilderReceiver`) somewhere inside it (e.g.
    // `Tuple2<K2, V2>` with both type args postponed, not itself bare).
    // Anything else means the context already pinned this slot to a real type;
    // never override it.
    // A type variable rigid in this body, the enclosing method's `U` or a
    // class's `T`, is a real type the context pinned, not a placeholder the
    // push left unsolved: vavr's `scanRight` passes `(u, t) ->
    // operation.apply(t, u)` against `BiFunction<? super U, ..., ? extends U>`,
    // and refining there put the body's capture of `? extends U` into the
    // `? super U` slot, which no capture reaches (J10002 javac doesn't report).
    let unsolved = match sam_ret.kind(ctx.db) {
        TypeKind::Error => true,
        TypeKind::TypeParam { owner, .. } => {
            !vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .contains(owner)
        }
        _ => vlie_inference_context::utils::type_contains_any_postponed(ctx, sam_ret),
    };
    if !unsolved {
        return expected_ty;
    }
    let TypeKind::Applied { base, args, outer } = expected_ty.kind(ctx.db) else {
        return expected_ty;
    };
    // The function type's result comes from an invariant or `? extends`
    // argument (JLS 9.9); a `? super` argument is a parameter's.
    let Some(slot) = args.iter().position(|a| {
        matches!(a, TypeArg::Invariant(_) | TypeArg::Covariant(_))
            && type_arg_inner(a) == Some(sam_ret)
    }) else {
        return expected_ty;
    };
    // §4.5.1: a type argument is a reference type — a primitive body return
    // (`Function<T, Integer>`'s SAM implemented by a lambda returning `int`)
    // must box before it fills the slot. Left unboxed, `Function<T, int>` is
    // not a real Java type, and the raw primitive it puts into the slot later
    // read as an inference variable's unboxed lower bound, which then failed
    // to resolve (J10002) instead of solving to the boxed wrapper.
    let boxed_body_ty = match body_ty.kind(ctx.db) {
        TypeKind::Primitive(p) if vlie_inference_context::utils::is_java(ctx) => {
            vlie_type_relations::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
        }
        _ => body_ty,
    };
    let mut new_args = args.to_vec();
    new_args[slot] = TypeArg::Invariant(boxed_body_ty);
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: new_args.into_boxed_slice(),
            outer: *outer,
        },
        expected_ty.nullability(ctx.db),
    )
}

/// Whether two projected candidate parameter types agree for overload
/// expected-type suppression. Each candidate's own method type parameters
/// are matched by index rather than by declaration owner, and two function
/// types whose receiver and parameter types agree do not disagree solely
/// because each leaves its return type as one of its own type parameters.
pub fn same_candidate_param<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: Option<Type<'db>>,
    a_owner: Option<TypeId<'db>>,
    b: Option<Type<'db>>,
    b_owner: Option<TypeId<'db>>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_candidate_type(db, a, a_owner, b, b_owner),
        (None, None) => true,
        _ => false,
    }
}

/// Same candidate type.
pub fn same_candidate_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: Type<'db>,
    a_owner: Option<TypeId<'db>>,
    b: Type<'db>,
    b_owner: Option<TypeId<'db>>,
) -> bool {
    same_candidate_type_within(db, a, a_owner, b, b_owner, 0)
}

/// Whether `t` still carries an unresolved marker anywhere in its structure
/// — an error or a class that didn't resolve, a non-enclosing type
/// parameter, or a postponed inference variable. Rigid type parameters of
/// enclosing classes or the enclosing method are fixed in scope and
/// therefore solved.
pub fn type_is_unsolved<'db>(ctx: &InferenceContext<'db>, t: Type<'db>) -> bool {
    let rigid = vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx);
    t.has_error(ctx.db)
        || t.has_infer_var(ctx.db)
        || t.mentions_type_param_where(ctx.db, &|owner, _| !rigid.contains(&owner))
}
