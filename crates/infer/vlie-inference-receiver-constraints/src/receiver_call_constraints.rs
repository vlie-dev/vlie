// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructs receiver constraints and propagates postponed type bindings.

use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
use vlie_inference_context::context::InferenceContext;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::record_postponed_bindings;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_receiver_lookup::call_site::ReceiverClasses;
use vlie_inference_receiver_lookup::call_site::defer_postponed_check;
use vlie_inference_receiver_lookup::call_site::exprs_in_subtree;
use vlie_inference_receiver_lookup::call_site::invocation_is_unchecked;
use vlie_inference_receiver_lookup::call_site::reverse_bound;
use vlie_inference_receiver_lookup::call_site::type_arg_inner;
use vlie_inference_receiver_lookup::call_site::unwrap_structural;
use vlie_inference_type_attribution::invocation_types::ExtensionReceiver;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_inference_type_attribution::invocation_types::argument_relation;
use vlie_inference_type_attribution::invocation_types::implicit_dispatch_receiver_for;
use vlie_inference_type_attribution::invocation_types::receiver_classes;
use vlie_inference_type_attribution::invocation_types::type_contains_postponed;

/// A call through an explicit receiver, as `finish_receiver_call` reads it.
pub struct ReceiverCall<'a, 'db> {
    pub expr_id: ExprId<'db>,
    pub method_name: &'a str,
    pub args: &'a [ExprId<'db>],
    /// The types of `args` that this pass offers.
    pub arg_tys: &'a [InferTy<'db>],
    pub type_args: &'a [vlie_item_tree::TypeRef],
    pub pass: Pass,
}

/// Whether a receiver of type `actual`, whose variables the calls of a
/// builder lambda have bounded so far, can be the `formal` that `extension`
/// declares: a `Sink<α>` that took an `Int` is no `Sink<String>`.
pub fn builder_receiver_fits<'db>(
    ctx: &InferenceContext<'db>,
    extension: &vlie_inference_context::state::Candidate<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
) -> bool {
    let mut bindings = Vec::new();
    extract_postponed_from_expected(ctx, actual, formal, BoundKind::Upper, &mut bindings);
    let own = extension.type_params.as_ref().map(|own| own.owner);
    bindings.retain(|(_, bound)| {
        let ty = bound.ty;
        !(own.is_some_and(|own| ty.mentions_type_param_of(ctx.db, own))
            || ty.has_error(ctx.db)
            || ty.has_solver_state(ctx.db))
    });
    ctx.pcla.receiver_fits(ctx.db, &bindings)
}

/// Capture the receiver at the same site regardless of how many invocation
/// arguments have been attributed. The receiver is not a value argument.
pub fn capture_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
) -> Type<'db> {
    if formal == actual {
        return actual;
    }
    vlie_inference_context::utils::capture_kotlin_type(
        ctx,
        actual,
        vlie_type_model::CaptureSite::ExtensionReceiver(expr.into_raw().into_u32()),
    )
}

/// Record structural self-recursion and diagnose a recursive inline call.
pub fn check_self_recursion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
) {
    // Structural self-recursion fact: the resolved callee is the function that
    // contains this call. Recorded for both K11001 (below) and K11010
    // `TailRecursionInTry`, computed downstream in `vlie-cfg-queries` from this set —
    // no argument typing involved, so no Kotlin false-positive risk.
    let is_self_recursive = resolved_is_enclosing_fn(ctx, best);
    if is_self_recursive {
        ctx.in_progress.self_recursive_calls.insert(expr_id);
    }

    // K11001: a Kotlin `inline` function that calls itself cannot be expanded at the
    // call site. Emit when the resolved target is the enclosing function and it is
    // `inline`. Structural (no argument typing), so no Kotlin false-positive risk.
    if vlie_inference_type_attribution::member_type_projection::enclosing_is_inline(ctx)
        && is_self_recursive
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::KRecursionInInline,
                ctx.expr_diagnostic_range(expr_id),
            ));
    }
}

/// The erasure of each type parameter of the class `tid`: what JLS 18.4
/// resolves a variable to that nothing bounds but its declaration.
pub fn erased_type_params<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Vec<Type<'db>> {
    let count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len();
    (0..count)
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            let param = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                Nullability::NotNull,
            );
            vlie_inference_type_attribution::application_diagnostics::erasure(ctx, param)
        })
        .collect()
}

