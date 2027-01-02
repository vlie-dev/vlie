// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks lambda and method-reference compatibility with functional overload candidates.

use vlie_hir_queries::ExprId;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::Candidate;

// ── Overload resolution (JLS §15.12.2 / G1) ──────────────────────────────

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body (`ReceiverSelection`).
/// A call no method applies to is typed through the candidate
/// `CallSelection::typed_candidate` takes from the same selection. A
/// diamond creation's is made among its constructors read as generic
/// methods ([`vlie_inference_context::state::DiamondSelection`]), which its inference and its
/// diagnosis read.
use vlie_inference_context::state::Phase;
use vlie_inference_receiver_lookup::overload_inputs::ReturnCheck;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;
use vlie_inference_receiver_lookup::overload_inputs::candidate_generics;
use vlie_inference_receiver_lookup::overload_inputs::rename_type_params;
use vlie_inference_receiver_lookup::overload_inputs::result_leaves;
use vlie_inference_type_attribution::application_diagnostics::erasure;
use vlie_inference_type_attribution::application_diagnostics::functional_result;
use vlie_inference_type_attribution::application_diagnostics::met_by_form;
use vlie_inference_type_attribution::application_diagnostics::names_type_variable;
use vlie_inference_type_attribution::application_diagnostics::unchecked_conversion;
use vlie_inference_type_attribution::application_diagnostics::with_unknown_parts;

/// A Java candidate's signature as JLS 8.4.2 compares it: its own type
/// parameters with their bounds, and its parameter types, read with the
/// receiver's type arguments (javac's `Types.memberType`). A nullness
/// annotation is no part of a signature (JLS 4.10), so
/// `contains(@Nullable Object)` has `Collection.contains(Object)`'s, and nor
/// is variable arity, so `status(Class<?>[])` has `status(Class<?>...)`'s.
pub struct MethodSignature<'a, 'db> {
    /// The candidate whose type parameters the signature declares, `None`
    /// for a method that declares none or is erased.
    pub generic: Option<&'a Candidate<'db>>,
    /// Its type parameters' bounds, `Object` for one declared without.
    pub bounds: Vec<Vec<Type<'db>>>,
    /// Its parameter types.
    pub params: Vec<Type<'db>>,
}

impl<'a, 'db> MethodSignature<'a, 'db> {
    /// The signature of `c` as it is declared.
    pub fn of(ctx: &InferenceContext<'db>, c: &'a Candidate<'db>) -> Self {
        let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
        let bounds = c
            .type_params
            .iter()
            .flat_map(|own| own.bounds.iter())
            .map(|bounds| {
                if bounds.is_empty() {
                    vec![strip(vlie_inference_context::utils::object_type(
                        ctx.db, ctx.view,
                    ))]
                } else {
                    bounds.iter().map(|b| strip(*b)).collect()
                }
            })
            .collect();
        MethodSignature {
            generic: c.type_params.is_some().then_some(c),
            bounds,
            params: c.params.iter().map(|p| strip(*p)).collect(),
        }
    }

    /// The erasure of the signature of `c` (JLS 4.6): no type parameters,
    /// and each parameter type erased.
    pub fn erased(ctx: &InferenceContext<'db>, c: &'a Candidate<'db>) -> Self {
        MethodSignature {
            generic: None,
            bounds: Vec::new(),
            params: c
                .params
                .iter()
                .map(|p| erasure(ctx, *p).with_nullability_stripped(ctx.db))
                .collect(),
        }
    }
}

