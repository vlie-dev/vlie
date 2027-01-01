// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks invocation arguments, explicit type arguments and candidate accessibility.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeKind};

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
use vlie_inference_functional::functional_applicability::no_applicable_overload;
use vlie_inference_functional::functional_applicability::report_anonymous_constructor_echo;
use vlie_inference_functional::functional_applicability::shown_arguments_with;
use vlie_inference_functional::functional_applicability::subsignature;
use vlie_inference_receiver_lookup::overload_inputs::Tie;
use vlie_inference_receiver_lookup::overload_inputs::compact_method_diags;
use vlie_inference_receiver_lookup::overload_inputs::is_interface;
use vlie_inference_receiver_lookup::overload_inputs::is_static_member;
use vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type;
use vlie_inference_receiver_lookup::overload_inputs::report_varargs_mismatch;
use vlie_inference_receiver_lookup::overload_inputs::written_type_args;
use vlie_inference_type_attribution::application_diagnostics::overridable_in;

/// J11014 for the member `sig` a call selected by variable arity when the
/// class of its varargs element type, erased, isn't accessible where the
/// call is, so the call can't create the array it passes (JLS 15.12.4.2).
/// javac checks it once the member is chosen, so it never sways the choice
/// (`Resolve.varargsAccessible`, reporting `inaccessible.varargs.type`).
pub fn check_varargs_element_accessible<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    sig: &Candidate<'db>,
) {
    let db = ctx.db;
    let Some(TypeKind::Array(elem)) = sig.params.last().map(|p| p.kind(db)) else {
        return;
    };
    let mut elem = *elem;
    while let TypeKind::Array(inner) = elem.kind(db) {
        elem = *inner;
    }
    let TypeKind::Applied { base, .. } = elem.kind(db) else {
        return;
    };
    let base = *base;
    if vlie_inference_member_attribution::member_access_and_type_resolution::inaccessible_type_visibility(ctx, base).is_none() {
        return;
    }
    let shown = base.fqn(db).class_path.join(".");
    let range = ctx.invocation_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::InaccessibleVarargsType,
            range,
            [
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(method_name),
            ],
        ));
}

/// Report the first argument of a call to the lone candidate `single`,
/// whose type parameters are inferred, that no inference can make
/// applicable: one whose parameter `concrete` says mentions none of them
/// and that the argument's type can't be assigned to. Returns whether it
/// reported one.
///
/// Such a parameter gives the constraint ‹eᵢ → Fᵢ› with no inference
/// variable in it, which reduces to plain compatibility (JLS 18.2.1), so a
/// false one makes the candidate inapplicable whatever is inferred (JLS
/// 18.5.1). javac reports it as `infer.no.conforming.assignment.exists`, or
/// as `infer.varargs.argument.mismatch` for a variable-arity element; Vlie
/// reports it as it reports the same argument of a non-generic candidate,
/// J11003 at the argument or J11004 at the invocation. A parameter that
/// mentions a type parameter is left to the candidate's inference.
pub fn diagnose_inferred_candidate_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    single: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    concrete: impl Fn(Type<'db>) -> bool,
) -> bool {
    let db = ctx.db;
    let params = &single.params;
    let is_vararg = single.varargs;
    let mut checker = SubtypeChecker::new(db, ctx.view);
    let fixed = single.fixed_arity();
    if arg_types.len() < fixed || (!is_vararg && arg_types.len() != fixed) {
        return false;
    }
    for (i, (&arg, &param)) in arg_types.iter().zip(&params[..fixed]).enumerate() {
        if concrete(param) && !param.has_error(db) && !checker.is_assignable(arg, param) {
            report_rejected_argument(ctx, expr_id, method_name, args, arg_types, i, param);
            return true;
        }
    }
    if !is_vararg {
        return false;
    }
    let Some(&array) = params.last() else {
        return false;
    };
    let TypeKind::Array(elem) = array.kind(db) else {
        return false;
    };
    let elem = *elem;
    // A lone trailing argument assignable to the array itself invokes the
    // method by fixed arity, with no element to check.
    if elem.has_error(db)
        || (arg_types.len() == fixed + 1
            && arg_types
                .get(fixed)
                .is_some_and(|&arg| checker.is_assignable(arg, array)))
        || !concrete(elem)
    {
        return false;
    }
    let Some((i, &arg)) = arg_types
        .iter()
        .enumerate()
        .skip(fixed)
        .find(|&(_, &arg)| !checker.is_assignable(arg, elem))
    else {
        return false;
    };
    let printer = ctx.type_printer();
    let want = printer.display_type(elem);
    let got = match args.get(i) {
        Some(&expr) => shown_arguments_with(ctx, &printer, &[expr], &[arg]),
        None => printer.display_type(arg),
    };
    report_varargs_mismatch(ctx, expr_id, method_name, i, want, got);
    true
}