/// Extension receiver.
pub fn extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> ExtensionReceiver<'db> {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::{Item, MemberItem};
    let source = |file: vlie_core::FileId,
                  function: &vlie_item_tree::FunctionItem,
                  enclosing_owner: Option<TypeId<'db>>| {
        let receiver = function.receiver_type.as_ref().map(|receiver| {
            let Some(source) = ctx.db.lookup_file(file) else {
                return ReceiverClasses::new();
            };
            let imports = vlie_name_resolution::file_import_map(ctx.db, source);
            let class_tps =
                enclosing_owner.map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o));
            let mut params: Vec<(&str, &[vlie_item_tree::TypeRef])> = function
                .type_params
                .iter()
                .map(|p| (p.name.as_str(), &*p.bounds))
                .collect();
            if let Some(ref class_tps) = class_tps {
                params.extend(class_tps.iter().map(|p| (p.name.as_str(), &*p.bounds)));
            }
            let enclosing_path: Vec<smol_str::SmolStr> = enclosing_owner
                .filter(|o| matches!(o.origin(ctx.db), DeclOrigin::Source(_)))
                .map(|o| o.fqn(ctx.db).class_path.to_vec())
                .unwrap_or_default();
            receiver_classes(ctx, &imports, receiver, &params, &enclosing_path)
        });
        ExtensionReceiver::Source(receiver)
    };
    let top_level = |file: vlie_core::FileId, item_index: u32| {
        let item = ctx
            .db
            .lookup_file(file)
            .and_then(|sf| ctx.declarations(sf).items.get(item_index as usize));
        match item {
            Some(Item::Function(function)) => source(file, function, None),
            _ => ExtensionReceiver::NotAFunction,
        }
    };
    let (owner, member_index) = match *candidate {
        ResolvedName::TopLevelFn { file, item_index } => return top_level(file, item_index),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (owner, member_index),
        _ => return ExtensionReceiver::NotAFunction,
    };
    let decl = ctx.type_decl(owner);
    let facade = decl.is_kotlin_file_facade(ctx.db);
    // A source file's facade numbers its members as the file's items.
    if facade && let DeclOrigin::Source(file) = owner.origin(ctx.db) {
        return top_level(file, member_index);
    }
    let library = |receiver: vlie_item_tree::TypeRef| {
        let params =
            vlie_inference_receiver_lookup::overload_inputs::method_type_params(ctx, candidate)
                .map(|(owner, _)| vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner));
        let params: Vec<_> = params
            .iter()
            .flat_map(|params| params.iter())
            .map(|p| (p.name.as_str(), &*p.bounds))
            .collect();
        receiver_classes(ctx, ctx.fim(), &receiver, &params, &[])
    };
    let receiver = decl.kotlin_receiver_type(member_index);
    if facade || receiver.is_some() {
        if vlie_inference_type_attribution::member_type_projection::member_is_value(
            ctx,
            owner,
            member_index,
        ) {
            return ExtensionReceiver::NotAFunction;
        }
        return ExtensionReceiver::Library(receiver.map(library));
    }
    match owner.origin(ctx.db) {
        DeclOrigin::Bytecode | DeclOrigin::Error => match decl.member(ctx.db, member_index) {
            Some(member) if matches!(member.kind, MemberDeclKind::Method { .. }) => {
                ExtensionReceiver::Library(None)
            }
            _ => ExtensionReceiver::NotAFunction,
        },
        DeclOrigin::Source(file) => {
            let member = ctx.db.lookup_file(file).and_then(|sf| {
                let class = vlie_declaration_index::class_item_for_fqn(
                    ctx.declarations(sf),
                    &owner.fqn(ctx.db),
                )?;
                class.members.get(member_index as usize)
            });
            match member {
                Some(MemberItem::Method(function)) => source(file, function, Some(owner)),
                // Kotlin spec ("Call with an explicit receiver"): only
                // extension functions and callable values with an extension
                // receiver participate in explicit-receiver extension lookup;
                // synthetic non-extension methods (e.g. data-class `toString`)
                // have no extension receiver and must not shadow outer
                // extensions.
                None if matches!(
                    decl.member(ctx.db, member_index).map(|m| m.kind),
                    Some(vlie_declaration_types::MemberDeclKind::Method { .. })
                ) =>
                {
                    ExtensionReceiver::Library(None)
                }
                _ => ExtensionReceiver::NotAFunction,
            }
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            match vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index) {
                Some(function) => source(file, &function, Some(owner)),
                None => ExtensionReceiver::NotAFunction,
            }
        }
        _ => ExtensionReceiver::NotAFunction,
    }
}

/// Body-driven PCLA constraint collection: walk `param_ty` (a builder
/// lambda-body call's expected parameter type, already substituted with the
/// call's postponed inference variable where applicable) and
/// `arg_ty` (that argument's own already-inferred, already-`resolve_completely`d
/// type) in lockstep, recording `(id, lower_bound)` into `out` for every
/// postponed variable found in `param_ty`. A nullable Kotlin occurrence
/// contributes the non-null part of the actual type. `resolve_generic_method`
/// later hands the engine these reduced lower bounds (PCLA).
/// Recurses through `Applied`/`Array` nesting,
/// projecting the argument onto the parameter's class first (§18.2.3).
pub fn extract_postponed_bindings<'db>(
    ctx: &InferenceContext<'db>,
    param_ty: Type<'db>,
    arg_ty: Type<'db>,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) {
    extract_related_bindings(ctx, param_ty, arg_ty, BoundKind::Lower, out);
}

