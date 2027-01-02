// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects and filters callable candidates for qualified expressions.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_type_attribution::application_diagnostics::CallDiagnosisOps as _;
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_overload_applicability::receiver_reachability::Reached;

use vlie_inference_candidate_mapping::receiver_call_candidates::receiver_call_candidates;
use vlie_inference_candidate_preparation::candidate_preparation::CalledValue;
use vlie_inference_candidate_preparation::candidate_preparation::extension_receiver_types;
use vlie_inference_candidate_preparation::candidate_preparation::select_through_receiver;
use vlie_inference_candidate_preparation::candidate_preparation::value_callee_type;
/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::record_postponed_bindings;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_overload_applicability::receiver_applicability::takes_receiver;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_bindings;
use vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_from_expected;
use vlie_inference_receiver_lookup::call_site::MemberScope;
use vlie_inference_receiver_lookup::call_site::candidate_vararg_element;
use vlie_inference_receiver_lookup::call_site::defer_postponed_check;
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_inference_receiver_lookup::call_site::is_callback_argument;
use vlie_inference_receiver_lookup::call_site::is_infix_call_expr;
use vlie_inference_receiver_lookup::call_site::package_segments;
use vlie_inference_receiver_lookup::call_site::record_kotlin_argument_facts;
use vlie_inference_type_attribution::invocation_types::is_extension_function;
use vlie_inference_type_attribution::invocation_types::is_lexical_function_value;
use vlie_inference_type_attribution::invocation_types::nested_class_of_name;

/// What each argument in `args` brings to its call's overload selection.
pub fn argument_types<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Vec<InferTy<'db>> {
    args.iter()
        .map(|&arg| {
            let ty = crate::integer_literal::given_type(ctx, arg);
            // Keep Kotlin spread operand array types intact so applicability
            // distinguishes `IntArray` from `Array<Int>` and handles `Array<*>`,
            // normalizing only a raw JVM `TypeKind::Array` to its Kotlin array class.
            if !vlie_inference_context::utils::is_java(ctx)
                && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
                && let InferTy::Resolved(array) = ty
                && let TypeKind::Array(element) = array.kind(ctx.db)
            {
                return InferTy::Resolved(vlie_type_views::kotlin_view::vararg_parameter(
                    ctx.db, ctx.view, *element,
                ));
            }
            ty
        })
        .collect()
}

/// The declared return type of a callback parameter type `pt`, whether it's
/// a native `Function { ret, .. }` (Kotlin's function-type syntax) or a
/// user/JDK-declared SAM (single-abstract-method) interface (Java's
/// `BiFunction<A, B, C>` and friends, resolved via
/// [`extract_sam_signature`](vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature) —
/// substituted with `pt`'s own actual type arguments, so a still-unresolved
/// synthetic type-param placeholder anywhere in `pt`'s type argument list
/// survives into the result unchanged). `None` when `pt` is neither shape
/// (not a callback parameter type at all).
pub fn callback_return_type<'db>(ctx: &InferenceContext<'db>, pt: Type<'db>) -> Option<Type<'db>> {
    match pt.kind(ctx.db) {
        TypeKind::Function { ret, .. } => Some(*ret),
        TypeKind::Applied { .. } => crate::callable_ref_mod::callable_target_return(ctx, pt)
            .or_else(|| {
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(pt, ctx)
                    .map(|(_, ret)| ret)
            }),
        _ => None,
    }
}

/// JLS 15.12.2 for a Java call through an explicit receiver: the methods of
/// the name that the receiver's type declares or inherits, checked for
/// applicability against the arguments in the three phases, through the
/// same diagnosis an unqualified call gets (ADR-0409), with the receiver's
/// type arguments, captured, substituted into each candidate's parameters.
/// The selection diagnoses applicability before inference and retains that
/// diagnosis for the check that reads the invocation's final type.
pub fn diagnose_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    owner: TypeId<'db>,
    receiver_type: Type<'db>,
    typed: &InferTy<'db>,
) {
    if !vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let made = ctx
        .receiver_selections
        .remove(&call.expr_id)
        .filter(|made| made.site == receiver_type);
    let made = match made {
        Some(made) => made,
        None => {
            let candidates = receiver_call_candidates(ctx, owner, call.method_name);
            if candidates.is_empty() {
                return;
            }
            select_through_receiver(ctx, call, receiver_type, &candidates)
        }
    };
    made.diagnosis.check_typed(ctx, call.args, Some(typed));
}

