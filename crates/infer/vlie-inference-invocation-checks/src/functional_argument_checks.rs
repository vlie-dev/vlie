// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks Java functional argument congruence and resolves method-reference qualifiers.

use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::TypeRef;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_functional::reference_targets::reference_members;
use vlie_inference_functional::reference_targets::type_is_unsolved;
use vlie_inference_receiver_lookup::callback_signatures::LAMBDA_BODY_KINDS;
use vlie_inference_receiver_lookup::callback_signatures::anonymous_context_params;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_inference_receiver_lookup::callback_signatures::is_block_body;
use vlie_inference_receiver_lookup::callback_signatures::lambda_block_ends_alive;
use vlie_inference_receiver_lookup::callback_signatures::lambda_body_is_conditional;
use vlie_inference_receiver_lookup::callback_signatures::lambda_is_argument;
use vlie_inference_receiver_lookup::callback_signatures::lambda_is_implicitly_typed;
use vlie_inference_receiver_lookup::callback_signatures::parameter_type;

/// The array type an array constructor reference `ArrayType::new` creates
/// (JLS 15.13.1): `Some(T[])` when `expr_id` has that form and its array type
/// resolves without error; `None` otherwise. An array constructor reference is
/// always exact.
pub fn array_constructor_ref_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<Type<'db>> {
    let Expr::MethodRef {
        receiver: None,
        type_ref: Some(array),
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    if method_name != "new" || !matches!(array.unannotated(), TypeRef::Array { .. }) {
        return None;
    }
    let ret = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
        ctx,
        array,
        ctx.expr_position(expr_id),
    );
    (!ret.has_error(ctx.db)).then_some(ret)
}