/// Collects into `out` how an expression of type `actual` that has to be an
/// `expected` bounds the postponed variables of `actual`, which are in
/// `relation` to the part of `expected` at their position: the other direction
/// of [`extract_related_bindings`].
pub fn extract_postponed_from_expected<'db>(
    ctx: &InferenceContext<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
    relation: BoundKind,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) {
    if !actual.has_infer_var(ctx.db) || expected.has_error(ctx.db) || actual == expected {
        return;
    }
    match actual.kind(ctx.db) {
        TypeKind::Flexible { lower, upper } => match relation {
            BoundKind::Upper => {
                extract_postponed_from_expected(ctx, *lower, expected, relation, out);
            }
            BoundKind::Lower => {
                extract_postponed_from_expected(ctx, *upper, expected, relation, out);
            }
            BoundKind::Equal => {
                extract_postponed_from_expected(ctx, *lower, expected, relation, out);
                if *upper != *lower {
                    extract_postponed_from_expected(ctx, *upper, expected, relation, out);
                }
            }
        },
        TypeKind::Intersection(parts) => {
            for &part in parts {
                extract_postponed_from_expected(ctx, part, expected, relation, out);
            }
        }
        TypeKind::Captured { upper, lower, .. } => {
            let upper = actual.captured_upper(ctx.db).unwrap_or(*upper);
            match relation {
                BoundKind::Upper => {
                    if let Some(lower) = lower {
                        extract_postponed_from_expected(ctx, *lower, expected, relation, out);
                    }
                }
                BoundKind::Lower => {
                    extract_postponed_from_expected(ctx, upper, expected, relation, out);
                }
                BoundKind::Equal => {
                    extract_postponed_from_expected(ctx, upper, expected, BoundKind::Lower, out);
                    if let Some(lower) = lower {
                        extract_postponed_from_expected(
                            ctx,
                            *lower,
                            expected,
                            BoundKind::Upper,
                            out,
                        );
                    }
                }
            }
        }
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } => {
            // In K2 PCLA (REQ-6058), passing a bare postponed variable `T` to
            // a parameter or expected type such as `Any?` (`leak(get())`) adds
            // the upper bound `T <: Any?` so the constraint solver settles `T`.
            // Compound types (`MutableList<E>`) against `Any?` or `Collection<*>`
            // take the `Applied` arm below and yield no bound on `E`.
            if !matches!(expected.kind(ctx.db), TypeKind::Never) {
                out.push((
                    *id,
                    Bound {
                        kind: relation,
                        ty: if actual.nullability(ctx.db) == Nullability::Nullable {
                            vlie_type_hierarchy::kotlin_nullability::non_null(
                                ctx.db, ctx.view, expected,
                            )
                        } else {
                            expected
                        },
                        source: BoundSource::Receiver,
                    },
                ));
            }
        }
        TypeKind::Applied { base, .. } => {
            let expected = unwrap_structural(ctx.db, expected, relation);
            let TypeKind::Applied {
                base: exp_base,
                args: exp_args,
                outer: exp_outer,
            } = expected.kind(ctx.db)
            else {
                return;
            };
            let platform = ctx.view.target_platform(ctx.db);
            let matches_base = |base: TypeId<'db>| {
                base == *exp_base
                    || vlie_declaration_types::same_mapped_type(ctx.db, platform, base, *exp_base)
            };
            let actual_as_exp = if matches_base(*base) {
                Some(actual)
            } else {
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, actual)
                    .iter()
                    .copied()
                    .find(|s| {
                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if matches_base(*base))
                    })
            };
            let Some(TypeKind::Applied {
                args: act_args,
                outer: act_outer,
                ..
            }) = actual_as_exp.map(|t| t.kind(ctx.db))
            else {
                return;
            };
            let params = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *exp_base);
            for (i, (aa, ea)) in act_args.iter().zip(exp_args.iter()).enumerate() {
                if let (Some(at), Some(et)) = (type_arg_inner(aa), type_arg_inner(ea)) {
                    let declared = params.get(i).map(|param| param.variance);
                    let relation = argument_relation(relation, declared, ea);
                    extract_postponed_from_expected(ctx, at, et, relation, out);
                }
            }
            if let (Some(ao), Some(eo)) = (*act_outer, *exp_outer) {
                extract_postponed_from_expected(ctx, ao, eo, relation, out);
            }
        }
        TypeKind::Array(act_elem) => {
            let expected = unwrap_structural(ctx.db, expected, relation);
            if let TypeKind::Array(exp_elem) = expected.kind(ctx.db) {
                extract_postponed_from_expected(ctx, *act_elem, *exp_elem, BoundKind::Equal, out);
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            let expected = unwrap_structural(ctx.db, expected, relation);
            if let TypeKind::Function {
                receiver: exp_receiver,
                params: exp_params,
                ret: exp_ret,
                ..
            } = expected.kind(ctx.db)
                && usize::from(receiver.is_some()) + params.len()
                    == usize::from(exp_receiver.is_some()) + exp_params.len()
            {
                for (&actual, &expected) in receiver
                    .iter()
                    .chain(params.iter())
                    .zip(exp_receiver.iter().chain(exp_params.iter()))
                {
                    extract_postponed_from_expected(
                        ctx,
                        actual,
                        expected,
                        reverse_bound(relation),
                        out,
                    );
                }
                extract_postponed_from_expected(ctx, *ret, *exp_ret, relation, out);
            }
        }
        _ => {}
    }
}

