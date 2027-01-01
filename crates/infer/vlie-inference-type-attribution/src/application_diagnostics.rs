// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Classifies invocation argument failures and creates their diagnostics.

use vlie_hir_queries::ExprId;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, OwnTypeParams};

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
use vlie_inference_context::state::Applicability;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;
use vlie_inference_receiver_lookup::overload_inputs::block_cannot_complete_normally;
use vlie_inference_receiver_lookup::overload_inputs::check_inexact_varargs;
use vlie_inference_receiver_lookup::overload_inputs::collect_reachable_returns;
use vlie_inference_receiver_lookup::overload_inputs::collect_returned_values;
use vlie_inference_receiver_lookup::overload_inputs::erasure_within;
use vlie_inference_receiver_lookup::overload_inputs::explicitly_typed;
use vlie_inference_receiver_lookup::overload_inputs::inferred_type_witness;
use vlie_inference_receiver_lookup::overload_inputs::is_interface;
use vlie_inference_receiver_lookup::overload_inputs::package_of_type;
use vlie_inference_receiver_lookup::overload_inputs::permits_unchecked_conversion;
use vlie_inference_receiver_lookup::overload_inputs::read_by_form;
use vlie_inference_receiver_lookup::overload_inputs::result_leaves;
use vlie_inference_receiver_lookup::overload_inputs::with_unknown_parts_within;
use vlie_inference_receiver_lookup::overload_inputs::written_type_args;

/// Operations on [`vlie_inference_context::state::CallDiagnosis`].
pub trait CallDiagnosisOps<'db>: Sized {
    /// A call the diagnosis reports nothing of, or reports only what
    /// leaves a method that applies.
    fn applies(selected: Option<Candidate<'db>>) -> Self;
    /// A call the diagnosis found no method applies to.
    fn none_applies() -> Self;
    /// The checks javac makes of the method once the invocation `args` is
    /// typed `typed` (`Check.checkMethod`), J11008 for an inexact argument
    /// of a variable-arity method applied by fixed arity. An invocation of a
    /// generic method whose inference failed has an erroneous type and javac
    /// checks nothing of it,
    /// so `static <T> T m(T t, Object... xs)` reports only the inference
    /// failure of `Integer i = m("s", null)`. `typed` is `None` for an
    /// invocation that has no inference of its own to fail.
    fn check_typed(
        &self,
        ctx: &mut InferenceContext<'db>,
        args: &[ExprId<'db>],
        typed: Option<&InferTy<'db>>,
    );
}

impl<'db> CallDiagnosisOps<'db> for vlie_inference_context::state::CallDiagnosis<'db> {
    /// A call the diagnosis reports nothing of, or reports only what
    /// leaves a method that applies.
    fn applies(selected: Option<Candidate<'db>>) -> Self {
        Self {
            selected,
            applicability: Applicability::Applies,
            fixed_arity_varargs: None,
        }
    }

    /// A call the diagnosis found no method applies to.
    fn none_applies() -> Self {
        Self {
            selected: None,
            applicability: Applicability::NoneApplies,
            fixed_arity_varargs: None,
        }
    }

    /// The checks javac makes of the method once the invocation `args` is
    /// typed `typed` (`Check.checkMethod`), J11008 for an inexact argument
    /// of a variable-arity method applied by fixed arity. An invocation of a
    /// generic method whose inference failed has an erroneous type and javac
    /// checks nothing of it,
    /// so `static <T> T m(T t, Object... xs)` reports only the inference
    /// failure of `Integer i = m("s", null)`. `typed` is `None` for an
    /// invocation that has no inference of its own to fail.
    fn check_typed(
        &self,
        ctx: &mut InferenceContext<'db>,
        args: &[ExprId<'db>],
        typed: Option<&InferTy<'db>>,
    ) {
        let failed = typed.is_some_and(
            |t| matches!(t, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Error)),
        );
        if let Some((sig, judged)) = &self.fixed_arity_varargs
            && !(failed && sig.is_generic())
        {
            check_inexact_varargs(ctx, sig, args, judged);
        }
    }
}