/// [`check_java_lambda_congruence`] over each lambda, at the lambda.
pub fn check_each_java_lambda<'db>(ctx: &mut InferenceContext<'db>) {
    use vlie_hir_queries::{HirNode, each_child};
    let mut targets: Vec<(ExprId<'db>, Type<'db>)> =
        ctx.lambda_targets.iter().map(|(&l, &t)| (l, t)).collect();
    // Deterministic source order independent of FxHashMap iteration order.
    targets.sort_by_key(|(lambda, _)| {
        (
            ctx.expr_diagnostic_range(*lambda).start(),
            lambda.into_raw(),
        )
    });
    for (lambda, target) in targets {
        if target.has_error(ctx.db) {
            continue;
        }
        // An unsolved result is still some type, never `void`, which is all
        // the shape of a body is read against (J10007).
        let unsolved = type_is_unsolved(ctx, target);
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            continue;
        };
        let void_target = vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, target);
        let report = |ctx: &mut InferenceContext<'db>,
                      at: ExprId<'db>,
                      kind: vlie_diagnostics::DiagnosticKind| {
            let range = ctx.expr_diagnostic_range(at);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::new(kind, range));
        };
        if matches!(ctx.bwsm.body.exprs[body], Expr::Block { .. }) {
            // The body's own `return`s, not those of a lambda inside it.
            let mut returns: Vec<(ExprId<'db>, Option<ExprId<'db>>)> = Vec::new();
            let mut work = vec![HirNode::Expr(body)];
            while let Some(node) = work.pop() {
                if let HirNode::Expr(e) = node {
                    match &ctx.bwsm.body.exprs[e] {
                        Expr::Lambda { .. } => continue,
                        Expr::Return { value, .. } => returns.push((e, *value)),
                        _ => {}
                    }
                }
                each_child(&ctx.bwsm.body, node, |c| work.push(c));
            }
            // The checked descriptor supplies the expected result even when
            // the block itself fails congruence. A return value rejected by
            // a void descriptor has an erroneous conversion result.
            let poly_argument =
                lambda_is_argument(ctx, lambda) && !ctx.java_sites().is_argument_lambda(&lambda);
            let lone =
                lambda_is_argument(ctx, lambda) && ctx.lone_candidate_lambdas.contains(&lambda);
            if !unsolved && ctx.record_lowering_facts
                && (poly_argument || !void_target
                    && (!lambda_is_argument(ctx, lambda) || lone)
                    && !vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility(ctx, body).0)
            {
                for &(_, value) in &returns {
                    if let Some(value) = value {
                        ctx.in_progress.assignment_targets.insert(value, target);
                        if void_target {
                            ctx.in_progress.record_expr(value, InferTy::Resolved(Type::new_error(ctx.db)));
                        }
                    }
                }
            }
            // An argument of an invocation with one candidate meets that
            // candidate's function type alone, and javac reports a body that
            // misses its result as the candidate's inapplicability, at the
            // lambda (`Resolve.InapplicableSymbolError` in the compact form
            // `MethodResolutionDiagHelper` rewrites it to).
            // An argument whose body returns a value on one path and none on
            // another is neither void- nor value-compatible (JLS 15.27.2).
            // javac reads that shape while it checks an implicitly typed
            // argument against a candidate whose function type returns a
            // value, and reports it there (J10007, the structural check of
            // `DeferredAttr`); an explicitly typed one is attributed in full,
            // and a `void` function type sees only the unexpected value.
            if vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility(
                ctx, body,
            ) == (false, false)
                && lambda_is_argument(ctx, lambda)
            {
                if !void_target && lambda_is_implicitly_typed(ctx, lambda) {
                    let range = ctx.expr_diagnostic_range(body);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                        range,
                    ));
                }
                if lone && !unsolved {
                    let kind = if void_target {
                        vlie_diagnostics::DiagnosticKind::LambdaReturnsValueForVoid
                    } else {
                        vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue
                    };
                    report(ctx, lambda, kind);
                }
                continue;
            }
            if unsolved {
                continue;
            }
            let mut reported_lone = false;
            for &(ret, value) in &returns {
                match (void_target, value) {
                    (true, Some(v)) if lone && matches!(ctx.bwsm.body.exprs[v], Expr::Missing) => {}
                    (true, Some(_)) if lone => {
                        if !reported_lone {
                            reported_lone = true;
                            report(
                                ctx,
                                lambda,
                                vlie_diagnostics::DiagnosticKind::LambdaReturnsValueForVoid,
                            );
                        }
                    }
                    (true, Some(v)) => {
                        // A value recovery left out has no text of its own.
                        let range = Some(ctx.expr_diagnostic_range(v))
                            .filter(|range| !range.is_empty())
                            .unwrap_or_else(|| ctx.expr_diagnostic_range(ret));
                        let diagnostic = vlie_diagnostics::Diagnostic::new(
                            vlie_diagnostics::DiagnosticKind::LambdaReturnsValueForVoid,
                            range,
                        )
                        .with_before_attribution();
                        // javac reports it at the value, before it attributes
                        // that (`Attr.visitReturn`).
                        let diagnostic = match ctx.java_sites().return_value_position_in_body(&ret)
                        {
                            Some(&at) => diagnostic.with_reported_at(at),
                            None => diagnostic,
                        };
                        ctx.in_progress.diagnostics.push(diagnostic);
                    }
                    (false, None) => {
                        if lone {
                            if !reported_lone {
                                reported_lone = true;
                                report(
                                    ctx,
                                    lambda,
                                    vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue,
                                );
                            }
                        } else {
                            report(
                                ctx,
                                ret,
                                vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue,
                            );
                        }
                    }
                    (false, Some(v)) => {
                        let value_ty = ctx.expr_ty(v);
                        vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion(
                            ctx,
                            v,
                            &value_ty,
                            &InferTy::Resolved(target),
                            vlie_inference_receiver_lookup::operand_types::Conversion::LambdaReturn,
                        );
                    }
                    (true, None) => {}
                }
            }
            // A body that control leaves at its end gives no value there where
            // one is expected (`Attr.checkLambdaCompatible`). A lone
            // candidate's lambda is reported once, whatever its body lacks.
            let argument = lambda_is_argument(ctx, lambda);
            if !void_target
                && !reported_lone
                && (lone || !argument)
                && lambda_block_ends_alive(ctx, body)
            {
                report(
                    ctx,
                    lambda,
                    vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue,
                );
            }
            continue;
        }
        // A missing body has no form or type to judge; the parser reports it.
        if unsolved || matches!(ctx.bwsm.body.exprs[body], Expr::Missing) {
            continue;
        }
        let body_ty = ctx.expr_ty(body);
        let body_is_void = matches!(&body_ty, InferTy::Resolved(t) if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, *t));
        if void_target {
            let statement = matches!(
                ctx.bwsm.body.exprs[body],
                Expr::Call { .. }
                    | Expr::New { .. }
                    | Expr::NewAnonymous { .. }
                    | Expr::Assign { .. }
                    | Expr::CompoundAssign { .. }
                    | Expr::PreIncrement { .. }
                    | Expr::PreDecrement { .. }
                    | Expr::PostIncrement { .. }
                    | Expr::PostDecrement { .. }
            );
            // A conditional or `switch` expression is a poly expression
            // whose result can't be `void` (JLS 15.25, 15.28.1), which
            // javac reports as a bad return type rather than as no
            // statement expression.
            if lambda_body_is_conditional(ctx, lambda) {
                report(
                    ctx,
                    body,
                    vlie_diagnostics::DiagnosticKind::LambdaConditionalBodyForVoid,
                );
                continue;
            }
            // A parenthesized statement expression is no statement
            // expression either (JLS 14.8).
            if !statement || ctx.java_sites().has_parenthesized_lambda_body(&lambda) {
                let range = ctx.expr_diagnostic_range(body);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::LambdaBodyNotStatementExpression,
                        range,
                    ));
            }
        } else if body_is_void {
            let want = ctx.type_printer().display_type(target);
            let range = ctx.expr_diagnostic_range(body);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::LambdaReturnNotConvertible,
                    range,
                    [smol_str::SmolStr::new("void"), smol_str::SmolStr::new(want)],
                ));
        } else {
            vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion(
                ctx,
                body,
                &body_ty,
                &InferTy::Resolved(target),
                vlie_inference_receiver_lookup::operand_types::Conversion::LambdaReturn,
            );
        }
    }
}