/// The extensions named `name` a Kotlin call through a receiver of type
/// `receiver` can invoke at `expr`, those of the nearest scope that has one.
/// Lambda inference and final selection both choose among these.
pub fn extensions_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    extensions_in_scope_matching(ctx, expr, name, receiver, &|_| true)
}

/// The extensions [`extensions_in_scope`] finds among those `accepts` takes:
/// one it doesn't hides none further out.
pub fn extensions_in_scope_matching<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let accepts = |candidate: &Reached<'db>| {
        ctx.reads_if(|| {
            !vlie_inference_member_attribution::property_cycles::is_recursive_property(
                ctx, candidate,
            ) && match value_callee_type(ctx, expr, candidate) {
                Some(value) => (!is_lexical_function_value(ctx, candidate)
                    || !is_infix_call_expr(ctx, expr))
                    && vlie_inference_member_attribution::function_receiver_calls::takes_receiver(
                        ctx, &value, receiver,
                    ),
                None => {
                    is_extension_function(ctx, candidate)
                        && takes_receiver(ctx, candidate, Some(receiver))
                }
            } && accepts(candidate)
        })
    };
    let scopes = &ctx.bwsm.scopes;
    let found = vlie_name_resolution::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_name_resolution::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scopes
                .expr_scopes
                .get(&expr)
                .copied()
                .unwrap_or(scopes.root),
        },
        name,
        ctx.expr_position(expr),
        Namespace::Value,
        &ctx.resolution_facts(),
        &|name| Reached::find(ctx, expr, name, &accepts).is_some(),
    );
    let found = Reached::all(ctx, expr, found, &accepts);
    // Lexical lookup reads the classes around the body and no receiver that a
    // function literal or an extension gives, whose members are nearer than
    // any declaration but a local one.
    if matches!(
        found.first().map(|found| &found.name),
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. })
    ) {
        return found;
    }
    let given = crate::member_extension_candidates::member_extensions(ctx, expr, name, &accepts);
    if given.is_empty() { found } else { given }
}

/// The function value a property gives, through an implicit receiver or as
/// an extension, the call
/// `expr_id` of `name` on a receiver of the type `site`, chosen before the
/// lambda arguments are typed: by the shape of the arguments and by those
/// `known_arg_tys` already types, against the extensions that pass the same
/// two tests.
pub fn implicit_value_by_shape<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    site: Type<'db>,
    name: &str,
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<CalledValue<'db>> {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let fits = |candidate: &vlie_inference_context::state::Candidate<'db>| {
        crate::callback_candidate_filtering::candidate_fits_known_args(
            ctx,
            candidate,
            args,
            known_arg_tys,
        )
    };
    let competing = extensions_in_scope_matching(ctx, expr_id, name, site, &|extension| {
        match vlie_inference_candidate_preparation::extension_candidate::candidate(
            ctx, expr_id, extension,
        ) {
            Some(_) => crate::callback_candidate_filtering::extension_by_shape(
                ctx, expr_id, site, args, extension,
            )
            .is_some_and(|candidate| fits(&candidate)),
            None => value_callee_type(ctx, expr_id, extension).is_some(),
        }
    });
    let competing =
        vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations(
            &competing,
        );
    let takes = |value: Type<'db>, params: Vec<Type<'db>>, ret| {
        params.len() == args.len()
            && vlie_inference_candidate_mapping::lambda_candidate_mapping::candidate_by_shape(
                ctx,
                expr_id,
                args,
                function_invoke_candidate(ctx, value, params, ret),
            )
            .is_some_and(|candidate| fits(&candidate))
    };
    let extension =
        vlie_inference_candidate_mapping::property_invoke_candidates::competing_extension_property::<
            Walk,
        >(
            ctx,
            expr_id,
            name,
            vec![site],
            &competing,
            false,
            &|value, _| {
                vlie_inference_type_attribution::function_value_shapes::function_value_params(
                    ctx,
                    expr_id,
                    value,
                    args.len(),
                )
                .is_some_and(|(params, ret)| takes(value, params, ret))
            },
        );
    let dispatch = extension.as_ref().and_then(|property| property.dispatch);
    let applies = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && vlie_inference_member_attribution::function_receiver_calls::receiver_function_params(
                ctx, value, site,
            )
            .is_some_and(|(params, ret)| takes(value, params.to_vec(), ret))
    };
    if let Some((_, value)) =
        vlie_inference_candidate_mapping::property_invoke_candidates::member_value_before(
            ctx, expr_id, name, &competing, dispatch, &applies,
        )
    {
        return Some(CalledValue {
            ty: InferTy::Resolved(value),
            takes_receiver: true,
        });
    }
    extension.map(|property| CalledValue {
        ty: InferTy::Resolved(property.ty),
        takes_receiver: false,
    })
}