/// Whether the invocation `expr_id` carries explicit (witness) type
/// arguments, `this.<String>m(...)` or `new <String>C(...)`.
pub fn call_has_explicit_type_args<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    !written_type_args(ctx, expr_id).is_empty()
}

/// The erasure of `ty` (JLS 4.6): a class type loses its arguments and its
/// enclosing type, an array erases its element, and a type variable becomes
/// the erasure of its leftmost bound, or `Object`, so `<U extends T>` under
/// `T extends CharSequence` erases to `CharSequence`; a capture erases
/// through its upper bound and an intersection to its leftmost component.
/// Each type keeps its
/// own nullability: an erased `T[]` is the same type as a declared
/// `CharSequence[]`, whose element a `String[]`'s element converts to. A
/// member reached through a raw type has this type (JLS 4.8), a generic
/// method's own type parameters erased too, so the erased method is not
/// generic and its call infers no type arguments.
pub fn erasure<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    erasure_within(ctx, ty, 0)
}

/// A bare callback needs a target even inside a conditional or switch argument.
pub fn functional_result<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<ExprId<'db>> {
    result_leaves(ctx, arg).into_iter().find(|&leaf| {
        matches!(
            ctx.bwsm.body.exprs[leaf],
            vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
        )
    })
}

/// Whether the type of one of the arguments `args`, typed `arg_tys`, is or
/// contains an unknown one, so the argument has an error of its own. A lambda
/// or method reference has no type before its target gives it one.
pub fn has_erroneous_argument<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    args.iter().zip(arg_tys).any(|(&arg, ty)| {
        let leaves = result_leaves(ctx, arg);
        if leaves.len() == 1 && leaves[0] == arg {
            !matches!(
                ctx.bwsm.body.exprs[arg],
                vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
            ) && arg_type(ctx, ty).has_error(ctx.db)
        } else {
            leaves.into_iter().any(|leaf| {
                !matches!(
                    ctx.bwsm.body.exprs[leaf],
                    vlie_hir_queries::Expr::Lambda { .. }
                        | vlie_hir_queries::Expr::MethodRef { .. }
                ) && arg_type(ctx, &ctx.expr_ty(leaf)).has_error(ctx.db)
            })
        }
    })
}

/// A partial explicit instantiation substitutes only the arguments actually
/// written. The remaining arguments retain the candidate's own variables.
pub fn kotlin_witness_substitution<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    own: &OwnTypeParams<'db>,
    witnesses: &[Type<'db>],
) -> Vec<Type<'db>> {
    let written = written_type_args(ctx, call);
    witnesses
        .iter()
        .enumerate()
        .map(|(i, &ty)| {
            if written.get(i).is_some_and(inferred_type_witness)
                && let Ok(index) = u16::try_from(i)
            {
                Type::new(
                    ctx.db,
                    TypeKind::TypeParam {
                        owner: own.owner,
                        index,
                    },
                    Nullability::NotNull,
                )
            } else {
                ty
            }
        })
        .collect()
}