/// Whether an exact method reference's method takes the function type's
/// parameters `sam_params` (JLS 18.2.1): each in a loose invocation context,
/// an unbound reference's first as an instance of its class. A parameter
/// that names a type variable or an inference variable, of a generic
/// candidate whose inference decides it, or one that doesn't resolve, is no
/// evidence, so the reference stays compatible.
pub fn exact_method_ref_meets<'db>(
    ctx: &InferenceContext<'db>,
    exact: &vlie_inference_receiver_lookup::callback_signatures::ExactMethodRef<'db>,
    sam_params: &[Type<'db>],
) -> bool {
    // `void` is no parameter type, so a function type that names it comes
    // from an inference that failed upstream and says nothing here.
    let proper = |t: Type<'db>| {
        !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, t)
            && !t.has_error(ctx.db)
            && !vlie_inference_context::utils::type_contains_any_postponed(ctx, t)
            && !names_type_variable(ctx.db, t)
    };
    // An unbound reference's receiver is decided before its variables are,
    // when no instantiation of them reaches the class: `T[]` never reaches
    // `Foo` (JLS 4.10.3).
    if let (Some(receiver), Some(first)) = (exact.receiver, sam_params.first())
        && let TypeKind::Applied { base, .. } = receiver.kind(ctx.db)
        && !vlie_inference_receiver_lookup::callback_signatures::may_be_subclass_of(
            ctx, *first, *base,
        )
    {
        return false;
    }
    if !sam_params.iter().all(|t| proper(*t)) {
        return true;
    }
    let (receiver, rest) = match exact.receiver {
        Some(receiver) => match sam_params.split_first() {
            Some((first, rest)) => (Some((*first, receiver)), rest),
            None => return false,
        },
        None => (None, sam_params),
    };
    if rest.len() != exact.params.len() {
        return false;
    }
    // A Java type has no nullness (JLS 4.1), whatever a declaration's
    // annotations or a class file's signature give it.
    let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    receiver.is_none_or(|(first, class)| checker.is_subtype(strip(first), strip(class)))
        && rest
            .iter()
            .zip(exact.params.iter())
            .all(|(from, to)| checker.is_assignable(strip(*from), strip(*to)))
}

/// Whether callback attribution contributes valid inference constraints or
/// recovers the written types of a structurally rejected invocation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttributionMode {
    /// Applicability or ordinary check-phase attribution.
    Normal,
    /// Attribution for a candidate that cannot apply.
    Recovery,
}

/// The explicitly typed Java lambda `lambda` as an attributed argument: its
/// declared parameter types and the type, or open inference context, of
/// each result expression. `None` when it hasn't been attributed, or a
/// result's type isn't known, which decides nothing.
pub fn explicit_lambda<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    mode: AttributionMode,
) -> Option<vlie_inference_context::state::JoinedLambda<'db>> {
    let vlie_hir_queries::Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return None;
    };
    let InferTy::Resolved(own) = ctx.expr_ty(lambda) else {
        return None;
    };
    let TypeKind::Function { params, .. } = own.kind(ctx.db) else {
        return None;
    };
    Some(vlie_inference_context::state::JoinedLambda {
        params: Some(params.to_vec()),
        results: lambda_results(ctx, body, mode)?,
    })
}

/// The constraint each result expression of the lambda body `body` adds
/// (JLS 18.2.1): a generic invocation or diamond whose inference stays open
/// adds its context, a lambda or method reference result nothing here, a
/// `null` nothing (JLS 4.1), and any other its type. `None` when a result's
/// type isn't known. A body with no result expression adds none.
pub fn lambda_results<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
    mode: AttributionMode,
) -> Option<Vec<vlie_inference_context::state::LambdaResult<'db>>> {
    // A rejected invocation still attributes each written result expression
    // against its recovered function type. It cannot apply the candidate.
    let recovered = match mode {
        AttributionMode::Normal => None,
        AttributionMode::Recovery => incompatible_lambda_return_values(ctx, body),
    };
    let results = recovered
        .or_else(|| {
            vlie_inference_type_attribution::functional_targets::lambda_result_expressions(
                ctx, body,
            )
        })
        .unwrap_or_default();
    result_constraints(ctx, results)
}

/// Value-bearing returns of a Java block that also has a bare return or
/// can complete normally.
/// These receive a target in recovery, but cannot apply a candidate.
pub fn incompatible_lambda_return_values<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<Vec<ExprId<'db>>> {
    if !vlie_inference_context::utils::is_java(ctx)
        || !matches!(
            ctx.bwsm.body.exprs[body],
            vlie_hir_queries::Expr::Block { .. }
        )
        || vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility(
            ctx, body,
        ) != (false, false)
    {
        return None;
    }
    let mut values = Vec::new();
    let mut saw_valueless_return = false;
    vlie_inference_receiver_lookup::callback_signatures::collect_reachable_return_values(
        ctx,
        body,
        &mut values,
        &mut saw_valueless_return,
    );
    (!values.is_empty()).then_some(values)
}