/// JLS 15.27.3: a lambda is compatible with its target function type only
/// when its body gives the result that type expects. Against a `void` result
/// an expression body must be a statement expression and no `return` may
/// carry a value; against a value result an expression body may not be
/// `void`, every `return` carries a value, and each value is in an
/// assignment context whose target is the result type. A target whose result
/// is still unsolved, or holds an error, is left alone.
pub fn check_java_lambda_congruence<'db>(ctx: &mut InferenceContext<'db>) {
    let before = ctx.in_progress.diagnostics.len();
    check_each_java_lambda(ctx);
    // A lambda checked as its generic invocation's argument against the
    // parameter the invocation's completion instantiated fails that
    // invocation's inference in javac, which reports it at the invocation
    // (`infer.no.conforming.assignment.exists`).
    let sites: Vec<(rowan::TextRange, rowan::TextSize)> = ctx
        .lambda_inference_sites
        .iter()
        .filter_map(|(&lambda, &call)| {
            let at = *ctx.java_sites().invocation_position_in_body(&call)?;
            Some((ctx.expr_range(lambda), at))
        })
        .collect();
    if sites.is_empty() {
        return;
    }
    for d in &mut ctx.in_progress.diagnostics[before..] {
        if !LAMBDA_BODY_KINDS.contains(&d.kind) {
            continue;
        }
        if let Some((_, at)) = sites
            .iter()
            .filter(|(range, _)| range.contains_range(d.range))
            .min_by_key(|(range, at)| (range.len(), range.start(), *at))
            && *at != d.range.start()
        {
            d.context.get_or_insert_default().reported_at = Some(*at);
        }
    }
}

/// The function type a Kotlin local function's own signature gives, for the
/// calls its body makes to it. `None` when an expression body leaves the
/// result to be inferred, which such a call can't take part in.
pub fn declared_function_type<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> Option<Type<'db>> {
    if !ctx.bwsm.is_function_expression(lambda) {
        return None;
    }
    let Expr::Lambda {
        params,
        param_types,
        return_type,
        signature,
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return None;
    };
    let at = ctx.expr_position(lambda);
    let resolve = |tr| {
        vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at)
    };
    let ret = match return_type {
        Some(tr) => resolve(tr),
        None if is_block_body(ctx, lambda) => ctx.unit_type(),
        None => return None,
    };
    let params = params
        .iter()
        .zip(param_types)
        .map(|(&param, tr)| {
            let written = tr.as_ref().map(resolve)?;
            Some(parameter_type(ctx, signature.as_deref(), param, written))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: written_receiver(ctx, lambda),
            params: value_function_params(ctx, lambda, params),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    ))
}

/// The arguments `receiver` gives `owner`'s class-level type parameters,
/// `Traversable<Integer>`'s for a `List<Integer>` receiver whose `product()`
/// `Traversable` declares, read off `parameterized_supertypes` so an ancestor
/// that reorders or drops arguments stays correct. Empty when there is no
/// receiver or it reaches `owner` raw.
pub fn member_class_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Option<Type<'db>>,
) -> Vec<Type<'db>> {
    let is_owner =
        |t: &Type<'db>| matches!(t.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner);
    let applied = receiver.and_then(|recv| {
        if is_owner(&recv) {
            return Some(recv);
        }
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, recv)
            .iter()
            .copied()
            .find(is_owner)
    });
    match applied.map(|a| a.kind(ctx.db).clone()) {
        Some(TypeKind::Applied { args, .. }) => {
            // A wildcard receiver gives a member its declared capture bound
            // (JLS 5.1.10, 15.13.1), not an unconditional Object.
            vlie_inference_member_attribution::member_access_and_type_resolution::type_args_as_solved(ctx, owner, &args)
        }
        _ => Vec::new(),
    }
}