/// Whether the class of `site` has a function `name` in `scope`, its own or
/// inherited, that takes the shape of `args`.
pub fn member_function_takes<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    site: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    scope: MemberScope,
) -> bool {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, site)
        .into_iter()
        .flat_map(|class| crate::callback_candidate_filtering::reachable_members(ctx, expr_id, class, name, args))
        .any(|function| {
            vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable(ctx, &function, args)
                && (scope == MemberScope::All
                    || !matches!(
                        function.name,
                        ResolvedName::Member { owner, member_index }
                            if vlie_inference_type_attribution::member_type_projection::is_instance_member(ctx, owner, member_index)
                    ))
        })
}

/// The class `name` of the package `receiver` spells, for a Kotlin call
/// `a.b.C()`. `None` when the first name of `receiver` means a value or a type
/// here, which hides a package.
pub fn package_qualified_class<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let segments = package_segments(ctx, receiver)?;
    let package = segments.join(".");
    // Only a package that exists can be hidden, so most calls through a
    // value resolve no name here.
    if !vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &package) {
        return None;
    }
    let head = segments.first()?;
    if crate::path_and_field_attribution::names_a_value_or_type::<Walk>(ctx, expr_id, head) {
        return None;
    }
    let tid = vlie_name_resolution::package_callable_class(ctx.db, ctx.file, &package, name)?;
    Some(vlie_declaration_index::canonical_in_view(
        ctx.db, ctx.view, tid,
    ))
}

/// The source and classpath top-level functions named `method_name` in the
/// package `receiver` spells, for a Kotlin call `a.b.f()`. Empty when the first
/// name of `receiver` means a value or a type here, which hides a package.
pub fn package_qualified_functions<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    method_name: &str,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    let Some(segments) = package_segments(ctx, receiver) else {
        return smallvec::SmallVec::new();
    };
    let Some(head) = segments.first() else {
        return smallvec::SmallVec::new();
    };
    let package = segments.join(".");
    if !vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &package) {
        return smallvec::SmallVec::new();
    }
    let source =
        vlie_declaration_index::source_package_members(ctx.db, ctx.file, &package, method_name)
            .into_iter()
            .filter(|f| {
                f.is_function
                    && !f.is_extension
                    && (f.visibility != vlie_item_tree::Visibility::Private
                        || vlie_salsa::same_declaring_file(ctx.db, f.file, ctx.file))
            })
            .map(|f| ResolvedName::TopLevelFn {
                file: f.file,
                item_index: f.item_index,
            });
    // A package cannot supply an extension receiver. Use the Kotlin
    // declaration of each facade member to exclude properties and extensions.
    let binary =
        vlie_declaration_index::classpath_package_members(ctx.db, ctx.view, &package, method_name)
            .filter_map(|(owner, member_index)| {
                let declaration = ctx.type_decl(owner);
                let function = declaration.kotlin_member(member_index)?.function()?;
                function.receiver.is_none().then_some(ResolvedName::Member {
                    owner,
                    member_index,
                })
            });
    let functions: smallvec::SmallVec<_> = source
        .chain(binary)
        .filter(|name| vlie_name_resolution::is_kotlin_callable_available(ctx.db, name, ctx.file))
        .collect();
    if !functions.is_empty()
        && crate::path_and_field_attribution::names_a_value_or_type::<Walk>(ctx, expr_id, head)
    {
        return smallvec::SmallVec::new();
    }
    functions
}

/// The class that the Kotlin call `expr_id`, `outer.name(..)`, constructs
/// through the name of a package or of a type around it, where `outer_ty` is
/// the type of `outer`.
pub fn qualified_constructed_class<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    outer_ty: &InferTy<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let Expr::Call {
        receiver: Some(outer),
        ..
    } = ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    package_qualified_class::<Walk>(ctx, expr_id, outer, name).or_else(|| match outer_ty {
        InferTy::Resolved(ty) => nested_class_of_name(ctx, outer, *ty, name),
        _ => None,
    })
}