/// [`extract_postponed_bindings`] with `relation`, how `arg_ty` bounds a
/// variable at the position of `param_ty`.
pub fn extract_related_bindings<'db>(
    ctx: &InferenceContext<'db>,
    param_ty: Type<'db>,
    arg_ty: Type<'db>,
    relation: BoundKind,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) {
    if !param_ty.has_infer_var(ctx.db) {
        return;
    }
    match param_ty.kind(ctx.db) {
        TypeKind::Flexible { lower, upper } => match relation {
            BoundKind::Lower => extract_related_bindings(ctx, *upper, arg_ty, relation, out),
            BoundKind::Upper => extract_related_bindings(ctx, *lower, arg_ty, relation, out),
            BoundKind::Equal => {
                extract_related_bindings(ctx, *lower, arg_ty, relation, out);
                if *upper != *lower {
                    extract_related_bindings(ctx, *upper, arg_ty, relation, out);
                }
            }
        },
        TypeKind::Intersection(parts) => {
            for &part in parts {
                extract_related_bindings(ctx, part, arg_ty, relation, out);
            }
        }
        TypeKind::Captured { upper, lower, .. } => {
            let upper = param_ty.captured_upper(ctx.db).unwrap_or(*upper);
            match relation {
                BoundKind::Lower => extract_related_bindings(ctx, upper, arg_ty, relation, out),
                BoundKind::Upper => {
                    if let Some(lower) = lower {
                        extract_related_bindings(ctx, *lower, arg_ty, relation, out);
                    }
                }
                BoundKind::Equal => {
                    extract_related_bindings(ctx, upper, arg_ty, BoundKind::Lower, out);
                    if let Some(lower) = lower {
                        extract_related_bindings(ctx, *lower, arg_ty, BoundKind::Upper, out);
                    }
                }
            }
        }
        // A value that is itself the same still-unsolved postponed variable
        // (e.g. `set(get())`, feeding the receiver's own stub value straight
        // back into a call expecting it) contributes no real information —
        // recording it as its own binding would let a tautological
        // constraint out-vote a genuine one instead of just being ignored.
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } if !matches!(arg_ty.kind(ctx.db), TypeKind::InferVar { id: arg_id, flavour: InferVarFlavour::BuilderReceiver } if arg_id == id) =>
        {
            // §4.5.1: a type argument is a reference type. This binding fills
            // a type-parameter slot (the postponed marker only ever stands
            // for one), so a primitive lambda-body return (`Character.digit`'s
            // `int`, vavr's `CharSeq.map(c -> Character.digit(c, 10))`) must
            // box before recording — left unboxed, `resolve`'s Java policy
            // rejects the raw primitive as an inconsistent lower bound
            // instead of treating it as no information, and the type
            // parameter falls back to its declared bound (`Object`) rather
            // than solving to the boxed wrapper.
            //
            // Corpus-verified only: reproducing the actual mismatch needs a
            // written reference to the boxed wrapper's own name (`Integer`),
            // which resolves as an ordinary unresolved name in the JDK-free
            // `TestDb` harness — a different, name-resolution flavor of
            // "unknown" than `boxed_type`'s own `DeclOrigin::Error` fallback,
            // so the two compare as trivially equal and the bug does not
            // reproduce in isolation (same limitation as
            // `java_wildcard_receiver_captures_to_the_type_parameters_declared_bound`).
            let arg_ty = match arg_ty.kind(ctx.db) {
                TypeKind::Primitive(p) if vlie_inference_context::utils::is_java(ctx) => {
                    vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, ctx.db, ctx.view,
                    )
                }
                // `S <: α?` holds for `null` whatever `α` is, so it bounds
                // `α` by the non-null part of `S` alone, as the engine
                // reduces the same constraint: a `mapNotNull` lambda that
                // returns `Menu?` for `(T) -> R?` gives `R` the bound `Menu`.
                _ if !vlie_inference_context::utils::is_java(ctx)
                    && param_ty.nullability(ctx.db) == Nullability::Nullable =>
                {
                    vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, arg_ty)
                }
                _ => arg_ty,
            };
            out.push((
                *id,
                Bound {
                    kind: relation,
                    ty: arg_ty,
                    source: BoundSource::Receiver,
                },
            ));
        }
        TypeKind::Applied {
            base: param_base,
            args: param_args,
            outer: param_outer,
        } => {
            // Zipping two type-argument lists positionally is only sound
            // when both are indexed by the same type parameters in the same
            // order — a shared base guarantees that, a mere subtype relation
            // does not (a subtype may reorder or drop its supertype's
            // parameters). So when the bases differ, JLS §18.2.3 reduces the
            // constraint `A <: F<...>` by first re-expressing `A` as its own
            // parameterization of `F`: a lambda returning `List<CharSeq>`
            // against a declared `Iterable<? extends P>` becomes
            // `Iterable<CharSeq>`, giving `P = CharSeq`. Without that step a
            // callback whose body returns a *subtype* of the declared return
            // contributed no binding at all, leaving the variable unsolved
            // and every member access on it unresolved.
            let arg_ty = unwrap_structural(ctx.db, arg_ty, relation);
            let platform = ctx.view.target_platform(ctx.db);
            let matches_param_base = |base: TypeId<'db>| {
                base == *param_base
                    || vlie_declaration_types::same_mapped_type(ctx.db, platform, base, *param_base)
            };
            let arg_as_param_base = match arg_ty.kind(ctx.db) {
                TypeKind::Applied { base, .. } if matches_param_base(*base) => Some(arg_ty),
                _ => vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, arg_ty)
                    .iter()
                    .copied()
                    .find(|s| {
                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if matches_param_base(*base))
                    }),
            };
            if let Some(TypeKind::Applied {
                args: arg_args,
                outer: arg_outer,
                ..
            }) = arg_as_param_base.map(|t| t.kind(ctx.db))
            {
                let params = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *param_base);
                for (i, (pa, aa)) in param_args.iter().zip(arg_args.iter()).enumerate() {
                    if let (Some(pt), Some(at)) = (type_arg_inner(pa), type_arg_inner(aa)) {
                        let declared = params.get(i).map(|param| param.variance);
                        let relation = match argument_relation(relation, declared, pa) {
                            // A Java lambda's result reaches its variable
                            // through unchecked conversion too, and a
                            // projected argument gives only a bound of what
                            // it stands for.
                            _ if vlie_inference_context::utils::is_java(ctx) => relation,
                            BoundKind::Equal if !matches!(aa, TypeArg::Invariant(_)) => relation,
                            of_argument => of_argument,
                        };
                        extract_related_bindings(ctx, pt, at, relation, out);
                    }
                }
                if let (Some(po), Some(ao)) = (*param_outer, *arg_outer) {
                    extract_related_bindings(ctx, po, ao, relation, out);
                }
            }
        }
        TypeKind::Array(elem) => {
            let arg_ty = unwrap_structural(ctx.db, arg_ty, relation);
            if let TypeKind::Array(arg_elem) = arg_ty.kind(ctx.db) {
                extract_related_bindings(ctx, *elem, *arg_elem, relation, out);
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } if !vlie_inference_context::utils::is_java(ctx) => {
            let arg_ty = unwrap_structural(ctx.db, arg_ty, relation);
            if let TypeKind::Function {
                receiver: arg_receiver,
                params: arg_params,
                ret: arg_ret,
                ..
            } = arg_ty.kind(ctx.db)
                && usize::from(receiver.is_some()) + params.len()
                    == usize::from(arg_receiver.is_some()) + arg_params.len()
            {
                for (&param, &arg) in receiver
                    .iter()
                    .chain(params.iter())
                    .zip(arg_receiver.iter().chain(arg_params.iter()))
                {
                    extract_related_bindings(ctx, param, arg, reverse_bound(relation), out);
                }
                extract_related_bindings(ctx, *ret, *arg_ret, relation, out);
            }
        }
        _ => {}
    }
}