/// §15.12.2.1: a lambda is potentially compatible with a functional interface
/// only when its arity matches the interface's function type. A typed lambda
/// (`TypeKind::Function`) against a parameter whose single abstract method
/// takes a different number of arguments rules the candidate out — without
/// this, a constraint the engine cannot decompose says nothing, and
/// `map(BiFunction)` and `map(Function)` both looked applicable to `(k, v) ->`.
pub fn lambda_arity_fits<'db>(
    ctx: &InferenceContext<'db>,
    param: Type<'db>,
    arg: Type<'db>,
) -> bool {
    let arity = match arg.kind(ctx.db) {
        TypeKind::Function { params, .. } => params.len(),
        TypeKind::Applied { .. } if !vlie_inference_context::utils::is_java(ctx) => {
            match vlie_type_relations::subtype_checker::function_value_signature(ctx.db, arg, true)
            {
                Some((params, _, _)) => params.len(),
                None => return true,
            }
        }
        _ => return true,
    };
    let TypeKind::Applied { base, .. } = param.kind(ctx.db) else {
        return true;
    };
    match vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(param, ctx) {
        Some((sam, _)) => sam.len() == arity,
        // Not a functional interface: a lambda is not potentially compatible
        // with it — `ofAll(() -> …)` names `ofAll(Iterable)`, never the
        // `ofAll(Stream)` sibling. Unless its declaration could not be read at
        // all, which decides nothing (invariant 1).
        None => matches!(
            ctx.type_decl(*base).kind(ctx.db),
            vlie_declaration_types::DeclKind::Error
        ),
    }
}

/// A lambda body's own void/value-compatibility (JLS §15.27.2/§15.27.3),
/// determined purely structurally from its shape — independent of, and
/// computed before, any type resolution. Returns `(value_compatible,
/// void_compatible)`; JLS allows both to hold at once (a body with no
/// `return` at all inside a block, or a single expression), and — for a
/// genuinely malformed lambda with both value- and void-returning `return`s
/// mixed — neither, which the filter treats as "don't reject", leaving that
/// case to whatever downstream diagnostic already covers it.
///
/// - **Block body**: value-compatible if it has at least one reachable
///   `return` with a value and none without; void-compatible if it has at
///   least one without a value and none with — or no `return` at all (a
///   block that falls off the end supplies no value the way an expression
///   body implicitly does, so it is never value-compatible on its own).
/// - **Expression body**: always value-compatible (the expression itself is
///   the returned value); additionally void-compatible when that expression is
///   a JLS §14.8 statement expression (method invocation, assignment,
///   pre/post-increment or decrement, or class instance creation) or a missing
///   error-recovery expression.
pub fn lambda_body_compatibility<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> (bool, bool) {
    match &ctx.bwsm.body.exprs[body] {
        vlie_hir_queries::Expr::Block { .. } => {
            let mut has_value = false;
            let mut has_void = false;
            collect_reachable_returns(ctx, body, &mut has_value, &mut has_void);
            if !has_value && !has_void {
                // JLS 15.27.2: a body with no `return` that cannot complete
                // normally, `{ throw ...; }`, is value-compatible as well.
                (block_cannot_complete_normally(ctx, body), true)
            } else {
                (has_value && !has_void, has_void && !has_value)
            }
        }
        // JLS 15.27.2: an expression body is void-compatible when it is a
        // statement expression (JLS 14.8), so `(e, s) -> e.value = s` takes a
        // `void` function type as well as a value-returning one. javac counts
        // an erroneous expression, a missing body, as one too.
        vlie_hir_queries::Expr::Missing
        | vlie_hir_queries::Expr::Call { .. }
        | vlie_hir_queries::Expr::Assign { .. }
        | vlie_hir_queries::Expr::CompoundAssign { .. }
        | vlie_hir_queries::Expr::PreIncrement { .. }
        | vlie_hir_queries::Expr::PreDecrement { .. }
        | vlie_hir_queries::Expr::PostIncrement { .. }
        | vlie_hir_queries::Expr::PostDecrement { .. }
        | vlie_hir_queries::Expr::New { .. }
        | vlie_hir_queries::Expr::NewAnonymous { .. } => (true, true),
        _ => (true, false),
    }
}