/// The type the method reference `expr_id` searches (JLS 15.13.1): its
/// receiver expression's type, or the type its qualifier names, type
/// arguments included, with whether an expression supplies the receiver.
/// `None` for an array type, or a receiver whose type isn't known yet.
pub fn method_ref_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    resolved_receiver: Option<Type<'db>>,
) -> Option<(Type<'db>, bool)> {
    let Expr::MethodRef {
        receiver, type_ref, ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    match (receiver, type_ref.as_ref().map(TypeRef::unannotated)) {
        (Some(r), _) => {
            let ty = resolved_receiver.or_else(|| match ctx.expr_ty(*r) {
                InferTy::Resolved(ty) => Some(ty),
                _ => None,
            })?;
            // A bare T::m parses as an expression. A value named T wins
            // over the type parameter, so only retry an unresolved path.
            if matches!(ty.kind(ctx.db), TypeKind::Error)
                && let Expr::Path(path) = &ctx.bwsm.body.exprs[*r]
                && let [name] = path.segments.as_ref()
            {
                let named = TypeRef::named([], vlie_item_tree::Name::new(name.clone()));
                let param =
                    vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                        ctx,
                        &named,
                        ctx.expr_position(*r),
                    );
                if matches!(param.kind(ctx.db), TypeKind::TypeParam { .. }) {
                    return Some((param, false));
                }
            }
            Some((ty, !ctx.in_progress.is_type_name(*r)))
        }
        (None, Some(TypeRef::Array { .. })) | (None, None) => None,
        (None, Some(tr)) => Some((
            vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                tr,
                ctx.expr_position(expr_id),
            ),
            false,
        )),
    }
}

/// The type arguments the method reference `expr_id` writes after its `::`
/// (JLS 15.13), resolved in the scope they are written in, as an
/// invocation's explicit type arguments are (JLS 6.5.5.1); empty when it
/// elides them.
pub fn method_ref_type_args<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Vec<Type<'db>> {
    match &ctx.bwsm.body.exprs[expr_id] {
        Expr::MethodRef { type_args, .. } => type_args
            .iter()
            .map(|tr| {
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                    ctx,
                    tr,
                    ctx.expr_position(expr_id),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The methods that the reference `expr_id` could denote if it wrote `name`.
pub fn reference_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Vec<vlie_name_resolution::ResolvedName<'db>> {
    method_ref_qualifier(ctx, expr_id, None)
        .and_then(|(self_ty, _)| reference_members(ctx, self_ty, name))
        .map(|members| members.candidates)
        .unwrap_or_default()
}

/// Whether `expected`'s single-abstract-method return position is still an
/// unsolved inference marker — the caller's own type parameter, not yet
/// bound to anything. Only then is it worth describing a method reference by
/// its own signature rather than by the target type (see
/// `infer_method_ref_combine`).
pub fn sam_return_is_unsolved<'db>(ctx: &InferenceContext<'db>, expected: Type<'db>) -> bool {
    let Some((_, ret)) = extract_sam_signature(expected, ctx) else {
        return false;
    };
    type_is_unsolved(ctx, ret)
}

/// Value function params.
pub fn value_function_params<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    params: Vec<Type<'db>>,
) -> Box<[Type<'db>]> {
    let context = anonymous_context_params(ctx, lambda);
    if context.is_empty() {
        return params.into_boxed_slice();
    }
    context
        .iter()
        .map(|(pat, written)| {
            if let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[*pat]
                && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding)
            {
                return *ty;
            }
            vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                written,
                ctx.expr_position(lambda),
            )
        })
        .chain(params)
        .collect()
}

/// The receiver type `fun A.f()` or `fun A.()` writes.
pub fn written_receiver<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> Option<Type<'db>> {
    let Expr::Lambda {
        signature: Some(signature),
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return None;
    };
    let receiver = signature.receiver_type.as_ref()?;
    let at = ctx.expr_position(lambda);
    Some(
        vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, receiver, at),
    )
}