/// The type `Object.getClass()`, declared `Class<?>`, has where `site` is
/// the type it is invoked on or referenced through: `Class<? extends |site|>`
/// (JLS 4.3.2), as javac's `Attr.adjustMethodReturnType` gives both a call
/// and a method reference. A type variable, a capture and an intersection
/// erase to their leftmost bound (JLS 4.6), so `t.getClass()` for `<T
/// extends EventListener>` is a `Class<? extends EventListener>`, and an
/// array to the array of its element's erasure, so `a.getClass()` for a
/// `T[]` is a `Class<? extends EventListener[]>`. Any other
/// site, or a declared type that isn't `java.lang.Class`, keeps `declared`.
pub fn get_class_at<'db>(
    ctx: &InferenceContext<'db>,
    declared: Type<'db>,
    site: Type<'db>,
) -> Type<'db> {
    let is_class = matches!(
        declared.kind(ctx.db),
        TypeKind::Applied { base, .. } if base.is(ctx.db, WellKnownType::JavaLangClass)
    );
    if !is_class {
        return declared;
    }
    let erased = match site.kind(ctx.db) {
        TypeKind::Applied { base, .. } => vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            *base,
            Nullability::NotNull,
        ),
        TypeKind::Array(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::Captured { .. }
        | TypeKind::Intersection(_) => {
            vlie_inference_type_attribution::application_diagnostics::erasure(ctx, site)
        }
        _ => return declared,
    };
    if !matches!(
        erased.kind(ctx.db),
        TypeKind::Applied { .. } | TypeKind::Array(_)
    ) {
        return declared;
    }
    vlie_inference_context::utils::java_get_class_type(ctx.db, ctx.view, erased)
}