/// Record what the call `expr_id` of `candidate` says about the variables of
/// the builder lambdas around it, for `resolve_generic_method`'s solve step
/// to read back once the outer call finishes (body-driven PCLA). kotlinc
/// completes the calls of such a lambda in one constraint system with the
/// outer call, so each of them bounds a variable, generic or not: by an
/// argument whose parameter names it (`add(x)` inside `buildList { add(x) }`),
/// by the parameter's type when the argument's names it,
/// by the receiver of a member extension that names it, and as the receiver
/// itself, when the extension's own type arguments decide its arguments.
pub fn record_builder_bounds<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
) {
    if (!vlie_inference_context::utils::is_java(ctx) && !candidate.accessible)
        || ctx.in_progress.reported_calls.contains(&expr_id)
        || ctx.pcla.committed(expr_id)
    {
        return;
    }
    let mut bindings: Vec<(InferVarId, Bound<'db>)> = Vec::new();
    let carries_variable = |ty: &InferTy<'db>| matches!(ty, InferTy::Resolved(ty) if type_contains_any_postponed(ctx, *ty));
    // One of the call's own type parameters can stand for a variable of the
    // builder: `send("")` for `fun <T> Sink<T>.send(value: T)` says of the
    // builder's variable what the argument says of `T`.
    let params: Vec<Type<'db>> = match ctx.in_progress.method_type_args.get(&expr_id) {
        Some((owner, solved)) => candidate
            .params
            .iter()
            .map(|&ty| substitute_type_params(ctx, *owner, ty, solved))
            .collect(),
        None => candidate.params.clone(),
    };
    let takes_variable = candidate.cls_subst.is_some()
        || params
            .iter()
            .any(|&ty| type_contains_any_postponed(ctx, ty));
    if takes_variable || arg_tys.iter().any(carries_variable) {
        // What such a type parameter is bounds nothing from above: the
        // argument decided it.
        let is_open = |expected: Type<'db>| {
            let own = candidate.type_params.as_ref();
            own.is_some_and(|own| expected.mentions_type_param_of(ctx.db, own.owner))
        };
        let open: Vec<bool> = params.iter().map(|&ty| is_open(ty)).collect();
        let mut contributions = Vec::new();
        for (((&expected, open), arg_ty), &arg_expr) in
            (params.iter().zip(open).zip(arg_tys)).zip(args)
        {
            let resolved_arg = ctx
                .in_progress
                .expr_tys
                .get(arg_expr)
                .cloned()
                .unwrap_or_else(|| arg_ty.clone());
            let resolved_arg = match crate::integer_literal::given_type(ctx, arg_expr) {
                InferTy::Resolved(ty) if matches!(ty.kind(ctx.db), TypeKind::IntegerLiteral(_)) => {
                    InferTy::Resolved(ty)
                }
                _ => resolved_arg,
            };
            let arg_concrete = ctx.table.resolve_completely(resolved_arg, None, ctx.db);
            if takes_variable {
                extract_postponed_bindings(ctx, expected, arg_concrete, &mut bindings);
            }
            if !open && type_contains_any_postponed(ctx, arg_concrete) {
                extract_postponed_from_expected(
                    ctx,
                    arg_concrete,
                    expected,
                    BoundKind::Upper,
                    &mut bindings,
                );
            }
            // The argument supplied a constraint on the postponed receiver's
            // own type or through the parameter's; it is not an unread use in
            // the no-information check.
            if bindings.is_empty() {
                continue;
            }
            let deferred = !vlie_inference_context::utils::is_java(ctx)
                && !open
                && !is_callback_argument(ctx, arg_expr)
                && type_contains_any_postponed(ctx, arg_concrete);
            contributions.push((
                arg_expr,
                expected,
                arg_concrete,
                deferred,
                std::mem::take(&mut bindings),
            ));
        }
        // A selected recovery candidate may have failed applicability
        // against the body's prior constraints. Reject all its new argument
        // bounds before they can change the enclosing solution.
        if !vlie_inference_context::utils::is_java(ctx) {
            let trial: Vec<_> = contributions
                .iter()
                .flat_map(|(_, _, _, _, bounds)| bounds.iter().copied())
                .collect();
            if ctx.pcla.argument_conflicts(ctx.db, &trial) {
                if ctx.in_progress.reported_calls.insert(expr_id) {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                            ctx.expr_diagnostic_range(expr_id),
                            [candidate.method_name.clone()],
                        ));
                }
                return;
            }
        }
        for (arg_expr, expected, arg_concrete, deferred, bounds) in contributions {
            if deferred {
                defer_postponed_check(
                    ctx,
                    &bounds,
                    vlie_inference_context::context::DeferredAssignability {
                        expr: arg_expr,
                        actual: arg_concrete,
                        expected,
                        kind: vlie_inference_context::context::DeferredAssignabilityKind::Argument(
                            expr_id,
                        ),
                    },
                );
            }
            vlie_inference_context::pcla::consume(ctx, arg_expr);
            record_postponed_bindings(ctx, arg_expr, bounds);
        }
    }
    if !vlie_inference_context::utils::is_java(ctx)
        && candidate.extended.is_some()
        && let Some((formal, actual)) = extension_receiver_types(ctx, candidate, expr_id)
        && (formal.has_infer_var(ctx.db) || actual.has_infer_var(ctx.db))
    {
        if formal.has_infer_var(ctx.db) {
            extract_postponed_bindings(ctx, formal, actual, &mut bindings);
        }
        if actual.has_infer_var(ctx.db) {
            extract_postponed_from_expected(ctx, actual, formal, BoundKind::Upper, &mut bindings);
            // The extension's own type parameters are variables of the same
            // system. Their solution says what they are at least, unless the
            // call writes them.
            if let Some((owner, solved)) = ctx.in_progress.method_type_args.get(&expr_id) {
                let written = matches!(
                    &ctx.bwsm.body.exprs[expr_id],
                    Expr::Call { type_args, .. } if !type_args.is_empty()
                );
                for (_, bound) in &mut bindings {
                    if bound.ty.mentions_type_param_of(ctx.db, *owner) {
                        bound.ty = substitute_type_params(ctx, *owner, bound.ty, solved);
                        if !written && bound.kind == BoundKind::Equal {
                            bound.kind = BoundKind::Lower;
                        }
                    }
                }
            }
            bindings.retain(|(_, bound)| !bound.ty.has_error(ctx.db));
        }
    }
    record_postponed_bindings(ctx, expr_id, bindings);
}