/// The types of a call's explicit type arguments, `C.<String>m(...)` or
/// `m<String>(...)`. They are written at the call, which stands at `at`, so
/// they resolve in the body's scope there.
pub fn explicit_type_arg_types<'db>(
    ctx: &InferenceContext<'db>,
    type_args: &[vlie_item_tree::TypeRef],
    at: Option<rowan::TextSize>,
) -> Vec<Type<'db>> {
    type_args
        .iter()
        .map(|tr| {
            vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at)
        })
        .collect()
}

/// The types of the explicit type arguments written at the invocation
/// `expr_id` ([`written_type_args`]), as [`explicit_type_arg_types`] reads
/// them.
pub fn explicit_type_args_at<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Vec<Type<'db>> {
    explicit_type_arg_types(
        ctx,
        written_type_args(ctx, expr_id),
        ctx.expr_position(expr_id),
    )
}

/// Whether the Java instance member `candidate` is reached through a raw
/// type, so that it has the erasure of its declared type (JLS 4.8),
/// constructors included: `N... nodes` of a raw `NodeList<N extends Node>`
/// takes any `Node`, and a generic method `<U extends T> void put(U u)` of
/// a raw `Box<T extends CharSequence>` is the non-generic `put(CharSequence)`.
/// The type the member is reached from is `receiver`, or for an unqualified
/// call the enclosing class's view of the owner, and a raw supertype on the
/// way erases the member as a raw receiver does.
pub fn is_erased_by_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
    is_implicit_self: bool,
    receiver: Option<Type<'db>>,
) -> bool {
    let (ResolvedName::Member { owner, .. }
    | ResolvedName::Extension {
        receiver: owner, ..
    }) = candidate
    else {
        return false;
    };
    if !vlie_inference_context::utils::is_java(ctx) || is_static_member(ctx, candidate) {
        return false;
    }
    let site = if is_implicit_self {
        Some(vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, *owner))
    } else {
        receiver
    };
    site.is_some_and(|site| member_of_raw_type(ctx, *owner, site))
}

/// Whether the code under inference may use `candidate`, a member of some
/// class, by its declared access (JLS 6.6).
pub fn member_accessible<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => ctx
            .type_decl(*owner)
            .member(ctx.db, *member_index)
            .is_none_or(|m| {
                !vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
                    ctx,
                    *owner,
                    m.visibility,
                )
            }),
        _ => true,
    }
}

/// Whether two Java candidates' signatures are override-equivalent (JLS
/// 8.4.2): either is a subsignature of the other.
pub fn override_equivalent<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
) -> bool {
    subsignature(ctx, a, b) || subsignature(ctx, b, a)
}

/// Whether the Java candidate `a` overrides or hides `b` (JLS 8.4.8.1,
/// 8.4.8.2, 9.4.1.1), as javac's `Resolve.mostSpecific` asks it: `a` is
/// declared in a proper subclass or subinterface of `b`'s class, `b` can be
/// overridden there, and `a`'s signature is a subsignature of `b`'s. A
/// method of an interface never overrides one of a class, so an interface's
/// abstract `toString()` leaves `Object`'s the concrete choice.
pub fn overrides<'db>(ctx: &InferenceContext<'db>, a: &Candidate<'db>, b: &Candidate<'db>) -> bool {
    let (
        ResolvedName::Member { owner: oa, .. },
        ResolvedName::Member {
            owner: ob,
            member_index: ib,
        },
    ) = (&a.name, &b.name)
    else {
        return false;
    };
    if oa == ob || (is_interface(ctx, *oa) && !is_interface(ctx, *ob)) {
        return false;
    }
    let class = |t: TypeId<'db>| {
        vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            t,
            Nullability::Unknown,
        )
    };
    SubtypeChecker::new(ctx.db, ctx.view).is_subtype(class(*oa), class(*ob))
        && overridable_in(ctx, *ob, *ib, *oa)
        && subsignature(ctx, a, b)
}