fn result_constraints<'db>(
    ctx: &InferenceContext<'db>,
    results: Vec<ExprId<'db>>,
) -> Option<Vec<vlie_inference_context::state::LambdaResult<'db>>> {
    let mut out = Vec::new();
    for result in results {
        for leaf in result_leaves(ctx, result) {
            if let Some(call) = ctx.nested_calls.get(&leaf) {
                out.push(vlie_inference_context::state::LambdaResult::Call(Box::new(
                    call.clone(),
                )));
                continue;
            }
            if matches!(
                ctx.bwsm.body.exprs[leaf],
                vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
            ) {
                continue;
            }
            match ctx.expr_ty(leaf) {
                InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Never) => {}
                InferTy::Resolved(t) if !t.has_error(ctx.db) => {
                    out.push(vlie_inference_context::state::LambdaResult::Type(t));
                }
                InferTy::Resolved(_) | InferTy::Var(_) => return None,
                literal => out.push(vlie_inference_context::state::LambdaResult::Type(arg_type(
                    ctx, &literal,
                ))),
            }
        }
    }
    Some(out)
}

/// J11002 for a call whose candidates functional arguments rule out.
pub fn no_applicable_overload<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> vlie_diagnostics::Diagnostic {
    vlie_diagnostics::Diagnostic::with_args(
        vlie_diagnostics::DiagnosticKind::NoApplicableOverload,
        ctx.invocation_range(expr_id),
        [
            smol_str::SmolStr::new(method_name),
            smol_str::SmolStr::new(shown_arguments(ctx, args, arg_types)),
        ],
    )
}

/// The argument types applicability tests: a Java argument that meets a
/// formal by its form ([`met_by_form`]), a lambda, a method reference, a
/// generic invocation whose inference stays open, or a conditional or
/// `switch` expression with one of those among its results, gives the
/// absorbing `Error` type here, because it has no type of its own before a
/// method is chosen (JLS 15.12.2.2); `potentially_applicable` and
/// `is_applicable` read its form instead.
pub fn pertinent_arg_types<'db>(
    ctx: &InferenceContext<'db>,
    arg_types: &[Type<'db>],
    args: &[ExprId<'db>],
) -> Vec<Type<'db>> {
    if !vlie_inference_context::utils::is_java(ctx) || args.len() != arg_types.len() {
        return arg_types.to_vec();
    }
    arg_types
        .iter()
        .zip(args)
        .map(|(ty, &arg)| {
            if met_by_form(ctx, arg) {
                Type::new_error(ctx.db)
            } else {
                *ty
            }
        })
        .collect()
}

/// J11015 at the creation `expr_id` of an anonymous class whose superclass
/// constructor rejected an argument, called only when javac gives method
/// diagnostics in their compact form (ADR-0586).
///
/// javac then gives the anonymous class no constructor
/// (`TypeEnter.getDefaultConstructorHelper` skips one whose superclass
/// constructor is erroneous), so `Attr.visitAnonymousClassDefinition`'s
/// resolution of the anonymous class's own constructor fails as
/// `cant.resolve.args` at the creation. `Log.shouldReport` keeps one error
/// per position: the verbose form's `cant.apply.symbol` already holds the
/// creation's position and drops the second error, while the compact form
/// has moved the first error to the argument and lets it through. A diamond
/// creation whose constructor fails leaves the class type erroneous
/// (`Attr.visitNewClass`), and `Resolve` logs no error for a lookup on an
/// erroneous type (`resolveDiagnosticNeeded`), so javac reports it once in
/// either form.
pub fn report_anonymous_constructor_echo<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    let vlie_hir_queries::Expr::NewAnonymous {
        anonymous_type_id, ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return;
    };
    if vlie_type_hierarchy::supertypes::is_diamond_anonymous(db, *anonymous_type_id) {
        return;
    }
    let shown = shown_arguments(ctx, args, arg_types);
    let range = ctx.creation_head_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::AnonymousClassConstructorNotFound,
            range,
            [
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(class_name),
            ],
        ));
}