/// Record Kotlin invocation or constructor shape, varargs element type, and
/// solved per-argument parameter target types when opt-in lowering facts are
/// requested.
pub fn record_kotlin_invocation_facts<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    args: &[ExprId<'db>],
    substituted_params: Option<&[Type<'db>]>,
    substituted_vararg_elem: Option<Type<'db>>,
) {
    let params = substituted_params.unwrap_or(&candidate.params);
    for (&arg, &param) in args.iter().zip(params) {
        if ctx.lambda_value_exits.contains_key(&arg) {
            vlie_inference_type_attribution::functional_targets::finish_bottom_lambda_target(
                ctx, arg, param,
            );
        }
    }
    if args
        .iter()
        .any(|arg| ctx.lambda_value_exits.contains_key(arg))
        && vlie_inference_candidate_mapping::kotlin_call_priority::has_lambda_return_resolution(
            ctx,
            &candidate.name,
        )
    {
        for (&arg, &param) in args.iter().zip(params) {
            crate::integer_literal::finish_contextual_lambda(ctx, arg, param);
        }
    }
    if !ctx.record_lowering_facts {
        return;
    }
    let vararg_elem = substituted_vararg_elem.or_else(|| candidate_vararg_element(ctx, candidate));
    record_kotlin_invocation_signature(ctx, expr_id, candidate, params, vararg_elem);
    record_kotlin_argument_facts(ctx, expr_id, candidate, args, params, vararg_elem);
}

/// Retain the callable's signature independently of whether its argument
/// mapping succeeded. A rejected call to a unique declaration has that
/// declaration's signature without committing argument conversions.
pub fn record_kotlin_invocation_signature<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    params: &[Type<'db>],
    vararg_elem: Option<Type<'db>>,
) {
    if !ctx.record_lowering_facts {
        return;
    }
    let member = match candidate.name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, Some(member_index))),
        ResolvedName::TopLevelFn { file, item_index } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| vlie_declaration_index::source_facade(ctx.db, sf))
            .map(|facade| (facade, Some(item_index))),
        ResolvedName::Type(owner) => Some((owner, None)),
        _ => None,
    };
    let is_constructor = candidate.method_name == vlie_item_tree::CONSTRUCTOR_NAME
        || matches!(candidate.name, ResolvedName::Type(_));
    if let Some(member) = member {
        let suspend = member
            .1
            .and_then(|index| ctx.method_modifiers(member.0, index))
            .is_some_and(|modifiers| modifiers.contains(vlie_item_tree::Modifiers::SUSPEND));
        ctx.kotlin_invocations.insert(
            expr_id,
            vlie_inference_context::context::KotlinInvocationFact {
                member,
                is_constructor,
                vararg_element: vararg_elem,
                signature_parameters: candidate.kotlin_mapping.as_ref().map_or_else(
                    || Some(params.to_vec().into_boxed_slice()),
                    |mapping| mapping.declaration_params.clone(),
                ),
                signature_result: None,
                extension_receiver: candidate.extended,
                suspend,
                awaits_completion: false,
            },
        );
    }
}