/// Report lambda arity fault.
pub fn report_lambda_arity_fault<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lone: bool,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    fault: (usize, Type<'db>),
) {
    let (index, param) = fault;
    let shown = ctx.type_printer().display_type(param);
    if compact_method_diags(ctx) {
        let range = ctx.expr_diagnostic_range(args[index]);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::LambdaParameterTypesMismatch,
                range,
                [smol_str::SmolStr::new(shown)],
            ));
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
        return;
    }
    if !lone {
        let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
        ctx.in_progress.diagnostics.push(diagnostic);
        return;
    }
    let range = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir_queries::Expr::New { .. } | vlie_hir_queries::Expr::NewAnonymous { .. } => {
            ctx.creation_head_range(expr_id)
        }
        _ => ctx.invocation_range(expr_id),
    };
    let arity = match &ctx.bwsm.body.exprs[args[index]] {
        vlie_hir_queries::Expr::Lambda { params, .. } => params.len(),
        _ => 0,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(format!("a lambda taking {arity} parameter(s)")),
            ],
        ));
}

/// J11003 for the argument at `index`, which the lone candidate of the call
/// `expr_id` rejects against its parameter `param`, reported where javac's
/// form of method diagnostics puts it (ADR-0586): the compact form at the
/// argument, because `Resolve.MethodResolutionDiagHelper` rewrites the
/// `cant.apply.symbol` of an `ARG_MISMATCH` to `prob.found.req` at the
/// argument's position, and the verbose form at the invocation, where
/// `cant.apply.symbol` stays.
pub fn report_rejected_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    index: usize,
    param: Type<'db>,
) {
    if param.has_error(ctx.db) {
        return;
    }
    let printer = ctx.type_printer();
    let want = printer.display_type(param);
    let got = match (args.get(index), arg_types.get(index)) {
        (Some(&arg), Some(&ty)) => shown_arguments_with(ctx, &printer, &[arg], &[ty]),
        (None, Some(&ty)) => printer.display_type(ty),
        _ => String::new(),
    };
    let compact = compact_method_diags(ctx);
    let range = match args.get(index) {
        Some(arg) if compact => ctx.expr_diagnostic_range(*arg),
        _ => match &ctx.bwsm.body.exprs[expr_id] {
            vlie_hir_queries::Expr::New { .. } | vlie_hir_queries::Expr::NewAnonymous { .. } => {
                ctx.creation_head_range(expr_id)
            }
            _ => ctx.invocation_range(expr_id),
        },
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(&want),
                smol_str::SmolStr::new(&got),
            ],
        ));
    if compact {
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
    }
}

/// [`Tie`] for the maximally specific Java candidates `a` and `b`, as
/// javac's `Resolve.mostSpecific` decides it: the same method reached twice
/// is one choice, and of two whose signatures are override-equivalent (JLS
/// 8.4.2) the one that overrides or hides the other wins, else the one that
/// isn't abstract. Two methods whose signatures aren't override-equivalent,
/// two concrete ones and two abstract ones tie.
pub fn tie<'db>(ctx: &InferenceContext<'db>, a: &Candidate<'db>, b: &Candidate<'db>) -> Tie {
    if a.name == b.name {
        return Tie::First;
    }
    if !override_equivalent(ctx, a, b) {
        return Tie::Neither;
    }
    if overrides(ctx, a, b) {
        return Tie::First;
    }
    if overrides(ctx, b, a) {
        return Tie::Second;
    }
    match (a.is_abstract, b.is_abstract) {
        (true, false) => Tie::Second,
        (false, true) => Tie::First,
        _ => Tie::Neither,
    }
}