/// J10003 for a creation whose generic constructor `sig` takes an argument
/// whose type isn't within the declared bound of the type parameter its
/// parameter is, as `new N("one")` against `<T extends Number> N(T t)`.
/// Returns whether it reported one.
///
/// The argument gives ‹A → T›, which reduces to the bound `A <: T` (JLS
/// 18.2.2, 18.2.3), and the declared bound gives `T <: B` (JLS 18.1.3);
/// incorporation then requires `A <: B` (JLS 18.3.1), so no instantiation of
/// `T` exists when it fails. javac reports `cant.apply.symbol` with
/// `incompatible.bounds` at the creation (`Infer.instantiateMethod`). Only a
/// parameter that is the type parameter itself, a bound that names no type
/// parameter and an argument that is no poly expression are read, because
/// each other case needs the whole inference: generic constructors take no
/// part in `resolve_generic_method`.
pub fn report_constructor_bound_failure<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> bool {
    if !matches!(
        ctx.bwsm.body.exprs[expr_id],
        vlie_hir_queries::Expr::New { .. } | vlie_hir_queries::Expr::NewAnonymous { .. }
    ) {
        return false;
    }
    let Some((owner, bounds)) = candidate_generics(ctx, sig) else {
        return false;
    };
    let db = ctx.db;
    let mut checker = SubtypeChecker::new(db, ctx.view);
    for ((&arg, &arg_type), &param) in args.iter().zip(arg_types).zip(&sig.params) {
        let TypeKind::TypeParam {
            owner: o, index, ..
        } = param.kind(db)
        else {
            continue;
        };
        let functional = matches!(
            ctx.bwsm.body.exprs[arg],
            vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
        );
        if *o != owner
            || functional
            || vlie_inference_type_attribution::invocation_types::is_poly_argument(ctx, arg)
        {
            continue;
        }
        let lower = match arg_type.kind(db) {
            TypeKind::Primitive(p) => {
                vlie_type_relations::subtype_checker::primitives::boxed_type(*p, db, ctx.view)
            }
            TypeKind::Applied { .. } | TypeKind::Array(_) => arg_type,
            _ => continue,
        };
        let Some(declared) = bounds.get(usize::from(*index)) else {
            continue;
        };
        let violated = declared.iter().any(|&bound| {
            !bound.has_error(db) && !bound.has_type_param(db) && !checker.is_subtype(lower, bound)
        });
        if violated {
            vlie_inference_receiver_constraints::receiver_call_constraints::report_inference_failure(ctx, expr_id, true);
            return true;
        }
    }
    false
}

/// Whether the return type of `s` is more specific than that of `s2` by
/// `check`, `s2`'s type parameters renamed to those of `s` by position.
pub fn return_more_specific<'db>(
    ctx: &InferenceContext<'db>,
    s: &Candidate<'db>,
    s2: &Candidate<'db>,
    same_sig: bool,
    check: ReturnCheck,
) -> bool {
    let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
    let t = strip(s.result.probe());
    let renamed = strip(rename_type_params(ctx, s2, s, s2.result.probe()));
    let other = match check {
        ReturnCheck::Subtype => renamed,
        ReturnCheck::Substitutable if same_sig => renamed,
        ReturnCheck::Substitutable => strip(erasure(ctx, s2.result.probe())),
    };
    if t == other {
        return true;
    }
    let primitive =
        |t: Type<'db>| matches!(t.kind(ctx.db), TypeKind::Primitive(_) | TypeKind::Unit);
    if primitive(t) || primitive(other) {
        return false;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    match check {
        ReturnCheck::Subtype => checker.is_subtype(t, other),
        ReturnCheck::Substitutable => checker.is_assignable(t, other),
    }
}

/// Whether two signatures are the same (JLS 8.4.2, javac's
/// `Types.hasSameArgs`): neither generic and with the same parameter types,
/// or both generic with as many type parameters, the same bounds (JLS
/// 8.4.4) and the same parameter types once the second's type parameters
/// are renamed to the first's. So `<T extends Object & CharSequence> m(T)`
/// and `<T extends CharSequence> m(T)` are two signatures.
pub fn same_args<'db>(
    ctx: &InferenceContext<'db>,
    s: &MethodSignature<'_, 'db>,
    t: &MethodSignature<'_, 'db>,
) -> bool {
    if s.params.len() != t.params.len() {
        return false;
    }
    match (s.generic, t.generic) {
        (None, None) => s.params == t.params,
        (Some(sc), Some(tc)) => {
            let rename = |ty: Type<'db>| {
                rename_type_params(ctx, tc, sc, ty).with_nullability_stripped(ctx.db)
            };
            s.bounds.len() == t.bounds.len()
                && s.bounds.iter().zip(&t.bounds).all(|(sb, tb)| {
                    sb.len() == tb.len()
                        && tb.iter().all(|y| sb.contains(&rename(*y)))
                        && sb.iter().all(|x| tb.iter().any(|y| *x == rename(*y)))
                })
                && s.params
                    .iter()
                    .zip(&t.params)
                    .all(|(x, y)| *x == rename(*y))
        }
        _ => false,
    }
}