/// Whether the Kotlin call `call` has an unjoined argument that is a generic
/// call without written type arguments. When such an argument was typed
/// independently instead of being joined into the enclosing solve, kotlinc
/// could still widen what the argument inferred (as `list("a")` in
/// `same(1, list("a"))`), so a contradiction against its isolated type proves
/// nothing. Joined arguments solve with the enclosing call and do not suppress
/// `K10004`.
pub fn has_inferred_argument<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    joined: &[vlie_inference_context::state::Joined<'db>],
) -> bool {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        return false;
    };
    !vlie_inference_context::utils::is_java(ctx)
        && args.iter().enumerate().any(|(k, &argument)| {
            if joined.iter().any(|j| j.pair == k) {
                return false;
            }
            let Some(Some((owner, member_index))) =
                ctx.in_progress.call_resolutions.get(argument).copied()
            else {
                return false;
            };
            let callee = ResolvedName::Member {
                owner,
                member_index,
            };
            vlie_inference_receiver_lookup::overload_inputs::method_type_params(ctx, &callee).is_some()
                && !vlie_inference_type_attribution::application_diagnostics::call_has_explicit_type_args(ctx, argument)
        })
}

/// The inference failure [`report_inference_failure`] reports.
pub fn inference_failure<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    violates_declared_bound: bool,
) -> vlie_diagnostics::Diagnostic {
    use vlie_diagnostics::DiagnosticKind as K;
    // Type arguments the call writes are no inference: one outside its
    // bound makes the method inapplicable (JLS 15.12.2.1).
    let explicit =
        vlie_inference_type_attribution::application_diagnostics::call_has_explicit_type_args(
            ctx, expr_id,
        );
    let kind = match (
        vlie_inference_context::utils::is_java(ctx),
        violates_declared_bound,
    ) {
        (true, true) if explicit => K::ExplicitTypeArgumentsOutsideBounds,
        (true, true) => K::InferredTypeViolatesBounds,
        (true, false) => K::IncompatibleInferenceBounds,
        (false, true) => K::KInferredTypeViolatesBounds,
        (false, false) => K::KIncompatibleInferenceBounds,
    };
    vlie_diagnostics::Diagnostic::new(kind, ctx.expr_diagnostic_range(expr_id))
}

/// JLS 4.3.2: a Java `getClass()` call is a `Class<? extends |T|>`, `T`
/// being the static type of its receiver, or the innermost enclosing class
/// for an unqualified call, where `Object` declares `Class<?>`. Only the
/// erasures of a class type and of an array type are known here; any other
/// receiver keeps the declared result. `Object.getClass` is `final` and an
/// interface cannot declare it, so the name and an empty argument list
/// identify it.
pub fn java_get_class_result<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<ExprId<'db>>,
    declared: InferTy<'db>,
) -> InferTy<'db> {
    let InferTy::Resolved(declared_ty) = declared else {
        return declared;
    };
    let searched = match receiver {
        Some(r) => match ctx.expr_ty(r) {
            InferTy::Resolved(t) => t,
            _ => return declared,
        },
        None => vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type(ctx),
    };
    InferTy::Resolved(get_class_at(ctx, declared_ty, searched))
}

/// The enclosing instance supplied to a Kotlin inner-class constructor.
/// A written receiver supplies it directly; a bare call takes the nearest
/// implicit receiver that has the inner class, including a subclass.
pub fn kotlin_constructor_outer<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let enclosing = vlie_declaration_index::enclosing_instance_class_in(ctx.db, ctx.view, class)?;
    if let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[expr]
    {
        let InferTy::Resolved(qualifier) = ctx.access_receiver_ty(expr, receiver) else {
            return None;
        };
        return vlie_inference_context::context::enclosing_type_of(
            ctx.db,
            ctx.view,
            class,
            Some(qualifier),
            None,
        );
    }
    let qualifier = vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        .into_iter()
        .find_map(|receiver| {
            vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(
                ctx, receiver, enclosing,
            )
        });
    vlie_inference_context::context::enclosing_type_of(
        ctx.db,
        ctx.view,
        class,
        qualifier,
        vlie_inference_type_lookup::body_scope_type_lookup::innermost_class(ctx),
    )
}