/// The result type of an explicitly typed lambda (including one with no
/// parameters), when that result names a class independent of the target
/// (JLS 15.12.2.2). Poly expressions (calls, conditionals, `switch`
/// expressions, nested lambdas, method references) are excluded because
/// their type depends on the target.
pub fn lambda_result_independent_of_target<'db>(
    ctx: &InferenceContext<'db>,
    params: &[vlie_hir_queries::PatId<'db>],
    param_types: &[Option<vlie_item_tree::TypeRef>],
    body: ExprId<'db>,
) -> Option<Type<'db>> {
    if !vlie_inference_context::utils::is_java(ctx) || !explicitly_typed(params, param_types) {
        return None;
    }
    let values: Vec<ExprId<'db>> = match ctx.bwsm.body.exprs[body] {
        vlie_hir_queries::Expr::Block { .. } => {
            let mut values = Vec::new();
            collect_returned_values(ctx, body, &mut values);
            values
        }
        _ => vec![body],
    };
    values.into_iter().find_map(|value| {
        if matches!(
            ctx.bwsm.body.exprs[value],
            vlie_hir_queries::Expr::Call { .. }
                | vlie_hir_queries::Expr::SafeCall { .. }
                | vlie_hir_queries::Expr::If { .. }
                | vlie_hir_queries::Expr::Match { .. }
                | vlie_hir_queries::Expr::Lambda { .. }
                | vlie_hir_queries::Expr::MethodRef { .. }
                | vlie_hir_queries::Expr::Missing
        ) {
            return None;
        }
        match ctx.expr_ty(value) {
            InferTy::Resolved(ty) => match ty.kind(ctx.db) {
                TypeKind::Applied { .. } => Some(ty),
                TypeKind::Primitive(p) => Some(
                    vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, ctx.db, ctx.view,
                    ),
                ),
                _ => None,
            },
            InferTy::IntLiteral => Some(
                vlie_type_relations::subtype_checker::primitives::boxed_type(
                    vlie_type_model::PrimitiveType::Int,
                    ctx.db,
                    ctx.view,
                ),
            ),
            _ => None,
        }
    })
}

/// Emit `K46001` `KPlatformTypeCoercion` when a Kotlin call dispatches on a
/// receiver of a Java platform type (`T!`, `Nullability::Unknown`), because
/// dispatch requires a non-null receiver.
///
/// Java source reports nothing here: it has no non-null types, so nothing is
/// coerced (REQ-9743).
pub fn maybe_emit_platform_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: &InferTy<'db>,
) {
    use vlie_hir_queries::Expr;
    use vlie_type_model::Nullability;
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    // Only a member that the source names or indexes counts as a dispatch,
    // and not the function an operator calls.
    if matches!(
        ctx.bwsm.body.exprs[expr],
        Expr::BinaryOp { .. } | Expr::UnaryOp { .. } | Expr::WhenIn { .. }
    ) {
        return;
    }
    // The iterator steps have no explicit receiver in source. Their shared
    // report site is for convention failures, not a second coercion on the
    // iterable that already receives the `iterator()` receiver check.
    if let Expr::Call {
        method_name, args, ..
    } = &ctx.bwsm.body.exprs[expr]
        && [
            vlie_name_resolution::ConventionName::HasNext,
            vlie_name_resolution::ConventionName::Next,
        ]
        .into_iter()
        .any(|step| {
            vlie_inference_receiver_lookup::call_site::is_synthetic_iterator_step_call(
                ctx,
                expr,
                method_name,
                args,
                step,
            )
        })
    {
        return;
    }
    if let &InferTy::Resolved(t) = ty
        && t.nullability(ctx.db) == Nullability::Unknown
        && t.warning_enhancement(ctx.db).is_none()
        && vlie_inference_receiver_lookup::operand_types::platform_coercion_checked(ctx)
    {
        // A synthetic (compiler-desugared or error-recovery) expression
        // carries no real source range anywhere along its receiver chain —
        // skip rather than violate `Diagnostic`'s invariant that every
        // diagnostic points at real source text.
        let range = ctx.expr_diagnostic_range(expr);
        if range.is_empty() {
            return;
        }
        let label = ctx.type_printer().display_type(t);
        let diagnostic = vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion,
            range,
            [smol_str::SmolStr::new(&label)],
        );
        // Multiple component calls share one source receiver occurrence.
        if !ctx.in_progress.diagnostics.contains(&diagnostic) {
            ctx.in_progress.diagnostics.push(diagnostic);
        }
    }
}