/// The arguments of a call as its diagnostics show them, each by its type.
/// A functional argument has no type of its own here, so it reads as what
/// it is written as.
fn shown_arguments<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> String {
    let printer = ctx.type_printer();
    shown_arguments_with(ctx, &printer, args, arg_types)
}

/// Shown arguments with.
pub fn shown_arguments_with<'db>(
    ctx: &InferenceContext<'db>,
    printer: &vlie_type_display::type_printer::TypePrinter<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> String {
    args.iter()
        .zip(arg_types)
        .map(|(&a, t)| match &ctx.bwsm.body.exprs[a] {
            vlie_hir_queries::Expr::MethodRef { method_name, .. } => format!("::{method_name}"),
            vlie_hir_queries::Expr::Lambda { .. } => "lambda".to_string(),
            vlie_hir_queries::Expr::Literal(lit)
                if matches!(lit.kind, vlie_hir_queries::LiteralKind::Null) =>
            {
                "null".to_string()
            }
            _ if t.has_error(ctx.db) => match functional_result(ctx, a) {
                Some(leaf) => match &ctx.bwsm.body.exprs[leaf] {
                    vlie_hir_queries::Expr::MethodRef { method_name, .. } => {
                        format!("::{method_name}")
                    }
                    vlie_hir_queries::Expr::Lambda { .. } => "lambda".to_string(),
                    _ => printer.display_type(*t),
                },
                None => printer.display_type(*t),
            },
            _ => printer.display_type(*t),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether the signature of the Java candidate `a` is a subsignature of
/// `b`'s (JLS 8.4.2): the same, or the same as its erasure.
pub fn subsignature<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
) -> bool {
    let sa = MethodSignature::of(ctx, a);
    same_args(ctx, &sa, &MethodSignature::of(ctx, b))
        || same_args(ctx, &sa, &MethodSignature::erased(ctx, b))
}

/// The types `pertinent` of the arguments with a fresh type variable,
/// of which only `Object` is known to be a supertype, for each part that
/// didn't resolve, and the first phase in which they tell what applies: an
/// expression of no type at all can be of a primitive type, which strict
/// invocation doesn't box. `None` when a conditional or `switch` argument has
/// such a part, because its results are checked by form, each on its own.
pub fn unknown_types<'db>(
    ctx: &InferenceContext<'db>,
    pertinent: &[Type<'db>],
    arg_unresolved: &[bool],
    unresolved_by_form: bool,
) -> Option<(Phase, Vec<Type<'db>>)> {
    if arg_unresolved.len() != pertinent.len() || unresolved_by_form {
        return None;
    }
    let mut first = Phase::Strict;
    let mut made = 0;
    let types = arg_unresolved
        .iter()
        .zip(pertinent)
        .map(|(&unresolved, &ty)| {
            if !unresolved {
                return ty;
            }
            if matches!(ty.kind(ctx.db), TypeKind::Error) {
                first = Phase::Loose;
            }
            with_unknown_parts(ctx, ty, &mut made)
        })
        .collect();
    Some((first, types))
}

/// Whether an explicit type argument of the generic method `sig` meets its
/// type parameter's declared bound only by an unchecked conversion, which
/// makes the invocation unchecked as an inferred one does (JLS 15.12.2.6):
/// `op.<CtBinaryOperator>setKind(k)` for `<C extends CtBinaryOperator<T>>`
/// meets the bound only through the raw `CtBinaryOperator`. javac checks
/// the witnesses against their bounds with `Types.isSubtypeUnchecked` and the
/// invocation's `Warner` (`Resolve.rawInstantiate`). Each bound reads the
/// receiver's type arguments and the witnesses in place of the variables it
/// names.
pub fn witness_meets_bound_only_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    if witnesses.is_empty() {
        return false;
    }
    let Some(own) = &sig.type_params else {
        return false;
    };
    if own.names.len() != witnesses.len() {
        return false;
    }
    let owner = own.owner;
    witnesses.iter().zip(&own.bounds).any(|(&witness, bounds)| {
        bounds.iter().any(|&bound| {
            let bound =
                vlie_inference_context::utils::substitute_type_params(ctx, owner, bound, witnesses);
            !bound.has_error(ctx.db)
                && !witness.has_error(ctx.db)
                && unchecked_conversion(ctx, witness, bound)
        })
    })
}