/// The arguments of unresolved calls inside the builder lambdas
/// `builder_lambda_args` whose type contains the postponed variable `id` and
/// that no member of the builder's receiver took as a constraint on it.
/// Resolved calls whose parameter types supplied no bound (such as `Any?` or
/// `Collection<*>`) leave `id` unconstrained (`REQ-6053`, `REQ-6058`).
pub fn postponed_uses<'db>(
    ctx: &InferenceContext<'db>,
    id: InferVarId,
    builder_lambda_args: &[ExprId<'db>],
) -> Vec<ExprId<'db>> {
    let exprs = &ctx.bwsm.body.exprs;
    let mut uses = Vec::new();
    for &lambda in builder_lambda_args {
        let Expr::Lambda { body, .. } = &exprs[lambda] else {
            continue;
        };
        for expr_id in exprs_in_subtree(&ctx.bwsm.body, *body) {
            let Expr::Call { args, .. } = &exprs[expr_id] else {
                continue;
            };
            if matches!(ctx.expr_ty(expr_id), InferTy::Resolved(t) if !t.has_error(ctx.db)) {
                continue;
            }
            uses.extend(args.iter().copied().filter(|a| {
                // The builder lambda itself carries the variable in its own
                // function type's receiver, how the receiver reaches its
                // body.
                !ctx.postponed_consumed_args.contains(a)
                    && !builder_lambda_args.contains(a)
                    && matches!(ctx.expr_ty(*a), InferTy::Resolved(t)
                        if type_contains_postponed(ctx, t, id))
            }));
        }
    }
    uses
}

/// Record the selected dispatch receiver type for a Kotlin instance member
/// call, property/field read, or member extension. For member extensions, the
/// syntactic receiver is the extension receiver, so the dispatch receiver is
/// always resolved from the enclosing implicit receiver stack.
pub fn record_dispatch_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    resolved: &ResolvedName<'db>,
    explicit_dispatch: Option<Type<'db>>,
) {
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let (owner, member_index, is_extension) = match *resolved {
        ResolvedName::Member {
            owner,
            member_index,
        } => (owner, member_index, false),
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (owner, member_index, true),
        _ => return,
    };
    let decl = ctx.type_decl(owner);
    if decl.is_kotlin_file_facade(ctx.db) {
        return;
    }
    let Some(member) = decl.member(ctx.db, member_index) else {
        return;
    };
    if member.modifiers.contains(vlie_item_tree::Modifiers::STATIC) {
        return;
    }
    let has_extension_receiver = is_extension
        || matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Method {
                receiver_type_index: Some(_),
                ..
            } | vlie_declaration_types::MemberDeclKind::Property {
                receiver_type_index: Some(_),
                ..
            }
        );
    let dispatch = if !has_extension_receiver {
        explicit_dispatch.or_else(|| implicit_dispatch_receiver_for(ctx, expr_id, owner))
    } else {
        implicit_dispatch_receiver_for(ctx, expr_id, owner)
    };
    if let Some(ty) = dispatch {
        ctx.in_progress.dispatch_receiver_types.insert(expr_id, ty);
    }
}

/// Collect directional bounds from an expected-type context in a postponed
/// body. Open variables in the actual type receive upper bounds, and open
/// variables in the expected type receive lower bounds, through the relevant
/// nominal projection. Mark the expression as a consuming use for the
/// no-information check.
pub fn record_postponed_from_expected<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
    check: Option<vlie_inference_context::context::DeferredAssignabilityKind<'db>>,
) {
    if actual.has_error(ctx.db) || expected.has_error(ctx.db) {
        return;
    }
    let mut bindings = Vec::new();
    if type_contains_any_postponed(ctx, actual) {
        extract_postponed_from_expected(ctx, actual, expected, BoundKind::Upper, &mut bindings);
    }
    if type_contains_any_postponed(ctx, expected) {
        extract_postponed_bindings(ctx, expected, actual, &mut bindings);
    }
    if bindings.is_empty() {
        return;
    }
    if let Some(kind) = check {
        defer_postponed_check(
            ctx,
            &bindings,
            vlie_inference_context::context::DeferredAssignability {
                expr: expr_id,
                actual,
                expected,
                kind,
            },
        );
    }
    vlie_inference_context::pcla::consume(ctx, expr_id);
    // When `expr_id` reads a component/property from a local variable whose
    // initializer forwarded the same postponed variable into its return type
    // (such as `val (a: Base<T>, b: Base<T>) = this to this`), mark those
    // forwarded arguments as consumed too for the no-information check.
    let receiver_local = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir_queries::Expr::Call {
            receiver: Some(recv),
            ..
        }
        | vlie_hir_queries::Expr::FieldAccess { receiver: recv, .. } => {
            match ctx.bwsm.body.exprs[*recv] {
                vlie_hir_queries::Expr::LocalRef(binding) => Some(binding),
                _ => None,
            }
        }
        _ => None,
    };
    if let Some(local_binding) = receiver_local
        && let Some(&stmt_id) = ctx.bwsm.body.local_declarations.get(local_binding)
        && let vlie_hir_queries::Stmt::Let {
            pat,
            initializer: Some(src),
            ..
        } = ctx.bwsm.body.stmts[stmt_id]
        && let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
        && binding == local_binding
        && let InferTy::Resolved(src_ty) = ctx.expr_ty(src)
        && bindings
            .iter()
            .any(|(id, _)| type_contains_postponed(ctx, src_ty, *id))
        && let vlie_hir_queries::Expr::Call { args, .. } = &ctx.bwsm.body.exprs[src]
    {
        let src_args: Vec<_> = args
            .iter()
            .copied()
            .filter(|&arg| {
                matches!(ctx.expr_ty(arg), InferTy::Resolved(at)
                    if bindings.iter().any(|(id, _)| type_contains_postponed(ctx, at, *id)))
            })
            .collect();
        for arg in src_args {
            vlie_inference_context::pcla::consume(ctx, arg);
        }
    }
    record_postponed_bindings(ctx, expr_id, bindings);
}