/// The call's own arguments that are lambda literals whose declared
/// parameter type is a callback type (native `Function` or a SAM interface)
/// mentioning `type_param_index` in its *return* position, regardless of
/// receiver — the "type parameter solvable only from a callback argument"
/// design's Phase 2 shape (`<K2, V2> HashMap<K2, V2> map(BiFunction<? super
/// K, ? super V, Tuple2<K2, V2>> mapper)`, `K2`/`V2` appearing only in
/// `mapper`'s return type). Purely structural, mirroring
/// [`vlie_inference_candidate_preparation::candidate_preparation::builder_lambda_args_for`] exactly except
/// for which position it checks
/// — used by `resolve_generic_method` as a second, independent
/// postponed-eligibility source beside the receiver shape.
pub fn return_position_lambda_args_for<'db>(
    ctx: &InferenceContext<'db>,
    type_param_index: u16,
    tp_owner: TypeId<'db>,
    param_types: &[Type<'db>],
    args: &[ExprId<'db>],
) -> Vec<ExprId<'db>> {
    param_types
        .iter()
        .zip(args.iter())
        .filter_map(|(pt, &a)| {
            let ret = callback_return_type(ctx, *pt)?;
            let is_lambda_literal = matches!(ctx.bwsm.body.exprs[a], Expr::Lambda { .. });
            (is_lambda_literal && ret.mentions_type_param(ctx.db, tp_owner, type_param_index))
                .then_some(a)
        })
        .collect()
}

/// Gives each literal argument whose parameter is a type parameter that a
/// callable reference beside it takes too the type the reference takes, when
/// the literal can have it, and its default class otherwise: in `ap(1, ::f)`
/// for `<T, R> ap(x: T, f: (T) -> R)`, `1` is a `Long` when `f` takes one
/// (Kotlin specification, "Integer literal types"). A lambda says nothing,
/// because its own parameter types come from the call.
pub fn type_literals_by_references<'db>(
    ctx: &InferenceContext<'db>,
    param_types: &[Type<'db>],
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    arg_concrete: &mut [Type<'db>],
) {
    use vlie_type_model::PrimitiveType as P;
    let db = ctx.db;
    let taken = |ty| {
        crate::callable_ref_mod::expected_callable_inputs(
            ctx,
            &Expected::Type(InferTy::Resolved(ty)),
        )
        .map(|(receiver, params)| receiver.into_iter().chain(params).collect::<Vec<_>>())
        .unwrap_or_default()
    };
    for (i, literal) in arg_tys.iter().enumerate().take(param_types.len()) {
        let admits: &[P] = match literal {
            InferTy::IntLiteral => &[P::Int, P::Long, P::Short, P::Byte],
            InferTy::LongLiteral => &[P::Long],
            InferTy::FloatLiteral => &[P::Float],
            InferTy::DoubleLiteral => &[P::Double],
            _ => continue,
        };
        let param = param_types[i];
        if !matches!(param.kind(db), TypeKind::TypeParam { .. }) {
            continue;
        }
        let accepted = param_types
            .iter()
            .zip(arg_concrete.iter())
            .zip(args)
            .filter(|(_, arg)| matches!(ctx.bwsm.body.exprs[**arg], Expr::MethodRef { .. }))
            .flat_map(|((formal, actual), _)| taken(*formal).into_iter().zip(taken(*actual)))
            .find_map(|(formal, actual)| (formal.kind(db) == param.kind(db)).then_some(actual));
        let Some(accepted) = accepted else {
            continue;
        };
        let admitted = vlie_type_views::kotlin_view::primitive_of_kotlin_class(db, accepted)
            .is_some_and(|primitive| admits.contains(&primitive));
        let default = arg_concrete[i];
        arg_concrete[i] = if admitted { accepted } else { default };
    }
}