/// Whether the Java argument `arg` meets a formal parameter by its form
/// rather than by a type of its own alone: a lambda, a method reference, a
/// generic invocation or diamond whose inference stays open for the
/// enclosing call, or a conditional or `switch` expression one of whose
/// results is one of those (JLS 15.12.2.2, 18.2.1).
pub fn met_by_form<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    vlie_inference_context::utils::is_java(ctx)
        && result_leaves(ctx, arg).into_iter().any(|leaf| {
            matches!(
                ctx.bwsm.body.exprs[leaf],
                vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
            ) || ctx.nested_calls.contains_key(&leaf)
        })
}

/// Whether `t` names a type parameter, a capture or an inference variable at
/// any depth.
pub fn names_type_variable<'db>(db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> bool {
    match t.kind(db) {
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } | TypeKind::InferVar { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            outer.is_some_and(|o| names_type_variable(db, o))
                || args
                    .iter()
                    .filter_map(vlie_inference_receiver_lookup::call_site::type_arg_inner)
                    .any(|a| names_type_variable(db, a))
        }
        TypeKind::Array(elem) => names_type_variable(db, *elem),
        TypeKind::Intersection(parts) => parts.iter().any(|p| names_type_variable(db, *p)),
        _ => false,
    }
}

/// Whether the method `member_index` of `owner` can be overridden in the
/// class or interface `from` (JLS 8.4.8.1): never a private one or an
/// interface's static one, a protected or package-private one only in a
/// class, and a package-private one only in its own package. A member of
/// an interface without an access modifier is public (JLS 9.4).
pub fn overridable_in<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    from: TypeId<'db>,
) -> bool {
    let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
        return false;
    };
    let owner_interface = is_interface(ctx, owner);
    match member.visibility {
        vlie_item_tree::Visibility::Private => false,
        vlie_item_tree::Visibility::Internal => {
            (match owner.origin(ctx.db) {
                vlie_salsa::DeclOrigin::Source(file) => {
                    vlie_salsa::can_read_internal(ctx.db, ctx.file, file)
                }
                vlie_salsa::DeclOrigin::Bytecode => {
                    vlie_declaration_index::is_friend_archive(ctx.db, ctx.view, owner)
                }
                _ => false,
            }) && !(owner_interface && member.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
        }
        _ if owner_interface => !member.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
        vlie_item_tree::Visibility::Public => true,
        vlie_item_tree::Visibility::Protected => !is_interface(ctx, from),
        vlie_item_tree::Visibility::PackagePrivate => {
            !is_interface(ctx, from) && package_of_type(ctx, owner) == package_of_type(ctx, from)
        }
    }
}

/// Whether the argument `arg` tells what it fits: each expression that can
/// be its value does so by its form or has a known type.
pub fn selected_by_form_or_type<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    result_leaves(ctx, arg)
        .into_iter()
        .all(|leaf| read_by_form(ctx, leaf) || !arg_type(ctx, &ctx.expr_ty(leaf)).has_error(ctx.db))
}

/// Whether the conversion triggers an unchecked warning and invocation
/// erasure. JLS 5.1.9 exempts all-wildcard parameterizations from warnings.
pub fn unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    !to.is_reifiable(ctx.db) && permits_unchecked_conversion(ctx, from, to)
}

/// `ty` with a fresh type variable for each part that didn't resolve, `made`
/// counting them: `X[]` for `Missing[]` and `List<X>` for `List<Missing>`.
pub fn with_unknown_parts<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    made: &mut u16,
) -> Type<'db> {
    with_unknown_parts_within(ctx, ty, made, 0)
}