/// Record retyped poly arg.
pub fn record_retyped_poly_arg<'db>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    ty: Type<'db>,
) {
    if vlie_inference_context::utils::is_java(ctx) {
        let recorded =
            vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
                ctx.db, ctx.view, ty,
            );
        ctx.in_progress
            .record_expr(arg_id, InferTy::Resolved(recorded));
    } else if !ty.has_transient_capture(ctx.db) {
        ctx.in_progress.record_expr(arg_id, InferTy::Resolved(ty));
    }
}

/// Report the access failure of a resolved constructor declaration.
pub fn report_inaccessible_constructor<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
) {
    let name = class.fqn(ctx.db).class_path.last().cloned();
    vlie_inference_type_lookup::body_scope_type_lookup::report_inaccessible_member(
        ctx,
        expr_id,
        class,
        visibility,
        smol_str::format_smolstr!("{}()", name.unwrap_or_default()),
    );
}

/// J10002 / K10004 when a call's inference system is contradictory, or
/// J10003 / K10005 when the contradiction traces back to a type parameter's
/// declared bound (§18.1.3) rather than to the call's arguments or target. The
/// kinds are language-specific because the Java and Kotlin diagnostic
/// references are separate.
pub fn report_inference_failure<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    violates_declared_bound: bool,
) {
    let diagnostic = inference_failure(ctx, expr_id, violates_declared_bound);
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// J10002 at the Java invocation `expr_id` whose target's bounds contradict
/// its arguments' (JLS 18.5.2.1): javac reports it as `prob.found.req` at
/// the invocation's `(`, the position of its tree, so it stands beside an
/// error javac reports at the method's name, such as the call's ambiguity.
pub fn report_target_contradiction<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let diagnostic = inference_failure(ctx, expr_id, false);
    let diagnostic = match ctx.java_sites().invocation_position_in_body(&expr_id) {
        Some(&at) => diagnostic.with_reported_at(at),
        None => diagnostic,
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// JLS 18.4 for an unchecked Java invocation: a variable its arguments leave
/// unbounded, `None` in `types`, resolves in `solved` to its first declared
/// bound, or its erasure when the bound names the method's own type
/// parameters, and to `Object` for none. The invocation's result is erased
/// (JLS 15.12.2.6), so the choice reaches only the formal parameter types
/// its arguments are checked against.
pub fn resolve_unchecked_unbounded<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    types: &[Option<Type<'db>>],
    first_bounds: &[Option<Type<'db>>],
    solved: &mut [Type<'db>],
) {
    if !vlie_inference_context::utils::is_java(ctx) || !invocation_is_unchecked(ctx, expr_id) {
        return;
    }
    for (i, slot) in solved.iter_mut().enumerate() {
        if types.get(i).is_some_and(|t| t.is_none()) {
            *slot = match first_bounds.get(i).copied().flatten() {
                Some(bound) if !bound.mentions_type_param_of(ctx.db, owner) => bound,
                Some(bound) => {
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, bound)
                }
                None => vlie_inference_context::utils::object_type(ctx.db, ctx.view),
            };
        }
    }
}

/// Whether `resolved` refers to the function currently under inference — the basis
/// for detecting a self-recursive call (K11001, K11010). Handles a top-level
/// function and a direct method of a top-level class; anonymous-class members
/// never match.
pub fn resolved_is_enclosing_fn<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
) -> bool {
    if ctx.func.inner_class(ctx.db).is_some() {
        return false;
    }
    match resolved {
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_salsa::same_declaring_file(ctx.db, *file, ctx.func.file(ctx.db))
                && ctx
                    .func
                    .item_loc(ctx.db)
                    .is_some_and(|loc| loc.top_level == *item_index)
                && ctx.func.member(ctx.db) == Some(0)
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            if ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db)
                && let DeclOrigin::Source(file) = owner.origin(ctx.db)
            {
                return vlie_salsa::same_declaring_file(ctx.db, file, ctx.func.file(ctx.db))
                    && ctx
                        .func
                        .item_loc(ctx.db)
                        .is_some_and(|loc| loc.top_level == *member_index)
                    && ctx.func.member(ctx.db) == Some(0);
            }
            ctx.func.member(ctx.db) == Some(*member_index)
                && matches!(
                    vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type(ctx).kind(ctx.db),
                    TypeKind::Applied { base, .. } if *base == *owner
                )
        }
        _ => false,
    }
}
