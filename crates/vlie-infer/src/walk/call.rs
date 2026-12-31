// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::{ConventionName, Namespace, ResolvedName, resolve_name_in_body};
use vlie_salsa::{DeclOrigin, FqName, TypeId, WellKnownType};
use vlie_types::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::context::{
    Expected, InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_type_params,
};
use crate::infer::{Bound, BoundKind, BoundSource};
use crate::refinements::NarrowTarget;
use crate::subtype_checker::SubtypeChecker;

use super::narrow_places::CalledOn;
use super::overload::{maybe_emit_platform_coercion, resolve_call_return_type};
use super::receivers::Reached;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
fn resolve_type_param_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<TypeId<'db>> {
    crate::declared_bounds::type_param_bound_classes(ctx.db, ctx.view, owner, index).to_vec()
}

/// Whether the `index`-th type parameter of `owner` is F-bounded on `owner`
/// itself — `SELF extends AbstractAssert<SELF, ACTUAL>` (AssertJ's own
/// self-typed builder pattern) declares its bound in terms of `AbstractAssert`
/// (`owner`), unlike an ordinary type parameter such as `java.lang.ref
/// .Reference<T>`'s unbounded `T`. Only an F-bounded parameter makes "a bare
/// wildcard-covered class type parameter resolves to the receiver's own type"
/// the correct substitution; for every other type parameter that shape must
/// go through ordinary JLS §5.1.10 capture conversion instead.
pub(super) fn is_self_bounded_type_param<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    resolve_type_param_bounds(ctx, owner, index)
        .into_iter()
        .any(|bound| bound == owner)
}

/// Like `resolve_type_param_bounds`, but keeps each bound's own type
/// arguments instead of
/// discarding them down to a bare `TypeId` — e.g. `<U extends Seq<T>>`'s
/// bound resolves here to `Seq<T>` (with `T` filled in), not just `Seq`.
///
/// Source and class-file signatures use the shared declared-bound reader.
/// If a declaration cannot be read, use the available nominal bounds.
/// An `Error`-origin owner has none.
///
/// Without this, looking up a method on a receiver typed as a doubly-bounded
/// method type parameter (`V extends Seq<U>`, `matrix: V`, `matrix.head()`
/// returning `U`) resolved the bound to bare `Seq` with no type argument —
/// `Seq<T>`'s own declared methods returning `T` (like `head()`) then had no
/// real argument to substitute `T` with, collapsing to `Error`/an
/// unsubstituted placeholder and breaking every further chained call
/// (`matrix.head().size()`) as an unresolved method (vavr's
/// `Collections.transposeNonEmptyMatrix`-shaped false positive).
pub(super) fn resolve_type_param_bound_types<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    if !matches!(owner.origin(ctx.db), DeclOrigin::Error) {
        if let Some(types) =
            crate::declared_bounds::declared_bound_types(ctx.db, ctx.view, owner, index)
        {
            return types;
        }
        // A missing declaration can still have available nominal bounds.
        return resolve_type_param_bounds(ctx, owner, index)
            .into_iter()
            .map(|base| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            })
            .collect();
    }
    // An `Error`-origin owner has no declaration to read.
    Vec::new()
}

/// The class and interface types whose members the type variable `owner`'s
/// `index`-th has (JLS 4.4, 4.9): its own class bounds, and those of each
/// type variable it is bounded by, in turn, so `T extends E` with `E extends
/// CharSequence` has `length()`.
pub(super) fn type_param_member_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen = FxHashSet::default();
    let mut pending = vec![(owner, index)];
    while let Some((owner, index)) = pending.pop() {
        if !seen.insert((owner, index)) {
            continue;
        }
        out.extend(resolve_type_param_bound_types(ctx, owner, index));
        let written =
            crate::declared_bounds::declared_bounds_as_written(ctx.db, ctx.view, owner, index)
                .unwrap_or_default();
        for bound in written {
            let parts = match bound.kind(ctx.db) {
                TypeKind::Intersection(parts) => parts.to_vec(),
                _ => vec![bound],
            };
            for part in parts {
                if let TypeKind::TypeParam { owner, index } = part.kind(ctx.db) {
                    pending.push((*owner, *index));
                }
            }
        }
    }
    out
}

/// The class types whose members a captured type variable with upper bound
/// `upper` has (JLS 4.4, 5.1.10): the bound's own class types, and for a
/// bound that is a type variable, as `? extends T` captures, that
/// variable's declared bounds, followed through captures and type variables
/// until a class type is reached. Without the type variable step,
/// `found.get(0).getSymbol()` on a `List<? extends T>` with `T extends
/// Mirror` found only `Object`'s members (pmd's `ReferenceCtx`). A capture,
/// a type variable or an intersection given as `upper` itself yields its
/// bounds' class types the same way.
fn captured_bound_classes<'db>(ctx: &InferenceContext<'db>, upper: Type<'db>) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut pending = vec![upper];
    let mut seen = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { .. } => out.push(ty),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().rev().copied()),
            TypeKind::Captured { upper, .. } => {
                pending.push(ty.captured_upper(ctx.db).unwrap_or(*upper));
            }
            TypeKind::TypeParam { owner, index } => pending.extend(
                resolve_type_param_bound_types(ctx, *owner, *index)
                    .into_iter()
                    .rev(),
            ),
            _ => {}
        }
    }
    out
}

// ── Call inference ───────────────────────────────────────────────────────

/// Register lambda arguments for loop analysis and inline contracts before
/// the Kotlin candidate attributes any of their bodies.
pub(super) fn register_kotlin_lambda_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    receiver_ty: Option<&InferTy<'db>>,
) {
    super::loops::register_lambda_args(ctx, args);
    super::contracts::record_in_place_lambda_args(ctx, expr_id, receiver_ty);
    super::contracts::complete_lambda_classification(ctx, args);
}

/// Whether the argument `arg` is a callback, a lambda or a method reference,
/// which Kotlin candidate completion attributes when its inputs are ready.
pub(super) fn is_callback_argument<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    matches!(
        ctx.bwsm.body.exprs[arg],
        Expr::Lambda { .. } | Expr::MethodRef { .. }
    )
}

/// A call's step once its receiver and arguments are typed: select the
/// callee and record the call's type.
pub(super) fn post_call_args<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let hir = Arc::clone(&ctx.bwsm);
    let Expr::Call {
        receiver,
        method_name,
        args,
        type_args,
        ..
    } = &hir.body.exprs[expr_id]
    else {
        return;
    };
    let ty = match (
        super::operator_call::lowered_convention(ctx, expr_id),
        *receiver,
    ) {
        (Some(convention), Some(receiver)) => {
            let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
            super::flow::check_unsafe_call(ctx, expr_id, receiver, &receiver_ty, method_name);
            super::operator_call::infer_operator_call(ctx, expr_id, receiver, convention, args)
                .unwrap_or_else(|| ctx.error_ty())
        }
        _ => infer_call_combine(ctx, expr_id, *receiver, method_name, args, type_args),
    };
    ctx.in_progress.record_expr(expr_id, ty);
}

/// The type of an operation of Java's enhanced `for` on `source` (JLS
/// 14.14.2). An array stands for its own iteration and gives its elements,
/// where an `Iterable` or its iterator is asked by the method the operation
/// calls.
pub(super) fn infer_for_each<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: ExprId<'db>,
    op: vlie_hir::ForEachOp,
) -> InferTy<'db> {
    use vlie_hir::ForEachOp;
    super::pcla::semi_fix_receiver(ctx, source);
    if let InferTy::Resolved(array) = ctx.receiver_ty(source)
        && let Some(element) = crate::kotlin_view::array_element(ctx.db, ctx.view, array)
    {
        return InferTy::Resolved(match op {
            ForEachOp::Start => array,
            ForEachOp::HasNext => ctx.value_type(vlie_types::PrimitiveType::Boolean),
            ForEachOp::Next => element,
        });
    }
    infer_call_combine(ctx, expr_id, Some(source), op.method_name(), &[], &[])
}

/// The class nested in `outer_ty` that the Kotlin call `outer.name(..)`
/// constructs where `outer` is the name of that type. An inner class needs an
/// instance of the outer one.
fn nested_class_of_name<'db>(
    ctx: &InferenceContext<'db>,
    outer: ExprId<'db>,
    outer_ty: Type<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let TypeKind::Applied { base, .. } = outer_ty.kind(ctx.db) else {
        return None;
    };
    if !ctx.in_progress.is_type_name(outer) {
        return None;
    }
    super::resolve::qualified_nested_class(ctx, *base, name)
        .filter(|nested| !is_kotlin_inner_class(ctx, *nested))
}

/// The class that the Kotlin call `expr_id`, `outer.name(..)`, constructs
/// through the name of a package or of a type around it, where `outer_ty` is
/// the type of `outer`.
pub(super) fn qualified_constructed_class<'db>(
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
    package_qualified_class(ctx, expr_id, outer, name).or_else(|| match outer_ty {
        InferTy::Resolved(ty) => nested_class_of_name(ctx, outer, *ty, name),
        _ => None,
    })
}

/// Whether `expr_id`'s call syntax is a Kotlin infix expression (`a to2 b`)
/// rather than a plain dot-call. Infix calls desugar to the identical
/// `Expr::Call { receiver: Some(_), .. }` shape as a dot-call — the only
/// remaining trace of the original syntax is the CST node kind recorded in
/// the source map for this expression.
pub(super) fn is_infix_call_expr<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr_id)
        .and_then(|opt| opt.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_INFIX_EXPR)
}

/// Whether `expr_id` is the `get` call that a Kotlin index expression with
/// several indices, `a[i, j]`, is lowered to.
pub(super) fn is_index_call<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr_id)
        .and_then(|opt| opt.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_INDEX_EXPR)
}

/// Whether `expr_id` is a call the source writes through its receiver by
/// name, `r.f()`, `r?.f()` or `r f x`, or by an index, `r[i]`, and not one a
/// loop or a destructuring declaration desugars to: kotlinc reports a
/// receiver that no extension of the name takes at the first.
pub(super) fn is_written_receiver_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> bool {
    use vlie_common::SyntaxKind;
    // A safe call's own `Call` has no syntax of its own, the `SafeCall`
    // around it has, and both name the member they select.
    let source_map = &ctx.bwsm.source_map;
    source_map.member_name_in_body(&expr_id).is_some()
        || source_map
            .expr_source(expr_id)
            .and_then(|opt| opt.as_ref())
            .is_some_and(|ptr| {
                matches!(
                    ptr.kind(),
                    SyntaxKind::KT_CALL_EXPR
                        | SyntaxKind::KT_INFIX_EXPR
                        | SyntaxKind::KT_INDEX_EXPR
                )
            })
}

/// Whether `expr_id` is the synthetic `xs.iterator()` call a `for (x in xs)`
/// loop desugars to: zero-arg, named `iterator`, and carrying no CST pointer
/// (real, user-written `.iterator()` calls go through the ordinary
/// `check_unsafe_call` path instead).
pub(super) fn is_synthetic_iterator_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> bool {
    method_name == ConventionName::Iterator.as_str()
        && args.is_empty()
        && ctx.expr_range(expr_id).is_empty()
}

/// Whether `expr_id` is the synthetic `iter.hasNext()`/`iter.next()` call a
/// `for (x : xs)`/`for (x in xs)` loop desugars to over its iterator: zero-arg,
/// named `name`, and carrying no CST pointer (mirrors
/// [`is_synthetic_iterator_call`]'s own shape check for the same reason: a
/// real, user-written call always has a CST pointer).
pub(super) fn is_synthetic_iterator_step_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    step: ConventionName,
) -> bool {
    method_name == step.as_str() && args.is_empty() && ctx.expr_range(expr_id).is_empty()
}

/// A type safe to display in diagnostics: `ty` itself when it carries neither
/// an error type nor an inference variable, or its erased class type when its
/// base class is resolved and only a type argument or enclosing type carries
/// one. `None` when the top-level type itself is unresolved.
fn displayable_type_or_erased<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    if !ty.has_error(ctx.db) && !ty.has_infer_var(ctx.db) {
        return Some(ty);
    }
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            let erased = crate::supertypes::erased_class_type(
                ctx.db,
                ctx.view,
                *base,
                ty.nullability(ctx.db),
            );
            (!erased.has_error(ctx.db) && !erased.has_infer_var(ctx.db)).then_some(erased)
        }
        _ => None,
    }
}

/// J08015 for the `close()` a `try`-with-resources desugars to, on a
/// `resource` whose type is no `AutoCloseable` (JLS 14.20.3), even though it
/// has a `close()` of its own: a class, a type variable none of whose bounds
/// is one, or a primitive type. Returns whether it reported.
fn report_resource_not_auto_closeable<'db>(
    ctx: &mut InferenceContext<'db>,
    close: ExprId<'db>,
    resource: Type<'db>,
) -> bool {
    if !super::flow::is_java(ctx) || ctx.bwsm.source_map.resource_close(&close).is_none() {
        return false;
    }
    let Some(checked) = displayable_type_or_erased(ctx, resource) else {
        return false;
    };
    if !super::resolve::bounds_fully_resolved(ctx, checked) {
        return false;
    }
    let auto_closeable =
        vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "AutoCloseable");
    let Some(auto_closeable) = auto_closeable else {
        return false;
    };
    if super::func::proper_may_be_subclass_of(ctx, checked, auto_closeable) {
        return false;
    }
    let found = ctx.type_printer().display_type(checked);
    let range = ctx.expr_diagnostic_range(close);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::ResourceNotAutoCloseable,
            range,
            [smol_str::SmolStr::new(&found)],
        ));
    true
}

/// Whether `expr_id` is a synthetic `p.componentN()` call for *any* position
/// `N` of a destructuring declaration — zero-arg, named `componentN` for some
/// non-empty digit suffix, and carrying no CST pointer. Each component
/// selects its own convention function, including on nullable receivers.
fn is_synthetic_componentn_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> bool {
    args.is_empty()
        && ctx.expr_range(expr_id).is_empty()
        && vlie_resolve::is_component_name(method_name)
}

/// Whether `target_t`'s class, or any type in its supertype closure, declares a
/// member with the given operator convention name for an implicit invoke.
/// Conservative: any member with that name (regardless of the `operator`
/// modifier) counts, so a real operator is never mistaken for missing.
fn type_closure_declares_convention<'db>(
    ctx: &InferenceContext<'db>,
    target_t: Type<'db>,
    convention: ConventionName,
) -> bool {
    let name = vlie_def::Name::new(convention.as_str());
    let declares = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => !ctx
            .type_decl(*base)
            .members_named_in(ctx.db, ctx.file_import_map.language, &name)
            .is_empty(),
        _ => false,
    };
    if declares(target_t) {
        return true;
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, target_t)
        .iter()
        .copied()
        .any(declares)
}

/// Whether a compiled top-level extension's receiver `recv` could apply to a
/// value of type `target_t`.
fn extension_receiver_matches<'db>(
    ctx: &InferenceContext<'db>,
    target_t: Type<'db>,
    recv: Type<'db>,
) -> bool {
    match recv.kind(ctx.db) {
        TypeKind::Applied {
            base: recv_base, ..
        } => {
            if SubtypeChecker::new(ctx.db, ctx.view).is_subtype(target_t, recv) {
                return true;
            }
            // Compiled top-level extensions with method type parameters (such as
            // `operator fun <T> MutableCollection<in T>.plusAssign(element: T)`)
            // leave `T` unresolved when resolved outside a call; check whether
            // `target_t`'s supertype closure reaches `recv_base`.
            matches!(target_t.kind(ctx.db), TypeKind::Applied { base, .. } if base == recv_base)
                || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, target_t)
                    .iter()
                    .any(|t| {
                        matches!(t.kind(ctx.db), TypeKind::Applied { base, .. } if base == recv_base)
                    })
        }
        // A receiver this walk cannot pin down (a type parameter, an unresolved
        // type) must not be ruled out.
        _ => true,
    }
}

/// Whether a callable with convention name `convention` (a member or extension
/// `operator fun T.<name>`) is visible in the scope at `expr_id` that could
/// apply to a value of type `target_t`.
///
/// A *classpath* top-level extension is only a candidate when the value
/// actually conforms to its declared receiver. Counting it on the name alone
/// let any stdlib extension in an implicitly-imported package (`kotlin.*`,
/// `kotlin.collections.*`, …) vouch for every value in every Kotlin file. A
/// source extension likewise counts only on a receiver it takes. Every other
/// candidate shape still counts on sight, since under-reporting is the safe
/// direction here.
fn scope_has_convention_candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_t: Option<Type<'db>>,
    convention: ConventionName,
) -> bool {
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        convention.as_str(),
        Namespace::Value,
        &ctx.resolution_facts(),
    )
    .iter()
    .any(|cand| match cand {
        ResolvedName::Member {
            owner,
            member_index,
        } if ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db) => {
            let Some(target_t) = target_t else {
                return true;
            };
            let decl = ctx.type_decl(*owner);
            match decl.member_param_type_refs(ctx.db, *member_index).first() {
                // The first parameter of a compiled top-level extension is its
                // receiver.
                Some(tr) => {
                    let recv = crate::context::resolve_type_ref_impl(ctx.db, ctx.fim(), tr);
                    extension_receiver_matches(ctx, target_t, recv)
                }
                None => true,
            }
        }
        // A source extension is no candidate on a receiver it doesn't take.
        name if is_extension_function(ctx, name) => target_t.is_none_or(|target| {
            Reached::find(ctx, expr_id, name, &|name| {
                takes_receiver(ctx, name, Some(target))
            })
            .is_some()
        }),
        _ => true,
    })
}

/// Kotlin augmented assignment on a non-variable requires an applicable
/// assignment operator. An unknown receiver or an incomplete class hierarchy
/// cannot prove that the operator is absent.
pub(super) fn value_lacks_operators<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    conventions: &[ConventionName],
) -> bool {
    use super::operator_selection::{self, Selection};

    let recv_ty = ctx.expr_ty(target);
    if operator_selection::is_unknown(ctx.db, &recv_ty) {
        return false;
    }
    let receiver = super::overload::arg_type(ctx, &recv_ty);
    let member_classes = super::receivers::member_classes(ctx, receiver);
    if member_classes.is_empty()
        || !member_classes
            .iter()
            .all(|&class| super::resolve::member_closure_complete(ctx, class))
    {
        return false;
    }
    let args = [value];
    let arg_tys = operator_selection::argument_types(ctx, &args);
    for &convention in conventions {
        let call = ReceiverCall {
            expr_id,
            method_name: convention.as_str(),
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        match operator_selection::select(ctx, &call, target, &recv_ty) {
            Selection::Unique(selected) => {
                let result = selected.probed_result();
                if result.has_error(ctx.db) || crate::kotlin_view::is_unit(ctx.db, ctx.view, result)
                {
                    return false;
                }
            }
            Selection::Ambiguous | Selection::Unknown => return false,
            Selection::Absent(_) => {}
        }
    }
    true
}

/// The built-in `invoke` of the function type `value`, with the parameters
/// `params`, as a candidate of a call.
pub(super) fn function_invoke_candidate<'db>(
    ctx: &InferenceContext<'db>,
    value: Type<'db>,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> super::candidate::Candidate<'db> {
    let owner = vlie_def::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Function").map_or_else(
        || ResolvedName::Package(vlie_def::PackageName(Box::default())),
        ResolvedName::Type,
    );
    super::candidate::Candidate {
        dispatch: None,
        extended: None,
        name: owner,
        method_name: smol_str::SmolStr::new_static(ConventionName::Invoke.as_str()),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: super::candidate::CandidateResult::declared(ret),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: super::candidate::TypeArgFit::Fits,
        called_on: Some(value),
    }
}

/// The type of a call's resolved callee when the callee is a **value** — a
/// local/parameter or a property/field member — whose invocation would be an
/// `invoke` on that value. `None` for a callee that is itself a function/method,
/// a type, a package, or an unresolved/typeless binding (those are ordinary
/// calls or handled elsewhere).
pub(super) fn value_callee_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    let declared = declared_value_callee_type(ctx, best)?;
    let target = match *best {
        ResolvedName::Local(binding) => NarrowTarget::Local(binding),
        ResolvedName::Captured { owner, binding } => NarrowTarget::Captured { owner, binding },
        _ => return Some(declared),
    };
    Some(match declared {
        InferTy::Resolved(ty) => InferTy::Resolved(ctx.callee_type(call, &target, ty)),
        other => other,
    })
}

/// The type at which `call` calls the value `best`, under the smart casts of
/// the call site. [`value_callee_type`] leaves a property at its declared type,
/// for the selection that checks whether its smart cast is stable.
pub(super) fn called_value_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    let ty = value_callee_type(ctx, call, best)?;
    Some(match (CalledOn::found_in_scope(ctx, best), ty) {
        (Some(on), InferTy::Resolved(declared)) if !super::flow::is_java(ctx) => {
            InferTy::Resolved(super::resolve::member_callee_type(ctx, call, on, declared))
        }
        (_, ty) => ty,
    })
}

/// The declared type of a callable value, before call-site smart casts. A
/// property inherited from a generic class, or read from an extension's
/// receiver, has the type arguments of the implicit receiver the call reads it
/// from.
pub(super) fn declared_value_callee_type<'db>(
    ctx: &InferenceContext<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    match *best {
        ResolvedName::Local(binding) => ctx.binding_types.get(&binding).cloned(),
        ResolvedName::Captured { owner, binding } => {
            super::class_facts::captured_declared_type(ctx, owner, binding).map(InferTy::Resolved)
        }
        ResolvedName::Member {
            owner,
            member_index,
        } if super::resolve::member_is_value(ctx, owner, member_index) => {
            Some(super::resolve::member_type_from_index_via_receiver(
                ctx,
                owner,
                member_index,
                super::narrow_places::dispatch_receiver(ctx, owner)
                    .unwrap_or_else(|| super::resolve::implicit_receiver_for_owner(ctx, owner)),
            ))
        }
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if super::resolve::member_is_value(ctx, owner, member_index) => {
            Some(super::resolve::member_type_on_extension_receiver(
                ctx,
                owner,
                member_index,
                super::resolve::implicit_receiver_for_owner(ctx, owner),
            ))
        }
        _ => None,
    }
}

/// Whether the callable is a local function declaration, including one
/// captured from the body that declares the class.
pub(super) fn is_local_function_declaration<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    match *name {
        ResolvedName::Local(binding) => ctx.bwsm.source_map.is_kotlin_local_function(binding),
        ResolvedName::Captured { owner, binding } => vlie_hir::function_body(ctx.db, owner)
            .source_map
            .is_kotlin_local_function(binding),
        _ => false,
    }
}

/// The local `binding` of a function type taking `params` and giving `ret`,
/// as the candidate of `call`. `None` when it doesn't accept the call's
/// arguments through Kotlin argument mapping and applicability.
fn local_candidate<'db>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir::BindingId<'db>,
    params: &[Type<'db>],
    ret: Type<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<super::candidate::Candidate<'db>> {
    let declared = local_function_parameters(&ctx.bwsm, binding, params.len());
    let candidate = super::candidate::Candidate {
        name: ResolvedName::Local(binding),
        method_name: ctx.bwsm.body.bindings[binding].name.clone(),
        type_params: None,
        params: params.to_vec(),
        kotlin_mapping: None,
        result: super::candidate::CandidateResult::declared(ret),
        varargs: declared.iter().any(|p| p.is_vararg),
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: super::candidate::TypeArgFit::Fits,
        called_on: None,
        dispatch: None,
        extended: None,
    };
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    super::kotlin_call::KotlinSelection::of_candidates(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    )
    .applicable_candidate()
    .cloned()
}

/// The local function `binding` as the candidate of `call`, without the
/// receiver of an extension. `None` when it is no function or doesn't accept
/// the call's arguments.
pub(super) fn local_function_candidate<'db>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir::BindingId<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<super::candidate::Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding) else {
        return None;
    };
    match ty.kind(ctx.db) {
        TypeKind::Function { params, ret, .. } => local_candidate(ctx, binding, params, *ret, call),
        _ => None,
    }
}

/// The local extension function or value of an extension-function type
/// `binding` as the candidate of `call`. `None` when it is neither or doesn't
/// accept the call's arguments.
pub(super) fn local_extension<'db>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir::BindingId<'db>,
    call: &ReceiverCall<'_, 'db>,
    actual: Option<Type<'db>>,
) -> Option<super::candidate::Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding) else {
        return None;
    };
    match ty.kind(ctx.db) {
        TypeKind::Function {
            receiver: Some(formal),
            params,
            ret,
            ..
        } => {
            let mut selected = local_candidate(ctx, binding, params, *ret, call)?;
            selected.extended = Some(*formal);
            selected.called_on = actual;
            Some(selected)
        }
        _ => None,
    }
}

/// The type of `call` as a call of `function`, a local function or a value
/// of a function type, which takes its arguments: the function's result.
pub(super) fn type_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    function: &super::candidate::Candidate<'db>,
) -> InferTy<'db> {
    let arg_tys = super::unstable_smartcast::settle_arguments(
        ctx,
        call.expr_id,
        function,
        call.args,
        call.arg_tys,
    );
    if !super::flow::is_java(ctx) {
        record_builder_bounds(ctx, call.expr_id, function, &arg_tys, call.args);
    }
    let result = function.result.read(ctx);
    if ctx.record_lowering_facts {
        let vararg_elem = candidate_vararg_element(ctx, function);
        record_kotlin_argument_facts(
            ctx,
            call.expr_id,
            function,
            call.args,
            &function.params,
            vararg_elem,
        );
        // A function value has a selected invoke signature even though
        // there is no declared member in Vlie's call-resolution table.
        // Its extension receiver is a parameter of FunctionN.invoke;
        // a real local extension function keeps its receiver separate.
        let local = is_local_function_declaration(ctx, &function.name);
        let function_type = function
            .called_on
            .filter(|ty| matches!(ty.kind(ctx.db), TypeKind::Function { .. }))
            .or_else(|| match declared_value_callee_type(ctx, &function.name) {
                Some(InferTy::Resolved(ty)) => Some(ty),
                _ => None,
            });
        let suspend = function_type
            .is_some_and(|ty| matches!(ty.kind(ctx.db), TypeKind::Function { suspend: true, .. }));
        let (receiver, params) = if local {
            // Argument mapping can drop defaulted parameters or expand a
            // vararg. The local declaration still owns the full signature.
            match function_type.map(|ty| ty.kind(ctx.db)) {
                Some(TypeKind::Function {
                    receiver, params, ..
                }) => (*receiver, params.to_vec()),
                _ => (function.extended, function.params.clone()),
            }
        } else {
            (
                None,
                function
                    .extended
                    .iter()
                    .chain(&function.params)
                    .copied()
                    .collect(),
            )
        };
        let signature = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver,
                params: params.into_boxed_slice(),
                ret: result,
                suspend,
            },
            Nullability::Unknown,
        );
        ctx.intrinsic_signatures.insert(call.expr_id, signature);
    }
    InferTy::Resolved(result)
}

/// The function literal of the local function `binding` names.
pub(super) fn local_function<'db>(
    bws: &vlie_hir::BodyWithSourceMap<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let body = &bws.body;
    let &stmt = body.local_declarations.get(binding)?;
    let vlie_hir::Stmt::Let {
        initializer: Some(value),
        ..
    } = &body.stmts[stmt]
    else {
        return None;
    };
    bws.source_map
        .is_kotlin_local_function(binding)
        .then_some(*value)
}

/// What each argument in `args` brings to its call's overload selection.
pub(super) fn argument_types<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<InferTy<'db>> {
    args.iter()
        .map(|&arg| {
            let ty = super::integer_literal::given_type(ctx, arg);
            // Keep Kotlin spread operand array types intact so applicability
            // distinguishes `IntArray` from `Array<Int>` and handles `Array<*>`,
            // normalizing only a raw JVM `TypeKind::Array` to its Kotlin array class.
            if !super::flow::is_java(ctx)
                && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
                && let InferTy::Resolved(array) = ty
                && let TypeKind::Array(element) = array.kind(ctx.db)
            {
                return InferTy::Resolved(crate::kotlin_view::vararg_parameter(
                    ctx.db, ctx.view, *element,
                ));
            }
            ty
        })
        .collect()
}

/// The parameters of the local function `binding` names, `count` of them,
/// each with its name, whether it has a default value and whether it is a
/// `vararg`. A value of a function type gives its parameters none of those.
pub(super) fn local_function_parameters<'db>(
    bws: &vlie_hir::BodyWithSourceMap<'db>,
    binding: vlie_hir::BindingId<'db>,
    count: usize,
) -> Vec<vlie_def::KotlinValueParam> {
    let body = &bws.body;
    let (params, signature) = match local_function(bws, binding).map(|f| &body.exprs[f]) {
        Some(Expr::Lambda {
            params, signature, ..
        }) => (&params[..], signature.as_deref()),
        _ => (&[][..], None),
    };
    let defaults = signature.map_or(&[][..], |signature| &signature.param_defaults);
    let vararg = signature.and_then(|signature| signature.vararg);
    (0..count)
        .map(|index| {
            let param = params.get(index).copied();
            vlie_def::KotlinValueParam {
                name: match param.map(|pat| &body.pats[pat]) {
                    Some(vlie_hir::Pat::Bind { binding, .. }) => {
                        body.bindings[*binding].name.clone()
                    }
                    _ => smol_str::SmolStr::default(),
                },
                has_default: defaults.iter().any(|&(pat, _)| Some(pat) == param),
                is_vararg: param.is_some() && param == vararg,
            }
        })
        .collect()
}

/// A lexical value rather than a declared local function.
pub(super) fn is_lexical_function_value<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
        && !is_local_function_declaration(ctx, name)
}

/// The type of the value that the bare call `expr_id` of `name` calls, when
/// the name is that of a value in scope and not of a declared function.
pub(super) fn value_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    let meaning = value_name_in_scope(ctx, expr_id, name);
    if let Some(callee) = &meaning
        && !matches!(callee, ResolvedName::Extension { .. })
        && let Some(value) = called_value_type(ctx, expr_id, callee)
    {
        return Some(value);
    }
    // A generic extension property is instantiated through the implicit
    // receiver before its value's invoke can supply callback targets. Reading
    // the member directly would leave its own type parameters unbound.
    let receivers = super::receivers::implicit_receivers(ctx, expr_id);
    super::invoke::competing_extension_property(
        ctx,
        expr_id,
        name,
        receivers,
        &[],
        false,
        &|value, _| super::invoke::applicable_so_far(ctx, expr_id, value),
    )
    .map(|property| InferTy::Resolved(property.ty))
    .or_else(|| {
        meaning
            .as_ref()
            .and_then(|callee| called_value_type(ctx, expr_id, callee))
    })
}

/// The nearest declaration of a callable value, retaining its binding.
fn value_name_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<ResolvedName<'db>> {
    let scopes = &ctx.bwsm.scopes;
    let scope = scopes.expr_scopes.get(&expr_id).copied();
    vlie_resolve::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope.unwrap_or(scopes.root),
        name,
        &ctx.resolution_facts(),
    )
    .first()
    .filter(|callee| !is_local_function_declaration(ctx, callee))
    .cloned()
}

/// The value a call through a receiver calls.
pub(super) struct CalledValue<'db> {
    pub(super) ty: InferTy<'db>,
    /// Whether the value takes the receiver written before the dot, as
    /// `1.f(x)` does for `f: Int.(X) -> R`, so that it is no argument.
    pub(super) takes_receiver: bool,
}

/// The value that the call `expr_id` of `name` on `receiver`, of the type
/// `site`, calls with `args`: the receiver itself for `f.invoke { .. }` on a
/// function type, a property of the receiver, or a value in scope of a
/// function type with a receiver. `None` when `site` has a function `name`
/// that takes the shape of `args`.
pub(super) fn called_through_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    site: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<CalledValue<'db>> {
    let of_receiver = |ty: Type<'db>| CalledValue {
        ty: InferTy::Resolved(ty),
        takes_receiver: false,
    };
    // A package names declarations and cannot supply an extension receiver.
    if let Some(written) = receiver
        && (!package_qualified_functions(ctx, expr_id, written, name).is_empty()
            || package_qualified_class(ctx, expr_id, written, name).is_some())
    {
        return None;
    }
    if matches!(site.kind(ctx.db), TypeKind::Function { .. }) {
        return (name == ConventionName::Invoke.as_str()).then(|| of_receiver(site));
    }
    // A class's name: its static scope, and then its companion object.
    if let Some(written) = receiver
        && let TypeKind::Applied { base, .. } = site.kind(ctx.db)
        && super::receivers::class_qualifier(ctx, written) == Some(*base)
    {
        if member_function_takes(ctx, expr_id, site, name, args, MemberScope::Static) {
            return None;
        }
        if has_static_property(ctx, site, name) {
            return super::receivers::member_property(
                ctx,
                site,
                name,
                super::resolve::FieldScope::StaticOnly,
            )
            .map(|(_, ty)| of_receiver(ty));
        }
        let companion = super::receivers::companion_value(ctx, *base)?;
        return called_through_receiver(
            ctx,
            expr_id,
            receiver,
            companion,
            name,
            args,
            known_arg_tys,
        );
    }
    if member_function_takes(ctx, expr_id, site, name, args, MemberScope::All) {
        return None;
    }
    let site_ty = Some(InferTy::Resolved(site));
    // Lambdas are typed against the property's value; reading it makes the
    // body depend on it only when the call can invoke that value. A property
    // whose type depends on itself is one the call can't mean.
    let mut value = None;
    ctx.reads_if(|| {
        let scope = super::resolve::FieldScope::InstanceOnly;
        if super::resolve::kotlin_property_hidden(ctx, site, name, scope) {
            return false;
        }
        let property = property_of_receiver(ctx, receiver, &site_ty, name).filter(|property| {
            !super::property::depends_on_itself(ctx, property.owner, property.member_index)
        });
        let Some(property) = property else {
            return false;
        };
        let called =
            super::resolve::member_callee_type(ctx, expr_id, CalledOn::Written, property.ty);
        value = Some(called);
        !matches!(called.kind(ctx.db), TypeKind::Error)
            && super::invoke::applicable_so_far(ctx, expr_id, called)
    });
    if let Some(value) = value {
        return Some(of_receiver(value));
    }
    let extended = |ty: InferTy<'db>| CalledValue {
        ty,
        takes_receiver: true,
    };
    let matches_shape = |signature: super::candidate::Candidate<'db>| {
        super::func::candidate_by_shape(ctx, expr_id, args, signature).is_some_and(|signature| {
            super::func::candidate_fits_known_args(ctx, &signature, args, known_arg_tys)
        })
    };
    let fits = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && !is_infix_call_expr(ctx, expr_id)
            && super::invoke::receiver_function_params(ctx, value, site).is_some_and(
                |(params, ret)| {
                    params.len() == args.len()
                        && matches_shape(function_invoke_candidate(
                            ctx,
                            value,
                            params.to_vec(),
                            ret,
                        ))
                },
            )
    };
    for candidate in super::implicit_it::call_candidates(ctx, expr_id) {
        if let super::implicit_it::CallCandidate::Declared(name) = &candidate
            && is_local_function_declaration(ctx, name)
        {
            if candidate.takes_receiver(ctx, expr_id, site)
                && super::func::extension_by_shape(
                    ctx,
                    expr_id,
                    site,
                    args,
                    &Reached::declared(name.clone()),
                )
                .is_some_and(|signature| {
                    super::func::candidate_fits_known_args(ctx, &signature, args, known_arg_tys)
                })
            {
                return None;
            }
            continue;
        }
        let chosen = ctx.chosen(|| {
            candidate
                .value(ctx, expr_id)
                .filter(|value| matches!(value, InferTy::Resolved(ty) if fits(*ty)))
        });
        if let Some(value) = chosen {
            return Some(extended(value));
        }
    }
    if let Some(value) = implicit_value_by_shape(ctx, expr_id, site, name, known_arg_tys) {
        return Some(value);
    }
    ctx.chosen(|| {
        value_in_scope(ctx, expr_id, name)
            .filter(|value| matches!(value, InferTy::Resolved(ty) if fits(*ty)))
    })
    .map(extended)
}

/// The function value a property gives, through an implicit receiver or as
/// an extension, the call
/// `expr_id` of `name` on a receiver of the type `site`, chosen before the
/// lambda arguments are typed: by the shape of the arguments and by those
/// `known_arg_tys` already types, against the extensions that pass the same
/// two tests.
fn implicit_value_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    site: Type<'db>,
    name: &str,
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<CalledValue<'db>> {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let fits = |candidate: &super::candidate::Candidate<'db>| {
        super::func::candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
    };
    let competing = extensions_in_scope_matching(ctx, expr_id, name, site, &|extension| {
        match super::extension::candidate(ctx, expr_id, extension) {
            Some(_) => super::func::extension_by_shape(ctx, expr_id, site, args, extension)
                .is_some_and(|candidate| fits(&candidate)),
            None => value_callee_type(ctx, expr_id, extension).is_some(),
        }
    });
    let competing = super::bare_call::declarations(&competing);
    let takes = |value: Type<'db>, params: Vec<Type<'db>>, ret| {
        params.len() == args.len()
            && super::func::candidate_by_shape(
                ctx,
                expr_id,
                args,
                function_invoke_candidate(ctx, value, params, ret),
            )
            .is_some_and(|candidate| fits(&candidate))
    };
    let extension = super::invoke::competing_extension_property(
        ctx,
        expr_id,
        name,
        vec![site],
        &competing,
        false,
        &|value, _| {
            super::invoke::function_value_params(ctx, expr_id, value, args.len())
                .is_some_and(|(params, ret)| takes(value, params, ret))
        },
    );
    let dispatch = extension.as_ref().and_then(|property| property.dispatch);
    let applies = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && super::invoke::receiver_function_params(ctx, value, site)
                .is_some_and(|(params, ret)| takes(value, params.to_vec(), ret))
    };
    if let Some((_, value)) =
        super::invoke::member_value_before(ctx, expr_id, name, &competing, dispatch, &applies)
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

/// The members of a class a receiver reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MemberScope {
    /// A value of the class: every member.
    All,
    /// The class's name: its static members.
    Static,
}

/// Whether the class of `site` has a function `name` in `scope`, its own or
/// inherited, that takes the shape of `args`.
fn member_function_takes<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    site: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    scope: MemberScope,
) -> bool {
    super::receivers::member_classes(ctx, site)
        .into_iter()
        .flat_map(|class| super::func::reachable_members(ctx, expr_id, class, name, args))
        .any(|function| {
            super::func::potentially_applicable(ctx, &function, args)
                && (scope == MemberScope::All
                    || !matches!(
                        function.name,
                        ResolvedName::Member { owner, member_index }
                            if super::resolve::is_instance_member(ctx, owner, member_index)
                    ))
        })
}

/// Reports the call `call` of a value of the type `callee_ty` that no `invoke`
/// the body can access takes: K04002 where the class has one that takes the
/// arguments, or K06007 where nothing can invoke such a value.
pub(super) fn report_refused_value<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee_ty: &InferTy<'db>,
) {
    if let InferTy::Resolved(value) = callee_ty
        && matches!(value.kind(ctx.db), TypeKind::Function { .. })
        && super::invoke::diagnose_function_value_arity(ctx, call, *value)
    {
        return;
    }
    if let InferTy::Resolved(value) = callee_ty
        && let Some((owner, member_index)) = super::invoke::inaccessible_invoke(ctx, call, *value)
    {
        super::resolve::check_member_visible(ctx, owner, member_index, call.expr_id);
    } else if value_not_invokable(ctx, call.expr_id, callee_ty) {
        report_function_expected(ctx, call.expr_id, call.method_name, callee_ty);
    }
}

/// K06007: the call `expr_id` invokes the value `name`, whose type `callee_ty`
/// has no way to be invoked.
fn report_function_expected<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
    callee_ty: &InferTy<'db>,
) {
    let label = match callee_ty {
        InferTy::Resolved(t) => {
            let Some(display_ty) = displayable_type_or_erased(ctx, *t) else {
                return;
            };
            ctx.type_printer().display_type(display_ty)
        }
        InferTy::IntLiteral => "Int".to_string(),
        InferTy::LongLiteral => "Long".to_string(),
        InferTy::FloatLiteral => "Float".to_string(),
        InferTy::DoubleLiteral => "Double".to_string(),
        InferTy::Var(_) => "?".to_string(),
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KFunctionExpected,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(name), smol_str::SmolStr::new(&label)],
        ));
}

/// Whether the property `name` of the class type `class` is static, as an
/// enum's entry is, so that the class's name reads it.
fn has_static_property<'db>(ctx: &InferenceContext<'db>, class: Type<'db>, name: &str) -> bool {
    super::receivers::member_property(ctx, class, name, super::resolve::FieldScope::StaticOnly)
        .is_some()
}

/// The Kotlin call `call` through the name of the class of type `class` as its
/// static scope alone diagnoses it: a static function of the name takes it
/// with its arguments diagnosed, and a static value of the name that can't be
/// invoked is K06007. `None` when the scope has neither.
fn static_miss<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: Type<'db>,
) -> Option<InferTy<'db>> {
    if let Some(result) = SelectionLookup::at_class_name(ctx, call, class).and_then(|lookup| {
        super::kotlin_call::type_receiver_call(
            ctx,
            &lookup,
            super::kotlin_call::ArityFallback::Allowed,
        )
    }) {
        return Some(finish_receiver_call(ctx, call, class, result));
    }
    if !has_static_property(ctx, class, call.method_name) {
        return None;
    }
    let (_, ty) = super::receivers::member_property(
        ctx,
        class,
        call.method_name,
        super::resolve::FieldScope::StaticOnly,
    )?;
    let callee_ty = InferTy::Resolved(ty);
    report_refused_value(ctx, call, &callee_ty);
    Some(ctx.error_ty())
}

/// The Kotlin call `call` through the name of a class without a companion
/// object, of type `class`, that no static member takes as it is written: a
/// static function of the name takes it with its arguments diagnosed, and
/// otherwise the name is unresolved, a static value of the name included, as
/// kotlinc reports it.
fn class_name_miss<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: Type<'db>,
) -> InferTy<'db> {
    if let Some(result) = SelectionLookup::at_class_name(ctx, call, class).and_then(|lookup| {
        super::kotlin_call::type_receiver_call(
            ctx,
            &lookup,
            super::kotlin_call::ArityFallback::Allowed,
        )
    }) {
        return finish_receiver_call(ctx, call, class, result);
    }
    let range = ctx.expr_diagnostic_range(call.expr_id);
    if !range.is_empty() && members_are_known(ctx, class) {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnresolvedReference,
                range,
                [smol_str::SmolStr::new(call.method_name)],
            ));
    }
    ctx.error_ty()
}

/// The property `name` of the call receiver `receiver`, whose type is `ty`, the
/// value it gives: the companion object for a class's name.
fn property_of_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<ExprId<'db>>,
    ty: &Option<InferTy<'db>>,
    name: &str,
) -> Option<super::resolve::SelectedField<'db>> {
    let (Some(receiver), Some(InferTy::Resolved(ty))) = (receiver, ty) else {
        return None;
    };
    if super::flow::is_java(ctx) {
        return None;
    }
    let field_scope = if super::receivers::class_qualifier(ctx, receiver).is_some_and(
        |class| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class),
    ) {
        super::resolve::FieldScope::StaticOnly
    } else {
        super::resolve::FieldScope::InstanceOnly
    };
    super::resolve::select_field_on_receiver(ctx, *ty, name, field_scope)
}

/// Whether invoking a value of type `callee_t` is provably a `FunctionExpected`
/// error: the type is a fully-known nominal type that is not a function type and
/// that neither it, its supertypes, nor an in-scope extension provides an `invoke`
/// operator. Returns `false` — no diagnostic — whenever invokability cannot be
/// ruled out (a function type, an `invoke` in scope, or an incompletely-resolved
/// supertype chain that could hide one).
pub(super) fn value_not_invokable<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee_ty: &InferTy<'db>,
) -> bool {
    let callee_t = match callee_ty {
        InferTy::Resolved(t) => *t,
        // A numeric literal's type (`Int`, `Double`, …) has no member `invoke`;
        // only an in-scope extension could make it invokable.
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => {
            return !scope_has_convention_candidate(ctx, expr_id, None, ConventionName::Invoke);
        }
        // An unsolved inference variable is not soundly decidable — under-report.
        InferTy::Var(_) => return false,
    };
    match callee_t.kind(ctx.db) {
        // A structural function type is directly invokable.
        TypeKind::Function { .. } => false,
        // A nominal value is invokable iff its class/supertype closure or an
        // in-scope extension declares `invoke`. Certain the value is *not*
        // invokable only when the whole closure is known (source or fully-loaded
        // builtins); an opaque bytecode ancestor could hide an `invoke`.
        // A number, a character, a Boolean and `Unit` have no `invoke` of
        // their own, whether or not their class is on the classpath.
        TypeKind::Applied { .. } => {
            let Some(check_ty) = displayable_type_or_erased(ctx, callee_t) else {
                return false;
            };
            let value = crate::kotlin_view::primitive_of(ctx.db, check_ty).is_some()
                || crate::kotlin_view::is_unit(ctx.db, ctx.view, check_ty);
            (value || !type_closure_declares_convention(ctx, check_ty, ConventionName::Invoke))
                && !scope_has_convention_candidate(
                    ctx,
                    expr_id,
                    Some(callee_t),
                    ConventionName::Invoke,
                )
                && (value || super::resolve::member_closure_complete(ctx, check_ty))
        }
        // Type parameters, intersections, arrays, `Never`, and error types are not
        // soundly decidable here — under-report.
        _ => false,
    }
}

/// Forget what an earlier typing of the call `expr_id` inferred, and note
/// that a Kotlin one is typed against a target.
pub(super) fn begin_call<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    ctx.inferred_invocations.remove(&expr_id);
    ctx.in_progress.call_candidates.remove(&expr_id);
    ctx.in_progress.refused_call_candidates.remove(&expr_id);
    ctx.in_progress.reported_calls.remove(&expr_id);
    ctx.call_contract_narrowings.remove(&expr_id);
    if ctx.record_lowering_facts {
        ctx.in_progress.invocations.remove(&expr_id);
        ctx.kotlin_invocations.remove(&expr_id);
        ctx.intrinsic_signatures.remove(&expr_id);
        ctx.call_arg_targets.remove(&expr_id);
        ctx.in_progress.method_type_args.remove(&expr_id);
    }
    if !super::flow::is_java(ctx) && matches!(ctx.current_expected(), Some(InferTy::Resolved(_))) {
        ctx.targeted_calls.insert(expr_id);
    }
}

/// Resolve and type a call given that its receiver and arguments have already
/// been evaluated (their types read from [`InferenceContext::expr_ty`]).
pub(super) fn infer_call_combine<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    type_args: &[vlie_def::TypeRef],
) -> InferTy<'db> {
    begin_call(ctx, expr_id);
    if !super::flow::is_java(ctx) {
        ctx.in_progress.constructor_resolutions.remove(&expr_id);
        ctx.in_progress.path_resolutions.remove(expr_id);
    }
    if let Some(receiver) = receiver {
        super::pcla::semi_fix_receiver(ctx, receiver);
    }
    let stub_receiver = receiver
        .filter(|_| !is_synthetic_iterator_call(ctx, expr_id, method_name, args))
        .and_then(|r| super::pcla::unfixed_explicit_receiver(ctx, r));
    let mut ty = infer_call(ctx, expr_id, receiver, method_name, args, type_args);
    if let Some(range) = stub_receiver
        && (ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .is_some_and(Option::is_some)
            || ctx.in_progress.path_resolutions.get(expr_id).is_some())
    {
        super::pcla::report_stub_receiver(ctx, range);
    }
    if !super::flow::is_java(ctx) {
        super::contracts::refine_selected_in_place_lambda_args(ctx, expr_id);
        ty = super::dataframe::refine_result(ctx, expr_id, receiver, args, ty);
        // A callback passed to a call may run even without a calls-in-place
        // contract. Its body restores entry facts when typed, but its writes
        // can invalidate them once the call has run.
        for &arg in args {
            if let Some(lambda) = super::contracts::unwrap_annotated_lambda(&ctx.bwsm.body, arg)
                && !ctx.in_place_closures.contains(&lambda)
                && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda]
            {
                super::flow::invalidate_callback_writes(ctx, expr_id, body);
            }
        }
    }
    super::contract_returns::apply_return_contracts(ctx, expr_id, receiver, args, type_args);
    let refused = ctx.in_progress.refused_call_candidates.remove(&expr_id);
    if !super::flow::is_java(ctx)
        && let Some(mut candidates) = ctx.in_progress.call_candidates.remove(&expr_id)
    {
        if let Some(refused) = refused {
            candidates.extend(refused);
        }
        // Constructors have a class's own overload pool, independent of the
        // functions that happen to share the class's name.
        if !candidates.iter().any(|name| matches!(name, ResolvedName::Member { owner, member_index }
            if ctx.type_decl(*owner).member(ctx.db, *member_index)
                .is_some_and(|member| matches!(member.kind, vlie_def::MemberDeclKind::Constructor { .. }))))
        {
            super::bare_call::extend_navigation_candidates(
                ctx, expr_id, receiver, method_name, &mut candidates,
            );
        }
        ctx.in_progress.call_candidates.insert(expr_id, candidates);
    }
    if super::integer_literal::is_constant_call(ctx, receiver, method_name, args) {
        return InferTy::IntLiteral;
    }
    if ctx
        .in_progress
        .invocations
        .get(&expr_id)
        .is_some_and(|i| i.polymorphic_signature)
    {
        super::java_call::check_polymorphic_arguments(ctx, args);
        return super::java_call::polymorphic_result(ctx, expr_id, ty);
    }
    if super::flow::is_java(ctx)
        && let Some(selected) = ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .copied()
            .flatten()
    {
        // A type qualifier supplies no receiver. A simple call needs the
        // nearest lexical instance that declares or inherits the method.
        let (owner, index) = selected;
        if receiver.is_none_or(|r| ctx.in_progress.is_type_name(r))
            && ctx
                .method_modifiers(owner, index)
                .is_some_and(|m| !m.contains(vlie_def::Modifiers::STATIC))
            && (receiver.is_some() || super::resolve::member_scope_is_static_context(ctx, owner))
        {
            let diagnostic = vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new(method_name)],
            )
            .with_reported_at(ctx.invocation_range(expr_id).start());
            ctx.in_progress.diagnostics.push(diagnostic);
        }
        // A generic method's own inference checked the arguments; any other
        // member's formals are their targets as the site gives them (JLS
        // 15.12.2.6).
        if !ctx.inferred_invocations.contains(&expr_id) {
            let was_unchecked = invocation_is_unchecked(ctx, expr_id);
            // The receiver as selection saw it, its value's capture (JLS
            // 6.5.6.1, 15.12.3), so the arguments meet the captures the
            // body's result keeps and not a fresh one of this check's own.
            match receiver.map(|r| ctx.receiver_ty(r)) {
                None => check_selected_arguments(ctx, expr_id, selected, true, None, args),
                Some(InferTy::Resolved(site)) => {
                    check_selected_arguments(ctx, expr_id, selected, false, Some(site), args);
                }
                Some(_) => {}
            }
            // An argument the check found to convert only unchecked, a poly
            // argument erased by its own unchecked invocation or a lambda
            // result, makes this invocation unchecked as a standalone one
            // would have at selection, so its type is erased (JLS 15.12.2.6).
            if !was_unchecked
                && invocation_is_unchecked(ctx, expr_id)
                && let InferTy::Resolved(t) = &ty
            {
                let erased = super::overload::erasure(ctx, *t);
                if !erased.has_error(ctx.db) {
                    ty = InferTy::Resolved(erased);
                }
            }
        }
        check_completed_call_method_refs(ctx, expr_id);
    }
    if method_name == "getClass"
        && args.is_empty()
        && type_args.is_empty()
        && matches!(ctx.fim().language, vlie_common::Language::Java)
    {
        return java_get_class_result(ctx, receiver, ty);
    }
    ty
}

/// The check phase of the Java invocation `call` of `selected`, a method or
/// constructor whose own inference didn't check its arguments, as seen from
/// `site`, the receiver's or the created class's type, or from the enclosing
/// class for an implicit `this` call (JLS 15.12.2.6): each argument at a
/// formal its site makes proper is checked against it
/// ([`super::java_call::check_arguments`]). A member reached through a raw
/// type takes its erased formals (JLS 4.8).
fn check_selected_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    selected: (TypeId<'db>, u32),
    is_implicit_self: bool,
    site: Option<Type<'db>>,
    args: &[ExprId<'db>],
) {
    let member = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    let Some(candidate) = super::overload::candidate_param_lists(
        ctx,
        std::slice::from_ref(&member),
        is_implicit_self,
        site,
    )
    .into_iter()
    .next() else {
        return;
    };
    // The class's own type variables the site didn't substitute are no
    // target either. When `candidate.cls_subst` is `Some`, the site already
    // supplied `selected.0`'s type arguments, so any remaining `TypeParam`
    // owned by `selected.0` is an in-scope type variable of the caller (such
    // as `new Box<T>(...)`, `this(...)`, or `other.accept(...)` inside
    // `Box<T>`).
    let erased = super::overload::is_erased_by_raw_type(ctx, &member, is_implicit_self, site);
    let open: Vec<TypeId<'db>> = candidate
        .own_type_params()
        .map(|(owner, _)| owner)
        .into_iter()
        .chain(
            (!is_implicit_self && !erased && candidate.cls_subst.is_none()).then_some(selected.0),
        )
        .collect();
    // A written witness supplies the same proper target to a lambda
    // as an inferred instantiation does to a method reference.
    let method_owner = candidate.own_type_params().map(|(owner, _)| owner);
    let varargs = candidate.varargs;
    let mut formals = instantiated_parameters(
        ctx,
        method_owner,
        candidate.params,
        ctx.in_progress.method_type_args.get(&call),
    );
    for formal in &mut formals {
        if open
            .iter()
            .any(|o| formal.mentions_type_param_of(ctx.db, *o))
        {
            *formal = Type::new_error(ctx.db);
        }
    }
    super::java_call::check_arguments(ctx, call, &formals, varargs, None, args);
}

/// `params`, the formal parameters of a member whose own type variables
/// `method_owner` owns, with `instantiation` substituted in place when it
/// solves that member's type variables.
fn instantiated_parameters<'db>(
    ctx: &InferenceContext<'db>,
    method_owner: Option<TypeId<'db>>,
    mut params: Vec<Type<'db>>,
    instantiation: Option<&(TypeId<'db>, Vec<Type<'db>>)>,
) -> Vec<Type<'db>> {
    if let Some((owner, solved)) = instantiation
        && Some(*owner) == method_owner
    {
        for param in &mut params {
            *param = substitute_type_params(ctx, *owner, *param, solved);
        }
    }
    params
}

/// The proper target type the selected member gives each argument position,
/// as a closure over `(ctx, index, element)`: the formal parameter at
/// `index`, or the varargs element type at or past the last parameter when
/// `element` says the argument is one element of the varargs array. `None`
/// for the whole member when it is reached through a raw site, whose
/// erased parameters are no target, and for a position whose parameter
/// still names the member's own type parameters, or its class's when the
/// site didn't substitute them, so that only inference could give it.
/// `instantiation`, the member's own type parameters as the invocation's
/// inference solved them, substitutes them first.
fn selected_parameter_targets<'db>(
    ctx: &mut InferenceContext<'db>,
    selected: (TypeId<'db>, u32),
    is_implicit_self: bool,
    site: Option<Type<'db>>,
    instantiation: Option<&(TypeId<'db>, Vec<Type<'db>>)>,
) -> Option<impl Fn(&InferenceContext<'db>, usize, bool) -> Option<Type<'db>> + use<'db>> {
    let selected_owner = selected.0;
    let selected = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    if super::overload::is_erased_by_raw_type(ctx, &selected, is_implicit_self, site) {
        return None;
    }
    let candidate = super::overload::candidate_param_lists(
        ctx,
        std::slice::from_ref(&selected),
        is_implicit_self,
        site,
    )
    .into_iter()
    .next()?;
    let method_owner = candidate.own_type_params().map(|(owner, _)| owner);
    let cls_unsubstituted = !is_implicit_self && candidate.cls_subst.is_none();
    let is_vararg = candidate.varargs;
    let params = instantiated_parameters(ctx, method_owner, candidate.params, instantiation);
    Some(
        move |ctx: &InferenceContext<'db>, index: usize, element: bool| {
            let last = params.len().checked_sub(1);
            let target = match params.get(index) {
                Some(p) if !(is_vararg && element && Some(index) == last) => *p,
                _ if is_vararg && element => {
                    last.and_then(|l| params.get(l))
                        .and_then(|p| match p.kind(ctx.db) {
                            TypeKind::Array(element) => Some(*element),
                            _ => None,
                        })?
                }
                _ => return None,
            };
            let open = method_owner.is_some_and(|m| target.mentions_type_param_of(ctx.db, m))
                || (cls_unsubstituted && target.mentions_type_param_of(ctx.db, selected_owner));
            (!open).then_some(target)
        },
    )
}

/// Checks each method reference argument of the completed invocation `call`
/// against the parameter the selected method, instantiated by the inferred
/// type arguments, gives it, as javac's check phase checks a deferred
/// reference against the instantiated formal (`DeferredAttr`'s `CHECK`
/// mode, JLS 15.12.2.6, 15.13.1): a reference typed against a provisional
/// target whose method takes none of the final function type's parameters
/// has no compile-time declaration. `each(R::over, 1)` for `<T> void
/// each(Consumer<T>, T)` and `over(String)`, `over(Thread)` is javac's
/// argument mismatch (J11003), `plain(R::over)` for a `Consumer<Integer>`
/// its invalid method reference (J08010). A position some diagnostic
/// already covers reports nothing more.
fn check_completed_call_method_refs<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    let Expr::Call { receiver, args, .. } = &ctx.bwsm.body.exprs[call] else {
        return;
    };
    let (receiver, args) = (*receiver, args.clone());
    let refs: Vec<(usize, ExprId<'db>)> = args
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, a)| matches!(ctx.bwsm.body.exprs[*a], Expr::MethodRef { .. }))
        .collect();
    if refs.is_empty() {
        return;
    }
    let Some(selected) = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .copied()
        .flatten()
    else {
        return;
    };
    let selected_member = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    let generic = super::overload::method_type_params(ctx, &selected_member)
        .is_some_and(|(_, count)| count > 0);
    let instantiation = ctx.in_progress.method_type_args.get(&call).cloned();
    if generic && instantiation.is_none() {
        return;
    }
    let (is_implicit_self, site) = match receiver.map(|r| ctx.expr_ty(r)) {
        None => (true, None),
        Some(InferTy::Resolved(site)) => (false, Some(site)),
        Some(_) => return,
    };
    let Some(target_of) = selected_parameter_targets(
        ctx,
        selected,
        is_implicit_self,
        site,
        instantiation.as_ref(),
    ) else {
        return;
    };
    let method_name = match &ctx.bwsm.body.exprs[call] {
        Expr::Call { method_name, .. } => method_name.clone(),
        _ => return,
    };
    for (index, arg) in refs {
        let Some(target) = target_of(ctx, index, true) else {
            continue;
        };
        let Some((sam_params, _)) = super::func::extract_sam_signature(target, ctx) else {
            continue;
        };
        if target.has_error(ctx.db)
            || target.has_infer_var(ctx.db)
            || sam_params
                .iter()
                .any(|p| p.has_error(ctx.db) || type_contains_any_postponed(ctx, *p))
        {
            continue;
        }
        let Some(site) = super::func::reference_site(ctx, arg) else {
            continue;
        };
        if site.name == "new" {
            continue;
        }
        let variable_arity = site.candidates.iter().any(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            } => ctx
                .type_decl(*owner)
                .member(ctx.db, *member_index)
                .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::VARARG)),
            _ => false,
        });
        if site.candidates.is_empty() || variable_arity {
            continue;
        }
        let declaration = site.declaration(ctx, &sam_params);
        let (tid, name) = (site.tid, site.name.clone());
        drop(site);
        // An ambiguous reference is the functional check's to report, which
        // reads every reference the check phase typed against its formal.
        if !matches!(declaration, super::func::Declaration::Missing) {
            continue;
        }
        // javac reports an inferred invocation's argument mismatch at the
        // invocation's argument list and its compact form at the argument,
        // which the invocation range holds both of; an invalid reference at
        // the reference.
        let range = if generic {
            ctx.invocation_range(call)
        } else {
            ctx.expr_diagnostic_range(arg)
        };
        let printer = ctx.type_printer();
        let diagnostic = if generic {
            let got = format!("a reference to '{name}', which takes none of its parameter types");
            vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::ArgumentTypeMismatch,
                range,
                [
                    smol_str::SmolStr::new((index + 1).to_string()),
                    method_name.clone(),
                    smol_str::SmolStr::new(printer.display_type(target)),
                    smol_str::SmolStr::new(got),
                ],
            )
        } else {
            let erased =
                crate::supertypes::erased_class_type(ctx.db, ctx.view, tid, Nullability::NotNull);
            if erased.has_error(ctx.db) || erased.has_infer_var(ctx.db) {
                continue;
            }
            let owner = printer.display_type(erased);
            vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::MethodReferenceNotApplicable,
                range,
                [name, smol_str::SmolStr::new(owner)],
            )
        };
        if !ctx
            .in_progress
            .diagnostics
            .iter()
            .any(|d| range.contains_range(d.range) || d.range.contains_range(range))
        {
            ctx.in_progress.diagnostics.push(diagnostic);
        }
    }
}

/// JLS 4.3.2: a Java `getClass()` call is a `Class<? extends |T|>`, `T`
/// being the static type of its receiver, or the innermost enclosing class
/// for an unqualified call, where `Object` declares `Class<?>`. Only the
/// erasures of a class type and of an array type are known here; any other
/// receiver keeps the declared result. `Object.getClass` is `final` and an
/// interface cannot declare it, so the name and an empty argument list
/// identify it.
fn java_get_class_result<'db>(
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
        None => super::resolve::enclosing_class_type(ctx),
    };
    InferTy::Resolved(get_class_at(ctx, declared_ty, searched))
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
pub(super) fn get_class_at<'db>(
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
        TypeKind::Applied { base, .. } => {
            crate::supertypes::erased_class_type(ctx.db, ctx.view, *base, Nullability::NotNull)
        }
        TypeKind::Array(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::Captured { .. }
        | TypeKind::Intersection(_) => super::overload::erasure(ctx, site),
        _ => return declared,
    };
    if !matches!(
        erased.kind(ctx.db),
        TypeKind::Applied { .. } | TypeKind::Array(_)
    ) {
        return declared;
    }
    super::entry::java_get_class_type(ctx.db, ctx.view, erased)
}

/// The extensions named `name` a Kotlin call through a receiver of type
/// `receiver` can invoke at `expr`, those of the nearest scope that has one.
/// Lambda inference and final selection both choose among these.
pub(crate) fn extensions_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    extensions_in_scope_matching(ctx, expr, name, receiver, &|_| true)
}

/// The extensions [`extensions_in_scope`] finds among those `accepts` takes:
/// one it doesn't hides none further out.
pub(super) fn extensions_in_scope_matching<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let accepts = |candidate: &Reached<'db>| {
        ctx.reads_if(|| {
            !super::property::is_recursive_property(ctx, candidate)
                && match value_callee_type(ctx, expr, candidate) {
                    Some(value) => {
                        (!is_lexical_function_value(ctx, candidate)
                            || !is_infix_call_expr(ctx, expr))
                            && super::invoke::takes_receiver(ctx, &value, receiver)
                    }
                    None => {
                        is_extension_function(ctx, candidate)
                            && takes_receiver(ctx, candidate, Some(receiver))
                    }
                }
                && accepts(candidate)
        })
    };
    let scopes = &ctx.bwsm.scopes;
    let found = vlie_resolve::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_resolve::UseSite {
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
    let given = super::receivers::member_extensions(ctx, expr, name, &accepts);
    if given.is_empty() { found } else { given }
}

/// The access through a receiver that selects no declaration, which decides
/// the extensions of the name that are its candidates.
#[derive(Copy, Clone)]
pub(super) enum ReceiverAccess {
    /// A call, whose candidates are the extension functions.
    Call,
    /// A property read or write, whose candidates are the extension
    /// properties and functions.
    Property(vlie_def::KotlinApiUseSite),
}

/// How kotlinc reports a Kotlin access through a receiver that no member and
/// no extension in scope takes.
pub(super) enum ReceiverMiss<'db> {
    /// `UNRESOLVED_REFERENCE`: no scope the file writes or declares has an
    /// extension of the name. A default import whose receiver class doesn't
    /// fit is skipped as if it weren't there.
    Unresolved,
    /// `UNRESOLVED_REFERENCE_WRONG_RECEIVER`: one extension of the name is
    /// in those scopes, and it takes another receiver.
    WrongReceiver(Option<ReceiverRecovery<'db>>),
    /// `NONE_APPLICABLE`: several are, across every scope, and each takes
    /// another receiver.
    NoneApplicable,
}

/// A wrong-receiver call may retain a uniquely selected error candidate.
pub(super) enum ReceiverRecovery<'db> {
    Extension(Reached<'db>),
    FunctionValue(Type<'db>),
}

impl<'db> ReceiverMiss<'db> {
    /// The diagnostic of the miss.
    pub(super) fn diagnostic(&self) -> vlie_common::DiagnosticKind {
        match self {
            ReceiverMiss::Unresolved => vlie_common::DiagnosticKind::KUnresolvedReference,
            ReceiverMiss::WrongReceiver(_) => {
                vlie_common::DiagnosticKind::KUnresolvedReferenceWrongReceiver
            }
            ReceiverMiss::NoneApplicable => vlie_common::DiagnosticKind::KInapplicableCandidate,
        }
    }

    /// K2 completes the result of a candidate even when its reference is
    /// erroneous. Its declared result is read through the selected dispatch;
    /// explicit witnesses can settle its own variables, while an uninferred
    /// variable of a failed call stays unknown.
    pub(super) fn recovered_result(
        &self,
        ctx: &InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
    ) -> Option<InferTy<'db>> {
        let result = match self {
            Self::WrongReceiver(Some(ReceiverRecovery::Extension(reached))) => {
                let candidate = super::extension::candidate(ctx, call.expr_id, reached)?;
                let result = candidate.result.read(ctx);
                if let Some((owner, count)) = candidate.own_type_params() {
                    let witnesses = if call.type_args.len() == count {
                        call.type_args
                            .iter()
                            .map(|reference| {
                                super::resolve::resolve_type_ref_in_body_scope(
                                    ctx,
                                    reference,
                                    ctx.expr_position(call.expr_id),
                                )
                            })
                            .collect::<Vec<_>>()
                    } else {
                        vec![Type::new_error(ctx.db); count]
                    };
                    substitute_type_params(ctx, owner, result, &witnesses)
                } else {
                    result
                }
            }
            Self::WrongReceiver(Some(ReceiverRecovery::FunctionValue(value))) => {
                let TypeKind::Function { ret, .. } = value.kind(ctx.db) else {
                    return None;
                };
                *ret
            }
            _ => return None,
        };
        Some(InferTy::Resolved(result))
    }
}

/// How kotlinc reports the Kotlin access `expr` through `receiver` to `name`,
/// which declares no member of the name and which no extension in scope
/// takes. A receiver whose class or a supertype no source or library
/// declares has members that can't all be known, so its miss is reported
/// by name.
pub(super) fn receiver_miss<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    access: ReceiverAccess,
) -> ReceiverMiss<'db> {
    if !members_are_known(ctx, receiver) {
        return ReceiverMiss::Unresolved;
    }
    let scopes = &ctx.bwsm.scopes;
    let site = vlie_resolve::UseSite {
        imports: ctx.fim(),
        func: ctx.func,
        body: &ctx.bwsm,
        scope: scopes
            .expr_scopes
            .get(&expr)
            .copied()
            .unwrap_or(scopes.root),
    };
    let given = super::receivers::all_member_extensions(ctx, expr, name, access);
    // Only a call can invoke a value; a property access reads no such one.
    let takes_values = matches!(access, ReceiverAccess::Call);
    let extensions = |accepts: &dyn Fn(&ResolvedName<'db>) -> bool| {
        let mut found = vlie_resolve::resolve_extension_in_written_scopes(
            ctx.db,
            &site,
            name,
            &ctx.resolution_facts(),
            &|candidate| {
                (is_extension_function(ctx, candidate)
                    || takes_values
                        && is_local_function_declaration(ctx, candidate)
                        && matches!(value_callee_type(ctx, expr, candidate), Some(InferTy::Resolved(ty))
                            if super::invoke::is_receiver_function(ctx, ty)))
                    && accepts(candidate)
            },
        );
        if let ReceiverAccess::Property(use_site) = access {
            found.extend(vlie_resolve::resolve_extension_property_in_written_scopes(
                ctx.db,
                &site,
                name,
                use_site,
                &ctx.resolution_facts(),
                accepts,
            ));
        }
        found.extend(given.iter().filter(|candidate| accepts(candidate)).cloned());
        found
    };
    // A platform source set sees the `expect` functions its `actual` ones
    // stand for, and kotlinc counts each pair as the `actual` alone.
    let platform = !extensions(&|candidate| {
        source_modifiers(ctx, candidate).contains(vlie_def::Modifiers::ACTUAL)
    })
    .is_empty();
    let counts = |candidate: &ResolvedName<'db>| {
        !platform || !source_modifiers(ctx, candidate).contains(vlie_def::Modifiers::EXPECT)
    };
    let mut nearest =
        super::receivers::member_extensions(ctx, expr, name, &|candidate| counts(candidate))
            .into_iter()
            .map(|candidate| candidate.name)
            .collect::<Vec<_>>();
    nearest.extend(extensions(&counts));
    // A receiver that is a type parameter is a class every value has until
    // its bounds are read, so kotlinc keeps such a default import.
    nearest.extend(vlie_resolve::resolve_extension_in_body(
        ctx.db,
        &site,
        name,
        &ctx.resolution_facts(),
        &|candidate| counts(candidate) && extends_its_type_parameter(ctx, candidate),
    ));
    let (additional, receiver_value) = if takes_values {
        additional_function_values(ctx, &site, expr, name)
    } else {
        (0, None)
    };
    let Some(one) = nearest.first().map(declaration) else {
        return match additional {
            0 => ReceiverMiss::Unresolved,
            1 => ReceiverMiss::WrongReceiver(receiver_value.map(ReceiverRecovery::FunctionValue)),
            _ => ReceiverMiss::NoneApplicable,
        };
    };
    // kotlinc gathers the candidates of every scope, so a scope past the
    // nearest one's single extension may hold another.
    if additional == 0
        && nearest.iter().all(|other| declaration(other) == one)
        && extensions(&|candidate| counts(candidate) && declaration(candidate) != one).is_empty()
    {
        let recovery = nearest
            .first()
            .filter(|_| takes_values)
            .map(|name| ReceiverRecovery::Extension(Reached::refused(ctx, expr, name)));
        ReceiverMiss::WrongReceiver(recovery)
    } else {
        ReceiverMiss::NoneApplicable
    }
}

/// The failed receiver-function values named `name`, reduced by the
/// canonical `invoke` declaration. K2 keeps the last occurrence of a
/// declaration even if its function type arguments differ. Different arities
/// or suspension kinds name different declarations.
fn additional_function_values<'db>(
    ctx: &InferenceContext<'db>,
    site: &vlie_resolve::UseSite<'_, 'db>,
    expr: ExprId<'db>,
    name: &str,
) -> (usize, Option<Type<'db>>) {
    let properties = super::invoke::refused_receiver_function_properties(ctx, expr, name);
    let mut lexical_values = Vec::new();
    let mut outer_values = Vec::new();
    let mut visited: FxHashSet<_> = properties
        .iter()
        .map(|(name, _)| declaration(name))
        .collect();
    let infix = is_infix_call_expr(ctx, expr);
    // The resolver returns the first level whose declarations pass its
    // predicate. Exclude declarations already visited to read later levels.
    loop {
        let names = vlie_resolve::resolve_extension_in_written_scopes(
            ctx.db,
            site,
            name,
            &ctx.resolution_facts(),
            &|candidate| {
                if visited.contains(&declaration(candidate))
                    || is_local_function_declaration(ctx, candidate)
                    || (infix && is_lexical_function_value(ctx, candidate))
                {
                    return false;
                }
                let mut found = false;
                ctx.reads_if(|| {
                    found = receiver_function_value_type(ctx, expr, candidate).is_some();
                    false
                });
                found
            },
        );
        if names.is_empty() {
            break;
        }
        for candidate in names {
            visited.insert(declaration(&candidate));
            let mut value = None;
            ctx.reads_if(|| {
                value = receiver_function_value_type(ctx, expr, &candidate);
                false
            });
            if let Some(value) = value {
                if is_lexical_function_value(ctx, &candidate) {
                    lexical_values.push(value);
                } else {
                    outer_values.push(value);
                }
            }
        }
    }
    if !infix {
        lexical_values.extend(
            super::implicit_it::call_candidates(ctx, expr)
                .iter()
                .filter(|candidate| {
                    !matches!(candidate, super::implicit_it::CallCandidate::Declared(_))
                })
                .filter_map(|candidate| match candidate.value(ctx, expr) {
                    Some(InferTy::Resolved(ty)) if super::invoke::is_receiver_function(ctx, ty) => {
                        Some(ty)
                    }
                    _ => None,
                }),
        );
    }
    let mut invocations: Vec<((usize, bool), Type<'db>)> = Vec::new();
    for value in lexical_values
        .into_iter()
        .chain(properties.into_iter().map(|(_, ty)| ty))
        .chain(outer_values)
    {
        let TypeKind::Function {
            params, suspend, ..
        } = value.kind(ctx.db)
        else {
            continue;
        };
        let signature = (params.len(), *suspend);
        if let Some((_, previous)) = invocations.iter_mut().find(|(key, _)| *key == signature) {
            *previous = value;
        } else {
            invocations.push((signature, value));
        }
    }
    let recovery = match invocations.as_slice() {
        [(_, value)] => Some(*value),
        _ => None,
    };
    (invocations.len(), recovery)
}

fn receiver_function_value_type<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    match value_callee_type(ctx, expr, candidate)? {
        InferTy::Resolved(ty) if super::invoke::is_receiver_function(ctx, ty) => Some(ty),
        _ => None,
    }
}

/// `name` as the one declaration it names: lookup gives a member extension
/// as a member of its class or as an extension, by the way it reaches it.
fn declaration<'db>(name: &ResolvedName<'db>) -> ResolvedName<'db> {
    match *name {
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => ResolvedName::Member {
            owner,
            member_index,
        },
        _ => name.clone(),
    }
}

/// Whether the extension function `candidate` has a type parameter of its
/// own for its receiver type, as `T.rangeTo` does.
fn extends_its_type_parameter<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    is_extension_function(ctx, candidate)
        && super::candidate::Candidate::of(ctx, candidate, super::candidate::Site::Declared)
            .and_then(|function| function.extended)
            .is_some_and(|receiver| matches!(receiver.kind(ctx.db), TypeKind::TypeParam { .. }))
}

/// The modifiers of the top-level source function or property `name` names,
/// none for any other declaration.
fn source_modifiers<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> vlie_def::Modifiers {
    let (file, index) = match *name {
        ResolvedName::TopLevelFn { file, item_index } => (file, item_index),
        // A source file's facade numbers its members as the file's items.
        ResolvedName::Member {
            owner,
            member_index,
        } if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => match owner.origin(ctx.db) {
            DeclOrigin::Source(file) => (file, member_index),
            _ => return vlie_def::Modifiers::default(),
        },
        _ => return vlie_def::Modifiers::default(),
    };
    let item = ctx
        .db
        .lookup_file(file)
        .and_then(|source| ctx.declarations(source).items.get(index as usize));
    match item {
        Some(vlie_def::Item::Function(function)) => function.modifiers,
        Some(vlie_def::Item::Property(property)) => property.modifiers,
        _ => vlie_def::Modifiers::default(),
    }
}

/// Whether every member of `receiver` is known: a source or a library
/// declares its class and each of its supertypes, as a class type. A
/// Kotlin intersection is known when each component is known. An
/// unresolved receiver, or one whose class no library on the classpath
/// declares, has members nobody can list, so a call through it that finds
/// none can't tell what it misses.
pub(super) fn members_are_known<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> bool {
    match receiver.kind(ctx.db) {
        TypeKind::Intersection(parts) if ctx.fim().language.is_kotlin() => {
            !parts.is_empty() && parts.iter().all(|part| members_are_known(ctx, *part))
        }
        TypeKind::Applied { .. } => {
            !receiver.has_error(ctx.db)
                && super::resolve::every_class_is_declared(ctx, receiver)
                && super::resolve::supertypes_fully_resolved(ctx, receiver)
        }
        _ => false,
    }
}

/// The extensions named `name` a Kotlin call through a receiver of type
/// `receiver` would invoke at `expr` but for their visibility from here, as
/// another file's private extension: the call still resolves to them, and
/// reports the access, as kotlinc's `INVISIBLE_REFERENCE` does. None for a
/// receiver whose members aren't all known, which may have a member of the
/// name that the call reaches.
pub(super) fn hidden_extensions_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    if !members_are_known(ctx, receiver) {
        return smallvec::SmallVec::new();
    }
    let scopes = &ctx.bwsm.scopes;
    vlie_resolve::resolve_extension_in_body_any(
        ctx.db,
        &vlie_resolve::UseSite {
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
        &ctx.resolution_facts(),
        &|candidate| {
            is_extension_function(ctx, candidate)
                && Reached::find(ctx, expr, candidate, &|candidate| {
                    takes_receiver(ctx, candidate, Some(receiver))
                })
                .is_some()
        },
    )
}

/// Whether a Kotlin call through a receiver of type `actual`, or a call
/// without one, can invoke `candidate`: an extension takes a receiver of its
/// own receiver type and nothing else takes any. An extension on its own type
/// parameter takes what meets the parameter's bounds. Per the Kotlin Language
/// Specification ("Type system -> Type parameters / Upper bounds" and
/// "Overload resolution -> Call with an explicit receiver"), a type-parameter
/// or intersection receiver is checked against its resolved upper-bound
/// classes and receiver type arguments; function types expose their
/// parameterized function classes. Unknown, bottom, or unresolved-bound
/// receivers fit every extension for recovery.
///
/// A call without a receiver can invoke every source candidate, as an
/// implicit receiver may supply an extension's.
pub(super) fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Reached<'db>,
    actual: Option<Type<'db>>,
) -> bool {
    let formal = match extension_receiver(ctx, candidate) {
        ExtensionReceiver::NotAFunction => return true,
        ExtensionReceiver::Library(formal) => match (formal, actual) {
            (None, _) => return actual.is_none(),
            (Some(_), None) => return false,
            (Some(formal), Some(_)) => formal,
        },
        ExtensionReceiver::Source(formal) => match (formal, actual) {
            (_, None) => return true,
            (None, Some(_)) => return false,
            (Some(formal), Some(_)) => formal,
        },
    };
    let Some(actual) = actual else {
        return true;
    };
    if formal.is_empty() {
        return takes_receiver_arguments(ctx, candidate, actual);
    }
    let super::receiver_bounds::ReceiverBounds::Classes(classes) =
        super::receiver_bounds::receiver_bound_classes(ctx, actual)
    else {
        return true;
    };
    let all_top = formal.iter().all(|&formal| {
        formal.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
            || formal.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
    });
    if !all_top {
        let platform = ctx.view.target_platform(ctx.db);
        type ClassBoundEntry<'db> = (Type<'db>, TypeId<'db>, Option<Arc<[Type<'db>]>>);
        let mut class_entries: smallvec::SmallVec<[ClassBoundEntry<'db>; 1]> = classes
            .iter()
            .filter_map(|&class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some((class, *base, None)),
                _ => None,
            })
            .collect();
        let class_matches = formal.iter().all(|&formal| {
            let same = |other| vlie_def::same_mapped_type(ctx.db, platform, formal, other);
            formal.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
                || formal.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
                || class_entries.iter().any(|(_, base, _)| same(*base))
                || class_entries.iter_mut().any(|(class, _, supertypes)| {
                    let supers = supertypes.get_or_insert_with(|| {
                        crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, *class)
                    });
                    supers.iter().any(|ty| {
                        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if same(*base))
                    })
                })
        });
        if !class_matches {
            return false;
        }
    }
    classes.is_empty()
        || classes
            .iter()
            .any(|&class| takes_receiver_arguments(ctx, candidate, class))
}

/// Whether the extension `candidate`, whose receiver has the class of the
/// type `actual`, takes its type arguments too: `Iterable<Int>.sum()` has no
/// receiver in a `List<Double>`. An inner class also takes the arguments of
/// its enclosing instance. A type argument that isn't known yet fits.
fn takes_receiver_arguments<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Reached<'db>,
    actual: Type<'db>,
) -> bool {
    let in_builder = actual.has_infer_var(ctx.db) && !super::flow::is_java(ctx);
    if actual.has_error(ctx.db) || (actual.has_solver_state(ctx.db) && !in_builder) {
        return true;
    }
    let Some(extension) =
        super::candidate::Candidate::extension_function(ctx, candidate, candidate.site(ctx))
    else {
        return true;
    };
    let Some(formal) = extension.params.first() else {
        return true;
    };
    let needs_arguments = match formal.kind(ctx.db) {
        TypeKind::Applied { args, outer, .. } => !args.is_empty() || outer.is_some(),
        TypeKind::Alias { .. } | TypeKind::Function { .. } => true,
        _ => false,
    };
    if !needs_arguments || formal.has_error(ctx.db) {
        return true;
    }
    if in_builder {
        return builder_receiver_fits(ctx, &extension, *formal, actual);
    }
    // The call itself reports a receiver that can be null.
    let actual = Type::new(ctx.db, actual.kind(ctx.db).clone(), Nullability::NotNull);
    super::delegate::receiver_solution(ctx, &extension, actual).is_some()
}

/// The receiver type a candidate callee declares: `None` for a function that
/// is no extension, and for an extension the classes its receiver has to be:
/// the one it names or those that bound the type parameter it names, and none
/// when that has no class.
enum ExtensionReceiver<'db> {
    /// A function supplied by a library or builtin declaration.
    Library(Option<ReceiverClasses<'db>>),
    /// A function or method a source file declares.
    Source(Option<ReceiverClasses<'db>>),
    /// A value, or a declaration no source or class file gives.
    NotAFunction,
}

type ReceiverClasses<'db> = smallvec::SmallVec<[TypeId<'db>; 1]>;

/// The classes a receiver of the type `receiver` has to be, `params` the names
/// and bounds of the type parameters it is written among, and
/// `enclosing_class_path` the lexical class path of a member extension's
/// declaring class (empty for top-level or already-qualified library
/// declarations).
fn receiver_classes<'db>(
    ctx: &InferenceContext<'db>,
    imports: &vlie_resolve::FileImportMap<'db>,
    receiver: &vlie_def::TypeRef,
    params: &[(&str, &[vlie_def::TypeRef])],
    enclosing_class_path: &[smol_str::SmolStr],
) -> ReceiverClasses<'db> {
    let parameter = |ty: &vlie_def::TypeRef| {
        let name = match ty.unannotated() {
            vlie_def::TypeRef::Named {
                qualifier, name, ..
            } if qualifier.is_empty() => name,
            vlie_def::TypeRef::TypeVariable { name, .. } => name,
            _ => return None,
        };
        let (_, bounds) = params.iter().find(|(param, _)| *param == name.as_str())?;
        Some(*bounds)
    };
    let class = |ty: &vlie_def::TypeRef| {
        if enclosing_class_path.is_empty() {
            vlie_resolve::resolve_type_ref_to_id(ctx.db, imports, ty)
        } else {
            vlie_resolve::resolve_type_ref_to_id_in_class_scope(
                ctx.db,
                imports,
                ty,
                enclosing_class_path,
            )
        }
    };
    match parameter(receiver) {
        Some(bounds) => bounds
            .iter()
            .flat_map(|bound| match bound {
                vlie_def::TypeRef::Intersection(parts) => parts,
                bound => std::slice::from_ref(bound),
            })
            .filter(|bound| parameter(bound).is_none())
            .filter_map(class)
            // Every type meets the top type a class file writes for a
            // parameter with no bound.
            .filter(|class| !class.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject))
            .collect(),
        None => class(receiver).into_iter().collect(),
    }
}

fn extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> ExtensionReceiver<'db> {
    use vlie_def::{Item, MemberDeclKind, MemberItem};
    let source = |file: vlie_common::FileId,
                  function: &vlie_def::FunctionItem,
                  enclosing_owner: Option<TypeId<'db>>| {
        let receiver = function.receiver_type.as_ref().map(|receiver| {
            let Some(source) = ctx.db.lookup_file(file) else {
                return ReceiverClasses::new();
            };
            let imports = vlie_resolve::file_import_map(ctx.db, source);
            let class_tps =
                enclosing_owner.map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o));
            let mut params: Vec<(&str, &[vlie_def::TypeRef])> = function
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
    let top_level = |file: vlie_common::FileId, item_index: u32| {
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
    let library = |receiver: vlie_def::TypeRef| {
        let params = super::overload::method_type_params(ctx, candidate)
            .map(|(owner, _)| vlie_hir::class_type_params(ctx.db, ctx.view, owner));
        let params: Vec<_> = params
            .iter()
            .flat_map(|params| params.iter())
            .map(|p| (p.name.as_str(), &*p.bounds))
            .collect();
        receiver_classes(ctx, ctx.fim(), &receiver, &params, &[])
    };
    let receiver = decl.kotlin_receiver_type(member_index);
    if facade || receiver.is_some() {
        if super::resolve::member_is_value(ctx, owner, member_index) {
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
                let class = vlie_def::class_item_for_fqn(ctx.declarations(sf), &owner.fqn(ctx.db))?;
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
                    Some(vlie_def::MemberDeclKind::Method { .. })
                ) =>
                {
                    ExtensionReceiver::Library(None)
                }
                _ => ExtensionReceiver::NotAFunction,
            }
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            match vlie_hir::local_or_anon_member_method(ctx.db, owner, member_index) {
                Some(function) => source(file, &function, Some(owner)),
                None => ExtensionReceiver::NotAFunction,
            }
        }
        _ => ExtensionReceiver::NotAFunction,
    }
}

/// What a bare use of `name` at `expr_id` reports when it is an extension
/// function no implicit receiver there fits, a call and a read alike.
/// `None` for any other declaration.
pub(super) fn unfit_extension<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<vlie_common::DiagnosticKind> {
    if !is_extension_function(ctx, name)
        || super::bare_call::implicit_receiver_of(ctx, expr_id, name).is_some()
    {
        return None;
    }
    Some(
        if super::receivers::implicit_receivers(ctx, expr_id).is_empty() {
            vlie_common::DiagnosticKind::KUnresolvedReference
        } else {
            vlie_common::DiagnosticKind::KUnresolvedReferenceWrongReceiver
        },
    )
}

/// Whether `name` is an extension function.
pub(super) fn is_extension_function<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    use vlie_def::{Item, MemberItem};
    let top_level = |file: vlie_common::FileId, item_index: u32| {
        matches!(
            ctx.db
                .lookup_file(file)
                .and_then(|sf| ctx.declarations(sf).items.get(item_index as usize)),
            Some(Item::Function(function)) if function.receiver_type.is_some()
        )
    };
    let (owner, member_index) = match *name {
        ResolvedName::TopLevelFn { file, item_index } => return top_level(file, item_index),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (owner, member_index),
        _ => return false,
    };
    let decl = ctx.type_decl(owner);
    if decl.is_kotlin_file_facade(ctx.db)
        && let DeclOrigin::Source(file) = owner.origin(ctx.db)
    {
        return top_level(file, member_index);
    }
    if decl.kotlin_receiver_type(member_index).is_some() {
        return !super::resolve::member_is_value(ctx, owner, member_index);
    }
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| {
                let class =
                    vlie_def::class_item_for_fqn(ctx.declarations(sf), &owner.fqn(ctx.db))?;
                class.members.get(member_index as usize)
            })
            .is_some_and(|member| {
                matches!(member, MemberItem::Method(function) if function.receiver_type.is_some())
            }),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            vlie_hir::local_or_anon_member_method(ctx.db, owner, member_index)
                .is_some_and(|function| function.receiver_type.is_some())
        }
        _ => false,
    }
}

/// The receiver type the extension `name` declares, with the import map of
/// its file when a source file declares it; a class file's is read by the
/// use site's.
pub(super) fn declared_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(
    vlie_def::TypeRef,
    Option<std::sync::Arc<vlie_resolve::FileImportMap<'db>>>,
)> {
    // A source extension, top-level or a member one, reads its receiver in
    // its own file's scope.
    if let Some((file, function)) = super::extension::source_function(ctx, name) {
        let imports = vlie_resolve::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
        return Some((function.receiver_type.clone()?, Some(imports)));
    }
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } =
        owner.origin(ctx.db)
        && let Some(function) = vlie_hir::local_or_anon_member_method(ctx.db, owner, member_index)
    {
        let imports = vlie_resolve::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
        return Some((function.receiver_type?, Some(imports)));
    }
    Some((
        ctx.type_decl(owner).kotlin_receiver_type(member_index)?,
        None,
    ))
}

/// The receiver type the extension `candidate` declares, in its own type
/// parameters, with the type of the receiver the call `expr_id` gives it:
/// a constraint of the early lambda signature and of the final invocation
/// alike.
pub(super) fn extension_constraint<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &super::candidate::Candidate<'db>,
    expr_id: ExprId<'db>,
) -> Option<(Type<'db>, Type<'db>)> {
    candidate.type_params.as_ref()?;
    let (formal, actual) = extension_receiver_types(ctx, candidate, expr_id)?;
    Some((
        formal,
        capture_extension_receiver(ctx, expr_id, formal, actual),
    ))
}

/// Capture the receiver at the same site regardless of how many invocation
/// arguments have been attributed. The receiver is not a value argument.
pub(in crate::walk) fn capture_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
) -> Type<'db> {
    if formal == actual {
        return actual;
    }
    super::resolve::capture_kotlin_type(
        ctx,
        actual,
        vlie_types::CaptureSite::ExtensionReceiver(expr.into_raw().into_u32()),
    )
}

/// The receiver type the extension `candidate` declares, with the type of
/// the receiver the call `expr_id` gives it.
fn extension_receiver_types<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &super::candidate::Candidate<'db>,
    expr_id: ExprId<'db>,
) -> Option<(Type<'db>, Type<'db>)> {
    // An operator or a value's `invoke` is a call the source writes as no
    // call on a receiver.
    let id = match ctx.bwsm.body.exprs[expr_id] {
        Expr::Call { receiver, .. } => receiver,
        _ if candidate.called_on.is_some() => None,
        _ => return None,
    };
    let formal = candidate.extended?;
    let actual = match (candidate.called_on, id) {
        (Some(actual), _) => actual,
        (None, Some(id)) => match ctx.access_receiver_ty(expr_id, id) {
            InferTy::Var(_) => return None,
            actual => super::overload::arg_type(ctx, &actual),
        },
        (None, None) => super::bare_call::implicit_receiver_of(ctx, expr_id, &candidate.name)?,
    };
    Some((formal, actual))
}

/// The class `name` of the package `receiver` spells, for a Kotlin call
/// `a.b.C()`. `None` when the first name of `receiver` means a value or a type
/// here, which hides a package.
pub(super) fn package_qualified_class<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let segments = package_segments(ctx, receiver)?;
    let package = segments.join(".");
    // Only a package that exists can be hidden, so most calls through a
    // value resolve no name here.
    if !vlie_def::package_exists(ctx.db, ctx.fim().language, &package) {
        return None;
    }
    let head = segments.first()?;
    if super::resolve::names_a_value_or_type(ctx, expr_id, head) {
        return None;
    }
    let tid = vlie_resolve::package_callable_class(ctx.db, ctx.file, &package, name)?;
    Some(vlie_def::canonical_in_view(ctx.db, ctx.view, tid))
}

/// The segments of the dotted name `receiver` spells, `a.b`, if it is one.
fn package_segments<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    receiver: ExprId<'db>,
) -> Option<Vec<&'a str>> {
    let mut segments: Vec<&str> = Vec::new();
    let mut at = receiver;
    loop {
        match &ctx.bwsm.body.exprs[at] {
            Expr::Path(path) => {
                segments.extend(path.segments.iter().rev().map(smol_str::SmolStr::as_str));
                break;
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                at = *receiver;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments)
}

/// The source and classpath top-level functions named `method_name` in the
/// package `receiver` spells, for a Kotlin call `a.b.f()`. Empty when the first
/// name of `receiver` means a value or a type here, which hides a package.
pub(super) fn package_qualified_functions<'db>(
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
    if !vlie_def::package_exists(ctx.db, ctx.fim().language, &package) {
        return smallvec::SmallVec::new();
    }
    let source = vlie_def::source_package_members(ctx.db, ctx.file, &package, method_name)
        .into_iter()
        .filter(|f| {
            f.is_function
                && !f.is_extension
                && (f.visibility != vlie_def::Visibility::Private
                    || vlie_salsa::same_declaring_file(ctx.db, f.file, ctx.file))
        })
        .map(|f| ResolvedName::TopLevelFn {
            file: f.file,
            item_index: f.item_index,
        });
    // A package cannot supply an extension receiver. Use the Kotlin
    // declaration of each facade member to exclude properties and extensions.
    let binary = vlie_def::classpath_package_members(ctx.db, ctx.view, &package, method_name)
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
        .filter(|name| vlie_resolve::is_kotlin_callable_available(ctx.db, name, ctx.file))
        .collect();
    if !functions.is_empty() && super::resolve::names_a_value_or_type(ctx, expr_id, head) {
        return smallvec::SmallVec::new();
    }
    functions
}

/// Select a Kotlin member call among all the class components of its receiver.
/// The winning class is the site through which the selected declaration is
/// reached, and carries the type arguments used in that selection.
pub(super) fn kotlin_call_on_classes<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    classes: impl IntoIterator<Item = Type<'db>>,
    fallback: super::kotlin_call::ArityFallback,
) -> Option<(Type<'db>, InferTy<'db>)> {
    let lookups: Vec<_> = classes
        .into_iter()
        .filter_map(|class| SelectionLookup::at_site(ctx, call, class))
        .collect();
    let (selected, result) = super::kotlin_call::type_receiver_call_among(ctx, &lookups, fallback)?;
    Some((lookups.get(selected)?.site, result))
}

fn infer_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    type_args: &[vlie_def::TypeRef],
) -> InferTy<'db> {
    // Java constructor-delegation call: bare `this(...)`/`super(...)` inside
    // a constructor body, lowered (see `lower_call_expr`) with `receiver:
    // None` and `method_name` literally `"this"`/`"super"`. Resolve and
    // diagnose against the current class's or explicit superclass's
    // constructors (JLS 15.12 via 8.8.7.1) and return `void`.
    if receiver.is_none()
        && (method_name == "this" || method_name == "super")
        && matches!(ctx.fim().language, vlie_common::Language::Java)
    {
        // JLS 15.12 via 8.8.7.1: the delegated constructor is chosen among
        // the class's or its superclass's constructors like any invocation.
        let own = super::resolve::enclosing_class_type_with_identity_args(ctx);
        let target = if method_name == "this" {
            Some(own)
        } else if is_enum(ctx, own) {
            // An enum constructor may not call `super(...)` at all
            // (J24005), and javac reports that alone, never a mismatch with
            // `Enum`'s own constructor.
            None
        } else {
            // javac's `Attr.visitApply` prefixes a `super(...)` call into
            // `java.lang.Enum` with the implicit `String` and `int` that
            // `Enum`'s one constructor takes, so `super()` in a class that
            // extends `Enum` (J14021) selects it.
            explicit_superclass_type(ctx, own).filter(|target| {
                !is_anonymous_class(ctx, *target)
                    && !(args.is_empty()
                        && matches!(target.kind(ctx.db), TypeKind::Applied { base, .. }
                        if vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Enum")
                            == Some(*base)))
            })
        };
        if let Some(target) = target {
            let arg_tys: Vec<InferTy<'db>> = args
                .iter()
                .map(|a| super::integer_literal::given_type(ctx, *a))
                .collect();
            diagnose_constructor_call(ctx, expr_id, target, args, &arg_tys, false, false);
        }
        return InferTy::Resolved(ctx.unit_type());
    }

    // A constructor run on the instance under construction creates none.
    if let Some(class) = delegated_class_type(ctx, expr_id) {
        check_supertype_constructor(ctx, expr_id, class, args);
        return InferTy::Resolved(class);
    }

    // `a.b.f()` through a package name has no receiver: the package names
    // the candidates.
    let package_functions = receiver
        .filter(|_| !super::flow::is_java(ctx))
        .map(|r| package_qualified_functions(ctx, expr_id, r, method_name))
        .unwrap_or_default();
    // The package such a call names, which its class is looked up in too.
    let package = receiver
        .filter(|_| !package_functions.is_empty())
        .and_then(|r| super::resolve::qualifier_prefix_package(ctx, r));
    let receiver = receiver.filter(|_| package_functions.is_empty());
    let receiver_ty = receiver.map(|r| ctx.access_receiver_ty(expr_id, r));
    // Check synthesized convention calls for ambiguity. Nullability is
    // diagnosed only after lookup has considered applicable extensions.
    if let (Some(r), Some(rt)) = (receiver, receiver_ty.as_ref()) {
        if is_synthetic_iterator_call(ctx, expr_id, method_name, args) {
            // K06015: the for-loop's `iterator`/`hasNext`/`next` convention
            // facet. Resolve all three together at the iterable so each
            // ambiguity has one source location.
            if ctx.fim().language.is_kotlin() {
                super::convention::check_for_loop_convention_ambiguity(ctx, r, rt);
            }
        }
        // K06015: the destructuring-declaration `componentN` facet, checked
        // independently per position (every `componentN()` names a distinct
        // convention function), alongside whichever nullable-receiver branch
        // above matched (or didn't — an ordinary, non-nullable receiver still
        // needs its `componentN` ambiguity checked).
        if is_synthetic_componentn_call(ctx, expr_id, method_name, args) {
            super::convention::check_componentn_convention_ambiguity(ctx, r, rt, method_name);
        }
    }
    let arg_tys = argument_types(ctx, args);

    // A literal in receiver position has no expected type, so a Kotlin call
    // selects among the members of the class it is by default.
    let receiver_ty = match receiver_ty {
        Some(ref receiver)
            if !super::flow::is_java(ctx) && !matches!(receiver, InferTy::Var(_)) =>
        {
            Some(InferTy::Resolved(super::overload::arg_type(ctx, receiver)))
        }
        other => other,
    };
    if let Some(InferTy::Resolved(resource)) = &receiver_ty
        && report_resource_not_auto_closeable(ctx, expr_id, *resource)
    {
        return ctx.error_ty();
    }

    // J08003: a method selected on a primitive receiver has no member table to
    // consult (a primitive is never boxed implicitly for member access). Flag it
    // and poison the call so sibling typing continues, rather than falling through
    // to scope resolution and reporting a misleading "unresolved method".
    if super::flow::is_java(ctx)
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
        && let TypeKind::Primitive(_) = recv_t.kind(ctx.db)
    {
        let label = ctx.type_printer().display_type(*recv_t);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::CannotDereference,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new(&label)],
            ));
        return ctx.error_ty();
    }

    // J07019: `K.super.m()` whose method another direct supertype overrides.
    if let Some(r) = receiver
        && matches!(
            ctx.bwsm.body.exprs[r],
            vlie_hir::Expr::Super {
                qualifier: Some(_),
                ..
            }
        )
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
    {
        let recv_t = *recv_t;
        super::resolve::report_overridden_default_super_call(
            ctx,
            expr_id,
            recv_t,
            method_name,
            args.len(),
        );
    }

    // JLS §10.7: an array type's members include a `clone()` that is
    // *covariantly* overridden to return the array type itself, not
    // `Object.clone()`'s `Object`. An array has no `Applied` owner to look a
    // member up on (the same reason `.length` is special-cased in
    // `resolve.rs`), so without this the call fell through to scope
    // resolution and typed as `Object` — jackson-databind's
    // `JavaType[] newTypes = _types.clone();` then reported J08001.
    //
    // Corpus-verified only: the JDK-free unit harness has no array `clone()`
    // member to resolve against either way, so it cannot tell the two
    // behaviors apart.
    if let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && method_name == "clone"
        && args.is_empty()
        && crate::kotlin_view::array_element(ctx.db, ctx.view, *recv_type).is_some()
    {
        return InferTy::Resolved(*recv_type);
    }

    // A processor plugin's extension classes that suppress the receiver's
    // own methods, Lombok's `@ExtensionMethod` by default, win over them
    // when one applies (ADR-0688, REQ-1499).
    if super::flow::is_java(ctx)
        && let Some(recv) = receiver
        && !ctx.in_progress.is_type_name(recv)
        && matches!(&receiver_ty, Some(InferTy::Resolved(t))
            if !matches!(t.kind(ctx.db), TypeKind::Error))
        && let Some(result) = super::processor_facts::extension_call(
            ctx,
            expr_id,
            recv,
            method_name,
            args,
            type_args,
            super::processor_facts::ExtensionPass::BeforeBase,
        )
    {
        return result;
    }

    let site = CallSite {
        receiver,
        receiver_ty,
        package_functions,
        package,
    };
    let search = |ctx: &mut InferenceContext<'db>, arg_tys: &[InferTy<'db>], pass| {
        let call = ReceiverCall {
            expr_id,
            method_name,
            args,
            arg_tys,
            type_args,
            pass,
        };
        infer_call_at(ctx, &call, site.clone())
    };
    // A candidate that needs an unstable smart cast doesn't end the search of
    // the scope tower while one further out needs none (SPC-0550).
    let found = match super::unstable_smartcast::searches(ctx, args, &arg_tys) {
        Some([declared, narrowed]) => search(ctx, &declared, Pass::Declared).or_else(|| {
            ctx.in_progress.refused_call_candidates.remove(&expr_id);
            search(ctx, &narrowed, Pass::Final)
        }),
        None => search(ctx, &arg_tys, Pass::Final),
    };
    found.unwrap_or_else(|| ctx.error_ty())
}

/// What a call is written on.
#[derive(Clone)]
struct CallSite<'db> {
    receiver: Option<ExprId<'db>>,
    /// The type of `receiver`.
    receiver_ty: Option<InferTy<'db>>,
    /// The functions that a Kotlin call through a package's name chooses
    /// among. Such a call has no receiver.
    package_functions: smallvec::SmallVec<[ResolvedName<'db>; 1]>,
    /// The package it names.
    package: Option<String>,
}

/// The type of `call` as the call of what its name means at `site`: the
/// receiver's members first, then what the scopes around the call declare.
/// `None` when [`Pass::Declared`] finds nothing that takes the arguments.
fn infer_call_at<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: CallSite<'db>,
) -> Option<InferTy<'db>> {
    let ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys,
        type_args,
        pass,
    } = *call;
    let CallSite {
        receiver,
        receiver_ty,
        package_functions,
        package,
    } = site;
    // When the receiver type is known (Applied → TypeId), try member lookup in the
    // receiver's class first — more precise than scope-based resolution. Pass the
    // receiver's actual type args for class-level type parameter substitution.
    // A Kotlin member of the name whose arity the call can't meet doesn't
    // end the search: an extension found in scope is a candidate on the same
    // receiver, which kotlinc takes when no member applies, as pmd's
    // `XPathRule(...).apply { }` takes the scope function `apply` over the
    // rule's own `apply(Node, RuleContext)`. That member stays the
    // best-effort answer below, when no extension of the name is in scope.
    let kotlin_caller = !super::flow::is_java(ctx);
    // `a.b.C(x)` through a package name constructs the class `a.b.C`.
    if package_functions.is_empty()
        && kotlin_caller
        && let Some(tid) =
            receiver.and_then(|r| package_qualified_class(ctx, expr_id, r, method_name))
    {
        return type_class_call(ctx, call, tid);
    }
    // `a.b.missing()` through an existing package qualifier whose head is not
    // shadowed by a value or type: `receiver_ty` is `Error` only because a
    // package has no value type, so report `K06004` rather than swallowing the
    // unresolved package-qualified call.
    if package_functions.is_empty()
        && kotlin_caller
        && let Some(r) = receiver
        && matches!(
            receiver_ty.as_ref(),
            Some(InferTy::Resolved(t)) if matches!(t.kind(ctx.db), TypeKind::Error)
        )
        && let Some(pkg) = super::resolve::qualifier_prefix_package(ctx, r)
        && let Some(head) = pkg.split('.').next()
        && !super::resolve::names_a_value_or_type(ctx, expr_id, head)
        && vlie_def::package_exists(ctx.db, ctx.fim().language, &pkg)
        && vlie_def::source_package_members(ctx.db, ctx.file, &pkg, method_name).is_empty()
        && vlie_def::classpath_package_members(ctx.db, ctx.view, &pkg, method_name)
            .next()
            .is_none()
    {
        let range = ctx.expr_diagnostic_range(expr_id);
        if !range.is_empty() {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KUnresolvedReference,
                    range,
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        return Some(ctx.error_ty());
    }
    // A Kotlin function type `(P...) -> R` or `T.(P...) -> R` declares its own
    // built-in `invoke` member before any extension `invoke` in scope; check
    // actual argument applicability so an incompatible call falls back to an
    // applicable extension `invoke`.
    // On a nullable Kotlin receiver outside a safe call (`?.`), ordinary
    // member functions and member properties require a non-null dispatch
    // receiver and are not applicable: Kotlin selects any applicable
    // nullable-receiver extension first, falling back to unsafe member
    // recovery (with K12004/K12008) only when none applies.
    let unsafe_nullable_receiver = kotlin_caller
        && !ctx.safe_call_inner.contains_key(&expr_id)
        && matches!(
            &receiver_ty,
            Some(InferTy::Resolved(t))
                if t.nullability(ctx.db) == Nullability::Nullable
                    && !matches!(t.kind(ctx.db), TypeKind::Never | TypeKind::Error)
        );
    let mut builtin_invoke_fallback: Option<(super::kotlin_call::KotlinSelection<'db>, Type<'db>)> =
        None;
    if kotlin_caller
        && method_name == ConventionName::Invoke.as_str()
        && let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && let TypeKind::Function { ret, .. } = recv_type.kind(ctx.db)
    {
        let invoke_candidates = super::invoke::function_invocations(ctx, expr_id, *recv_type);
        let invoke_selection = super::kotlin_call::KotlinSelection::of_candidates(
            ctx,
            invoke_candidates,
            expr_id,
            arg_tys,
            args,
            &[],
        );
        if !unsafe_nullable_receiver && let Some(invoke) = invoke_selection.applicable_candidate() {
            return Some(type_value_call(ctx, call, invoke));
        }
        builtin_invoke_fallback = Some((invoke_selection, *ret));
    }
    // `Outer.Nested(x)` creates a nested class, which the class's own scope
    // declares, so its constructors come before the companion's functions. An
    // inner class needs an instance of the outer one.
    let nested = match (receiver, &receiver_ty) {
        (Some(outer), Some(InferTy::Resolved(ty))) if kotlin_caller => {
            nested_class_of_name(ctx, outer, *ty, method_name)
        }
        _ => None,
    };
    let constructed = nested.filter(|nested| {
        matches!(
            ctx.type_decl(*nested).kind(ctx.db),
            vlie_def::DeclKind::Class | vlie_def::DeclKind::ValueClass
        )
    });

    // A class's name reaches the class's static members and nested classes,
    // and then stands for its companion object, which is the receiver of the
    // rest of the call (REQ-9948). `static_scope` is the class a call that the
    // companion doesn't take is diagnosed against.
    let mut receiver_ty = receiver_ty;
    let mut static_scope = None;
    if let Some(InferTy::Resolved(class_ty)) = receiver_ty
        && kotlin_caller
        && let Some(class) = super::receivers::call_class_qualifier(ctx, expr_id, class_ty)
    {
        if let Some(result) =
            SelectionLookup::at_class_name(ctx, call, class_ty).and_then(|lookup| {
                super::kotlin_call::type_receiver_call(
                    ctx,
                    &lookup,
                    super::kotlin_call::ArityFallback::Refused,
                )
            })
        {
            return Some(finish_receiver_call(ctx, call, class_ty, result));
        }
        if has_static_property(ctx, class_ty, method_name)
            && let Some(result) =
                super::invoke::member_property_call(ctx, call, class_ty, CalledOn::Written)
        {
            return Some(result);
        }
        if let Some(nested) = constructed
            && let Some(result) = type_class_call(ctx, call, nested)
        {
            return Some(result);
        }
        match super::receivers::companion_value(ctx, class) {
            Some(companion) => {
                if pass == Pass::Final
                    && let Some(written) = receiver
                    && let TypeKind::Applied { base: comp_tid, .. } = *companion.kind(ctx.db)
                    && super::resolve::inaccessible_type_visibility(ctx, comp_tid).is_some()
                {
                    let range = ctx.selected_name_range(written);
                    super::resolve::report_inaccessible_type(ctx, comp_tid, range);
                }
                receiver_ty = Some(InferTy::Resolved(companion));
                static_scope = Some(class_ty);
            }
            // Without one, the name reaches no value, so no extension takes it
            // either; an object nested in the class still takes the arguments.
            None => {
                return match nested {
                    Some(nested) => type_class_call(ctx, call, nested),
                    None if pass == Pass::Declared => None,
                    None => Some(class_name_miss(ctx, call, class_ty)),
                };
            }
        }
    }

    if !unsafe_nullable_receiver
        && let Some(recv) = &receiver_ty
        && let InferTy::Resolved(recv_type) = recv
        && let Some((site, result)) = if kotlin_caller {
            let classes = super::receivers::member_classes(ctx, *recv_type);
            kotlin_call_on_classes(
                ctx,
                call,
                classes,
                super::kotlin_call::ArityFallback::Refused,
            )
        } else {
            lookup_receiver_method(ctx, call, *recv_type).map(|result| (*recv_type, result))
        }
    {
        maybe_emit_platform_coercion(ctx, expr_id, recv);
        return Some(finish_receiver_call(ctx, call, site, result));
    }

    // A property of the receiver whose value takes the arguments comes after
    // the member functions and before every extension.
    if kotlin_caller
        && !unsafe_nullable_receiver
        && let Some(InferTy::Resolved(recv_type)) = receiver_ty
        && let Some(result) =
            super::invoke::member_property_call(ctx, call, recv_type, CalledOn::Written)
    {
        return Some(result);
    }

    // The companion's nested classes are none the class's name reaches.
    if static_scope.is_none()
        && let Some(nested) = constructed
        && let Some(result) = type_class_call(ctx, call, nested)
    {
        return Some(result);
    }

    // `Outer.Object(x)` calls the `invoke` of an object nested in the class.
    if constructed.is_none()
        && let Some(nested) = nested
        && let Some(result) = type_class_call(ctx, call, nested)
    {
        return Some(result);
    }

    // In Java an intersection, a type variable and a captured variable
    // expose the members of their bounds (JLS 4.4, 4.9, 5.1.10). Kotlin
    // already selected among these through its common receiver projection.
    if !kotlin_caller && let Some(InferTy::Resolved(recv_type)) = &receiver_ty {
        let classes = match recv_type.kind(ctx.db) {
            TypeKind::Intersection(parts) => parts
                .iter()
                .copied()
                .filter(|part| matches!(part.kind(ctx.db), TypeKind::Applied { .. }))
                .collect(),
            TypeKind::TypeParam { owner, index } => type_param_member_bounds(ctx, *owner, *index),
            TypeKind::Captured { upper, .. } => {
                let upper = recv_type.captured_upper(ctx.db).unwrap_or(*upper);
                captured_bound_classes(ctx, upper)
            }
            _ => Vec::new(),
        };
        if !classes.is_empty() {
            // javac selects in the capture of the bound (`Attr.visitSelect`),
            // identified by the receiver expression as its own capture is.
            let classes: Vec<_> = match receiver {
                Some(receiver) => classes
                    .into_iter()
                    .map(|class| super::capture_at_expression(ctx, receiver, class))
                    .collect(),
                None => classes,
            };
            if let Some((site, result)) =
                super::java_call::type_selection_among(ctx, call, &classes)
            {
                return Some(finish_receiver_call(ctx, call, site, result));
            }
        }
    }

    // Every array, type variable, captured variable and intersection has
    // `Object`'s members (JLS 4.3.2, 4.4, 10.7): a receiver none of the arms
    // above answered for asks them last, so a Java call with a receiver
    // never needs the enclosing scope to find `getClass()` or `equals`.
    if super::flow::is_java(ctx)
        && let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && matches!(
            recv_type.kind(ctx.db),
            TypeKind::Array(_)
                | TypeKind::TypeParam { .. }
                | TypeKind::Captured { .. }
                | TypeKind::Intersection(_)
        )
        && let Some(object) =
            vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Object")
    {
        let site =
            crate::supertypes::erased_class_type(ctx.db, ctx.view, object, Nullability::NotNull);
        if let Some(result) = lookup_receiver_method(ctx, call, site) {
            return Some(finish_receiver_call(ctx, call, site, result));
        }
    }

    // A lambda's implicit parameter is a local callable value, including
    // when an extension function type takes the receiver before the dot.
    let implicit_it = kotlin_caller
        .then(|| super::implicit_it::implicit_it(ctx, expr_id))
        .flatten();
    let actual = match receiver_ty {
        Some(InferTy::Resolved(actual)) => Some(actual),
        _ => None,
    };
    let lexical_it = if kotlin_caller && actual.is_some() {
        super::implicit_it::call_candidates(ctx, expr_id)
    } else {
        Vec::new()
    };
    if let Some(actual) = actual {
        if let Some(candidate) = lexical_it
            .iter()
            .find(|candidate| candidate.applies(ctx, call, actual))
            && let Some(result) = candidate.invoke(
                ctx,
                call,
                actual,
                super::kotlin_call::ArityFallback::Refused,
            )
        {
            return Some(result);
        }
    } else if receiver.is_none()
        && let Some(it) = implicit_it
        && let Some(result) = super::invoke::implicit_it_call(
            ctx,
            call,
            it,
            None,
            super::kotlin_call::ArityFallback::Refused,
        )
    {
        return Some(result);
    }
    let lexical_it_recovery = lexical_it
        .iter()
        .find(|candidate| candidate.is_recovery_candidate(ctx, expr_id));

    // A bare call inside a builder lambda's body (`buildList { add(x) }`)
    // resolves against the lambda's own extension-function-type receiver
    // before falling to ordinary scope-based resolution, unless a local
    // declaration inside the lambda has the name.
    if receiver.is_none()
        && kotlin_caller
        && package_functions.is_empty()
        && let Some(result) = super::bare_call::on_literal_receiver(
            ctx,
            call,
            super::kotlin_call::ArityFallback::Refused,
        )
    {
        return Some(result);
    }

    // Fallback: scope-based resolution.
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);

    // JLS §15.12.1: in **Java**, a call with an explicit receiver is searched in
    // the receiver's type and nowhere else. This scope-based tower is for the
    // receiverless form. Falling through to it binds the call to whatever
    // same-named method the enclosing scope happens to offer, and the wrong
    // binding is the real damage: hover, go-to-definition and the result type
    // all follow it, not just the diagnostic.
    //
    // Applied here only when the receiver's type is **unknown**, which is what
    // makes the fallback unambiguously wrong — there is no type left to search,
    // so the tower can only invent an answer:
    //
    // - lombok's `tb.isClass()` on an `org.eclipse.jdt` `TypeBinding` off the classpath
    //   bound `EclipseHandlerUtil`'s own static `isClass(EclipseNode)`, and
    //   J11001 reported that unrelated method's arity;
    // - vavr's `obj -> type.isAssignableFrom(obj.getClass())` reached
    //   `getClass` as an *inherited member of the enclosing class* and typed
    //   the call from `Predicates.this.getClass()`.
    //
    // The JLS rule is unconditional, so a receiver that resolves and lacks
    // the member doesn't reach the tower either: lombok's `type.isPrimitive()`
    // must not bind a static-imported `isPrimitive(JCTree)`. The receiver
    // shapes the tower used to mask, an array's `Object` members, an
    // unbounded type parameter's implicit `Object` bound and each arm of a
    // multi-bound one, are answered by the `Object` arm above, so any
    // resolved receiver is final here and a miss is reported below.
    //
    // Kotlin is excluded deliberately: an extension callable is declared
    // *outside* the receiver's type and found through exactly this tower, so
    // the scope walk is part of resolving an explicit-receiver call there
    // (`a to b` reaches `kotlin.TuplesKt.to` this way).
    let java_explicit_receiver = super::flow::is_java(ctx)
        && receiver.is_some()
        && matches!(&receiver_ty, Some(InferTy::Resolved(t)) if matches!(
            t.kind(ctx.db),
            TypeKind::Error
                | TypeKind::Applied { .. }
                | TypeKind::Array(_)
                | TypeKind::TypeParam { .. }
                | TypeKind::Captured { .. }
                | TypeKind::Intersection(_)
                | TypeKind::Primitive(_)
        ));

    // A helper local class, Lombok's `@Helper`, lends its methods to the
    // unqualified calls after it in its block before any enclosing class's
    // (ADR-0688, REQ-1494).
    if receiver.is_none()
        && super::flow::is_java(ctx)
        && let Some(result) =
            super::processor_facts::helper_call(ctx, expr_id, method_name, args, type_args)
    {
        return Some(result);
    }

    // The callee of an invocation resolves in the method namespace (JLS
    // §6.5.7.1), so a same-named field neither matches nor hides a statically
    // imported method — see `resolve_callee_in_body`.
    let mut implicit_extension = None;
    let mut takes_call = true;
    // How the call reaches each Kotlin function among `candidates`.
    let mut reached = super::bare_call::Names::new();
    let candidates = if !package_functions.is_empty() {
        package_functions.clone()
    } else if java_explicit_receiver {
        Default::default()
    } else if kotlin_caller && let Some(InferTy::Resolved(actual)) = &receiver_ty {
        let (names, applicable) =
            super::extension::call_names_with_applicability(ctx, call, *actual, pass.fallback());
        takes_call = applicable;
        reached = names;
        super::bare_call::declarations(&reached)
    } else if kotlin_caller && receiver.is_none() {
        let callees = super::bare_call::callees(ctx, call);
        if let Some(result) = super::invoke::bare_java_property_call(ctx, call, &callees) {
            return Some(result);
        }
        if (!callees.applicable || callees.names.is_empty())
            && let Some(result) = super::invoke::deferred_member_property_call(ctx, call)
        {
            return Some(result);
        }
        takes_call = callees.applicable;
        if pass == Pass::Declared && !takes_call {
            Default::default()
        } else {
            if let [callee] = &callees.names[..]
                && let ResolvedName::Type(class) = callee.name
            {
                return type_class_call(ctx, call, class);
            }
            implicit_extension = callees.extended;
            reached = callees.names;
            super::bare_call::declarations(&reached)
        }
    } else {
        crate::resolve_callee_in_body(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            method_name,
            &ctx.resolution_facts(),
        )
    };
    if kotlin_caller
        && package_functions.is_empty()
        && let Some(result) = super::invoke::extension_property_call(
            ctx,
            call,
            match receiver_ty {
                Some(InferTy::Resolved(ty)) => Some(ty),
                _ => None,
            },
            if takes_call { &candidates } else { &[] },
            true,
        )
    {
        return Some(result);
    }
    // K12004/K12008: when a Kotlin receiver call has a nullable receiver
    // outside `?.` and no applicable nullable-receiver extension answered it,
    // report the unsafe receiver only for a known callable. An absent name
    // on a nullable receiver does not establish an unsafe invocation.
    let report_nullable_receiver = |ctx: &mut InferenceContext<'db>, rt: &InferTy<'db>| {
        let Some(r) = receiver else { return };
        if is_synthetic_iterator_call(ctx, expr_id, method_name, args) {
            super::flow::check_iterator_on_nullable(ctx, r, rt);
        } else if is_synthetic_componentn_call(ctx, expr_id, method_name, args) {
            super::flow::check_component_on_nullable(ctx, r, rt);
        } else if is_infix_call_expr(ctx, expr_id) {
            super::flow::report_unsafe_infix_call(ctx, r, rt);
        } else if method_name == ConventionName::Invoke.as_str()
            && ctx.bwsm.source_map.member_name_in_body(&expr_id).is_none()
            && let InferTy::Resolved(callee) = rt
            && matches!(callee.kind(ctx.db), TypeKind::Function { .. })
            && !callee.has_error(ctx.db)
            && !callee.has_solver_state(ctx.db)
        {
            // An expression used directly as a callee, such as a function
            // result `f()()`, invokes the selected function value implicitly.
            super::invoke::report_nullable_function(ctx, call, *callee);
        } else {
            super::flow::report_unsafe_call(ctx, expr_id, r, rt);
        }
    };
    if kotlin_caller && let Some(actual) = actual {
        if pass == Pass::Final
            && !takes_call
            && !candidates.is_empty()
            && let Some(candidate) = lexical_it_recovery
            && let Some(result) = candidate.invoke(
                ctx,
                call,
                actual,
                super::kotlin_call::ArityFallback::Allowed,
            )
        {
            return Some(result);
        }
        if let [name] = candidates.as_slice()
            && is_lexical_function_value(ctx, name)
            && let Some(value) = value_callee_type(ctx, expr_id, name)
            && let Some(result) = super::invoke::extension_value_call(
                ctx,
                call,
                Some(&value),
                actual,
                pass.fallback(),
            )
        {
            record_value_callee(ctx, expr_id, name);
            return Some(result);
        }
    }
    // Lexical receiver-function recovery diagnoses its selected receiver.
    let nullable_recovery =
        pass == Pass::Final && unsafe_nullable_receiver && (!takes_call || candidates.is_empty());
    let reported_nullable = nullable_recovery
        && (!candidates.is_empty()
            || builtin_invoke_fallback.is_some()
            || is_synthetic_iterator_call(ctx, expr_id, method_name, args)
            || is_synthetic_componentn_call(ctx, expr_id, method_name, args));
    if reported_nullable && let Some(rt) = receiver_ty.as_ref() {
        report_nullable_receiver(ctx, rt);
    }
    // The function literals around the class this body belongs to give their
    // receivers' members where no nearer declaration has the name.
    if receiver.is_none() && kotlin_caller && candidates.is_empty() {
        let around = super::receivers::receivers_around_class(ctx);
        if let Some(result) = super::bare_call::on_receivers(ctx, call, around, pass.fallback()) {
            return Some(result);
        }
    }
    // What follows recovers a call that nothing takes, which the final pass
    // does.
    if pass == Pass::Declared && candidates.is_empty() {
        return match receiver_ty {
            Some(InferTy::Resolved(actual)) => {
                super::invoke::implicit_member_value_call(ctx, call, actual)
            }
            _ => None,
        };
    }
    // No declaration in scope takes the call either, so a member of a
    // function literal's receiver, the nearest of all, answers it as the
    // best effort.
    if receiver.is_none()
        && kotlin_caller
        && candidates.is_empty()
        && let Some(result) = super::bare_call::on_literal_receiver(
            ctx,
            call,
            super::kotlin_call::ArityFallback::Allowed,
        )
    {
        return Some(result);
    }
    // Resolve then flag (SPC-0600): a bare Kotlin callee that only its
    // visibility hides, such as another file's private top-level function,
    // is still the call's declaration. K04002 reports the access, and the
    // call resolves to it, as kotlinc's does.
    let candidates = if candidates.is_empty() && receiver.is_none() && !super::flow::is_java(ctx) {
        let hidden = vlie_resolve::resolve_name_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            method_name,
            vlie_resolve::Namespace::Value,
            &ctx.resolution_facts(),
        );
        // A member extension that no implicit receiver fits is a miss of its
        // receiver, not of its name.
        let hidden = if hidden.is_empty() {
            super::bare_call::declarations(&super::receivers::member_extensions(
                ctx,
                expr_id,
                method_name,
                &|_| true,
            ))
        } else {
            hidden
        };
        match hidden.first() {
            Some(name) if let Some(kind) = unfit_extension(ctx, expr_id, name) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        kind,
                        ctx.expr_diagnostic_range(expr_id),
                        [smol_str::SmolStr::new(method_name)],
                    ));
                return Some(ctx.error_ty());
            }
            Some(ResolvedName::TopLevelFn { file, item_index }) => {
                super::resolve::check_top_level_visible(ctx, *file, *item_index, expr_id);
                hidden
            }
            Some(
                ResolvedName::Member {
                    owner,
                    member_index,
                }
                | ResolvedName::Extension {
                    receiver: owner,
                    member_index,
                },
            ) => {
                super::resolve::check_member_visible(ctx, *owner, *member_index, expr_id);
                hidden
            }
            _ => candidates,
        }
    } else {
        candidates
    };

    // A receiver whose own type is unknown cannot establish that the method is
    // missing either, so that case resolves to `Error` *silently* — reporting
    // J06005 would trade one invented fact for another, and the receiver
    // already carries the root-cause diagnostic. The declaration of a type
    // variable that is its own bound carries it for the variable and its
    // captures. A receiver that resolved and genuinely lacks the member falls
    // through to the ordinary report below.
    if java_explicit_receiver
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
        && match recv_t.capture_upper_bound(ctx.db).kind(ctx.db) {
            TypeKind::Error => true,
            TypeKind::TypeParam { owner, index } => {
                crate::declared_bounds::bound_is_cyclic(ctx.db, ctx.view, *owner, *index)
            }
            _ => false,
        }
    {
        return Some(ctx.error_ty());
    }

    // No extension of the name is in scope, so a Kotlin receiver's member of
    // another arity answers the call after all, as the best effort its
    // first lookup refused. An enclosing class's own member of the name
    // takes no explicit receiver, so it is no extension: `super.f()` in an
    // override `f(x)` is the superclass's `f(x: Int = 5)`, not the
    // override itself. A local extension function or value is one when it
    // accepts the arguments.
    let extension_in_scope = (!unsafe_nullable_receiver || takes_call)
        && candidates.iter().any(|c| match c {
            ResolvedName::Local(binding) => local_extension(ctx, *binding, call, None).is_some(),
            ResolvedName::Captured { .. } => {
                super::bare_call::candidate(ctx, expr_id, &Reached::declared(c.clone()))
                    .is_some_and(|candidate| {
                        super::bare_call::takes_arguments(ctx, call, candidate)
                    })
            }
            ResolvedName::Extension { .. } | ResolvedName::TopLevelFn { .. } => true,
            ResolvedName::Member { owner, .. } => {
                ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db) || is_extension_function(ctx, c)
            }
            _ => false,
        });
    if kotlin_caller
        && candidates.is_empty()
        && let Some(InferTy::Resolved(actual)) = receiver_ty
        && let Some(result) = super::invoke::implicit_member_value_call(ctx, call, actual)
    {
        return Some(result);
    }
    // Demand-driven smart-cast failure for an unstable non-null property
    // receiver: ordinary applicable member, property, and extension lookup on
    // the declared receiver found no match. Try the tested subtype before
    // falling back to wrong-arity / best-effort recovery on the declared type
    // (`lookup_receiver_method`), so `if (p is Sub) p.f(1)` reports stability
    // even when `Base` declares `f()`.
    let (candidates, receiver_ty) = if !extension_in_scope
        && kotlin_caller
        && let Some(recv) = receiver
        && let Some(InferTy::Resolved(actual)) = &receiver_ty
        && let Some(test) = super::unstable_smartcast::take_receiver_test(ctx, recv, *actual)
    {
        let classes = super::receivers::member_classes(ctx, test.narrowed);
        let member = kotlin_call_on_classes(
            ctx,
            call,
            classes,
            super::kotlin_call::ArityFallback::Refused,
        )
        .map(|(site, result)| finish_receiver_call(ctx, call, site, result));
        if let Some(result) = member.or_else(|| {
            super::invoke::member_property_call(ctx, call, test.narrowed, CalledOn::Written)
        }) {
            ctx.in_progress.require_type_test(test);
            return Some(result);
        }
        let ext = super::extension::call_names(
            ctx,
            call,
            test.narrowed,
            super::kotlin_call::ArityFallback::Refused,
        );
        if !ext.is_empty() {
            let narrowed = test.narrowed;
            ctx.in_progress.require_type_test(test);
            reached = ext;
            takes_call = true;
            (
                super::bare_call::declarations(&reached),
                Some(InferTy::Resolved(narrowed)),
            )
        } else {
            ctx.in_progress.unstable_type_tests.insert(recv, test);
            (candidates, receiver_ty)
        }
    } else {
        (candidates, receiver_ty)
    };
    let extension_in_scope =
        extension_in_scope || ((!unsafe_nullable_receiver || takes_call) && !candidates.is_empty());

    // Prefer the member's recovery if it maps the arguments, or if no
    // extension maps them. Extension lookup supplies only mapped recovery
    // candidates for a function value's invoke.
    if let Some((invoke_selection, ret)) = &builtin_invoke_fallback
        && (candidates.is_empty() || (!takes_call && invoke_selection.has_mapped_candidate()))
    {
        super::kotlin_call::diagnose_kt_call_application(
            ctx,
            expr_id,
            method_name,
            invoke_selection,
            args,
            arg_tys,
        );
        return Some(InferTy::Resolved(*ret));
    }

    if !extension_in_scope
        && kotlin_caller
        && let Some(recv) = &receiver_ty
        && let InferTy::Resolved(recv_type) = recv
        && let Some((site, result)) = {
            let classes = super::receivers::member_classes(ctx, *recv_type);
            kotlin_call_on_classes(
                ctx,
                call,
                classes,
                super::kotlin_call::ArityFallback::Allowed,
            )
        }
    {
        if nullable_recovery && !reported_nullable {
            report_nullable_receiver(ctx, recv);
        }
        maybe_emit_platform_coercion(ctx, expr_id, recv);
        return Some(finish_receiver_call(ctx, call, site, result));
    }

    if nullable_recovery
        && !extension_in_scope
        && let Some(InferTy::Resolved(recv_type)) = receiver_ty
        && let Some(result) = super::invoke::member_property_call(
            ctx,
            call,
            crate::kotlin_view::non_null(ctx.db, ctx.view, recv_type),
            CalledOn::Written,
        )
    {
        if !reported_nullable {
            report_nullable_receiver(ctx, &InferTy::Resolved(recv_type));
        }
        return Some(result);
    }

    // A member that only the Java class of a mapped Kotlin type declares.
    if kotlin_caller {
        let receivers = match &receiver_ty {
            Some(InferTy::Resolved(ty)) => vec![*ty],
            Some(_) => Vec::new(),
            None if candidates.is_empty() => super::receivers::implicit_receivers(ctx, expr_id),
            None => Vec::new(),
        };
        for own in receivers {
            if let Some(java) = super::mapped_members::java_receiver(ctx, own, method_name)
                && !super::mapped_members::takes_shape(ctx, own, &candidates, expr_id, args)
                && let Some(result) = lookup_receiver_method(ctx, call, java)
            {
                if nullable_recovery
                    && !reported_nullable
                    && let Some(rt) = receiver_ty.as_ref()
                {
                    report_nullable_receiver(ctx, rt);
                }
                return Some(finish_receiver_call(ctx, call, java, result));
            }
        }
    }

    // Resolve then flag (SPC-0600), through a receiver: an extension that
    // only its visibility hides, such as another file's private one, is the
    // call's declaration when the receiver has no member of the name.
    // K04002 reports the access, as kotlinc's `INVISIBLE_REFERENCE` does.
    let candidates = match &receiver_ty {
        Some(InferTy::Resolved(actual)) if kotlin_caller && candidates.is_empty() => {
            let hidden = hidden_extensions_in_scope(ctx, expr_id, method_name, *actual);
            match hidden.first() {
                Some(ResolvedName::TopLevelFn { file, item_index }) => {
                    super::resolve::check_top_level_visible(ctx, *file, *item_index, expr_id);
                    hidden
                }
                Some(
                    ResolvedName::Member {
                        owner,
                        member_index,
                    }
                    | ResolvedName::Extension {
                        receiver: owner,
                        member_index,
                    },
                ) => {
                    super::resolve::check_member_visible(ctx, *owner, *member_index, expr_id);
                    hidden
                }
                _ => candidates,
            }
        }
        _ => candidates,
    };

    if candidates.is_empty() {
        // K06006 (call form): `o.Nested()` constructs a nested class through an
        // instance receiver instead of the enclosing class name. The receiver is an
        // instance exactly when it is not a recorded static type reference; a static
        // `Outer.Nested()` is a legitimate construction and is left alone.
        if matches!(
            ctx.fim().language,
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
        ) && let Some(recv_expr) = receiver
            && !ctx.in_progress.is_type_name(recv_expr)
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && let TypeKind::Applied { base, .. } = recv_t.kind(ctx.db)
            && let Some(nested) =
                crate::supertypes::nested_type_in(ctx.db, ctx.view, *base, method_name)
        {
            // `outer.Inner()` creates an inner class on its instance.
            if is_kotlin_inner_class(ctx, nested) {
                return type_class_call(ctx, call, nested);
            }
            let owner_ty = if recv_t.has_error(ctx.db) || recv_t.has_infer_var(ctx.db) {
                crate::supertypes::erased_class_type(ctx.db, ctx.view, *base, Nullability::NotNull)
            } else {
                *recv_t
            };
            if !owner_ty.has_error(ctx.db) && !owner_ty.has_infer_var(ctx.db) {
                let owner_label = ctx.type_printer().display_type(owner_ty);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KNestedClassViaInstance,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            smol_str::SmolStr::new(method_name),
                            smol_str::format_smolstr!("{owner_label}.{method_name}"),
                        ],
                    ));
            }
            return Some(ctx.error_ty());
        }
        // A call of the implicit parameter whose value takes no such call.
        if let Some(actual) = actual
            && let Some(candidate) = lexical_it_recovery
            && let Some(result) = candidate.invoke(
                ctx,
                call,
                actual,
                super::kotlin_call::ArityFallback::Allowed,
            )
        {
            return Some(result);
        }
        if receiver.is_none()
            && let Some(it) = implicit_it
            && let Some(result) = super::invoke::implicit_it_call(
                ctx,
                call,
                it,
                None,
                super::kotlin_call::ArityFallback::Allowed,
            )
        {
            return Some(result);
        }
        if kotlin_caller
            && let Some(actual) = actual
            && let Some(name) = value_name_in_scope(ctx, expr_id, method_name)
            && is_lexical_function_value(ctx, &name)
            && let Some(value) = value_callee_type(ctx, expr_id, &name)
            && let Some(result) = super::invoke::extension_value_call(
                ctx,
                call,
                Some(&value),
                actual,
                super::kotlin_call::ArityFallback::Allowed,
            )
        {
            record_value_callee(ctx, expr_id, &name);
            return Some(result);
        }
        // K14031/K14032 (use-site constructor-call resolution): a bare
        // (no-receiver) Kotlin call whose name is not a value anywhere in the
        // tower — the only shape a constructor call to a top-level/imported
        // class can take, since Kotlin has no `new` keyword to mark it
        // structurally. `resolve_name_in_body` above never surfaces
        // `ResolvedName::Type` for `Namespace::Value` (a class name is not a
        // value), so this is the first point the callee is re-resolved as a
        // type. A hit here is unambiguously a constructor-call use site: if it
        // were a real function/member/local, the `Namespace::Value` lookup
        // above would already have found it.
        if receiver.is_none()
            && matches!(
                ctx.fim().language,
                vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
            )
            && let Some(tid) = super::resolve::resolve_callable_name_as_type_id(
                ctx,
                method_name,
                ctx.expr_position(expr_id),
            )
        {
            return type_class_call(ctx, call, tid);
        }
        // Java reports the terse `UnresolvedMethod` (J06005); Kotlin's use-site
        // unresolved reference is K06004, carrying the callee name for the hint.
        let kotlin = matches!(
            ctx.fim().language,
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
        );
        // The `iterator()` an enhanced `for` desugars to, and the `close()` a
        // `try`-with-resources does, find no method when the expression isn't
        // an `Iterable` or an array (JLS 14.14.2), or the resource no
        // `AutoCloseable` (JLS 14.20.3), each an error of its own that javac
        // reports at the expression.
        if !kotlin
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && args.is_empty()
            && ctx.expr_range(expr_id).is_empty()
        {
            let kind = match method_name {
                "iterator" => Some(vlie_common::DiagnosticKind::ForeachNotApplicable),
                "close" => Some(vlie_common::DiagnosticKind::ResourceNotAutoCloseable),
                _ => None,
            };
            let range = ctx.expr_diagnostic_range(expr_id);
            if let Some(kind) = kind
                && !range.is_empty()
            {
                if !recv_t.has_error(ctx.db) && !recv_t.has_infer_var(ctx.db) {
                    let found = ctx.type_printer().display_type(*recv_t);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            kind,
                            range,
                            [smol_str::SmolStr::new(&found)],
                        ));
                }
                return Some(ctx.error_ty());
            }
        }
        // A processor plugin's extension classes, Lombok's
        // `@ExtensionMethod`, give an instance call on a receiver whose type
        // lacks the method a static method taking the receiver first
        // (ADR-0687, REQ-1473).
        // A delegate field, Lombok's `@Delegate`, gives the receiver's class
        // the delegated type's methods (REQ-1474).
        // An unqualified call reaches the methods a delegate gives an
        // enclosing class as a call on `this` does (REQ-1495).
        if receiver.is_none()
            && !kotlin
            && let Some(class) =
                super::processor_facts::delegating_enclosing_class(ctx, method_name)
            && let Some(result) = super::processor_facts::delegated_call(
                ctx,
                expr_id,
                class,
                method_name,
                args,
                type_args,
            )
        {
            return Some(result);
        }
        if java_explicit_receiver
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && let TypeKind::Applied { base, .. } = recv_t.kind(ctx.db)
            && let Some(result) = super::processor_facts::delegated_call(
                ctx,
                expr_id,
                *base,
                method_name,
                args,
                type_args,
            )
        {
            return Some(result);
        }
        if java_explicit_receiver
            && let Some(recv) = receiver
            && !ctx.in_progress.is_type_name(recv)
            && let Some(result) = super::processor_facts::extension_call(
                ctx,
                expr_id,
                recv,
                method_name,
                args,
                type_args,
                super::processor_facts::ExtensionPass::AfterBase,
            )
        {
            return Some(result);
        }
        // A Kotlin receiver whose own type is unknown cannot establish that
        // the callee is missing, and it already carries the root-cause
        // diagnostic, as a Java receiver's does above.
        if kotlin
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && matches!(recv_t.kind(ctx.db), TypeKind::Error)
        {
            return Some(ctx.error_ty());
        }
        // The companion takes no such call, so a static function of the class
        // the name is diagnoses its arguments, and a static value of the name
        // is one that can't be invoked.
        if let Some(class_ty) = static_scope
            && let Some(result) = static_miss(ctx, call, class_ty)
        {
            return Some(result);
        }
        // The name is a property's after all: one the call can't access, one
        // whose value can't be invoked, or one of unknown type, which leaves
        // the call's type unknown.
        if let Some(property) = property_of_receiver(ctx, receiver, &receiver_ty, method_name) {
            super::resolve::check_member_visible(
                ctx,
                property.owner,
                property.member_index,
                expr_id,
            );
            let cast = super::resolve::member_callee_cast(
                ctx,
                expr_id,
                CalledOn::Written,
                (property.owner, property.member_index),
                property.ty,
            );
            if let Some(result) = super::invoke::invoke_member_callee(ctx, call, cast) {
                return Some(result);
            }
            let callee_ty = InferTy::Resolved(property.ty);
            report_refused_value(ctx, call, &callee_ty);
            return Some(ctx.error_ty());
        }
        let mut recovery = None;
        let kind = match &receiver_ty {
            Some(InferTy::Resolved(recv_t)) if kotlin && is_written_receiver_call(ctx, expr_id) => {
                let miss = receiver_miss(ctx, expr_id, method_name, *recv_t, ReceiverAccess::Call);
                recovery = miss.recovered_result(ctx, call);
                miss.diagnostic()
            }
            _ if kotlin => vlie_common::DiagnosticKind::KUnresolvedReference,
            _ => vlie_common::DiagnosticKind::UnresolvedMethod,
        };
        // A synthetic (compiler-desugared or error-recovery) call carries no
        // real source range anywhere along its receiver chain — by this
        // codebase's own convention (see the `ctx.expr_range(..).is_empty()`
        // synthetic-call checks above), an empty range marks exactly that
        // case. Emitting a diagnostic there would violate `Diagnostic`'s own
        // invariant that every diagnostic points at real source text; skip
        // it rather than report a real-looking error on invisible text.
        let range = ctx.expr_diagnostic_range(expr_id);
        if !range.is_empty() {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    kind,
                    range,
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        return Some(recovery.unwrap_or_else(|| ctx.error_ty()));
    }

    // A package-qualified call can name both a classifier and functions.
    // Offer all of them to the same selection, just as a lexical level does.
    let mut candidates = candidates;
    if kotlin_caller
        && let Some(package) = package.as_deref()
        && let Some(class) =
            vlie_resolve::package_callable_class(ctx.db, ctx.file, package, method_name)
    {
        candidates.push(ResolvedName::Type(vlie_def::canonical_in_view(
            ctx.db, ctx.view, class,
        )));
    }

    // Java selects in JLS 15.12.2 phases; Kotlin selects within the applicable
    // scope level. Typing and diagnostics consume the language's selection.
    let is_implicit_self =
        receiver.is_none() && implicit_extension.is_none() && package_functions.is_empty();
    let receiver_type = match &receiver_ty {
        Some(InferTy::Resolved(t)) => Some(*t),
        _ => implicit_extension,
    };
    let sole = super::overload::sole_meaning(&candidates)
        .filter(|name| {
            !kotlin_caller
                || (pass == Pass::Final
                    && (takes_call || builtin_invoke_fallback.is_none())
                    && !matches!(name, ResolvedName::Type(_))
                    && !is_local_function_declaration(ctx, name)
                    && !(candidates.len() > 1
                        && matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })))
        })
        .cloned();
    // A Java call is diagnosed against its selection whatever the name
    // means; a Kotlin call whose name has one meaning needs none.
    let lists = |ctx: &InferenceContext<'db>| {
        if kotlin_caller {
            candidates
                .iter()
                .flat_map(|name| match *name {
                    ResolvedName::Type(class) => kotlin_constructors(
                        ctx,
                        class,
                        kotlin_constructor_outer(ctx, expr_id, class),
                    ),
                    _ if receiver_type.is_some() && !is_implicit_self => {
                        super::extension::candidate(ctx, expr_id, &Reached::among(&reached, name))
                            .map(|mut c| {
                                c.called_on = receiver_type;
                                c
                            })
                            .into_iter()
                            .collect()
                    }
                    _ => super::bare_call::candidates_for_bare(
                        ctx,
                        expr_id,
                        &Reached::among(&reached, name),
                    ),
                })
                .collect()
        } else {
            super::overload::candidate_param_lists(
                ctx,
                &candidates,
                is_implicit_self,
                receiver_type,
            )
        }
    };
    let witnesses =
        super::overload::explicit_type_arg_types(ctx, type_args, ctx.expr_position(expr_id));
    let selection = (!kotlin_caller).then(|| {
        super::overload::CallSelection::of_candidates(ctx, lists(ctx), arg_tys, args, &witnesses)
    });
    let kotlin_selection = (kotlin_caller && sole.is_none()).then(|| {
        super::kotlin_call::KotlinSelection::of_candidates(
            ctx,
            lists(ctx),
            expr_id,
            arg_tys,
            args,
            &witnesses,
        )
    });
    // When no function or ordinary constructor applies, a SAM constructor
    // or the classifier's object or companion invoke can still answer.
    if kotlin_selection
        .as_ref()
        .is_some_and(|selection| selection.applicable_candidate().is_none())
    {
        if let Some(class) = candidates.iter().find_map(|name| match *name {
            ResolvedName::Type(class) if classifier_fallback_applicable(ctx, call, class) => {
                Some(class)
            }
            _ => None,
        }) {
            return Some(infer_constructor_call(ctx, call, class, None));
        }
        if pass == Pass::Declared {
            return None;
        }
    }
    if let Some(selection) = &selection {
        selection.record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
    } else if let Some(selection) = &kotlin_selection {
        selection.record_navigation_candidates(
            ctx,
            expr_id,
            selection
                .candidates()
                .map(|candidate| candidate.name.clone()),
        );
    } else {
        ctx.in_progress.call_candidates.remove(&expr_id);
    }
    let selected_kotlin = kotlin_selection
        .as_ref()
        .and_then(|selection| selection.typed_candidate(args.len()))
        .cloned();
    let best = sole
        .or_else(|| {
            selection
                .as_ref()
                .and_then(|selection| selection.typed_candidate(args.len()))
                .map(|sig| sig.name.clone())
        })
        .or_else(|| selected_kotlin.as_ref().map(|sig| sig.name.clone()))
        .unwrap_or_else(|| candidates[0].clone());

    if kotlin_caller && let Some(selection) = &kotlin_selection {
        let selected = selection.typed_candidate(args.len());
        let constructor = match best {
            ResolvedName::Type(class) => Some(class),
            ResolvedName::Member { owner, .. }
                if selected.is_some_and(|candidate| {
                    candidate.method_name == vlie_def::CONSTRUCTOR_NAME
                }) =>
            {
                Some(owner)
            }
            _ => None,
        };
        if let Some(class) = constructor {
            super::kotlin_call::kotlin_overload_ambiguity(
                ctx,
                expr_id,
                method_name,
                selection,
                arg_tys,
                receiver_type,
            );
            let constructor = selection.applicable_candidate();
            return Some(infer_constructor_call(ctx, call, class, constructor));
        }
    }

    // J11001/J11002/J11003: diagnose a call that overload selection could not
    // satisfy (wrong arity, no applicable overload, or an argument type mismatch).
    // Java-only.
    let diagnosis = selection.as_ref().map(|selection| {
        super::overload::diagnose_call_application(
            ctx,
            expr_id,
            method_name,
            &candidates,
            selection,
            args,
            arg_tys,
            None,
        )
    });
    let applicability = diagnosis
        .as_ref()
        .map_or(super::overload::Applicability::Applies, |diagnosis| {
            diagnosis.applicability
        });
    // Missing members in an explicit or implicit receiver's hierarchy can
    // supply a callable of the name. A bare recovery extension also leaves
    // the other implicit receiver levels open.
    let incomplete_receiver = kotlin_caller
        && (receiver_type.is_some_and(|ty| {
            receiver.is_none_or(|r| !ctx.in_progress.is_type_name(r))
                && super::receiver_bounds::has_incomplete_members(ctx, ty)
        }) || (receiver.is_none()
            && !takes_call
            && candidates
                .iter()
                .any(|name| is_extension_function(ctx, name))
            && super::receivers::implicit_receivers(ctx, expr_id)
                .into_iter()
                .any(|ty| super::receiver_bounds::has_incomplete_members(ctx, ty))));
    // K11002-K11009: report argument mapping and applicability diagnostics
    // directly from KotlinSelection. When a receiver call refused Java
    // member(s) due to named arguments and no extension accepted the call's
    // argument mapping, report K11006 before extension-only mapping errors.
    if let Some(selection) = &kotlin_selection
        && !incomplete_receiver
        && !super::kotlin_call::diagnose_refused_java_named_arguments(
            ctx,
            expr_id,
            method_name,
            selection,
            args,
        )
    {
        super::kotlin_call::diagnose_kt_call_application(
            ctx,
            expr_id,
            method_name,
            selection,
            args,
            arg_tys,
        );
    }
    // A receiver that's still an inference variable hasn't constrained
    // the extension overloads yet. Only a bare or package-qualified call
    // needs no receiver.
    if kotlin_caller
        && !incomplete_receiver
        && (is_implicit_self
            || !package_functions.is_empty()
            || receiver_type.is_some() && is_written_receiver_call(ctx, expr_id))
        && let Some(selection) = &kotlin_selection
    {
        super::kotlin_call::kotlin_overload_ambiguity(
            ctx,
            expr_id,
            method_name,
            selection,
            arg_tys,
            receiver_type,
        );
    }

    record_call_resolution(ctx, expr_id, &best);
    record_dispatch_receiver(
        ctx,
        expr_id,
        &best,
        receiver
            .filter(|r| !ctx.in_progress.is_type_name(*r))
            .and(receiver_type),
    );
    record_value_callee(ctx, expr_id, &best);

    if let (Some(r), Some(rt)) = (receiver, receiver_ty.as_ref())
        && !kotlin_selection
            .as_ref()
            .is_some_and(|selection| selection.applicable_candidate().is_none())
    {
        crate::java_nullability::check_enhanced_dispatch_receiver(
            ctx,
            expr_id,
            r,
            rt,
            &crate::java_nullability::SelectedReceiverTarget {
                resolved: &best,
                member_name: method_name,
                arity: args.len(),
                is_property: false,
            },
        );
    }

    if let Some(selection) = &kotlin_selection {
        check_ambiguous_context_argument(ctx, expr_id, selection.context_parameters(&best));
    }

    // Local functions overload each other, and a call that none of several
    // takes means no one of them.
    if receiver.is_none()
        && !takes_call
        && matches!(best, ResolvedName::Local(_))
        && ctx.bwsm.scopes.bindings_named(scope, method_name).count() > 1
    {
        return Some(ctx.error_ty());
    }

    // K12006: `g()` where the bare callee resolves to a local of nullable function
    // type is an implicit `invoke` on a nullable value.
    if receiver.is_none() {
        match best {
            ResolvedName::Local(b) => {
                super::flow::check_unsafe_implicit_invoke(ctx, expr_id, ctx.func, b);
            }
            ResolvedName::Captured { owner, binding } => {
                super::flow::check_unsafe_implicit_invoke(ctx, expr_id, owner, binding);
            }
            _ => {}
        }
    }

    // K06007: invoking a value that is not callable. The callee resolves to a
    // value (a local/parameter, or a property member) whose type provides no way
    // to be invoked — it is not a function type and neither it, its supertypes, nor
    // an in-scope extension declares an `invoke` operator. Full callability
    // analysis, so it fires on any such type (`Int`, `String`, a user class …) and
    // never on a type that could be invoked. Kotlin only.
    if matches!(
        ctx.fim().language,
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        let callee_ty = value_callee_type(ctx, expr_id, &best);
        if let ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } = best
            && let Some(on) = CalledOn::found_in_scope(ctx, &best)
            && let Some(InferTy::Resolved(declared)) = callee_ty
        {
            let cast = super::resolve::member_callee_cast(
                ctx,
                expr_id,
                on,
                (owner, member_index),
                declared,
            );
            if let Some(result) = super::invoke::invoke_member_callee(ctx, call, cast) {
                return Some(result);
            }
            let declared_ty = InferTy::Resolved(declared);
            report_refused_value(ctx, call, &declared_ty);
            return Some(ctx.error_ty());
        }
        // Calling a value of a function type gives the function's result.
        if let Some(InferTy::Resolved(callee)) = &callee_ty
            && let TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } = callee.kind(ctx.db)
        {
            let function = selected_kotlin
                .filter(|function| function.name == best)
                .or_else(|| {
                    lists(ctx).into_iter().find(|function| {
                        super::bare_call::takes_arguments(ctx, call, function.clone())
                    })
                });
            return Some(match function {
                Some(function) => type_value_call(ctx, call, &function),
                None => {
                    if !is_local_function_declaration(ctx, &best) {
                        super::invoke::diagnose_function_value_arity(ctx, call, *callee);
                    }
                    super::invoke::settle_function_value_args(
                        ctx, expr_id, args, *receiver, params,
                    );
                    InferTy::Resolved(*ret)
                }
            });
        }
        if let Some(InferTy::Resolved(callee)) = callee_ty
            && let Some(result) = super::invoke::value_call(ctx, call, callee)
        {
            return Some(result);
        }
        // The value's own type is no call's result.
        if let Some(callee_ty) = callee_ty {
            report_refused_value(ctx, call, &callee_ty);
            return Some(ctx.error_ty());
        }
    }

    check_self_recursion(ctx, expr_id, &best);

    // An unchecked invocation infers its type arguments from its arguments
    // alone, the target taking only the erased result (JLS 18.5.2.1).
    let unchecked = super::flow::is_java(ctx) && is_unchecked_invocation(ctx, expr_id, &best);
    if unchecked {
        ctx.push_expected(Expected::Nothing);
    }
    // The name of a lone member extension says nothing of its dispatch
    // receiver, which lookup chose.
    let selected_kotlin = selected_kotlin.filter(|sig| sig.name == best).or_else(|| {
        let best = Reached::among(&reached, &best);
        best.is_dispatched()
            .then(|| super::extension::candidate(ctx, expr_id, &best))
            .flatten()
    });
    let result = infer_call_result(
        ctx,
        expr_id,
        receiver,
        &receiver_ty,
        receiver_type,
        &best,
        selected_kotlin,
        arg_tys,
        args,
        type_args,
        applicability,
    );
    if unchecked {
        ctx.pop_expected();
    }
    if let Some(diagnosis) = &diagnosis {
        diagnosis.check_typed(ctx, args, Some(&result));
    }
    let typed = match erased_invocation_type(ctx, expr_id, &best, receiver_type, &result) {
        Some(erased) => InferTy::Resolved(erased),
        None => result,
    };
    Some(match &selection {
        Some(selection) => selection.invocation_type(ctx, typed),
        None => typed,
    })
}

/// Record `function` as what the call `expr_id` resolves to. A top-level
/// function is a member of its file's facade class, the one symbol Kotlin and
/// Java uses both name (SPC-0600). A selected abstract method also determines
/// whether a call through `super` can dispatch to an implementation.
pub(super) fn record_call_resolution<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    function: &ResolvedName<'db>,
) {
    let member = called_member(ctx, function);
    if let Some((owner, member_index)) = member {
        ctx.in_progress.call_resolutions.insert(expr_id, member);
        if matches!(function, ResolvedName::Member { .. }) {
            report_abstract_super_call(ctx, expr_id, owner, member_index);
        }
    }
}

/// Record the selected dispatch receiver type for a Kotlin instance member
/// call, property/field read, or member extension. For member extensions, the
/// syntactic receiver is the extension receiver, so the dispatch receiver is
/// always resolved from the enclosing implicit receiver stack.
pub(super) fn record_dispatch_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    resolved: &ResolvedName<'db>,
    explicit_dispatch: Option<Type<'db>>,
) {
    if super::flow::is_java(ctx) {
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
    if member.modifiers.contains(vlie_def::Modifiers::STATIC) {
        return;
    }
    let has_extension_receiver = is_extension
        || matches!(
            member.kind,
            vlie_def::MemberDeclKind::Method {
                receiver_type_index: Some(_),
                ..
            } | vlie_def::MemberDeclKind::Property {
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

fn implicit_dispatch_receiver_for<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    let owner_ty =
        crate::supertypes::erased_class_type(ctx.db, ctx.view, owner, Nullability::NotNull);
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    super::receivers::implicit_receivers(ctx, expr_id)
        .into_iter()
        .find(|&recv| {
            let non_null = Type::new(ctx.db, recv.kind(ctx.db).clone(), Nullability::NotNull);
            checker.is_subtype(non_null, owner_ty)
        })
}

/// A call through `super` has no implementation when its selected method is
/// abstract (J07005 / K07005). Read the declaration of the selected member,
/// including inherited and binary members, and keep typing its signature.
pub(super) fn report_abstract_super_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) {
    let (receiver, method_name, access) = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } => (
            *receiver,
            method_name,
            crate::SuperAccess::Call {
                arguments: args.len(),
            },
        ),
        Expr::FieldAccess { receiver, name } if !super::flow::is_java(ctx) => {
            (*receiver, name, crate::SuperAccess::Property)
        }
        _ => return,
    };
    if !matches!(ctx.bwsm.body.exprs[receiver], Expr::Super { .. })
        || matches!(access, crate::SuperAccess::Call { .. })
            && !ctx
                .method_modifiers(owner, member_index)
                .is_some_and(|modifiers| modifiers.contains(vlie_def::Modifiers::ABSTRACT))
    {
        return;
    }
    let InferTy::Resolved(site) = ctx.receiver_ty(receiver) else {
        return;
    };
    let TypeKind::Applied { base, .. } = site.kind(ctx.db) else {
        return;
    };
    if crate::super_members::super_member_implementation(
        ctx,
        *base,
        owner,
        member_index,
        &vlie_def::Name::new(method_name.as_str()),
        access,
    ) != Some(false)
    {
        return;
    }
    let kind = if super::flow::is_java(ctx) {
        vlie_common::DiagnosticKind::AbstractMemberAccessedDirectly
    } else {
        vlie_common::DiagnosticKind::KAbstractMemberAccessedDirectly
    };
    let mut diagnostic = vlie_common::Diagnostic::with_args(
        kind,
        ctx.expr_diagnostic_range(expr_id),
        [smol_str::SmolStr::new(method_name.as_str())],
    );
    // javac reports at the selection dot, preserving a separate diagnostic
    // for a receiver used in a static context.
    if super::flow::is_java(ctx) {
        diagnostic = diagnostic.with_reported_at(ctx.invocation_range(expr_id).start());
    }
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// The class member that a call of `function` is recorded as: a top-level
/// function is a member of its file's facade class. `None` for a name that
/// is no class's member, such as a local function.
pub(super) fn called_member<'db>(
    ctx: &InferenceContext<'db>,
    function: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match *function {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| vlie_def::source_facade(ctx.db, sf))
            .map(|facade| (facade, item_index)),
        _ => None,
    }
}

/// Record the local whose value the call `expr_id` calls, and whether a
/// smart cast narrows it there. A call typed again keeps what its last typing
/// chose.
pub(super) fn record_value_callee<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee: &ResolvedName<'db>,
) {
    ctx.value_callees.remove(&expr_id);
    if super::flow::is_java(ctx) {
        return;
    }
    let (owner, binding, declared) = match *callee {
        ResolvedName::Local(binding) => {
            let declared = match ctx.binding_types.get(&binding) {
                Some(InferTy::Resolved(ty)) => Some(*ty),
                _ => None,
            };
            (ctx.func, binding, declared)
        }
        ResolvedName::Captured { owner, binding } => (
            owner,
            binding,
            super::class_facts::captured_declared_type(ctx, owner, binding),
        ),
        _ => return,
    };
    ctx.value_callees.insert(expr_id, (owner, binding));
    if let Some(declared) = declared
        && let Some(InferTy::Resolved(narrowed)) = value_callee_type(ctx, expr_id, callee)
    {
        // A captured `var` that a closure reassigns can't be narrowed (K17006);
        // `fixup` drops `smart_casts` when `check_unsafe_implicit_invoke` finds
        // the callee unstable against the full `in_place_closures` set.
        super::resolve::note_smart_cast(ctx, expr_id, declared, narrowed);
    }
}

/// A call through an explicit receiver, as [`finish_receiver_call`] reads it.
pub(super) struct ReceiverCall<'a, 'db> {
    pub(super) expr_id: ExprId<'db>,
    pub(super) method_name: &'a str,
    pub(super) args: &'a [ExprId<'db>],
    /// The types of `args` that this pass offers.
    pub(super) arg_tys: &'a [InferTy<'db>],
    pub(super) type_args: &'a [vlie_def::TypeRef],
    pub(super) pass: Pass,
}

/// One search for what a call means. A Kotlin call with an argument under an
/// unstable smart cast has two, and any other call the final one alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Pass {
    /// The arguments have their declared types. A declaration that doesn't
    /// take them is no answer, because the final pass asks it again.
    Declared,
    /// The arguments have the types their smart casts give, and a call that
    /// nothing takes is answered by the best effort.
    Final,
}

impl Pass {
    /// Whether this pass recovers through a declaration that doesn't take the
    /// arguments.
    fn fallback(self) -> super::kotlin_call::ArityFallback {
        match self {
            Pass::Declared => super::kotlin_call::ArityFallback::Refused,
            Pass::Final => super::kotlin_call::ArityFallback::Allowed,
        }
    }
}

/// The type of a call `lookup_method_in_type` typed `result` on the class
/// type `site`, the receiver's type or the bound of a type variable,
/// captured variable or intersection it has the members of (JLS 4.4, 4.9):
/// selection is diagnosed and recorded against `site`, and the invocation
/// typed again and erased where JLS 4.8 and 15.12.2.6 say.
pub(super) fn finish_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
    result: InferTy<'db>,
) -> InferTy<'db> {
    let TypeKind::Applied { base: tid, .. } = site.kind(ctx.db) else {
        return result;
    };
    let tid = *tid;
    let expr_id = call.expr_id;
    diagnose_receiver_call(ctx, call, tid, site, &result);
    let best = ctx
        .in_progress
        .call_resolutions
        .get(expr_id)
        .copied()
        .flatten()
        .map(|(owner, member_index)| ResolvedName::Member {
            owner,
            member_index,
        });
    let mut result = result;
    if let Some(best) = best {
        match ctx.bwsm.body.exprs[expr_id] {
            Expr::Call { receiver: None, .. } => {
                check_self_recursion(ctx, expr_id, &best);
            }
            Expr::Call {
                receiver: Some(r), ..
            } if matches!(ctx.bwsm.body.exprs[r], Expr::This { .. }) => {
                check_self_recursion(ctx, expr_id, &best);
            }
            _ => {}
        }
        record_dispatch_receiver(ctx, expr_id, &best, Some(site));
        if let Expr::Call {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[expr_id]
        {
            let recv_ty = ctx.access_receiver_ty(expr_id, r);
            crate::java_nullability::check_enhanced_dispatch_receiver(
                ctx,
                expr_id,
                r,
                &recv_ty,
                &crate::java_nullability::SelectedReceiverTarget {
                    resolved: &best,
                    member_name: call.method_name,
                    arity: call.args.len(),
                    is_property: false,
                },
            );
        }
        // An unchecked conversion may become known during attribution, so
        // infer the type arguments again from the arguments alone (JLS
        // 18.5.2.1); the first typing already reported its diagnostics.
        if is_unchecked_invocation(ctx, expr_id, &best)
            && !matches!(result, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Error))
            && let ResolvedName::Member {
                owner,
                member_index,
            } = best
        {
            let reported = ctx.in_progress.diagnostics.len();
            ctx.push_expected(Expected::Nothing);
            if let Some(lookup) = SelectionLookup::at_site(ctx, call, site)
                && let Some(own) =
                    super::java_call::type_member_through(ctx, &lookup, owner, member_index)
            {
                result = own;
            }
            ctx.pop_expected();
            ctx.in_progress.diagnostics.truncate(reported);
        }
        if let Some(erased) = erased_invocation_type(ctx, expr_id, &best, Some(site), &result) {
            return InferTy::Resolved(erased);
        }
    }
    // A return type naming an enclosing class's parameter takes its argument
    // from the receiver's enclosing type.
    match (result, site.kind(ctx.db)) {
        (InferTy::Resolved(t), TypeKind::Applied { outer, .. }) => {
            InferTy::Resolved(crate::context::substitute_enclosing(ctx.db, *outer, t))
        }
        (result, _) => result,
    }
}

/// Whether overload selection found the Java invocation `expr_id` of `best`
/// applicable only by an unchecked conversion of an argument (JLS
/// 15.12.2.6).
fn is_unchecked_invocation<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = best
    else {
        return false;
    };
    ctx.in_progress
        .invocations
        .get(&expr_id)
        .is_some_and(|i| i.member == (*owner, *member_index))
        && invocation_is_unchecked(ctx, expr_id)
}

/// JLS 18.4 for an unchecked Java invocation: a variable its arguments leave
/// unbounded, `None` in `types`, resolves in `solved` to its first declared
/// bound, or its erasure when the bound names the method's own type
/// parameters, and to `Object` for none. The invocation's result is erased
/// (JLS 15.12.2.6), so the choice reaches only the formal parameter types
/// its arguments are checked against.
pub(super) fn resolve_unchecked_unbounded<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    types: &[Option<Type<'db>>],
    first_bounds: &[Option<Type<'db>>],
    solved: &mut [Type<'db>],
) {
    if !super::flow::is_java(ctx) || !invocation_is_unchecked(ctx, expr_id) {
        return;
    }
    for (i, slot) in solved.iter_mut().enumerate() {
        if types.get(i).is_some_and(|t| t.is_none()) {
            *slot = match first_bounds.get(i).copied().flatten() {
                Some(bound) if !bound.mentions_type_param_of(ctx.db, owner) => bound,
                Some(bound) => super::overload::erasure(ctx, bound),
                None => super::entry::object_type(ctx.db, ctx.view),
            };
        }
    }
}

/// Whether the Java invocation `expr_id`, as overload selection or constraint
/// reduction recorded it, applies only by an unchecked conversion.
pub(super) fn invocation_is_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> bool {
    ctx.unchecked_reduction_invocations.contains(&expr_id)
        || ctx
            .in_progress
            .invocations
            .get(&expr_id)
            .is_some_and(|i| i.is_unchecked())
}

/// The type of a Java method invocation that JLS 4.8 and 15.12.2.6 erase,
/// `inferred` being the type its type arguments give it: the erasure of the
/// method's declared return type when the method is an instance member of a
/// raw type, reached from a raw receiver or a receiver that reaches the
/// method's class through a supertype named raw, and the erasure of
/// `inferred` when the invocation applies only by an unchecked conversion,
/// as javac takes it, so `<T> T pick(T t, List<String> l)` given a `String`
/// and a raw `List` stays a `String`. `None` for any other invocation.
fn erased_invocation_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
    receiver: Option<Type<'db>>,
    inferred: &InferTy<'db>,
) -> Option<Type<'db>> {
    if !super::flow::is_java(ctx) {
        return None;
    }
    let ResolvedName::Member {
        owner,
        member_index,
    } = best
    else {
        return None;
    };
    let (owner, member_index) = (*owner, *member_index);
    let is_static = ctx
        .type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
    let of_raw_type = !is_static && {
        let site = match &ctx.bwsm.body.exprs[expr_id] {
            vlie_hir::Expr::Call { receiver: None, .. } => {
                Some(super::resolve::implicit_receiver_for_owner(ctx, owner))
            }
            _ => receiver,
        };
        site.is_some_and(|site| super::overload::member_of_raw_type(ctx, owner, site))
    };
    // An unknown argument says nothing about the class an erasure keeps.
    let known_erasure = |t: Type<'db>| {
        let erased = super::overload::erasure(ctx, t);
        (!erased.has_error(ctx.db)).then_some(erased)
    };
    let erased_inferred = || match inferred {
        InferTy::Resolved(t) => known_erasure(*t),
        _ => None,
    };
    if of_raw_type {
        // JLS 4.8, 6.4.1: a generic method's own type parameters shadow the
        // class's, so erase the declared return through `erased_member_return`,
        // which resolves method type parameters under their own owner.
        return super::overload::erased_member_return(ctx, owner, member_index)
            .filter(|erased| !erased.has_error(ctx.db))
            .or_else(erased_inferred);
    }
    if is_unchecked_invocation(ctx, expr_id, best) {
        return erased_inferred();
    }
    None
}

/// The type of the call `expr_id` of `best`, its type arguments substituted
/// and, for a generic method, inferred. `receiver_type` is the class type the
/// member is reached through, which decides whether it is erased (JLS 4.8).
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub(super) fn infer_call_result<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    receiver_ty: &Option<InferTy<'db>>,
    receiver_type: Option<Type<'db>>,
    best: &ResolvedName<'db>,
    selected_candidate: Option<super::candidate::Candidate<'db>>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    type_args: &[vlie_def::TypeRef],
    applicability: super::overload::Applicability,
) -> InferTy<'db> {
    let receiver_ty = receiver_ty.clone();
    let best = best.clone();
    let arg_tys = arg_tys.to_vec();
    // A member reached through a raw type returns the erasure of its declared
    // return type, a generic method erased whole so it infers nothing (JLS
    // 4.8). Otherwise a generic method tries type-parameter substitution and
    // solving before the plain (non-generic) return-type lookup.
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = &best
        && super::overload::is_erased_by_raw_type(ctx, &best, receiver.is_none(), receiver_type)
        && let Some(ret) = super::overload::erased_member_return(ctx, *owner, *member_index)
    {
        if let Some(recv_ty) = receiver_ty.clone() {
            maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, None);
        }
        return InferTy::Resolved(ret);
    }
    // A generic method or top-level function, whatever declares it, is
    // inferred from its candidate: an unqualified call reaches the declaring
    // class's type variables through the enclosing class's own
    // parameterization (JLS 15.12.1), a qualified one through its receiver.
    let site = match receiver_ty.as_ref() {
        Some(InferTy::Resolved(t)) if is_extension_function(ctx, &best) => {
            Reached::on_value(ctx, expr_id, &best, *t).site(ctx)
        }
        Some(InferTy::Resolved(t)) => {
            super::candidate::Site::Receiver(super::candidate::Receiver::written(*t))
        }
        None if receiver.is_none() => super::candidate::Site::ImplicitSelf,
        _ => super::candidate::Site::Declared,
    };
    let candidate = selected_candidate
        .or_else(|| super::candidate::Candidate::of(ctx, &best, site))
        .map(|mut candidate| {
            candidate.called_on = receiver_type;
            candidate
        });
    let arg_tys = match &candidate {
        Some(candidate) => {
            super::unstable_smartcast::settle_arguments(ctx, expr_id, candidate, args, &arg_tys)
        }
        None => arg_tys,
    };
    match candidate.as_ref().and_then(|candidate| candidate.dispatch) {
        Some(dispatch) => ctx.in_progress.dispatch_receivers.insert(expr_id, dispatch),
        None => ctx.in_progress.dispatch_receivers.remove(&expr_id),
    };
    if let Some(candidate) = &candidate
        && let Some(generic_result) = resolve_generic_method(
            ctx,
            expr_id,
            candidate,
            &arg_tys,
            args,
            type_args,
            applicability,
        )
    {
        record_builder_bounds(ctx, expr_id, candidate, &arg_tys, args);
        if let Some(recv_ty) = receiver_ty {
            maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, Some(candidate));
        }
        return generic_result;
    }
    if let Some(candidate) = &candidate {
        if !super::flow::is_java(ctx) {
            record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
            finalize_nested_kotlin_args_against_params(
                ctx,
                &candidate.params,
                candidate.varargs,
                args,
            );
            super::callable_ref::finalize_callable_ref_args(
                ctx,
                &candidate.params,
                candidate.varargs,
                args,
            );
        }
        record_builder_bounds(ctx, expr_id, candidate, &arg_tys, args);
        crate::java_nullability::check_call_arguments_for_warning_mismatch(
            ctx,
            &candidate.params,
            candidate.varargs,
            args,
            &arg_tys,
        );
    }

    // The receiver type to substitute an inherited member's owner-class type
    // params against: the explicit receiver's own resolved type when there is
    // one, or `this`'s type for a bare call — see
    // `member_type_from_index_via_receiver`.
    let effective_receiver_ty = match &receiver_ty {
        Some(InferTy::Resolved(t)) => Some(*t),
        _ if receiver.is_none() => Some(match &best {
            ResolvedName::Member { owner, .. } => {
                super::resolve::implicit_receiver_for_owner(ctx, *owner)
            }
            _ => super::resolve::enclosing_class_type_with_identity_args(ctx),
        }),
        _ => None,
    };
    let return_ty = match &best {
        // The receiver a member extension extends says nothing about the
        // class that declares it; the candidate's dispatch receiver does.
        _ if let Some(extension) = candidate
            .as_ref()
            .filter(|candidate| candidate.extended.is_some() && candidate.cls_subst.is_some()) =>
        {
            InferTy::Resolved(extension.result.read(ctx))
        }
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if receiver_ty.is_none() && receiver.is_none() => {
            let extended = super::resolve::implicit_receiver_for_owner(ctx, *owner);
            super::resolve::member_type_on_extension_receiver(ctx, *owner, *member_index, extended)
        }
        _ => resolve_call_return_type(ctx, &best, effective_receiver_ty),
    };

    if let Some(recv_ty) = receiver_ty {
        maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, candidate.as_ref());
    }

    return_ty
}

/// An extension's receiver is an ordinary value parameter. Only a
/// non-null receiver type after the call's substitution requires a
/// platform coercion. Member dispatch always requires a non-null value.
fn maybe_emit_selected_receiver_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: &InferTy<'db>,
    selected: &ResolvedName<'db>,
    candidate: Option<&super::candidate::Candidate<'db>>,
) {
    let InferTy::Resolved(actual) = *receiver else {
        return;
    };
    if super::flow::is_java(ctx)
        || actual.nullability(ctx.db) != Nullability::Unknown
        || actual.warning_enhancement(ctx.db).is_some()
        || !ctx.check_enabled(vlie_common::DiagnosticKind::KPlatformTypeCoercion)
    {
        return;
    }
    if let Some(mut extension) = super::candidate::Candidate::extension_function(
        ctx,
        selected,
        Reached::on_value(ctx, expr_id, selected, actual).site(ctx),
    ) && let Some(&formal) = extension.params.first()
    {
        let formal = match candidate.and_then(|candidate| candidate.cls_subst.as_ref()) {
            Some((owner, solved)) => substitute_type_params(ctx, *owner, formal, solved),
            None => formal,
        };
        extension.params[0] = formal;
        let formal = match ctx.in_progress.method_type_args.get(&expr_id) {
            Some((owner, solved)) => substitute_type_params(ctx, *owner, formal, solved),
            None => {
                // A nested call can still await its enclosing target.
                // Its selected extension already has receiver constraints.
                extension
                    .type_params
                    .as_ref()
                    .and_then(|own| {
                        let solved = super::delegate::receiver_solution(ctx, &extension, actual)?;
                        Some(substitute_type_params(ctx, own.owner, formal, &solved))
                    })
                    .unwrap_or(formal)
            }
        };
        if formal.nullability(ctx.db) != Nullability::NotNull
            || crate::kotlin_view::holds_null(ctx.db, ctx.view, formal)
        {
            return;
        }
    }
    maybe_emit_platform_coercion(ctx, expr_id, receiver);
}

/// Whether `class` is an inner class, one an instance of its outer class
/// creates. A class declared in a body says so in that body alone.
pub(super) fn is_kotlin_inner_class(ctx: &InferenceContext<'_>, class: TypeId<'_>) -> bool {
    match vlie_hir::local_class_item(ctx.db, class) {
        Some(item) => item.modifiers.contains(vlie_def::Modifiers::INNER),
        None => ctx.type_decl(class).is_inner_class(ctx.db),
    }
}

/// The constructor signatures of a Kotlin classifier, separated by whether a
/// direct call may select them. Rejected signatures still type its arguments.
pub(super) struct KotlinConstructorCandidates<'db> {
    pub(super) available: Vec<super::candidate::Candidate<'db>>,
    pub(super) rejected: Vec<super::candidate::Candidate<'db>>,
    /// Constructor declarations inaccessible to a callable reference.
    pub(super) reference_hidden: Vec<(ResolvedName<'db>, vlie_def::Visibility)>,
}

/// The enclosing instance supplied to a Kotlin inner-class constructor.
/// A written receiver supplies it directly; a bare call takes the nearest
/// implicit receiver that has the inner class, including a subclass.
pub(super) fn kotlin_constructor_outer<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let enclosing = vlie_def::enclosing_instance_class_in(ctx.db, ctx.view, class)?;
    if let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[expr]
    {
        let InferTy::Resolved(qualifier) = ctx.access_receiver_ty(expr, receiver) else {
            return None;
        };
        return crate::context::enclosing_type_of(ctx.db, ctx.view, class, Some(qualifier), None);
    }
    let qualifier = super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find_map(|receiver| super::receivers::class_with_members_of(ctx, receiver, enclosing));
    crate::context::enclosing_type_of(
        ctx.db,
        ctx.view,
        class,
        qualifier,
        super::resolve::innermost_class(ctx),
    )
}

/// The accessible Kotlin constructors that can compete with functions and
/// companion invocations for the classifier's name.
pub(super) fn kotlin_constructors<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    outer: Option<Type<'db>>,
) -> Vec<super::candidate::Candidate<'db>> {
    kotlin_constructor_candidates(ctx, class, outer).available
}

/// Read the declared constructors with their class parameters open for
/// inference, with the supplied enclosing type substituted into their
/// signatures. Only selection filters inaccessible or non-instantiable
/// declarations; argument attribution can use the rejected signatures.
pub(super) fn kotlin_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    outer: Option<Type<'db>>,
) -> KotlinConstructorCandidates<'db> {
    use super::candidate::{Candidate, CandidateResult, Site, TypeArgFit};
    let decl = ctx.type_decl(class);
    let local = vlie_hir::local_class_item(ctx.db, class);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(ctx.db), |class| class.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(ctx.db), |class| class.modifiers);
    let mut result = KotlinConstructorCandidates {
        available: Vec::new(),
        rejected: Vec::new(),
        reference_hidden: Vec::new(),
    };
    let constructible = matches!(
        kind,
        vlie_def::DeclKind::Class
            | vlie_def::DeclKind::ValueClass
            | vlie_def::DeclKind::Record
            | vlie_def::DeclKind::AnnotationDecl
    );
    if !constructible && kind != vlie_def::DeclKind::Enum {
        return result;
    }
    let Some(constructors) = creation_constructors(ctx, class, true) else {
        return result;
    };
    let candidates = if let Some((_, mut candidates)) =
        diamond_constructor_candidates(ctx, class, true, outer)
    {
        candidates.retain(|candidate| {
            matches!(candidate.name, ResolvedName::Type(_))
                || constructors.candidates.contains(&candidate.name)
                || constructors
                    .hidden
                    .iter()
                    .any(|(name, _)| *name == candidate.name)
        });
        candidates
    } else if constructors.default_only {
        vec![Candidate {
            name: ResolvedName::Type(class),
            method_name: smol_str::SmolStr::new_static(vlie_def::CONSTRUCTOR_NAME),
            type_params: None,
            params: Vec::new(),
            kotlin_mapping: None,
            result: CandidateResult::declared(super::resolve::identity_class_type(ctx, class)),
            varargs: false,
            polymorphic_signature: false,
            throws: Vec::new(),
            thrown: Vec::new(),
            accessible: true,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        }]
    } else {
        constructors
            .candidates
            .iter()
            .chain(constructors.hidden.iter().map(|(name, _)| name))
            .filter_map(|name| Candidate::of(ctx, name, Site::ImplicitSelf))
            .collect()
    };
    let direct = constructible && !modifiers.is_sealed();
    let kotlin_source =
        !matches!(class.origin(ctx.db), DeclOrigin::Bytecode) && !owner_is_java(ctx, class);
    for mut candidate in candidates {
        let visibility = match candidate.name {
            ResolvedName::Member { member_index, .. } => match &local {
                Some(item) => match item.members.get(member_index as usize) {
                    Some(vlie_def::MemberItem::Constructor(ctor)) => Some(ctor.visibility),
                    _ => None,
                },
                None => decl
                    .member(ctx.db, member_index)
                    .map(|member| member.visibility),
            },
            ResolvedName::Type(_) => Some(vlie_def::Visibility::Public),
            _ => None,
        };
        // A Kotlin sealed class's default constructor is protected. A
        // reference can also reach a protected constructor from a subclass,
        // where an ordinary creation call could only be a super-call.
        let reference_hidden = if kotlin_source
            && (visibility == Some(vlie_def::Visibility::Protected)
                || visibility == Some(vlie_def::Visibility::Public) && modifiers.is_sealed())
        {
            super::resolve::member_access_denied(ctx, class, vlie_def::Visibility::Protected)
                .then_some(vlie_def::Visibility::Protected)
        } else {
            constructors
                .hidden
                .iter()
                .find_map(|(name, visibility)| (*name == candidate.name).then_some(*visibility))
        };
        if let Some(visibility) = reference_hidden {
            result
                .reference_hidden
                .push((candidate.name.clone(), visibility));
        }
        // Constructor parameters and their bounds can name the enclosing
        // class's type parameters, independently of the inner class's own.
        for param in &mut candidate.params {
            *param = crate::context::substitute_enclosing(ctx.db, outer, *param);
        }
        if let Some(own) = &mut candidate.type_params {
            for bounds in &mut own.bounds {
                for bound in bounds {
                    *bound = crate::context::substitute_enclosing(ctx.db, outer, *bound);
                }
            }
        }
        if direct
            && (matches!(candidate.name, ResolvedName::Type(_))
                || constructors.candidates.contains(&candidate.name))
        {
            result.available.push(candidate);
        } else {
            result.rejected.push(candidate);
        }
    }
    result
}

/// The object or companion that can answer a call of a classifier's name.
pub(super) fn classifier_invoke_receiver<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let kind = vlie_hir::local_class_item(ctx.db, class)
        .as_ref()
        .map_or_else(
            || ctx.type_decl(class).kind(ctx.db),
            |class| class.kind.into(),
        );
    let callable = match kind {
        vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject => class,
        _ => vlie_def::companion_type_id_in(ctx.db, ctx.view, class)?,
    };
    Some(super::resolve::identity_class_type(ctx, callable))
}

/// Whether the classifier can answer through a SAM constructor or the
/// invoke operator of its object or companion.
pub(super) fn classifier_fallback_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) -> bool {
    sam_constructor_applicable(ctx, call, class)
        || classifier_invoke_receiver(ctx, class)
            .is_some_and(|value| super::invoke::invoke_applicable(ctx, call, value))
}

/// The attributed argument must implement the function type of the SAM
/// constructor, using the same target as callback attribution.
fn sam_constructor_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) -> bool {
    let [argument] = call.arg_tys else {
        return false;
    };
    let written = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let Some(target) = super::func::sam_constructor_parameter(ctx, class, &written) else {
        return false;
    };
    crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view)
        .with_sam_rule(ctx.sam_rule())
        .is_assignable(super::overload::arg_type(ctx, argument), target)
}

/// Settles the unstable smart cast of the argument of `call` against the
/// function type that the SAM constructor of `class` takes.
fn settle_sam_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) {
    let [argument] = call.args else {
        return;
    };
    let written = super::overload::explicit_type_args_at(ctx, call.expr_id);
    // A target of unknown parts can't tell whether it needs the smart cast.
    if let Some(target) = super::func::sam_constructor_parameter(ctx, class, &written)
        && !target.has_error(ctx.db)
    {
        super::unstable_smartcast::settle_for_target(ctx, *argument, target);
    }
}

/// [`infer_constructor_call`] for the class `tid` a call names. `None` when
/// [`Pass::Declared`] finds that neither a constructor nor an `invoke` takes
/// the arguments.
fn type_class_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
) -> Option<InferTy<'db>> {
    let takes_call = call.pass == Pass::Final
        || super::bare_call::is_applicable(ctx, call, &Reached::declared(ResolvedName::Type(tid)));
    takes_call.then(|| infer_constructor_call(ctx, call, tid, None))
}

/// The type of `call`, a Kotlin call of the name of the class `tid`.
///
/// An accessible constructor that takes the arguments comes first, then the
/// functional-interface constructor, then the `invoke` operator of the
/// object the name stands for: the class's companion, or the class itself
/// when it is an object. When none takes them, the call is a wrong use of
/// the class:
///
/// - K14032 for a sealed class and K14031 for an abstract one, which a call
///   can't create even with a constructor that fits
///   (`ObjectConstructorError`'s abstract-class facet).
/// - K14035 for an object or an interface whose companion has no `invoke`
///   either. A `fun interface`, or a Java interface with one abstract
///   method, is called with the function that implements it.
/// - K04002 for a class whose every constructor is hidden from here.
pub(super) fn infer_constructor_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
    selected: Option<&super::candidate::Candidate<'db>>,
) -> InferTy<'db> {
    let expr_id = call.expr_id;
    // A reattributed call can reach the class after taking a factory.
    ctx.in_progress.call_resolutions.remove(expr_id);
    let name = ctx.selected_name_range(expr_id);
    super::resolve::report_inaccessible_type(ctx, tid, name);
    let decl = ctx.type_decl(tid);
    let local = vlie_hir::local_class_item(ctx.db, tid);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(ctx.db), |class| class.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(ctx.db), |class| class.modifiers);
    let is_class = matches!(
        kind,
        vlie_def::DeclKind::Class | vlie_def::DeclKind::ValueClass | vlie_def::DeclKind::Record
    );
    let annotation = kind == vlie_def::DeclKind::AnnotationDecl && !owner_is_java(ctx, tid);
    let constructible = is_class || annotation;
    let outer = kotlin_constructor_outer(ctx, expr_id, tid);
    let class = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer,
        },
        Nullability::NotNull,
    ));
    let constructors = constructible
        .then(|| creation_constructors(ctx, tid, true))
        .flatten();
    let selection = selected.is_none().then(|| {
        let candidates = kotlin_constructors(ctx, tid, outer);
        let witnesses = super::overload::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        );
        super::kotlin_call::KotlinSelection::of_candidates(
            ctx,
            candidates,
            call.expr_id,
            call.arg_tys,
            call.args,
            &witnesses,
        )
    });
    if let Some(selection) = &selection {
        super::kotlin_call::kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            selection,
            call.arg_tys,
            None,
        );
    }
    let selected = selected.or_else(|| {
        selection
            .as_ref()
            .and_then(|selection| selection.applicable_candidate())
    });
    let constructs = selected.is_some_and(|candidate| candidate.accessible);
    if !constructs && sam_constructor_applicable(ctx, call, tid) {
        settle_sam_argument(ctx, call, tid);
        let expected = ctx.current_expected().cloned();
        let has_interface_target = expected
            .and_then(|ty| match ctx.table.shallow_resolve(ty) {
                InferTy::Resolved(ty) => Some(ty),
                _ => None,
            })
            .is_some_and(|ty| {
                matches!(
                    ty.kind(ctx.db),
                    TypeKind::Applied { base, args, .. } if *base == tid && !args.is_empty()
                )
            });
        let inferred = if has_interface_target {
            class
        } else {
            infer_sam_constructor_type(ctx, tid, call.type_args, call.args).unwrap_or(class)
        };
        return crate::java_nullability::infer_sam_constructor_call(
            ctx,
            expr_id,
            tid,
            inferred,
            call.type_args,
            call.args,
        );
    }
    if !constructs
        && let Some(value) = classifier_invoke_receiver(ctx, tid)
        && super::invoke::invoke_applicable(ctx, call, value)
        && let Some(result) = super::invoke::value_call(ctx, call, value)
    {
        return result;
    }
    let wrong_use = match kind {
        _ if is_class && modifiers.is_sealed() => {
            Some(vlie_common::DiagnosticKind::KSealedClassInstantiated)
        }
        _ if is_class && modifiers.contains(vlie_def::Modifiers::ABSTRACT) => {
            Some(vlie_common::DiagnosticKind::KAbstractClassInstantiated)
        }
        vlie_def::DeclKind::Object
        | vlie_def::DeclKind::CompanionObject
        | vlie_def::DeclKind::Interface
            if object_or_interface_call_is_illegal(ctx, tid, &class) =>
        {
            Some(vlie_common::DiagnosticKind::KObjectOrInterfaceInstantiated)
        }
        _ => None,
    };
    if let Some(kind) = wrong_use {
        let args = if kind == vlie_common::DiagnosticKind::KObjectOrInterfaceInstantiated {
            tid.fqn(ctx.db).class_path.last().cloned()
        } else {
            None
        };
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                kind,
                ctx.expr_diagnostic_range(expr_id),
                args,
            ));
        return ctx.error_ty();
    }
    if let Some(selection) = &selection {
        selection.record_navigation_candidates(
            ctx,
            expr_id,
            selection
                .candidates()
                .map(|candidate| candidate.name.clone()),
        );
    }
    let Some(constructors) = constructors else {
        if matches!(
            kind,
            vlie_def::DeclKind::Interface | vlie_def::DeclKind::FunInterface
        ) && !super::flow::is_java(ctx)
        {
            let inferred = infer_sam_constructor_type(ctx, tid, call.type_args, call.args);
            let has_error_arg = call
                .arg_tys
                .iter()
                .any(|arg| super::overload::arg_type(ctx, arg).has_error(ctx.db));
            if inferred.is_none()
                && !has_error_arg
                && let Some(target) = super::func::sam_constructor_parameter(
                    ctx,
                    tid,
                    &super::overload::explicit_type_args_at(ctx, call.expr_id),
                )
                && !target.has_error(ctx.db)
            {
                let diagnostic = if call.args.len() != 1 {
                    let supplied = smol_str::format_smolstr!("{} were", call.args.len());
                    vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KInvalidArgumentCount,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            smol_str::SmolStr::new(call.method_name),
                            smol_str::SmolStr::new_static("1 argument"),
                            supplied,
                        ],
                    )
                } else {
                    vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KInapplicableCandidate,
                        ctx.expr_diagnostic_range(expr_id),
                        [smol_str::SmolStr::new(call.method_name)],
                    )
                };
                ctx.in_progress.diagnostics.push(diagnostic);
            }
            return crate::java_nullability::infer_sam_constructor_call(
                ctx,
                call.expr_id,
                tid,
                inferred.unwrap_or(class),
                call.type_args,
                call.args,
            );
        }
        return class;
    };
    if let Some(constructor) = selected {
        let arg_tys = super::unstable_smartcast::settle_arguments(
            ctx,
            expr_id,
            constructor,
            call.args,
            call.arg_tys,
        );
        let call = &ReceiverCall {
            arg_tys: &arg_tys,
            ..*call
        };
        crate::java_nullability::check_call_arguments_for_warning_mismatch(
            ctx,
            &constructor.params,
            constructor.varargs,
            call.args,
            call.arg_tys,
        );
        if !ctx.in_progress.call_candidates.contains_key(&expr_id) {
            match constructor.name {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => {
                    ctx.in_progress
                        .constructor_resolutions
                        .insert(expr_id, (owner, member_index));
                }
                ResolvedName::Type(owner) => {
                    ctx.in_progress
                        .path_resolutions
                        .insert(expr_id, ResolvedName::Type(owner));
                }
                _ => {}
            }
        }
        let generic = generic_class_type(ctx, call, tid, constructor);
        if !super::flow::is_java(ctx) {
            record_builder_bounds(ctx, expr_id, constructor, call.arg_tys, call.args);
        }
        if let Some(generic) = generic {
            return generic;
        }
        if !super::flow::is_java(ctx) {
            record_kotlin_invocation_facts(ctx, call.expr_id, constructor, call.args, None, None);
        }
        return class;
    }
    if report_unavailable_api_constructors(ctx, name, call.method_name, &constructors) {
        return ctx.error_ty();
    }
    if !report_hidden_constructors(ctx, call, tid, &constructors)
        && let Some(selection) = &selection
        && !super::kotlin_call::diagnose_kt_mapping_errors(
            ctx,
            call.expr_id,
            call.method_name,
            selection,
            call.args,
            call.arg_tys,
        )
    {
        super::kotlin_call::diagnose_kt_nullability_arg_errors(
            ctx,
            selection,
            call.args,
            call.arg_tys,
        );
    }
    class
}

/// Infer the interface type arguments from a Kotlin SAM constructor's function
/// argument. Inapplicable expected types cannot dictate this solution.
fn infer_sam_constructor_type<'db>(
    ctx: &mut InferenceContext<'db>,
    tid: TypeId<'db>,
    type_args: &[vlie_def::TypeRef],
    args: &[ExprId<'db>],
) -> Option<InferTy<'db>> {
    if !type_args.is_empty() {
        return None;
    }
    let Ok(count) = u16::try_from(vlie_hir::class_type_params(ctx.db, ctx.view, tid).len()) else {
        return None;
    };
    if count == 0 {
        return None;
    }
    let [lambda_expr] = args else {
        return None;
    };
    let identity = super::resolve::identity_class_type(ctx, tid);
    let function = super::func::function_type(identity, ctx)?;
    let sam_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: function.receiver,
            params: function.params.into_boxed_slice(),
            ret: function.ret,
            suspend: function.suspend,
        },
        Nullability::NotNull,
    );
    let lambda_ty = ctx
        .table
        .resolve_completely(ctx.expr_ty(*lambda_expr), None, ctx.db);
    if lambda_ty.has_error(ctx.db) {
        return None;
    }
    let declared_bounds: Vec<Vec<Type<'db>>> = (0..count)
        .map(|i| resolve_type_param_bound_types(ctx, tid, i))
        .collect();
    let joined: Vec<_> = super::kotlin_call::joint_argument(ctx, *lambda_expr, sam_fn)
        .map(|kind| super::solve::Joined { pair: 0, kind })
        .into_iter()
        .collect();
    let problem = super::solve::Problem {
        call: None,
        owner: tid,
        declared_bounds,
        pairs: vec![(sam_fn, lambda_ty)],
        return_target: None,
        recorded: Vec::new(),
        exact: Vec::new(),
        mode: crate::infer::CompletionMode::Kotlin(crate::infer::KotlinCompletionMode::Full),
        exceptions: Default::default(),
    };
    let sol = super::solve::solve_kotlin_call(
        ctx,
        &problem,
        &joined,
        identity,
        super::solve::KotlinCallMode::Full,
    );
    if sol.inconsistent || sol.unsettled {
        return None;
    }
    let solved = sol.types_or_error(ctx.db);
    if solved.iter().any(|t| t.has_error(ctx.db)) {
        return None;
    }
    Some(InferTy::Resolved(substitute_type_params(
        ctx, tid, identity, &solved,
    )))
}

/// The type of the Kotlin constructor call `call` of the generic class
/// `tid`, using the chosen `constructor`. Its type arguments are the ones
/// the call writes, or those its arguments and its target give. One that
/// they leave unknown is the error type in its place, so the others are kept:
/// Kotlin has no raw types, and `Pair("a", emptyList())` is a `Pair` of a
/// `String` and a `List` whatever the list holds. `None` when `tid` isn't
/// generic or the call writes another number of type arguments.
fn generic_class_type<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
    constructor: &super::candidate::Candidate<'db>,
) -> Option<InferTy<'db>> {
    let count = vlie_hir::class_type_params(ctx.db, ctx.view, tid).len();
    if count == 0 || !call.type_args.is_empty() && call.type_args.len() != count {
        return None;
    }
    resolve_generic_method(
        ctx,
        call.expr_id,
        constructor,
        call.arg_tys,
        call.args,
        call.type_args,
        super::overload::Applicability::Applies,
    )
}

/// K14035: whether the call syntax on the `object` or `interface` `tid`, of
/// the type `class`, has no legitimate interpretation: its own body declares
/// no `operator fun invoke` and no companion object with one, declared or
/// inherited, which may take other arguments, and it is no interface a
/// function implements. A Kotlin type from a class file has no member data
/// here, so it is never reported.
fn object_or_interface_call_is_illegal<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    class: &InferTy<'db>,
) -> bool {
    use vlie_def::{ClassKind, MemberItem, locate_class_path, navigate_class_item};
    let is_java_functional = owner_is_java(ctx, tid)
        && matches!(class, InferTy::Resolved(ty)
            if super::func::extract_sam_signature(*ty, ctx).is_some());
    let DeclOrigin::Source(file) = tid.origin(ctx.db) else {
        // A Java interface can declare no companion or `operator` member, so
        // its class file says enough.
        return owner_is_java(ctx, tid)
            && ctx.type_decl(tid).kind(ctx.db) == vlie_def::DeclKind::Interface
            && !is_java_functional;
    };
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    let fqn = tid.fqn(ctx.db);
    let Some(item) =
        locate_class_path(tree, &fqn.class_path).and_then(|loc| navigate_class_item(tree, &loc))
    else {
        return false;
    };
    let declares_invoke = |member: &MemberItem| {
        matches!(member, MemberItem::Method(f)
            if f.name.as_str() == ConventionName::Invoke.as_str()
                && f.modifiers.contains(vlie_def::Modifiers::OPERATOR))
    };
    let answers_calls = item.members.iter().any(|m| match m {
        MemberItem::Nested(c) => {
            c.kind == ClassKind::CompanionObject
                && (c.superclass.is_some()
                    || !c.interfaces.is_empty()
                    || c.members.iter().any(declares_invoke))
        }
        _ => declares_invoke(m),
    });
    !answers_calls && !is_java_functional
}

/// K06017: check the resolved callee `best` for an ambiguous `context(...)`
/// argument. Reads the callee's declared context parameters (if any) from the
/// item tree, resolves each one's type, and — for each required type — counts
/// how many of the *enclosing* context parameters (the function/method
/// currently under inference; see [`super::resolve::enclosing_context_params`])
/// are subtypes of it. Zero enclosing context parameters, or a callee with no
/// `context(...)` clause, is a silent no-op (respectively: not this card's
/// concern, and nothing to check). More than one match for any single required
/// type reports the diagnostic once and stops — one ambiguous requirement is
/// enough to flag the call.
pub(super) fn check_ambiguous_context_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee_context_params: &[Type<'db>],
) {
    if callee_context_params.is_empty() {
        return;
    }

    let enclosing = super::resolve::enclosing_context_params(ctx);
    if enclosing.is_empty() {
        return;
    }
    let enclosing_tys: Vec<Type<'db>> = enclosing
        .iter()
        .map(|p| resolve_type_ref_impl(ctx.db, ctx.fim(), &p.type_ref))
        .collect();

    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    for &required_ty in callee_context_params {
        if matches!(required_ty.kind(ctx.db), TypeKind::Error) {
            continue;
        }
        let match_count = enclosing_tys
            .iter()
            .filter(|t| {
                !matches!(t.kind(ctx.db), TypeKind::Error) && checker.is_subtype(**t, required_ty)
            })
            .count();
        if match_count > 1 {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::KAmbiguousContextArgument,
                    ctx.expr_diagnostic_range(expr_id),
                ));
            return;
        }
    }
}

/// The invocation type of a call to the generic method `candidate` (JLS
/// 18.5.2): its own type parameters inferred from the arguments, the
/// call's target and what a builder lambda's body recorded, or taken from
/// the call's explicit type arguments, which only have to meet their
/// declared bounds (JLS 15.12.2.1), and substituted into its result type.
/// Every origin of the method is inferred here alike, from the candidate
/// alone (ADR-0704). `None` when `candidate` isn't generic.
fn resolve_generic_method<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    // Explicit type-witness arguments from the call site itself
    // (`Either.<String, Integer> right(1)`), resolved against the *caller's*
    // imports — empty for an ordinary (inferred) generic call.
    call_type_args: &[vlie_def::TypeRef],
    // What the call's diagnosis, when it ran first, found of its selection.
    applicability: super::overload::Applicability,
) -> Option<InferTy<'db>> {
    ctx.postponed_branch_results.remove(&expr_id);
    let own = candidate.type_params.as_ref()?;
    let tp_owner = own.owner;
    let param_types: Vec<Type<'db>> = candidate.params.clone();
    let ret_ty = candidate.result.read(ctx);
    // §18.1.3: each type parameter's declared bounds, with the callee's own
    // placeholders intact so an F-bounded parameter bounds itself.
    let declared_bounds: Vec<Vec<Type<'db>>> = own.bounds.clone();

    // JLS §15.12.2.1: explicit type arguments (`Foo.<String, Integer>bar(1)`)
    // are not inferred; they only have to satisfy their declared bounds.
    // Written at the call, so resolved against the caller's imports. A count
    // that does not match the method's type parameters is an arity mismatch,
    // diagnosed elsewhere, and falls through to ordinary inference.
    if call_type_args.len() == own.names.len()
        && (super::flow::is_java(ctx)
            || !call_type_args
                .iter()
                .any(super::overload::inferred_type_witness))
    {
        // Resolved through the scope the witness was written in, not the import
        // map alone (JLS §6.5.5.1): a member type of the enclosing class is
        // invisible to imports, and one of the enclosing *method's* own type
        // parameters (`TreeMap.<K, V> empty()` inside a `static <K, V>` method)
        // is not a type at all — either way an `Error` witness substitutes
        // straight into the return type.
        let at = ctx.expr_position(expr_id);
        let raw_witnesses: Vec<Type<'db>> = call_type_args
            .iter()
            .map(|tr| super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at))
            .collect();
        let callee_is_java = match &candidate.name {
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            } => owner_is_java(ctx, *owner),
            _ => false,
        };
        let witnesses = crate::java_nullability::adapt_explicit_java_type_args(
            ctx,
            callee_is_java,
            &raw_witnesses,
        );
        let sol = super::solve::solve(
            ctx,
            &super::solve::Problem {
                call: None,
                owner: tp_owner,
                declared_bounds,
                pairs: Vec::new(),
                return_target: None,
                recorded: Vec::new(),
                exact: witnesses
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| u16::try_from(i).ok().map(|idx| (idx, *t)))
                    .collect(),
                mode: if super::flow::is_java(ctx) {
                    crate::infer::CompletionMode::Full
                } else {
                    crate::infer::CompletionMode::Kotlin(crate::infer::KotlinCompletionMode::Full)
                },
                exceptions: Default::default(),
            },
        );
        if let Some(ty) = finish_unsettled_generic_call(ctx, expr_id, tp_owner, ret_ty, &sol) {
            return Some(ty);
        }
        // With every type argument written, only the declared bounds can
        // contradict them, whichever variable a conflict surfaces on. A
        // Java call's selection already found so and made the method
        // inapplicable (`with_explicit_type_args`): the call is typed
        // through it only to recover, and its diagnosis reports it, J11011
        // for a lone candidate and J11002 among others.
        if sol.inconsistent {
            if !super::flow::is_java(ctx) {
                report_inference_failure(ctx, expr_id, true);
            }
        } else {
            ctx.in_progress
                .method_type_args
                .insert(expr_id, (tp_owner, witnesses.clone()));
            let substituted_params: Vec<Type<'db>> = param_types
                .iter()
                .map(|p| substitute_type_params(ctx, tp_owner, *p, &witnesses))
                .collect();
            if !super::flow::is_java(ctx) {
                let substituted_vararg = candidate_vararg_element(ctx, candidate)
                    .map(|elem| substitute_type_params(ctx, tp_owner, elem, &witnesses));
                record_kotlin_invocation_facts(
                    ctx,
                    expr_id,
                    candidate,
                    args,
                    Some(&substituted_params),
                    substituted_vararg,
                );
                finalize_nested_kotlin_args_against_params(
                    ctx,
                    &substituted_params,
                    candidate.varargs,
                    args,
                );
                super::callable_ref::finalize_callable_ref_args(
                    ctx,
                    &substituted_params,
                    candidate.varargs,
                    args,
                );
            }
            crate::java_nullability::check_call_arguments_for_warning_mismatch(
                ctx,
                &substituted_params,
                candidate.varargs,
                args,
                arg_tys,
            );
        }
        return Some(InferTy::Resolved(substitute_type_params(
            ctx, tp_owner, ret_ty, &witnesses,
        )));
    }

    let is_vararg = candidate.varargs;
    let mut arg_concrete: Vec<Type<'db>> = arg_tys
        .iter()
        .map(|a| ctx.table.resolve_completely(a.clone(), None, ctx.db))
        .collect();
    // A Java invocation defers its poly arguments to its check phase
    // (ADR-0707).
    if super::flow::is_java(ctx) {
        return super::java_call::infer_generic_invocation(
            ctx,
            expr_id,
            candidate,
            &arg_concrete,
            args,
            applicability,
        )
        .map(|inferred| inferred.ty);
    }
    // Each attribution owns its deferred diagnostics, including a retry of
    // a candidate whose attempted suspension could not retain its problem.
    ctx.kotlin_nested_no_information.remove(&expr_id);
    for (i, &arg) in args.iter().enumerate() {
        if let Some(formal) = super::callable_ref::formal_for_arg(ctx, &param_types, is_vararg, i)
            && let Some(actual) = arg_concrete.get_mut(i)
        {
            let fit = super::callable_ref::check_against_target(ctx, arg, formal);
            *actual = fit.constraint_type(ctx, arg, formal, *actual);
            if let Some(adapted) =
                super::integer_literal::contextual_lambda_type(ctx, arg, formal, *actual)
                && super::kotlin_call::has_lambda_return_resolution(ctx, &candidate.name)
            {
                *actual = adapted;
            }
        }
    }
    type_literals_by_references(ctx, &param_types, args, arg_tys, &mut arg_concrete);
    let mut pairs = super::solve::argument_pairs(ctx, &param_types, &arg_concrete, is_vararg);
    let joined: Vec<_> = args
        .iter()
        .zip(&pairs)
        .enumerate()
        .filter_map(|(i, (&arg, &(formal, _)))| {
            super::kotlin_call::joint_argument(ctx, arg, formal)
                .map(|kind| super::solve::Joined { pair: i, kind })
        })
        .collect();
    let receiver = extension_constraint(ctx, candidate, expr_id);
    // A receiver of unknown type and an argument the candidate has no
    // parameter for have their own report, and kotlinc infers nothing from
    // the arguments of a call it can't map.
    let ill_formed = receiver.is_some_and(|(_, actual)| actual.has_error(ctx.db))
        || (!is_vararg && args.len() > param_types.len());
    pairs.extend(receiver);
    // The formals whose actual says something about them, be it that its own
    // type is in error. `null`, a function literal without a type of its own,
    // and a partially completed nested call joined into this solve say nothing
    // unreadable (joined calls participate directly in the constraint system).
    let is_clean_joined = |pair: usize| {
        joined.iter().any(|j| {
            j.pair == pair
                && !matches!(
                    &j.kind,
                    super::solve::JoinedKind::Call(nested)
                        if nested_call_has_error_arg(ctx, nested)
                )
        })
    };
    // A function literal's inputs can be unknown only because the call hasn't
    // given them yet. Any other value of a function type has them already.
    let is_literal = |pair: usize| {
        args.get(pair)
            .is_some_and(|&arg| matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. }))
    };
    let unread: Vec<Type<'db>> = pairs
        .iter()
        .enumerate()
        .filter(|(k, (_, actual))| {
            !is_clean_joined(*k)
                && match actual.kind(ctx.db) {
                    TypeKind::Never => false,
                    TypeKind::Function {
                        receiver, params, ..
                    } if is_literal(*k) => {
                        let input_has_error = receiver.is_some_and(|r| r.has_error(ctx.db))
                            || params.iter().any(|p| p.has_error(ctx.db));
                        let typed_lambda = args
                            .get(*k)
                            .is_some_and(|&arg| ctx.in_progress.expr_tys.get(arg).is_some());
                        (!actual.has_error(ctx.db) || (!input_has_error && typed_lambda))
                            && !type_contains_any_postponed(ctx, *actual)
                    }
                    // The variable of a builder lambda around the call, as
                    // for `fun <E> Sink<E>.sorted()` on the builder.
                    _ => true,
                }
        })
        .map(|(_, (formal, _))| *formal)
        .collect();
    // An argument of unknown type fits every overload, so it can't tell which
    // one the call means, and the chosen one's type parameters may not be the
    // ones the call has. A function literal's own type says nothing here.
    let has_unknown_argument = pairs.iter().enumerate().any(|(k, (_, actual))| {
        !is_clean_joined(k)
            && !(is_literal(k) && matches!(actual.kind(ctx.db), TypeKind::Function { .. }))
            && actual.has_error(ctx.db)
    });

    // A Kotlin function's declared return type can constrain the call through
    // this frame. The fallback return inference variable can leave the frame
    // unresolved. K10003 is checked only when there is no frame or when
    // nested completion supplies the necessary information.
    let delegate_target = super::delegate::return_constraint(ctx, expr_id, ret_ty);
    let cast_target = ctx.kotlin_cast_targets.get(&expr_id).copied().filter(|_| {
        // FIR isFunctionForExpectTypeFromCastFeature: one own type parameter
        // returned directly, never used in a value or extension receiver
        // parameter. Explicit witnesses already instantiate the invocation.
        let is_result = matches!(ret_ty.kind(ctx.db), TypeKind::TypeParam { owner, index: 0 }
            if *owner == tp_owner);
        call_type_args.is_empty()
            && own.names.len() == 1
            && is_result
            && !param_types
                .iter()
                .any(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            && !candidate
                .extended
                .is_some_and(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            && !candidate.kotlin_mapping.as_ref().is_some_and(|mapping| {
                mapping.omitted_defaults != 0
                    || mapping
                        .vararg_element
                        .is_some_and(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            })
    });
    let has_expected_context = delegate_target.is_some()
        || cast_target.is_some()
        || matches!(ctx.expected(), Expected::Type(_));
    let return_target = delegate_target
        .or_else(|| cast_target.map(|expected| (ret_ty, expected)))
        .or_else(|| {
            ctx.current_expected()
                .cloned()
                .map(|expected| (ret_ty, ctx.table.resolve_completely(expected, None, ctx.db)))
        })
        .map(|(result, expected)| (result, ctx.pcla.substitute_fixed(ctx.db, expected)));
    let target = return_target.map(|(_, expected)| expected);

    // PCLA (`SPC-0580`, "Postponed atoms and nested poly expressions"): a type
    // parameter that a lambda argument declares in its receiver or return
    // position is also bounded from below by what that lambda's body recorded
    // — the calls made against a builder receiver, or the body's own return
    // type.
    let n = own.names.len();
    let mut recorded_bounds: Vec<(InferVarId, Bound<'db>)> = Vec::new();
    let mut builder_args: Vec<Vec<ExprId<'db>>> = Vec::with_capacity(n);
    for i in 0..n {
        let Ok(param_idx) = u16::try_from(i) else {
            builder_args.push(Vec::new());
            continue;
        };
        let builders = builder_lambda_args_for(ctx, param_idx, tp_owner, &param_types, args);
        let is_postponed = !builders.is_empty()
            || !return_position_lambda_args_for(ctx, param_idx, tp_owner, &param_types, args)
                .is_empty();
        if is_postponed {
            if ctx.kotlin_branch_results.contains(&expr_id)
                && ret_ty.mentions_type_param(ctx.db, tp_owner, param_idx)
            {
                ctx.postponed_branch_results.insert(expr_id);
            }
            if let Ok(pcla_idx) = u8::try_from(i) {
                let id = ctx.pcla.variable(expr_id, u16::from(pcla_idx));
                recorded_bounds.extend(ctx.pcla.bounds(id).map(|bound| (id, bound)));
            }
        }
        builder_args.push(builders);
    }

    recorded_bounds.extend(ctx.pcla.body_bounds(ctx, expr_id));
    let given: Vec<Type<'db>> = pairs
        .iter()
        .map(|(_, actual)| *actual)
        .chain(target)
        .collect();
    let args_interact_with_postponed = pairs.iter().any(|(formal, actual)| {
        type_contains_outer_postponed(ctx, *actual, expr_id)
            || type_contains_outer_postponed(ctx, *formal, expr_id)
    }) || recorded_bounds
        .iter()
        .any(|(_, bound)| type_contains_outer_postponed(ctx, bound.ty, expr_id));
    let target_interacts_with_postponed =
        target.is_some_and(|t| type_contains_outer_postponed(ctx, t, expr_id));
    let in_argument_position = (ctx.call_arguments.contains(&expr_id)
        || ctx.lambda_results.contains(&expr_id)
        || (ctx.kotlin_branch_results.contains(&expr_id)
            && matches!(ret_ty.kind(ctx.db), TypeKind::TypeParam { owner, .. } if *owner == tp_owner)))
        && !ctx.call_receivers.contains(&expr_id);
    let has_pending_callbacks = args
        .iter()
        .any(|&arg| is_callback_argument(ctx, arg) && ctx.in_progress.expr_tys.get(arg).is_none());
    let proper_target =
        target.is_some_and(|t| !t.has_error(ctx.db) && !type_contains_any_postponed(ctx, t));
    let kotlin_call_mode = if has_pending_callbacks && in_argument_position && !proper_target {
        super::solve::KotlinCallMode::Partial
    } else if in_argument_position && !proper_target && !args_interact_with_postponed {
        // A target that is still open only through the enclosing call's own
        // variables leaves the argument to that call's constraint system.
        super::solve::KotlinCallMode::AutoPartial
    } else if args_interact_with_postponed || target_interacts_with_postponed {
        super::solve::KotlinCallMode::PclaPostponedCall
    } else {
        super::solve::KotlinCallMode::Full
    };
    let exceptions = super::solve::Exceptions {
        throws: candidate.throws.clone(),
        callbacks: super::solve::callback_exceptions(ctx, &param_types, args),
    };
    let exact = if call_type_args.len() == own.names.len() {
        let at = ctx.expr_position(expr_id);
        let raw = super::overload::explicit_type_arg_types(ctx, call_type_args, at);
        let callee_is_java = super::kotlin_call::candidate_is_java(ctx, &candidate.name);
        crate::java_nullability::adapt_explicit_java_type_args(ctx, callee_is_java, &raw)
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !super::overload::inferred_type_witness(&call_type_args[*i]))
            .filter_map(|(i, ty)| u16::try_from(i).ok().map(|idx| (idx, ty)))
            .collect()
    } else {
        Vec::new()
    };
    let mut problem = super::solve::Problem {
        call: Some(expr_id),
        owner: tp_owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: recorded_bounds,
        exact,
        mode: crate::infer::CompletionMode::Kotlin(crate::infer::KotlinCompletionMode::Full),
        exceptions,
    };
    let jointly_inferred = !joined.is_empty();
    let mut sol = super::solve::solve_kotlin_call(ctx, &problem, &joined, ret_ty, kotlin_call_mode);

    // K2 PCLA: when a postponed variable carries both forward lower/equal
    // bounds from builder calls (e.g., `add(1)` -> `Int <: E`) and reverse
    // upper bounds from inner expected-type statements (e.g.,
    // `val s: CharSequence = get(0)` -> `E <: CharSequence`) that contradict,
    // settle from the forward bounds (`E := Int`) and let the deferred
    // inner-statement assignability check report `K08001` at `get(0)`.
    if sol.inconsistent
        && !sol.completed_partially
        && problem
            .recorded
            .iter()
            .any(|(_, bound)| bound.kind == BoundKind::Upper)
        && problem
            .recorded
            .iter()
            .any(|(_, bound)| bound.kind != BoundKind::Upper)
    {
        let recorded = problem.recorded.clone();
        problem.recorded.retain(|(_, bound)| {
            bound.kind != BoundKind::Upper || bound.source.is_from_declared_bound()
        });
        let retry =
            super::solve::solve_kotlin_call(ctx, &problem, &joined, ret_ty, kotlin_call_mode);
        if retry.inconsistent {
            problem.recorded = recorded;
        } else {
            sol = retry;
        }
    }
    if let Some(ty) = finish_unsettled_generic_call(ctx, expr_id, tp_owner, ret_ty, &sol) {
        return Some(ty);
    }
    if sol.completed_partially {
        if !sol.inconsistent {
            // Preserve the selected declaration and its mapped parameter
            // types while the invocation waits on an enclosing candidate.
            // Its joint completion will publish the instantiation; lowering
            // substitutes that final solution into these declaration facts.
            if !ctx.in_progress.reported_calls.contains(&expr_id) {
                record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
                if let Some(fact) = ctx.kotlin_invocations.get_mut(&expr_id) {
                    fact.awaits_completion = true;
                }
            }
            let exact: Vec<(u16, Type<'db>)> = sol
                .types
                .iter()
                .enumerate()
                .filter_map(|(i, ty)| Some((u16::try_from(i).ok()?, (*ty)?)))
                .collect();
            ctx.nested_calls.insert(
                expr_id,
                super::solve::NestedCall {
                    call: expr_id,
                    owner: tp_owner,
                    declared_bounds: problem.declared_bounds.clone(),
                    pairs: problem.pairs.clone(),
                    joined: joined.clone(),
                    ret: ret_ty,
                    throws: Vec::new(),
                    exact,
                    recorded: problem.recorded.clone(),
                    pending: args
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &arg)| {
                            (is_callback_argument(ctx, arg)
                                && ctx.in_progress.expr_tys.get(arg).is_none())
                            .then_some((i, arg))
                        })
                        .collect(),
                },
            );
        } else {
            ctx.nested_calls.remove(&expr_id);
        }
    } else {
        if !sol.inconsistent {
            super::kotlin_call::record_nested(ctx, expr_id, &sol);
        } else {
            for (nested_expr, solved_nested) in &sol.nested {
                if let Some(missing) = ctx.kotlin_nested_no_information.get_mut(nested_expr) {
                    missing.retain(|(i, _)| solved_nested.get(*i).is_none_or(Option::is_none));
                    if missing.is_empty() {
                        ctx.kotlin_nested_no_information.remove(nested_expr);
                    }
                }
            }
        }
        ctx.nested_calls.remove(&expr_id);
    }
    let mut solved = sol.types_or_error(ctx.db);
    super::nullable_inference::widen_to_type_variables(ctx, own, ret_ty, &given, &mut solved);

    // The metadata signature supplies declaration constraints. A JVM-only
    // signature or an incomplete library signature whose types failed to load
    // does not establish a complete Kotlin inference problem, and neither does
    // an ill-formed call. Keep the solution for recovery; only complete
    // problems reach the inference diagnostics below. Both source and complete
    // library builders (`buildList`, `buildMap`, `sequence`, etc.) use the
    // body-attribution path, except an annotated callback, which is typed as
    // an ordinary argument before the candidate's type parameters are known.
    let incomplete_library_signature = candidate.declared_in_class_file(ctx)
        && (param_types.iter().any(|p| p.has_error(ctx.db))
            || ret_ty.has_error(ctx.db)
            || problem
                .declared_bounds
                .iter()
                .flatten()
                .any(|b| b.has_error(ctx.db)));
    let annotated_callback = args.iter().any(|&arg| {
        ctx.bwsm
            .body
            .unannotated(arg)
            .is_some_and(|value| value != arg && is_callback_argument(ctx, value))
    });
    // A call that no candidate takes has its own report, and this candidate
    // only gives it a type.
    let reported = ctx.in_progress.reported_calls.contains(&expr_id);
    if !reported
        && !ill_formed
        && !sol.inconsistent
        && !sol.target_contradicted
        && !candidate.has_erased_generic_signature(ctx)
        && !incomplete_library_signature
        && !annotated_callback
    {
        if matches!(
            kotlin_call_mode,
            super::solve::KotlinCallMode::PclaPostponedCall
        ) {
            ctx.pcla
                .commit_candidate(ctx.db, expr_id, args, solved.len(), &sol.pcla_bounds);
            for (index, ty) in solved.iter_mut().enumerate() {
                let Ok(index) = u8::try_from(index) else {
                    continue;
                };
                let id = ctx.pcla.variable(expr_id, u16::from(index));
                if !sol.informed[usize::from(index)]
                    || ty.has_error(ctx.db)
                    || ctx.pcla.related_to_other_call(ctx.db, id)
                {
                    *ty = Type::new(
                        ctx.db,
                        TypeKind::InferVar {
                            id,
                            flavour: InferVarFlavour::BuilderReceiver,
                        },
                        Nullability::NotNull,
                    );
                }
            }
        } else if !sol.completed_partially {
            ctx.pcla.complete(&sol.pcla_substitutions);
        }
    }

    if candidate.has_erased_generic_signature(ctx)
        || incomplete_library_signature
        || annotated_callback
        || ill_formed
        || reported
    {
        if !sol.inconsistent && !sol.completed_partially {
            let stored_solved: Vec<Type<'db>> = solved
                .iter()
                .map(|&t| crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, t))
                .collect();
            ctx.in_progress
                .method_type_args
                .insert(expr_id, (tp_owner, stored_solved));
            let substituted_params: Vec<Type<'db>> = param_types
                .iter()
                .map(|p| {
                    let sub = substitute_type_params(ctx, tp_owner, *p, &solved);
                    crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, sub)
                })
                .collect();
            super::callable_ref::finalize_callable_ref_args(
                ctx,
                &substituted_params,
                candidate.varargs,
                args,
            );
        }
        return Some(InferTy::Resolved(substitute_kotlin_result_type(
            ctx, expr_id, tp_owner, ret_ty, &solved, &sol,
        )));
    }

    if !has_expected_context
        || jointly_inferred
        || sol.completed_partially
        || ctx.pcla.committed(expr_id)
    {
        for (i, tp_name) in own.names.iter().enumerate() {
            if sol.informed[i] {
                continue;
            }
            // K10003: neither the arguments, the target nor a lambda body say
            // anything. K2 reports it and gives the variable the error type.
            // A receiver, an argument or a use of a builder's receiver that
            // names the variable and still gives no bound says something
            // inference doesn't read, a callable reference's type for one:
            // the variable is then unknown, not unconstrained.
            if ctx.pcla.committed(expr_id) {
                ctx.kotlin_nested_no_information
                    .entry(expr_id)
                    .or_default()
                    .push((i, tp_name.clone()));
            } else {
                let param_idx = u16::try_from(i).ok();
                let builders = builder_args.get(i).map_or(&[][..], Vec::as_slice);
                let is_constrained = has_unknown_argument
                    || param_idx.is_some_and(|idx| {
                        unread
                            .iter()
                            .any(|formal| formal.mentions_type_param(ctx.db, tp_owner, idx))
                            || (matches!(
                                kotlin_call_mode,
                                super::solve::KotlinCallMode::PclaPostponedCall
                            ) && problem.pairs.iter().any(|(formal, actual)| {
                                type_contains_any_postponed(ctx, *actual)
                                    && formal.mentions_type_param(ctx.db, tp_owner, idx)
                            }))
                    })
                    || u8::try_from(i).ok().is_some_and(|idx| {
                        !postponed_uses(ctx, ctx.pcla.variable(expr_id, u16::from(idx)), builders)
                            .is_empty()
                    })
                    || uses_receiver_out_of_sight(ctx, builders);
                if !is_constrained {
                    if sol.completed_partially
                        || !has_expected_context && ctx.kotlin_branch_results.contains(&expr_id)
                    {
                        ctx.kotlin_nested_no_information
                            .entry(expr_id)
                            .or_default()
                            .push((i, tp_name.clone()));
                    } else if !has_expected_context
                        || (jointly_inferred
                            && param_idx.is_none_or(|idx| {
                                !ret_ty.mentions_type_param(ctx.db, tp_owner, idx)
                            }))
                    {
                        detect_no_information_for_type_param(ctx, expr_id, tp_name.as_str());
                    }
                }
                // A solution that is unknown in part keeps what it knows,
                // which another branch can complete.
                if !has_expected_context && !solved[i].has_error(ctx.db) {
                    solved[i] = Type::new_error(ctx.db);
                }
            }
        }
    }

    // K10004 and K10005. An argument that is itself still unresolved could be
    // what the contradiction is really about, so a call carrying one reports
    // nothing (invariant 1). A partially completed nested call joined through
    // `ctx.nested_calls` is NOT unresolved unless one of its own arguments is.
    if sol.inconsistent {
        let has_unresolved_arg = arg_concrete.iter().enumerate().any(|(k, a)| {
            if let Some(j) = joined.iter().find(|j| j.pair == k) {
                matches!(&j.kind, super::solve::JoinedKind::Call(nested)
                    if nested_call_has_error_arg(ctx, nested))
            } else {
                a.has_error(ctx.db) || type_contains_outer_postponed(ctx, *a, expr_id)
            }
        });
        if !has_unresolved_arg {
            if !sol.violates_declared_bound && has_inferred_argument(ctx, expr_id, &joined) {
                // Reported at the unjoined inferred argument.
            } else if sol.violates_declared_bound && !sol.declared_bound_violations.is_empty() {
                for _ in &sol.declared_bound_violations {
                    report_inference_failure(ctx, expr_id, true);
                }
            } else {
                report_inference_failure(ctx, expr_id, sol.violates_declared_bound);
            }
        }
    }
    // A call in an argument position whose target isn't known yet may still
    // have its type arguments widened by the enclosing call, so only a call
    // inferred whole records them.
    if !sol.inconsistent && !sol.completed_partially {
        let stored_solved: Vec<Type<'db>> = solved
            .iter()
            .map(|&t| crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, t))
            .collect();
        ctx.in_progress
            .method_type_args
            .insert(expr_id, (tp_owner, stored_solved));
        let substituted_params: Vec<Type<'db>> = param_types
            .iter()
            .map(|p| {
                let sub = substitute_type_params(ctx, tp_owner, *p, &solved);
                crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, sub)
            })
            .collect();
        let substituted_vararg = candidate_vararg_element(ctx, candidate)
            .map(|elem| substitute_type_params(ctx, tp_owner, elem, &solved));
        record_kotlin_invocation_facts(
            ctx,
            expr_id,
            candidate,
            args,
            Some(&substituted_params),
            substituted_vararg,
        );
        for ((&expected, &actual), &arg_expr) in substituted_params
            .iter()
            .zip(arg_concrete.iter())
            .zip(args.iter())
        {
            let check = (!is_callback_argument(ctx, arg_expr))
                .then_some(crate::context::DeferredAssignabilityKind::Argument(expr_id));
            record_postponed_from_expected(ctx, arg_expr, actual, expected, check);
        }
        if !ctx.pcla.committed(expr_id) {
            replay_postponed_assignability(ctx, expr_id, &solved);
        }
        super::callable_ref::finalize_callable_ref_args(
            ctx,
            &substituted_params,
            candidate.varargs,
            args,
        );
        crate::java_nullability::check_call_arguments_for_warning_mismatch(
            ctx,
            &substituted_params,
            candidate.varargs,
            args,
            arg_tys,
        );
    }
    Some(InferTy::Resolved(substitute_kotlin_result_type(
        ctx, expr_id, tp_owner, ret_ty, &solved, &sol,
    )))
}

/// Substitutes `tp_owner`'s type parameters in `ret_ty` from `solved`,
/// preserving every post-solve adjustment to `solved` (widening, blind
/// `Error`, and `K10003` fallback). Only where `solved[i]` is concrete and
/// `sol.inputs[i]` retains a transient capture does this substitute the
/// capture first, then approximates any exit captures on the resulting return
/// type so `MutableList<CAP(*)>` becomes `MutableList<out Any?>` rather than
/// leaking transient captures past the fixup boundary. The type with its
/// captures is kept for `expr_id` in [`InferenceContext::captured_results`].
fn substitute_kotlin_result_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tp_owner: vlie_salsa::TypeId<'db>,
    ret_ty: Type<'db>,
    solved: &[Type<'db>],
    sol: &super::solve::Solution<'db>,
) -> Type<'db> {
    if super::flow::is_java(ctx) || sol.completed_partially {
        return substitute_type_params(ctx, tp_owner, ret_ty, solved);
    }
    let mut has_capture = false;
    let args: Vec<Type<'db>> = solved
        .iter()
        .enumerate()
        .map(|(i, &ty)| {
            if !matches!(ty.kind(ctx.db), TypeKind::Error)
                && let Some(captured) = sol.inputs.get(i).copied().flatten()
                && captured.has_transient_capture(ctx.db)
            {
                has_capture = true;
                captured
            } else {
                ty
            }
        })
        .collect();
    let raw = substitute_type_params(ctx, tp_owner, ret_ty, &args);
    if has_capture || raw.has_transient_capture(ctx.db) {
        ctx.captured_results.insert(expr_id, raw);
        crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, raw)
    } else {
        ctx.captured_results.remove(&expr_id);
        raw
    }
}

/// Gives each literal argument whose parameter is a type parameter that a
/// callable reference beside it takes too the type the reference takes, when
/// the literal can have it, and its default class otherwise: in `ap(1, ::f)`
/// for `<T, R> ap(x: T, f: (T) -> R)`, `1` is a `Long` when `f` takes one
/// (Kotlin specification, "Integer literal types"). A lambda says nothing,
/// because its own parameter types come from the call.
fn type_literals_by_references<'db>(
    ctx: &InferenceContext<'db>,
    param_types: &[Type<'db>],
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    arg_concrete: &mut [Type<'db>],
) {
    use vlie_types::PrimitiveType as P;
    let db = ctx.db;
    let taken = |ty| {
        super::callable_ref::expected_callable_inputs(ctx, &Expected::Type(InferTy::Resolved(ty)))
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
        let admitted = crate::kotlin_view::primitive_of_kotlin_class(db, accepted)
            .is_some_and(|primitive| admits.contains(&primitive));
        let default = arg_concrete[i];
        arg_concrete[i] = if admitted { accepted } else { default };
    }
}

/// Adds to the invocation selection recorded for `expr_id` each argument
/// that converts to its formal parameter only by an unchecked conversion
/// once applicability inference has solved the method's type parameters
/// (JLS 15.12.2.6, 18.5.1): `m(new X<X<Integer>>(), new X())` for
/// `<T> void m(X<T> x, T t)` solves `T` as `X<Integer>` from the first
/// argument, which the raw `X` reaches only unchecked. Selection compared the
/// argument with the bare `T` and couldn't see it.
///
/// Applicability inference reads the arguments and not the target, so the
/// solve here leaves the target out, as javac's does before it reports
/// `compiler.warn.unchecked.meth.invocation.applied` (`Attr.checkMethod`,
/// whose `Resolve.checkMethod` notes the unchecked conversion in its
/// `Warner`). Only an argument whose own
/// type is raw somewhere can need the conversion, so a call without one
/// costs no solve.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub(super) fn record_unchecked_inferred_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tp_owner: TypeId<'db>,
    param_types: &[Type<'db>],
    arg_concrete: &[Type<'db>],
    args: &[ExprId<'db>],
    is_vararg: bool,
    declared_bounds: &[Vec<Type<'db>>],
) {
    let db = ctx.db;
    if !ctx.in_progress.invocations.contains_key(&expr_id) {
        return;
    }
    let pairs = super::solve::argument_pairs(ctx, param_types, arg_concrete, is_vararg);
    let open: Vec<usize> = pairs
        .iter()
        .enumerate()
        .filter(|&(i, &(param, arg))| {
            i < args.len()
                && param.mentions_type_param_of(db, tp_owner)
                && mentions_raw_class_type(db, ctx.view, arg)
        })
        .map(|(i, _)| i)
        .collect();
    if open.is_empty() {
        return;
    }
    let sol = super::solve::solve(
        ctx,
        &super::solve::Problem {
            call: None,
            owner: tp_owner,
            declared_bounds: declared_bounds.to_vec(),
            pairs: pairs.clone(),
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    if sol.inconsistent {
        return;
    }
    let solved = sol.types_or_error(db);
    let found: Vec<(ExprId<'db>, Type<'db>)> = open
        .into_iter()
        .filter_map(|i| {
            let (param, arg) = pairs[i];
            let formal = substitute_type_params(ctx, tp_owner, param, &solved);
            (!formal.has_error(db) && super::overload::unchecked_conversion(ctx, arg, formal))
                .then_some((args[i], param))
        })
        .collect();
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&expr_id) {
        for (arg, param) in found {
            if !invocation.unchecked_args.iter().any(|&(a, _)| a == arg) {
                invocation.unchecked_args.push((arg, param));
            }
        }
    }
}

/// Whether applicability inference of a generic method, `pairs` its
/// `(parameter, argument)` pairs in `tp_owner`'s type variables, chooses a
/// type argument that meets its declared bound only by an unchecked
/// conversion (JLS 5.1.9), which makes the invocation unchecked: javac's
/// incorporation checks each instantiation against its bound with
/// `Types.isSubtypeUnchecked` and the invocation's `Warner`
/// (`Infer.IncorporationBinaryOpKind.IS_SUBTYPE`), so `Enum.valueOf(c, s)`
/// with `c` a `Class<U>`, `U extends Enum` raw, meets `T extends Enum<T>`
/// only unchecked. Only a parameterized bound can need the conversion, and
/// only an argument naming a raw type or a type variable can bring one, so
/// any other call costs no solve.
pub(super) fn bound_met_only_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    tp_owner: TypeId<'db>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    declared_bounds: &[Vec<Type<'db>>],
) -> bool {
    let db = ctx.db;
    let may_need = declared_bounds
        .iter()
        .flatten()
        .any(|b| matches!(b.kind(db), TypeKind::Applied { args, .. } if !args.is_empty()))
        && pairs.iter().any(|&(_, a)| {
            mentions_raw_class_type(db, ctx.view, a) || mentions_type_variable(db, a)
        });
    if !may_need {
        return false;
    }
    let sol = super::solve::solve(
        ctx,
        &super::solve::Problem {
            call: None,
            owner: tp_owner,
            declared_bounds: declared_bounds.to_vec(),
            pairs,
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    if sol.inconsistent {
        return false;
    }
    let solved = sol.types_or_error(db);
    sol.types.iter().zip(declared_bounds).any(|(ty, bounds)| {
        ty.is_some_and(|ty| {
            bounds.iter().any(|b| {
                let bound = substitute_type_params(ctx, tp_owner, *b, &solved);
                !bound.has_error(db) && super::overload::unchecked_conversion(ctx, ty, bound)
            })
        })
    })
}

/// Whether `ty` names a type variable or a capture, whose bound may be raw,
/// at its top or in an array's element type or a type argument.
fn mentions_type_variable<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } => true,
        TypeKind::Applied { args, .. } => args
            .iter()
            .filter_map(type_arg_inner)
            .any(|a| mentions_type_variable(db, a)),
        TypeKind::Array(elem) => mentions_type_variable(db, *elem),
        _ => false,
    }
}

/// Whether `ty` names a raw class type, at its top or in an array's element
/// type or a type argument (JLS 4.8).
fn mentions_raw_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { args, .. } => {
            crate::supertypes::is_raw_class_type(db, view, ty)
                || args
                    .iter()
                    .filter_map(type_arg_inner)
                    .any(|a| mentions_raw_class_type(db, view, a))
        }
        TypeKind::Array(elem) => mentions_raw_class_type(db, view, *elem),
        _ => false,
    }
}

/// K10003: nothing at all — no argument, no expected-return-type context —
/// constrains this type parameter. Kotlin-only: Java's diamond/inference story
/// goes through `DiamondInferenceFailure`/generic-constructor inference
/// instead (see the Java EJ10 page's scope note), and changing Java's silent
/// fallback here is out of scope for this change.
fn detect_no_information_for_type_param<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_param_name: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KNoInformationForTypeParameter,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(type_param_name)],
        ));
}

/// J10002 / K10004 when a call's inference system is contradictory, or
/// J10003 / K10005 when the contradiction traces back to a type parameter's
/// declared bound (§18.1.3) rather than to the call's arguments or target. The
/// kinds are language-specific because the Java and Kotlin diagnostic
/// references are separate.
pub(super) fn report_inference_failure<'db>(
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
pub(super) fn report_target_contradiction<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
) {
    let diagnostic = inference_failure(ctx, expr_id, false);
    let diagnostic = match ctx.java_sites().invocation_position_in_body(&expr_id) {
        Some(&at) => diagnostic.with_reported_at(at),
        None => diagnostic,
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// Whether the Kotlin call `call` has an unjoined argument that is a generic
/// call without written type arguments. When such an argument was typed
/// independently instead of being joined into the enclosing solve, kotlinc
/// could still widen what the argument inferred (as `list("a")` in
/// `same(1, list("a"))`), so a contradiction against its isolated type proves
/// nothing. Joined arguments solve with the enclosing call and do not suppress
/// `K10004`.
fn has_inferred_argument<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    joined: &[super::solve::Joined<'db>],
) -> bool {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        return false;
    };
    !super::flow::is_java(ctx)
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
            super::overload::method_type_params(ctx, &callee).is_some()
                && !super::overload::call_has_explicit_type_args(ctx, argument)
        })
}

/// The inference failure [`report_inference_failure`] reports.
fn inference_failure<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    violates_declared_bound: bool,
) -> vlie_common::Diagnostic {
    use vlie_common::DiagnosticKind as K;
    // Type arguments the call writes are no inference: one outside its
    // bound makes the method inapplicable (JLS 15.12.2.1).
    let explicit = super::overload::call_has_explicit_type_args(ctx, expr_id);
    let kind = match (super::flow::is_java(ctx), violates_declared_bound) {
        (true, true) if explicit => K::ExplicitTypeArgumentsOutsideBounds,
        (true, true) => K::InferredTypeViolatesBounds,
        (true, false) => K::IncompatibleInferenceBounds,
        (false, true) => K::KInferredTypeViolatesBounds,
        (false, false) => K::KIncompatibleInferenceBounds,
    };
    vlie_common::Diagnostic::new(kind, ctx.expr_diagnostic_range(expr_id))
}

/// Handles `Solution::unsettled` for a generic invocation: reports
/// `J90001`/`K90001` once at `expr_id` and returns the return type substituted
/// with unresolved (`Error`) type arguments without recording `method_type_args`.
pub(super) fn finish_unsettled_generic_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tp_owner: vlie_salsa::TypeId<'db>,
    ret_ty: Type<'db>,
    sol: &super::solve::Solution<'db>,
) -> Option<InferTy<'db>> {
    if !sol.unsettled {
        return None;
    }
    report_unsettled_inference(ctx, expr_id);
    let solved = sol.types_or_error(ctx.db);
    let result = substitute_type_params(ctx, tp_owner, ret_ty, &solved);
    let result = if !super::flow::is_java(ctx) && !sol.completed_partially {
        crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, result)
    } else {
        result
    };
    Some(InferTy::Resolved(result))
}

/// J90001 / K90001 at the invocation `expr_id` whose incorporation didn't
/// settle (`Solution::unsettled`): a fixpoint over a finite bound set that
/// never settles is a defect of the engine, reported once for the invocation
/// however often its inference runs.
pub(super) fn report_unsettled_inference<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
) {
    let range = ctx.expr_diagnostic_range(expr_id);
    let kind = if super::flow::is_java(ctx) {
        vlie_common::DiagnosticKind::JInternalError
    } else {
        vlie_common::DiagnosticKind::KInternalError
    };
    if ctx
        .in_progress
        .diagnostics
        .iter()
        .any(|d| d.kind == kind && d.range == range)
    {
        return;
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [
                smol_str::SmolStr::new("type inference"),
                smol_str::SmolStr::new("the bounds of this invocation didn't settle"),
            ],
        ));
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
pub(super) fn extract_postponed_bindings<'db>(
    ctx: &InferenceContext<'db>,
    param_ty: Type<'db>,
    arg_ty: Type<'db>,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) {
    extract_related_bindings(ctx, param_ty, arg_ty, BoundKind::Lower, out);
}

/// Unwrap transparent `Alias` wrappers and, optionally, `Flexible` intervals
/// to inspect structural shape while preserving the original type for leaf
/// bounds.
fn unwrap_structural<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut ty: Type<'db>,
    relation: BoundKind,
) -> Type<'db> {
    loop {
        match ty.kind(db) {
            TypeKind::Alias { expansion, .. } => ty = *expansion,
            TypeKind::Flexible { lower, upper } => {
                ty = match relation {
                    BoundKind::Lower | BoundKind::Equal => *lower,
                    BoundKind::Upper => *upper,
                };
            }
            _ => return ty,
        }
    }
}

/// [`extract_postponed_bindings`] with `relation`, how `arg_ty` bounds a
/// variable at the position of `param_ty`.
fn extract_related_bindings<'db>(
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
        TypeKind::Alias { expansion, .. } => {
            extract_related_bindings(ctx, *expansion, arg_ty, relation, out);
        }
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
                TypeKind::Primitive(p) if super::flow::is_java(ctx) => {
                    crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
                }
                // `S <: α?` holds for `null` whatever `α` is, so it bounds
                // `α` by the non-null part of `S` alone, as the engine
                // reduces the same constraint: a `mapNotNull` lambda that
                // returns `Menu?` for `(T) -> R?` gives `R` the bound `Menu`.
                _ if !super::flow::is_java(ctx)
                    && param_ty.nullability(ctx.db) == Nullability::Nullable =>
                {
                    crate::kotlin_view::non_null(ctx.db, ctx.view, arg_ty)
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
                    || vlie_def::same_mapped_type(ctx.db, platform, base, *param_base)
            };
            let arg_as_param_base = match arg_ty.kind(ctx.db) {
                TypeKind::Applied { base, .. } if matches_param_base(*base) => Some(arg_ty),
                _ => crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, arg_ty)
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
                let params = vlie_hir::class_type_params(ctx.db, ctx.view, *param_base);
                for (i, (pa, aa)) in param_args.iter().zip(arg_args.iter()).enumerate() {
                    if let (Some(pt), Some(at)) = (type_arg_inner(pa), type_arg_inner(aa)) {
                        let declared = params.get(i).map(|param| param.variance);
                        let relation = match argument_relation(relation, declared, pa) {
                            // A Java lambda's result reaches its variable
                            // through unchecked conversion too, and a
                            // projected argument gives only a bound of what
                            // it stands for.
                            _ if super::flow::is_java(ctx) => relation,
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
        } if !super::flow::is_java(ctx) => {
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

fn reverse_bound(relation: BoundKind) -> BoundKind {
    match relation {
        BoundKind::Lower => BoundKind::Upper,
        BoundKind::Upper => BoundKind::Lower,
        BoundKind::Equal => BoundKind::Equal,
    }
}

/// How the type argument of a type bounds a variable inside the argument of
/// the same type parameter of another, where `target` is the argument of the
/// type that takes the other's values, the parameter's class declares it with
/// the variance `declared`, and the types are in `relation` (Kotlin
/// specification, "Type containment"). An invariant argument is equal to the
/// other, and a contravariant one bounds it from the other side.
fn argument_relation(
    relation: BoundKind,
    declared: Option<vlie_def::Variance>,
    target: &TypeArg<'_>,
) -> BoundKind {
    use vlie_def::Variance;
    match (target, declared) {
        (TypeArg::Covariant(_), _) | (TypeArg::Invariant(_), Some(Variance::Covariant)) => relation,
        (TypeArg::Contravariant(_), _) | (TypeArg::Invariant(_), Some(Variance::Contravariant)) => {
            reverse_bound(relation)
        }
        _ => BoundKind::Equal,
    }
}

/// Collect directional bounds from an expected-type context in a postponed
/// body. Open variables in the actual type receive upper bounds, and open
/// variables in the expected type receive lower bounds, through the relevant
/// nominal projection. Mark the expression as a consuming use for the
/// no-information check.
pub(super) fn record_postponed_from_expected<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
    check: Option<crate::context::DeferredAssignabilityKind<'db>>,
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
            crate::context::DeferredAssignability {
                expr: expr_id,
                actual,
                expected,
                kind,
            },
        );
    }
    super::pcla::consume(ctx, expr_id);
    // When `expr_id` reads a component/property from a local variable whose
    // initializer forwarded the same postponed variable into its return type
    // (such as `val (a: Base<T>, b: Base<T>) = this to this`), mark those
    // forwarded arguments as consumed too for the no-information check.
    let receiver_local = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir::Expr::Call {
            receiver: Some(recv),
            ..
        }
        | vlie_hir::Expr::FieldAccess { receiver: recv, .. } => match ctx.bwsm.body.exprs[*recv] {
            vlie_hir::Expr::LocalRef(binding) => Some(binding),
            _ => None,
        },
        _ => None,
    };
    if let Some(local_binding) = receiver_local
        && let Some(&stmt_id) = ctx.bwsm.body.local_declarations.get(local_binding)
        && let vlie_hir::Stmt::Let {
            pat,
            initializer: Some(src),
            ..
        } = ctx.bwsm.body.stmts[stmt_id]
        && let vlie_hir::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
        && binding == local_binding
        && let InferTy::Resolved(src_ty) = ctx.expr_ty(src)
        && bindings
            .iter()
            .any(|(id, _)| type_contains_postponed(ctx, src_ty, *id))
        && let vlie_hir::Expr::Call { args, .. } = &ctx.bwsm.body.exprs[src]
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
            super::pcla::consume(ctx, arg);
        }
    }
    record_postponed_bindings(ctx, expr_id, bindings);
}

/// Retain a selected use until every postponed variable it mentions settles.
fn defer_postponed_check<'db>(
    ctx: &mut InferenceContext<'db>,
    bindings: &[(InferVarId, Bound<'db>)],
    check: crate::context::DeferredAssignability<'db>,
) {
    let mut seen_ids = rustc_hash::FxHashSet::default();
    for &(id, _) in bindings {
        if seen_ids.insert(id) {
            super::pcla::defer_check(ctx, id, check);
        }
    }
}

/// Replay deferred assignability checks now that the builder variable is
/// concrete. Each selected use owns its diagnostic at its source range.
fn replay_postponed_assignability<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    solved: &[Type<'db>],
) {
    let mut subs = super::pcla::complete_body_variables(ctx);
    for (i, &ty) in solved.iter().enumerate() {
        if let Ok(idx) = u8::try_from(i)
            && !ty.has_solver_state(ctx.db)
            && !ty.has_error(ctx.db)
        {
            let id = ctx.pcla.variable(expr_id, u16::from(idx));
            subs.insert(id, ty);
        }
    }
    let mut checks = Vec::new();
    for id in subs.keys() {
        if let Some(pending) = super::pcla::take_checks(ctx, *id) {
            checks.extend(pending);
        }
    }
    if checks.is_empty() {
        return;
    }
    let mut seen_exprs = rustc_hash::FxHashSet::default();
    for check in checks {
        let (stmt_expr, raw_actual, expected) = (check.expr, check.actual, check.expected);
        if seen_exprs.contains(&stmt_expr) {
            continue;
        }
        let substitute = |id: InferVarId, variable: Type<'db>| {
            let Some(&solution) = subs.get(&id) else {
                return variable;
            };
            match variable.nullability(ctx.db) {
                Nullability::Nullable => solution.or_null(ctx.db),
                Nullability::Unknown if solution.nullability(ctx.db) == Nullability::NotNull => {
                    solution.with_top_nullability(ctx.db, Nullability::Unknown)
                }
                _ => solution,
            }
        };
        let actual = replace_infer_vars(ctx.db, raw_actual, &substitute);
        let expected = replace_infer_vars(ctx.db, expected, &substitute);
        if actual.has_infer_var(ctx.db)
            || expected.has_infer_var(ctx.db)
            || actual.has_error(ctx.db)
            || expected.has_error(ctx.db)
        {
            continue;
        }
        seen_exprs.insert(stmt_expr);
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view).with_sam_rule(ctx.sam_rule());
        if checker.is_assignable(actual, expected) {
            continue;
        }
        if let crate::context::DeferredAssignabilityKind::Argument(call) = check.kind {
            if let Expr::Call { method_name, .. } = &ctx.bwsm.body.exprs[call]
                && ctx.in_progress.reported_calls.insert(call)
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KInapplicableCandidate,
                        ctx.expr_diagnostic_range(call),
                        [method_name.clone()],
                    ));
            }
            continue;
        }
        let nullability_only = {
            let a_nn = crate::kotlin_view::non_null(ctx.db, ctx.view, actual);
            let e_nn = Type::new(ctx.db, expected.kind(ctx.db).clone(), Nullability::NotNull);
            SubtypeChecker::new(ctx.db, ctx.view)
                .with_sam_rule(ctx.sam_rule())
                .is_assignable(a_nn, e_nn)
        };
        let range = ctx.expr_diagnostic_range(stmt_expr);
        let printer = ctx.type_printer();
        let (found, want) = (printer.display_type(actual), printer.display_type(expected));
        if !nullability_only {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KTypeMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&found),
                        smol_str::SmolStr::new(&want),
                    ],
                ));
        } else if actual.nullability(ctx.db) == Nullability::Nullable {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KNullabilityMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&found),
                        smol_str::SmolStr::new(&want),
                    ],
                ));
        }
    }
    super::pcla::remove_checked(ctx, &seen_exprs);
}

/// Collects into `out` how an expression of type `actual` that has to be an
/// `expected` bounds the postponed variables of `actual`, which are in
/// `relation` to the part of `expected` at their position: the other direction
/// of [`extract_related_bindings`].
pub(super) fn extract_postponed_from_expected<'db>(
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
        TypeKind::Alias { expansion, .. } => {
            extract_postponed_from_expected(ctx, *expansion, expected, relation, out);
        }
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
                            crate::kotlin_view::non_null(ctx.db, ctx.view, expected)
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
                base == *exp_base || vlie_def::same_mapped_type(ctx.db, platform, base, *exp_base)
            };
            let actual_as_exp = if matches_base(*base) {
                Some(actual)
            } else {
                crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, actual)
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
            let params = vlie_hir::class_type_params(ctx.db, ctx.view, *exp_base);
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

/// Record a binding for every `Postponed` id found in `expected_ret` against
/// `actual_ret` — the *return-position* postponed-solving counterpart to
/// `type_selected_member`'s own receiver-position recording. Called
/// once a callback lambda argument's body finishes (`schedule_lambda`'s
/// Cases A/B, evaluated inline, and `infer_lambda_deferred`'s Case C), with
/// `expected_ret` the expected return type that was pushed for that lambda
/// (carrying the call's own still-unsolved type parameter as a `Postponed`
/// marker wherever it occurs) and `actual_ret` the lambda body's own
/// concretely-inferred return type. A plain wrapper around
/// `extract_postponed_bindings` (already structurally general enough —
/// nothing about it is receiver-specific) plus the fold into
/// PCLA constraint storage that call site already performs too. A Kotlin
/// `lambda` with an incomplete call among its results records nothing: each
/// result joins the enclosing call's constraint system, where the incomplete
/// call keeps its variables, and its type on its own is no bound.
pub(super) fn record_lambda_return_postponed_bindings<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    expected_ret: Type<'db>,
    actual_ret: Type<'db>,
) {
    // A Java lambda or method reference typed only by its own shape, the
    // result of a lambda that returns a lambda, bounds no variable: javac
    // keeps it stuck on the variable until something else resolves the
    // variable (`DeferredAttr`, JLS 18.5.2.2), as
    // `func::refine_sam_return_type_arg` keeps it out of the slot.
    if super::flow::is_java(ctx) && matches!(actual_ret.kind(ctx.db), TypeKind::Function { .. }) {
        return;
    }
    if super::kotlin_call::has_incomplete_result(ctx, lambda) {
        return;
    }
    let mut bindings = Vec::new();
    extract_postponed_bindings(ctx, expected_ret, actual_ret, &mut bindings);
    record_postponed_bindings(ctx, lambda, bindings);
}

/// Commit the attributed expression's bounds to the body's constraint
/// system. An equality to a proper type also informs implicit receivers.
pub(super) fn record_postponed_bindings<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    bindings: Vec<(InferVarId, Bound<'db>)>,
) {
    let db = ctx.db;
    for (id, bound) in bindings {
        if !ctx.pcla.record(db, id, bound, expr) {
            continue;
        }
        if bound.kind == BoundKind::Equal && !bound.ty.has_solver_state(db) {
            super::pcla::fix_implicit_receivers(ctx, id, bound.ty);
        }
    }
}

/// Whether a lambda input exposes a builder type parameter. K2 can
/// attribute a nominal parameter such as `Sink<T>` while `T` is still
/// open, just as it can attribute an extension receiver of that type.
/// A bare value parameter has no such known shape.
pub(super) fn builder_input_occurs<'db>(
    ctx: &InferenceContext<'db>,
    target: Type<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    let kotlin = !super::flow::is_java(ctx);
    let exposes = |receiver: Option<Type<'db>>, params: &[Type<'db>]| {
        receiver.is_some_and(|ty| ty.mentions_type_param(ctx.db, owner, index))
            || (kotlin
                && params.iter().any(|ty| {
                    !matches!(ty.kind(ctx.db), TypeKind::TypeParam { .. })
                        && ty.mentions_type_param(ctx.db, owner, index)
                }))
    };
    match target.kind(ctx.db) {
        TypeKind::Function {
            receiver, params, ..
        } => exposes(*receiver, params),
        _ if kotlin => super::func::function_type(target, ctx)
            .is_some_and(|sam| exposes(sam.receiver, &sam.params)),
        _ => false,
    }
}

/// The call's own arguments that are lambda literals with a builder-shaped
/// input mentioning `type_param_index`, in argument order. This is a
/// purely structural read of the call's syntax — no body-driven solving
/// involved — used by
/// `resolve_generic_method` to decide whether a type parameter is a PCLA
/// postponed variable at all.
fn builder_lambda_args_for<'db>(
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
            let is_lambda_literal = matches!(ctx.bwsm.body.exprs[a], Expr::Lambda { .. });
            (is_lambda_literal && builder_input_occurs(ctx, *pt, tp_owner, type_param_index))
                .then_some(a)
        })
        .collect()
}

/// The declared return type of a callback parameter type `pt`, whether it's
/// a native `Function { ret, .. }` (Kotlin's function-type syntax) or a
/// user/JDK-declared SAM (single-abstract-method) interface (Java's
/// `BiFunction<A, B, C>` and friends, resolved via
/// [`extract_sam_signature`](super::func::extract_sam_signature) —
/// substituted with `pt`'s own actual type arguments, so a still-unresolved
/// synthetic type-param placeholder anywhere in `pt`'s type argument list
/// survives into the result unchanged). `None` when `pt` is neither shape
/// (not a callback parameter type at all).
pub(super) fn callback_return_type<'db>(
    ctx: &InferenceContext<'db>,
    pt: Type<'db>,
) -> Option<Type<'db>> {
    match pt.kind(ctx.db) {
        TypeKind::Function { ret, .. } => Some(*ret),
        TypeKind::Applied { .. } | TypeKind::Alias { .. } => {
            super::callable_ref::callable_target_return(ctx, pt)
                .or_else(|| super::func::extract_sam_signature(pt, ctx).map(|(_, ret)| ret))
        }
        _ => None,
    }
}

/// The call's own arguments that are lambda literals whose declared
/// parameter type is a callback type (native `Function` or a SAM interface)
/// mentioning `type_param_index` in its *return* position, regardless of
/// receiver — the "type parameter solvable only from a callback argument"
/// design's Phase 2 shape (`<K2, V2> HashMap<K2, V2> map(BiFunction<? super
/// K, ? super V, Tuple2<K2, V2>> mapper)`, `K2`/`V2` appearing only in
/// `mapper`'s return type). Purely structural, mirroring
/// [`builder_lambda_args_for`] exactly except for which position it checks
/// — used by `resolve_generic_method` as a second, independent
/// postponed-eligibility source beside the receiver shape.
fn return_position_lambda_args_for<'db>(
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

/// The type parameter index encoded in a postponed variable's identity.
pub(super) fn postponed_var_index(id: InferVarId) -> usize {
    (id.0 & 255) as usize
}

/// Whether `ty` is, or structurally contains, a `BuilderReceiver`
/// [`TypeKind::InferVar`] matching `id`.
fn type_contains_postponed<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    id: InferVarId,
) -> bool {
    if !ty.has_infer_var(ctx.db) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id: pid,
            flavour: InferVarFlavour::BuilderReceiver,
        } => *pid == id,
        TypeKind::Applied { args, outer, .. } => {
            args.iter()
                .any(|a| type_arg_inner(a).is_some_and(|t| type_contains_postponed(ctx, t, id)))
                || outer.is_some_and(|t| type_contains_postponed(ctx, t, id))
        }
        TypeKind::Array(elem) => type_contains_postponed(ctx, *elem, id),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_some_and(|r| type_contains_postponed(ctx, r, id))
                || params.iter().any(|p| type_contains_postponed(ctx, *p, id))
                || type_contains_postponed(ctx, *ret, id)
        }
        TypeKind::Alias { expansion, .. } => type_contains_postponed(ctx, *expansion, id),
        TypeKind::Flexible { lower, upper } => {
            type_contains_postponed(ctx, *lower, id) || type_contains_postponed(ctx, *upper, id)
        }
        TypeKind::Intersection(parts) => parts.iter().any(|p| type_contains_postponed(ctx, *p, id)),
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .any(|b| type_contains_postponed(ctx, b, id)),
        _ => false,
    }
}

/// Whether `ty` structurally contains *any* [`TypeKind::InferVar`] variable
/// (unlike `type_contains_postponed`, which checks for one specific id).
pub(super) fn type_contains_any_postponed<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    ty.has_infer_var(ctx.db)
}

/// Whether `ty` structurally contains a `BuilderReceiver` postponed variable
/// belonging to an *enclosing* builder call,
/// distinguishing an inner PCLA call (`myPclaRun` inside `myPclaBuilder`) from
/// an outer builder call's own lambda argument (`buildList {}`).
fn type_contains_outer_postponed<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    call: ExprId<'db>,
) -> bool {
    if !ty.has_infer_var(ctx.db) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } => ctx.pcla.local_call(*id).map_or_else(
            || {
                !ctx.pcla
                    .inner_variable_in(*id, ctx.expr_diagnostic_range(call))
            },
            |owner| owner != call && !ctx.encloses(call, owner),
        ),
        TypeKind::Applied { args, outer, .. } => {
            args.iter()
                .filter_map(type_arg_inner)
                .any(|t| type_contains_outer_postponed(ctx, t, call))
                || outer.is_some_and(|t| type_contains_outer_postponed(ctx, t, call))
        }
        TypeKind::Array(elem) => type_contains_outer_postponed(ctx, *elem, call),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_some_and(|r| type_contains_outer_postponed(ctx, r, call))
                || params
                    .iter()
                    .any(|p| type_contains_outer_postponed(ctx, *p, call))
                || type_contains_outer_postponed(ctx, *ret, call)
        }
        TypeKind::Alias { expansion, .. } => type_contains_outer_postponed(ctx, *expansion, call),
        TypeKind::Flexible { lower, upper } => {
            type_contains_outer_postponed(ctx, *lower, call)
                || type_contains_outer_postponed(ctx, *upper, call)
        }
        TypeKind::Intersection(parts) => parts
            .iter()
            .any(|p| type_contains_outer_postponed(ctx, *p, call)),
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .any(|b| type_contains_outer_postponed(ctx, b, call)),
        _ => false,
    }
}

/// Every expression id reachable from `root` (inclusive), gathered via
/// [`vlie_hir::each_child`]'s non-recursive child enumeration. Used to scope
/// the scan of unresolved receiver uses to a single builder lambda's body.
fn exprs_in_subtree<'db>(body: &vlie_hir::Body<'db>, root: ExprId<'db>) -> Vec<ExprId<'db>> {
    use vlie_hir::{HirNode, each_child};
    let mut out = vec![root];
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        each_child(body, node, |child| {
            if let HirNode::Expr(id) = child {
                out.push(id);
            }
            stack.push(child);
        });
    }
    out
}

/// The arguments of unresolved calls inside the builder lambdas
/// `builder_lambda_args` whose type contains the postponed variable `id` and
/// that no member of the builder's receiver took as a constraint on it.
/// Resolved calls whose parameter types supplied no bound (such as `Any?` or
/// `Collection<*>`) leave `id` unconstrained (`REQ-6053`, `REQ-6058`).
fn postponed_uses<'db>(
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

/// Whether a builder lambda of `builder_lambda_args` can use its receiver
/// where no call on it is recorded: in the body of an object expression or
/// of a local class, each inferred on its own, or as a `this` that is neither
/// selected on nor passed as an argument to a resolved call.
fn uses_receiver_out_of_sight<'db>(
    ctx: &InferenceContext<'db>,
    builder_lambda_args: &[ExprId<'db>],
) -> bool {
    let body = &ctx.bwsm.body;
    builder_lambda_args.iter().any(|&lambda| {
        let Expr::Lambda { body: root, .. } = &body.exprs[lambda] else {
            return false;
        };
        let around = ctx.expr_diagnostic_range(lambda);
        if body
            .local_classes
            .iter()
            .any(|class| class.declaration_site.is_within_range_in_body(around))
        {
            return true;
        }
        let exprs = exprs_in_subtree(body, *root);
        let mut accounted_for: FxHashSet<ExprId<'db>> = FxHashSet::default();
        for &e in &exprs {
            match &body.exprs[e] {
                Expr::Call { receiver, args, .. } => {
                    if let Some(recv) = receiver {
                        accounted_for.insert(*recv);
                    }
                    if matches!(ctx.expr_ty(e), InferTy::Resolved(t) if !t.has_error(ctx.db)) {
                        accounted_for.extend(args.iter().copied());
                    }
                }
                Expr::FieldAccess { receiver, .. } => {
                    accounted_for.insert(*receiver);
                }
                _ => {}
            }
        }
        exprs.into_iter().any(|e| match &body.exprs[e] {
            Expr::NewAnonymous { .. } => true,
            Expr::This { .. } => !accounted_for.contains(&e),
            _ => false,
        })
    })
}

/// Replace inference variables throughout `ty` with their solved bindings.
/// An id absent from `solved` becomes `TypeKind::Error`, so no inference
/// variable reaches a final, diagnostic-visible type (REQ-2401). Traverse
/// the stored bounds of captures to keep their self-placeholders acyclic.
///
/// Needed by the fixup phase (`InferenceContext::fixup`) for the
/// return-position postponed-variable design: a deferred lambda's own body
/// (`infer_lambda_deferred`, Phase 2 of the walk) can solve an id *after*
/// the call whose return type embedded it was already recorded (Phase 1
/// finishes the whole function body, including that recording, before
/// Phase 2 ever runs) — this re-walk is what lets the already-recorded
/// expression type catch up. Takes `db` directly rather than
/// `&InferenceContext` so the fixup phase (which is consuming `self`, with
/// `self.table` already mutably borrowed in the same loop) can call it
/// without a borrow conflict.
pub(crate) fn substitute_solved_infer_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    solved: &FxHashMap<InferVarId, Type<'db>>,
) -> Type<'db> {
    // Any flavour, not just `BuilderReceiver`: invariant 2 of
    // `SPC-0570` ("Invariants") is that no inference variable escapes a
    // call's own resolution, so an unsolved one becomes `Error` here
    // rather than reaching `InferenceResult` or a diagnostic message.
    replace_infer_vars(db, ty, &|id, variable| {
        let solution = solved.get(&id).copied();
        let solution = solution.unwrap_or_else(|| Type::new_error(db));
        match variable.nullability(db) {
            Nullability::Nullable => solution.or_null(db),
            Nullability::Unknown if !matches!(solution.kind(db), TypeKind::Never) => {
                solution.with_top_nullability(db, Nullability::Unknown)
            }
            _ => solution,
        }
    })
}

/// `ty` with each inference variable replaced by what `of` gives for the
/// variable and its type there.
pub(super) fn replace_infer_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    of: &dyn Fn(InferVarId, Type<'db>) -> Type<'db>,
) -> Type<'db> {
    if !ty.has_infer_var(db) {
        return ty;
    }
    let warning = ty
        .warning_enhancement(db)
        .map(|ew| vlie_types::WarningEnhancement {
            ty: replace_infer_vars(db, ew.ty, of),
            origin: ew.origin,
        });
    let recur = |t: Type<'db>| replace_infer_vars(db, t, of);
    let kind = match ty.kind(db) {
        TypeKind::InferVar { id, .. } => {
            let base = of(*id, ty);
            return match warning {
                Some(ew) => base.with_warning_enhancement(db, ew.ty, ew.origin),
                None => base,
            };
        }
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: *base,
            args: args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                    TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                    TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                    TypeArg::Star => TypeArg::Star,
                })
                .collect(),
            outer: outer.map(recur),
        },
        TypeKind::Array(elem) => TypeKind::Array(recur(*elem)),
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => TypeKind::Function {
            receiver: receiver.map(recur),
            params: params.iter().map(|p| recur(*p)).collect(),
            ret: recur(*ret),
            suspend: *suspend,
        },
        TypeKind::Intersection(parts) => {
            TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
        }
        captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(recur),
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: recur(*lower),
            upper: recur(*upper),
        },
        TypeKind::Alias {
            alias_id,
            expansion,
        } => TypeKind::Alias {
            alias_id: *alias_id,
            expansion: recur(*expansion),
        },
        TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. } => {
            return match warning {
                Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
                None => ty,
            };
        }
    };
    Type::new_with_warning(db, kind, ty.nullability(db), warning)
}

pub(super) fn type_arg_inner<'db>(arg: &TypeArg<'db>) -> Option<Type<'db>> {
    match arg {
        TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => Some(*t),
        TypeArg::Star => None,
    }
}

/// Whether `ty` is an enum class.
fn is_enum<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
        if ctx.type_decl(*base).kind(ctx.db) == vlie_def::DeclKind::Enum)
}

/// The superclass of `own` as `own`'s declaration parameterizes it, the
/// target of `super(...)`, or the raw superclass `own` names raw (JLS 4.8);
/// `None` when the superclass isn't a declared type, so the call is left
/// unchecked.
fn explicit_superclass_type<'db>(ctx: &InferenceContext<'db>, own: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = own.kind(ctx.db) else {
        return None;
    };
    // A local class's `extends` clause is on its record in the declaring
    // body, which no `DeclProvider` serves.
    if matches!(base.origin(ctx.db), DeclOrigin::Local { .. }) {
        return crate::supertypes::body_class_superclass(ctx.db, *base, args);
    }
    let superclass = ctx.supertypes_of(*base).superclass?;
    if super::overload::member_of_raw_type(ctx, superclass, own) {
        return Some(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: superclass,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        ));
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, own)
        .iter()
        .copied()
        .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == superclass))
}

/// Whether `class_type` is an anonymous class of a class file. No class may
/// extend it (J13028), and javac then types the superclass as erroneous
/// (`Attr.checkBase`), so it selects no constructor of it.
fn is_anonymous_class<'db>(ctx: &InferenceContext<'db>, class_type: Type<'db>) -> bool {
    matches!(class_type.kind(ctx.db), TypeKind::Applied { base, .. }
        if vlie_def::type_decl_in(ctx.db, ctx.view, *base).is_anonymous_class(ctx.db))
}

/// JLS 15.9.3 and 8.8.7.1 for Java: the constructors of `class_type`, chosen
/// for the arguments in the three phases of JLS 15.12.2 through the same
/// diagnosis a method call gets (ADR-0409), with the class's type arguments
/// substituted into each constructor's parameters. A source class that
/// declares no constructor has only the default one, which takes no
/// argument.
pub(super) fn diagnose_constructor_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class_type: Type<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    // A class instance creation that declares no class body, as opposed to
    // `super(...)` or `this(...)`.
    simple_creation: bool,
    // A diamond creation of a generic class, whose failed selection is the
    // diamond's (`diagnose_call_application`).
    diamond: bool,
) {
    if !super::flow::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = class_type.kind(ctx.db) else {
        return;
    };
    let base = *base;
    let class_name = base
        .fqn(ctx.db)
        .class_path
        .last()
        .cloned()
        .unwrap_or_default();
    // kotlinc makes each constructor of a value class synthetic, so Java
    // finds none.
    if ctx.type_decl(base).is_kotlin_value_class() {
        let range = ctx.expr_diagnostic_range(expr_id);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::UnresolvedMethod,
                range,
                [class_name],
            ));
        return;
    }
    let Some(CreationConstructors {
        mut candidates,
        hidden,
        first_visibility,
        default_only,
        had_unavailable_api: _,
    }) = creation_constructors(ctx, base, simple_creation)
    else {
        return;
    };
    // When the creation can access no constructor, selection is among the
    // hidden ones: javac checks access only of a constructor that applies
    // (`Resolve.selectBest`).
    let inaccessible = first_visibility
        .filter(|_| candidates.is_empty())
        .map(|visibility| super::overload::InaccessibleCreation {
            class: base,
            class_name: class_name.clone(),
            visibility,
            diamond,
        });
    if inaccessible.is_some() {
        candidates = hidden.into_iter().map(|(name, _)| name).collect();
    }
    if candidates.is_empty() {
        if default_only
            && !args.is_empty()
            && !super::overload::has_missing_argument(ctx, args)
            && !super::overload::has_erroneous_argument(ctx, args, arg_tys)
        {
            let range = ctx.expr_diagnostic_range(expr_id);
            let was_were = if args.len() == 1 { "was" } else { "were" };
            let diagnostic = if diamond {
                vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::DiamondInferenceFailure,
                    range,
                )
            } else {
                vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::InvalidArgumentCount,
                    range,
                    [
                        class_name,
                        smol_str::SmolStr::new("0 arguments"),
                        smol_str::SmolStr::new(format!("{} {was_were}", args.len())),
                    ],
                )
            };
            ctx.in_progress.diagnostics.push(diagnostic);
        }
        return;
    }
    // A diamond's diagnosis reads the one selection its inference made
    // among its constructors read as generic methods (JLS 15.9.3).
    let diagnosis = if diamond {
        let Some(made) = made_diamond_selection(ctx, expr_id, base, args) else {
            return;
        };
        made.selection
            .record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
        if let Some(creation) = &inaccessible
            && super::overload::report_inaccessible_creation(
                ctx,
                expr_id,
                creation,
                &made.selection,
                args,
                arg_tys,
            )
        {
            ctx.diamond_selections.insert(expr_id, made);
            return;
        }
        let diagnosis = super::overload::diagnose_call_application(
            ctx,
            expr_id,
            &class_name,
            &candidates,
            &made.selection,
            args,
            arg_tys,
            Some(class_type),
        );
        ctx.diamond_selections.insert(expr_id, made);
        diagnosis
    } else {
        // The constructor type arguments of `new <T>C(..)`, `<T>this(..)` or
        // `<T>super(..)` select among the constructors as a method call's do
        // (JLS 15.9.3, 15.12.2.1).
        let type_args = super::overload::explicit_type_args_at(ctx, expr_id);
        let selection = super::overload::CallSelection::of_call(
            ctx,
            &candidates,
            arg_tys,
            args,
            false,
            Some(class_type),
            &type_args,
        );
        selection.record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
        if let Some(creation) = &inaccessible
            && super::overload::report_inaccessible_creation(
                ctx, expr_id, creation, &selection, args, arg_tys,
            )
        {
            return;
        }
        super::overload::diagnose_call_application(
            ctx,
            expr_id,
            &class_name,
            &candidates,
            &selection,
            args,
            arg_tys,
            None,
        )
    };
    // A creation that reaches no constructor invokes none.
    if inaccessible.is_some() {
        return;
    }
    // The constructor the creation invokes, which a later pass reads for
    // whether it is deprecated.
    let mut typed = None;
    if let Some(candidate) = diagnosis.selected.clone()
        && let ResolvedName::Member {
            owner,
            member_index,
        } = candidate.name
    {
        ctx.in_progress
            .constructor_resolutions
            .insert(expr_id, (owner, member_index));
        // A diamond's class and constructor type arguments are inferred and
        // its poly arguments checked by `solve_diamond` (JLS 15.9.3), from
        // the same selection.
        let is_diamond_expr = diamond
            || matches!(
                ctx.bwsm.body.exprs[expr_id],
                Expr::New { diamond: true, .. }
            );
        if !is_diamond_expr {
            if candidate.is_generic() {
                let resolved_arg_tys: Vec<Type<'db>> = arg_tys
                    .iter()
                    .map(|t| ctx.table.resolve_completely(t.clone(), None, ctx.db))
                    .collect();
                typed = super::java_call::infer_generic_invocation(
                    ctx,
                    expr_id,
                    &candidate,
                    &resolved_arg_tys,
                    args,
                    super::overload::Applicability::Applies,
                )
                .map(|inferred| inferred.ty);
            } else {
                check_selected_arguments(
                    ctx,
                    expr_id,
                    (owner, member_index),
                    false,
                    Some(class_type),
                    args,
                );
            }
        }
    }
    diagnosis.check_typed(ctx, args, typed.as_ref());
}

/// The class of `ty` parameterized by its own type parameters, `HashSet<E>`
/// for any `HashSet<..>`: the type a diamond's constructor is read at with
/// those parameters open, as the generic method a diamond invokes declares
/// them (JLS 15.9.3).
pub(super) fn with_own_type_params<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, outer, .. } = ty.kind(ctx.db) else {
        return ty;
    };
    let count = vlie_hir::class_type_params(ctx.db, ctx.view, *base).len();
    let args: Box<[TypeArg<'db>]> = (0..count)
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam {
                    owner: *base,
                    index,
                },
                Nullability::NotNull,
            ))
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args,
            outer: *outer,
        },
        ty.nullability(ctx.db),
    )
}

struct CreationConstructors<'db> {
    candidates: Vec<ResolvedName<'db>>,
    /// The constructors the creation can't access, with their visibility.
    hidden: Vec<(ResolvedName<'db>, vlie_def::Visibility)>,
    first_visibility: Option<vlie_def::Visibility>,
    default_only: bool,
    had_unavailable_api: bool,
}

/// Collect the accessible constructors and retain the first declaration's
/// visibility for access diagnostics. Only an accessible
/// constructor is potentially applicable (JLS 15.9.3, 15.12.2.1), and a
/// `simple_creation`, a `new C(...)` with no class body, reaches a
/// protected one only from C's own package, subclasses included (JLS
/// 6.6.2.2): `new ExecutionException(null)` outside
/// `java.util.concurrent` sees only the public
/// `ExecutionException(Throwable)`.
fn creation_constructors<'db>(
    ctx: &InferenceContext<'db>,
    base: TypeId<'db>,
    simple_creation: bool,
) -> Option<CreationConstructors<'db>> {
    let local = matches!(base.origin_ref(ctx.db), DeclOrigin::Local { .. });
    let outside_package =
        simple_creation && !local && base.fqn(ctx.db).package.as_str() != from_package(ctx);
    let mut candidates = Vec::new();
    let mut hidden = Vec::new();
    let mut first_visibility = None;
    let mut any_declared = false;
    let mut had_unavailable_api = false;
    let mut consider = |member_index, visibility| {
        first_visibility.get_or_insert(visibility);
        let constructor = ResolvedName::Member {
            owner: base,
            member_index,
        };
        let kotlin_protected_denied = simple_creation
            && !super::flow::is_java(ctx)
            && !owner_is_java(ctx, base)
            && visibility == vlie_def::Visibility::Protected
            && super::resolve::member_access_denied(ctx, base, visibility);
        if outside_package && visibility == vlie_def::Visibility::Protected
            || kotlin_protected_denied
            || super::resolve::constructor_access_denied(ctx, base, visibility)
        {
            hidden.push((constructor, visibility));
        } else {
            candidates.push(constructor);
        }
    };
    let source_class = if local {
        // Keep the declaring body's member indices, including synthesized
        // constructors, so declared_signature reads the same declaration.
        let item = vlie_hir::local_class_item(ctx.db, base)?;
        for (index, member) in item.members.iter().enumerate() {
            if let vlie_def::MemberItem::Constructor(ctor) = member {
                any_declared = true;
                if !vlie_resolve::is_kotlin_member_available(
                    ctx.db,
                    base,
                    index as u32,
                    ctx.file,
                    vlie_def::KotlinApiUseSite::Read,
                ) {
                    had_unavailable_api = true;
                    continue;
                }
                consider(index as u32, ctor.visibility);
            }
        }
        item.kind == vlie_def::ClassKind::Class
    } else {
        let decl = ctx.type_decl(base);
        let kotlin_metadata = !super::flow::is_java(ctx) && decl.is_kotlin_class(ctx.db);
        for member in decl.members(ctx.db).iter() {
            // Kotlin metadata names the declared constructors. JVM overloads
            // generated for defaults or @JvmOverloads are Java entry points.
            if matches!(member.kind, vlie_def::MemberDeclKind::Constructor { .. })
                && (!kotlin_metadata
                    || decl
                        .member_kotlin_value_params(ctx.db, member.member_index)
                        .is_some())
            {
                any_declared = true;
                if !vlie_resolve::is_kotlin_member_available(
                    ctx.db,
                    base,
                    member.member_index,
                    ctx.file,
                    vlie_def::KotlinApiUseSite::Read,
                ) {
                    had_unavailable_api = true;
                    continue;
                }
                consider(member.member_index, member.visibility);
            }
        }
        matches!(base.origin_ref(ctx.db), DeclOrigin::Source(_))
            && (decl.kind(ctx.db) == vlie_def::DeclKind::Class
                || decl.kind(ctx.db) == vlie_def::DeclKind::AnnotationDecl
                    && !super::flow::is_java(ctx)
                    && vlie_def::declaring_language(ctx.db, ctx.view, base)
                        .is_some_and(|language| language.is_kotlin()))
    };
    Some(CreationConstructors {
        candidates,
        hidden,
        first_visibility,
        default_only: source_class && !any_declared,
        had_unavailable_api,
    })
}

/// Whether every declared constructor of `class` was hidden by Kotlin API
/// availability (so a constructor reference `::Class` has no available target).
pub(super) fn class_has_only_api_unavailable_constructors<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
) -> bool {
    creation_constructors(ctx, class, true).is_some_and(|c| {
        c.candidates.is_empty() && c.hidden.is_empty() && !c.default_only && c.had_unavailable_api
    })
}

/// Report K06004 when every declared constructor of a Kotlin class was hidden
/// by `@SinceKotlin` / `API_VERSION` availability.
fn report_unavailable_api_constructors<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    name: &str,
    constructors: &CreationConstructors<'db>,
) -> bool {
    if constructors.candidates.is_empty()
        && constructors.hidden.is_empty()
        && !constructors.default_only
        && constructors.had_unavailable_api
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnresolvedReference,
                range,
                [smol_str::SmolStr::new(name)],
            ));
        return true;
    }
    false
}

/// A Kotlin constructor delegation uses the current instance's class
/// arguments for `this`, or the declared supertype arguments for `super`.
fn delegated_class_type<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<Type<'db>> {
    let written = ctx.bwsm.body.delegated_class(expr)?;
    let class =
        super::resolve::resolve_type_ref_in_body_scope(ctx, written, ctx.expr_position(expr));
    let own = super::resolve::enclosing_class_type_with_identity_args(ctx);
    if let TypeKind::Applied { base, .. } = class.kind(ctx.db)
        && let TypeKind::Applied { base: owner, .. } = own.kind(ctx.db)
        && base == owner
    {
        Some(own)
    } else {
        Some(class)
    }
}

/// The argument targets of a delegated constructor read the class
/// substitution used by final delegation selection.
pub(super) fn delegated_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<super::candidate::Candidate<'db>>> {
    let class = delegated_class_type(ctx, expr)?;
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return Some(Vec::new());
    };
    let Some(constructors) = creation_constructors(ctx, *base, false) else {
        return Some(Vec::new());
    };
    let site = super::candidate::Site::Receiver(super::candidate::Receiver::written(class));
    Some(
        constructors
            .candidates
            .iter()
            .filter_map(|name| super::candidate::Candidate::of(ctx, name, site))
            .collect(),
    )
}

/// Report K04002 or K06004 when `call`, which runs a constructor of the Kotlin
/// class `class` with `args` on the instance under construction, selects a
/// hidden constructor or finds every constructor unavailable at the effective
/// Kotlin API version.
pub(super) fn check_supertype_constructor<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    class: Type<'db>,
    args: &[ExprId<'db>],
) {
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return;
    };
    if super::flow::is_java(ctx) {
        return;
    }
    let Some(constructors) = creation_constructors(ctx, *base, false) else {
        return;
    };
    let arg_tys = argument_types(ctx, args);
    // The type arguments the supertype writes decide what its constructors
    // take: that of `Named<String?>` takes null.
    let site = super::candidate::Site::Receiver(super::candidate::Receiver::written(class));
    let candidates: Vec<_> = constructors
        .candidates
        .iter()
        .filter_map(|name| super::candidate::Candidate::of(ctx, name, site))
        .collect();
    let select = |arg_tys: &[InferTy<'db>]| {
        super::kotlin_call::KotlinSelection::of_candidates(
            ctx,
            candidates.clone(),
            call,
            arg_tys,
            args,
            &[],
        )
    };
    let selection = super::unstable_smartcast::search(ctx, args, &arg_tys, |arg_tys| {
        let selection = select(arg_tys);
        selection
            .applicable_candidate()
            .is_some()
            .then_some(selection)
    })
    .unwrap_or_else(|| select(&arg_tys));
    if let Some(constructor) = selection.applicable_candidate() {
        let settled =
            super::unstable_smartcast::settle_arguments(ctx, call, constructor, args, &arg_tys);
        if selection.is_unique(ctx) {
            record_builder_bounds(ctx, call, constructor, &settled, args);
        }
    }
    let source_class = matches!(base.origin(ctx.db), DeclOrigin::Source(_));
    let call = ReceiverCall {
        expr_id: call,
        method_name: vlie_def::CONSTRUCTOR_NAME,
        args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: Pass::Final,
    };
    if source_class {
        selection.record_navigation_candidates(
            ctx,
            call.expr_id,
            constructors.candidates.iter().cloned(),
        );
        let selected = selection
            .is_unique(ctx)
            .then(|| selection.applicable_candidate())
            .flatten()
            .map(|candidate| candidate.name.clone());
        if let Some(ResolvedName::Member {
            owner,
            member_index,
        }) = selected
        {
            ctx.in_progress
                .delegated_constructors
                .insert(call.expr_id, (owner, member_index));
        } else {
            ctx.in_progress.delegated_constructors.remove(&call.expr_id);
        }
    }
    let accessible = selection.applicable_candidate().is_some();
    if !accessible {
        let class_name = base
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_else(|| smol_str::SmolStr::new_static(vlie_def::CONSTRUCTOR_NAME));
        if report_unavailable_api_constructors(
            ctx,
            ctx.expr_diagnostic_range(call.expr_id),
            class_name.as_str(),
            &constructors,
        ) {
            return;
        }
        if source_class {
            report_hidden_constructors(ctx, &call, *base, &constructors);
        }
    }
}

/// Report K04002 at `call` for the constructor of `class` hidden from it that
/// takes its arguments, or for the first one when each is hidden.
fn report_hidden_constructors<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
    constructors: &CreationConstructors<'db>,
) -> bool {
    let takes_arguments = |name: &ResolvedName<'db>| {
        super::candidate::Candidate::of(ctx, name, super::candidate::Site::ImplicitSelf)
            .is_some_and(|candidate| super::bare_call::takes_arguments(ctx, call, candidate))
    };
    let selected = constructors
        .hidden
        .iter()
        .find(|(name, _)| takes_arguments(name))
        .or_else(|| {
            constructors
                .hidden
                .first()
                .filter(|_| constructors.candidates.is_empty())
        });
    if let Some(&(_, visibility)) = selected
        && matches!(
            visibility,
            vlie_def::Visibility::Private
                | vlie_def::Visibility::Internal
                | vlie_def::Visibility::Protected
        )
    {
        report_inaccessible_constructor(ctx, call.expr_id, class, visibility);
        return true;
    }
    false
}

/// Report the access failure of a resolved constructor declaration.
pub(super) fn report_inaccessible_constructor<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: TypeId<'db>,
    visibility: vlie_def::Visibility,
) {
    let name = class.fqn(ctx.db).class_path.last().cloned();
    super::resolve::report_inaccessible_member(
        ctx,
        expr_id,
        class,
        visibility,
        smol_str::format_smolstr!("{}()", name.unwrap_or_default()),
    );
}

/// Whether `owner` is declared in Java, in source or on the classpath.
pub(crate) fn owner_is_java(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> bool {
    vlie_def::declaring_language(ctx.db, ctx.view, owner) == Some(vlie_salsa::Language::Java)
}

/// The type of the call `method_name(args)` on a receiver whose members are
/// those of the class type `site`: the receiver's own type, an intersection
/// component, a type variable's bound or a captured variable's upper bound
/// (JLS 4.4, 4.9). The lookup reads `site`, so it sees a member reached
/// through a raw type erased (JLS 4.8); [`finish_receiver_call`] diagnoses
/// the call against the same `site`. `None` when `site` is no class type or
/// declares no such method.
fn lookup_receiver_method<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
) -> Option<InferTy<'db>> {
    let lookup = SelectionLookup::at_site(ctx, call, site)?;
    type_through_receiver(ctx, &lookup)
}

/// JLS 15.12.2 for a Java call through an explicit receiver: the methods of
/// the name that the receiver's type declares or inherits, checked for
/// applicability against the arguments in the three phases, through the
/// same diagnosis an unqualified call gets (ADR-0409), with the receiver's
/// type arguments, captured, substituted into each candidate's parameters.
/// The selection diagnoses applicability before inference and retains that
/// diagnosis for the check that reads the invocation's final type.
fn diagnose_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    owner: TypeId<'db>,
    receiver_type: Type<'db>,
    typed: &InferTy<'db>,
) {
    if !super::flow::is_java(ctx) {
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

/// The methods named `method_name` a Java call through the class `owner`
/// chooses among (JLS 15.12.2.1): the ones `owner` declares or inherits,
/// with every method `owner` itself declares, inaccessible ones too, since
/// javac's `Resolve.findMethod` weighs those and folds an inaccessible one
/// into the inapplicable candidates it reports (JDK-8255968). When that
/// leaves none, the candidates are the methods of the name `owner` inherits
/// and the call can't access ([`inaccessible_inherited_methods`]), which
/// the call is reported against as javac reports them.
pub(super) fn receiver_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    if vlie_hir::is_local_or_anonymous(ctx.db, owner) {
        return body_class_call_candidates(ctx, owner, method_name);
    }
    let mut candidates = closure_methods(ctx, owner, method_name);
    let mut seen: FxHashSet<_> = candidates.iter().cloned().collect();
    for member_index in super::func::member_indices(ctx, owner, method_name) {
        let own = ResolvedName::Member {
            owner,
            member_index,
        };
        if seen.insert(own.clone()) && !ctx.is_hidden(owner, member_index) {
            candidates.push(own);
        }
    }
    if candidates.is_empty() {
        return inaccessible_inherited_methods(ctx, owner, method_name);
    }
    candidates
}

/// The methods named `method_name` the class `owner` inherits from its
/// supertypes (JLS 8.4.8, 9.4.1) that the member closure leaves out because
/// the call can't access them: a package-private method of a class in the
/// package of `owner` called from another package, or a protected one
/// called from outside the package through no subclass. A private method
/// and a package-private one of another package are no member of `owner`,
/// so a call naming only those finds no method, as javac's
/// `Symbol.isInheritedIn` decides. Each part of a Kotlin multi-file facade
/// owns the methods it declares.
fn inaccessible_inherited_methods<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    let db = ctx.db;
    let own_package = owner.fqn(db).package;
    let own_type = crate::supertypes::erased_class_type(db, ctx.view, owner, Nullability::NotNull);
    let name_key = vlie_def::Name::new(method_name);
    let mut found = Vec::new();
    let mut seen = FxHashSet::default();
    for class in crate::supertypes::parameterized_supertypes(db, ctx.view, own_type)
        .iter()
        .filter_map(|s| match s.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
    {
        for part in vlie_def::source_facade_parts(db, class) {
            let decl = ctx.type_decl(part);
            for m in decl
                .members_named_in(db, ctx.file_import_map.language, &name_key)
                .iter()
            {
                if !vlie_resolve::is_kotlin_member_available(
                    db,
                    part,
                    m.member_index,
                    ctx.file,
                    vlie_def::KotlinApiUseSite::Read,
                ) {
                    continue;
                }
                let inherited = match m.visibility {
                    vlie_def::Visibility::Private => false,
                    vlie_def::Visibility::PackagePrivate => part.fqn(db).package == own_package,
                    _ => true,
                };
                let name = ResolvedName::Member {
                    owner: part,
                    member_index: m.member_index,
                };
                if matches!(m.kind, vlie_def::MemberDeclKind::Method { .. })
                    && inherited
                    && !ctx.is_hidden(part, m.member_index)
                    && vlie_resolve::is_inherited_by(db, owner, part, m)
                    && seen.insert(name.clone())
                {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// The methods named `method_name` the member closure of `owner`, a class
/// the item tree or a class file declares, gives a call from the body:
/// its own and inherited ones the call can access.
fn closure_methods<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    vlie_resolve::members_over_type_closure(ctx.db, owner, method_name, ctx.func.file(ctx.db))
        .into_iter()
        .filter(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            } => {
                !ctx.is_hidden(*owner, *member_index)
                    && ctx.method_modifiers(*owner, *member_index).is_some()
            }
            _ => false,
        })
        .collect()
}

/// [`receiver_call_candidates`] for `owner`, a local or anonymous class,
/// whose own methods live in the body declaring it, which the member
/// closure doesn't read: its own methods of the name, then those of each
/// supertype, nearest first, a local or anonymous one's read from its body
/// in turn and any other's from its member closure ([`closure_methods`]).
/// No supertype's private method is a member of `owner` (JLS 8.2), so
/// `new L2().m()` finds no method when `L2 extends L1` and `m` is private
/// to `L1`. A supertype's method a subtype already met overrides, one whose
/// parameter types, read as members of `owner` and erased, are a method's
/// declared by a subclass or subinterface of its class, is no member of
/// `owner` (JLS 8.4.2, 8.4.8.1, 9.4.1.1): `add(String)` of
/// `class L extends ArrayList<String>` overrides `ArrayList.add(E)`.
fn body_class_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    let db = ctx.db;
    let own_type = crate::supertypes::erased_class_type(db, ctx.view, owner, Nullability::NotNull);
    let as_member = super::candidate::Site::Receiver(super::candidate::Receiver::written(own_type));
    let classes: Vec<TypeId<'db>> = std::iter::once(owner)
        .chain(
            crate::supertypes::parameterized_supertypes(db, ctx.view, own_type)
                .iter()
                .filter_map(|s| match s.kind(db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                }),
        )
        .collect();
    let erased_params = |name: &ResolvedName<'db>| {
        super::candidate::Candidate::of(ctx, name, as_member).map(|c| {
            c.params
                .into_iter()
                .map(|p| super::overload::erasure(ctx, p))
                .collect::<Vec<_>>()
        })
    };
    let declaring = |name: &ResolvedName<'db>| match name {
        ResolvedName::Member { owner, .. } => Some(*owner),
        _ => None,
    };
    let mut super_bases: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    let mut seen = FxHashSet::default();
    let mut met: Vec<(ResolvedName<'db>, Option<Vec<Type<'db>>>)> = Vec::new();
    for (position, class) in classes.into_iter().enumerate() {
        let found: Vec<ResolvedName<'db>> = if vlie_hir::is_local_or_anonymous(db, class) {
            vlie_hir::local_or_anon_methods(db, class)
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, m)| {
                    m.name.as_str() == method_name
                        && (position == 0 || m.visibility != vlie_def::Visibility::Private)
                })
                .map(|(member_index, _)| ResolvedName::Member {
                    owner: class,
                    member_index,
                })
                .collect()
        } else {
            closure_methods(ctx, class, method_name)
        };
        for name in found {
            if !seen.insert(name.clone()) {
                continue;
            }
            let params = erased_params(&name);
            let overridden = position > 0
                && params.is_some()
                && met.iter().any(|(m, p)| {
                    *p == params
                        && declaring(m)
                            .zip(declaring(&name))
                            .is_some_and(|(sub, sup)| {
                                sub != sup
                                    && super_bases
                                        .entry(sub)
                                        .or_insert_with(|| {
                                            crate::supertypes::parameterized_supertypes(
                                                db,
                                                ctx.view,
                                                crate::supertypes::erased_class_type(
                                                    db,
                                                    ctx.view,
                                                    sub,
                                                    Nullability::NotNull,
                                                ),
                                            )
                                            .iter()
                                            .filter_map(|s| match s.kind(db) {
                                                TypeKind::Applied { base, .. } => Some(*base),
                                                _ => None,
                                            })
                                            .collect()
                                        })
                                        .contains(&sup)
                            })
                });
            if !overridden {
                met.push((name, params));
            }
        }
    }
    met.into_iter().map(|(name, _)| name).collect()
}

/// The selection of the Java call `expr_id` through the class type `site`
/// among `candidates`, from [`receiver_call_candidates`].
pub(super) fn select_through_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
    candidates: &[ResolvedName<'db>],
) -> super::overload::ReceiverSelection<'db> {
    let type_args = super::overload::explicit_type_args_at(ctx, call.expr_id);
    let selection = super::overload::CallSelection::of_call(
        ctx,
        candidates,
        call.arg_tys,
        call.args,
        false,
        Some(site),
        &type_args,
    );
    super::overload::ReceiverSelection::diagnosed(ctx, call, site, candidates, selection)
}

/// Substitute solved type-param values back into a `Type` that may contain
/// `TypeKind::TypeParam { owner, .. }` placeholders for `owner`.
///
/// A placeholder with no solved entry becomes `Error`: these are *method*
/// type parameters after solving, so a gap means inference genuinely failed
/// to determine one, not that the type is raw.
pub(super) fn substitute_type_params<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    crate::context::substitute_owner_type_params(
        ctx.db,
        owner,
        ty,
        solved,
        Some(Type::new_error(ctx.db)),
    )
}

/// Whether an argument is one [`retype_and_record_poly_argument`] re-types
/// against a candidate's parameter: a method invocation, which may be generic,
/// a diamond creation, which always is (JLS §15.9.3, §15.12), or a
/// conditional one of whose arms is either.
pub(super) fn is_poly_argument<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    match ctx.bwsm.body.exprs[arg] {
        Expr::Call { .. } => !resolves_to_non_generic_method(ctx, arg),
        Expr::New { diamond: true, .. } => true,
        Expr::NewAnonymous {
            anonymous_type_id, ..
        } => crate::supertypes::is_diamond_anonymous(ctx.db, anonymous_type_id),
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => [then_branch, else_branch].into_iter().any(|arm| {
            // A lambda or method reference operand makes the conditional a
            // poly expression whose type is its target (JLS 15.25.3), so
            // caffeine's `flag ? ForkJoinPool::commonPool : () -> Runnable::run`
            // is a `Factory<Executor>` there and not the arms' joined type.
            matches!(
                ctx.bwsm.body.exprs[arm],
                Expr::Lambda { .. } | Expr::MethodRef { .. }
            ) || is_poly_argument(ctx, arm)
        }),
        _ => false,
    }
}

/// Whether the Java call `arg` resolved to a method that declares no type
/// parameters of its own: no poly expression (JLS 15.12), so its type is
/// the same whatever candidate it is an argument of, and a candidate's type
/// variables read it as they read any standalone argument. `items()` beside
/// a generic `containsInAnyOrder(a)` then gives `assertThat`'s `T` its
/// `List<Item>` before the generic argument is re-typed.
fn resolves_to_non_generic_method<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    if !super::flow::is_java(ctx) {
        return false;
    }
    let Some((owner, member_index)) = ctx.in_progress.call_resolutions.get(arg).copied().flatten()
    else {
        return false;
    };
    crate::member_parameters::member_parameters(ctx.db, ctx.fim(), owner, owner, member_index)
        .is_some_and(|read| !read.is_generic())
}

fn record_retyped_poly_arg<'db>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    ty: Type<'db>,
) {
    if super::flow::is_java(ctx) {
        let recorded = super::resolve::project_invocation_captures(ctx.db, ctx.view, ty);
        ctx.in_progress
            .record_expr(arg_id, InferTy::Resolved(recorded));
    } else if !ty.has_transient_capture(ctx.db) {
        ctx.in_progress.record_expr(arg_id, InferTy::Resolved(ty));
    }
}

/// Re-type a *poly* argument expression against the chosen invocation's
/// parameter type during the check phase, recording the settled argument type
/// (REQ-5831) with invocation-local Java captures projected out, and recording
/// updated arm types for reference conditionals (`Expr::If`).
///
/// A generic method invocation has no standalone type — its own type
/// parameters are inferred from the target type — and a diamond creation is
/// inferred the same way (§15.9.3): `new ArrayList<>()` passed to a
/// `List<String>` parameter is an `ArrayList<String>`. A reference conditional
/// is a poly expression whose type is its target when each arm, a poly arm
/// re-typed against the target, is compatible with it (JLS 15.25.3); an arm
/// that isn't gives its own type. Diagnostics produced during re-typing are
/// discarded; returns the re-typed result with captures intact for the rest of
/// the invocation's checking, or `None` for a non-poly argument (see
/// [`is_poly_argument`]) or one whose re-typing did not resolve.
pub(super) fn retype_and_record_poly_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    let diagnostics_before = ctx.in_progress.diagnostics.len();
    let ty = retype_poly_argument_in_place(ctx, arg_id, target);
    ctx.in_progress.diagnostics.truncate(diagnostics_before);
    let t = ty?;
    if !matches!(ctx.bwsm.body.exprs[arg_id], Expr::If { .. }) {
        record_retyped_poly_arg(ctx, arg_id, t);
    }
    Some(t)
}

/// Re-type `arg_id` against `target` in place, recording re-typed leaf arm
/// types for reference conditionals (`Expr::If`).
fn retype_poly_argument_in_place<'db>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    if matches!(ctx.bwsm.body.exprs[arg_id], Expr::If { .. }) {
        let arms = reference_conditional_arms(ctx, arg_id)?;
        let mut checker = crate::SubtypeChecker::new(ctx.db, ctx.view);
        for (arm, standalone) in arms {
            let ty = if is_poly_argument(ctx, arm) {
                if let Some(retyped) = retype_poly_argument_in_place(ctx, arm, target) {
                    if !matches!(ctx.bwsm.body.exprs[arm], Expr::If { .. }) {
                        record_retyped_poly_arg(ctx, arm, retyped);
                    }
                    retyped
                } else {
                    standalone
                }
            } else {
                standalone
            };
            if !checker.is_assignable(ty, target) {
                return Some(ty);
            }
        }
        return Some(target);
    }
    if let Expr::NewAnonymous {
        anonymous_type_id,
        args,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
        && crate::supertypes::is_diamond_anonymous(ctx.db, *anonymous_type_id)
    {
        let (anonymous_type_id, args) = (*anonymous_type_id, args.clone());
        let created = crate::supertypes::anonymous_class_superclass(ctx.db, anonymous_type_id)
            .or_else(|| crate::supertypes::anonymous_class_interface(ctx.db, anonymous_type_id))?;
        ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
        let inferred = infer_anonymous_diamond(ctx, arg_id, created, &args);
        ctx.pop_expected();
        if let Some(AnonymousDiamond::Supertype(supertype)) = inferred {
            if let vlie_salsa::DeclOrigin::Anonymous { anon_index, .. } =
                anonymous_type_id.origin(ctx.db)
            {
                ctx.in_progress
                    .anonymous_supertypes
                    .insert(anon_index, supertype.with_nullability_stripped(ctx.db));
            }
            return Some(supertype);
        }
        return None;
    }
    if let Expr::New {
        type_ref,
        args,
        outer,
        diamond: true,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
    {
        let (type_ref, args, outer) = (type_ref.clone(), args.clone(), *outer);
        let outer_ty = outer.and_then(|o| match ctx.expr_ty(o) {
            InferTy::Resolved(t) => Some(t),
            _ => None,
        });
        ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
        let ty =
            super::resolve::resolve_new_expr_type(ctx, arg_id, &type_ref, &args, outer_ty, true);
        ctx.pop_expected();
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && let Some(erased) = erased_unchecked_diamond(ctx, arg_id, *base, &args)
        {
            return Some(erased);
        }
        return Some(ty);
    }
    let Expr::Call {
        receiver,
        method_name,
        args,
        type_args,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
    else {
        return None;
    };
    let (receiver, method_name, args, type_args) = (
        *receiver,
        method_name.clone(),
        args.clone(),
        type_args.clone(),
    );
    // The candidate's captures belong to the invocation being checked, so
    // the argument's own solve keeps them (ADR-0541); what this re-typing
    // records for the argument is put back, so none is ever recorded.
    let recorded = ctx.recorded_ty(arg_id);
    let keep_before = std::mem::replace(&mut ctx.keep_target_captures, true);
    ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
    // A range or an index expression lowered to a call is an operator's.
    let operator = super::operator_call::lowered_convention(ctx, arg_id);
    let ty = match (operator, receiver) {
        (Some(convention), Some(receiver)) => {
            super::operator_call::infer_operator_call(ctx, arg_id, receiver, convention, &args)
                .unwrap_or_else(|| ctx.error_ty())
        }
        _ => infer_call_combine(ctx, arg_id, receiver, &method_name, &args, &type_args),
    };
    ctx.pop_expected();
    ctx.keep_target_captures = keep_before;
    if let InferTy::Resolved(t) = ty
        && t.has_transient_capture(ctx.db)
    {
        ctx.in_progress.record_expr(arg_id, recorded);
    }
    match ty {
        InferTy::Resolved(t) => Some(t),
        _ => None,
    }
}

/// The type of the call `expr_id` that invokes `candidate`, a method of
/// the class `tid` it was looked up in through its receiver: the call's
/// resolution recorded, its access checked, and its result erased through
/// a raw `site`, inferred for a generic method, or as declared.
pub(super) fn type_selected_member<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    call_type_args: &[vlie_def::TypeRef],
    site: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let ResolvedName::Member {
        owner: tid,
        member_index,
    } = candidate.name
    else {
        return None;
    };
    record_call_resolution(ctx, expr_id, &candidate.name);
    // Java receiver selection already checked the member's access before
    // its diagnosis folded any access error into an overload error.
    let applicability = match ctx.receiver_selections.get(&expr_id) {
        Some(made) => made.diagnosis.applicability,
        None => {
            super::resolve::check_member_visible(ctx, tid, member_index, expr_id);
            super::overload::Applicability::Applies
        }
    };
    let arg_tys =
        &super::unstable_smartcast::settle_arguments(ctx, expr_id, candidate, args, arg_tys);
    if let Some(ret) = erased_by_raw_site(ctx, tid, member_index, site) {
        return Some(InferTy::Resolved(ret));
    }
    if let Some(result) = resolve_generic_method(
        ctx,
        expr_id,
        candidate,
        arg_tys,
        args,
        call_type_args,
        applicability,
    ) {
        if !super::flow::is_java(ctx) {
            record_builder_bounds(ctx, expr_id, candidate, arg_tys, args);
        }
        return Some(result);
    }
    if !super::flow::is_java(ctx) {
        record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
        finalize_nested_kotlin_args_against_params(ctx, &candidate.params, candidate.varargs, args);
        super::callable_ref::finalize_callable_ref_args(
            ctx,
            &candidate.params,
            candidate.varargs,
            args,
        );
    }
    record_builder_bounds(ctx, expr_id, candidate, arg_tys, args);
    crate::java_nullability::check_call_arguments_for_warning_mismatch(
        ctx,
        &candidate.params,
        candidate.varargs,
        args,
        arg_tys,
    );
    Some(InferTy::Resolved(candidate.result.read(ctx)))
}

fn candidate_vararg_element<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &super::candidate::Candidate<'db>,
) -> Option<Type<'db>> {
    candidate
        .kotlin_mapping
        .as_ref()
        .and_then(|mapping| mapping.vararg_element)
        .or_else(|| {
            candidate
                .varargs
                .then(|| candidate.params.last())
                .flatten()
                .map(|p| crate::kotlin_view::array_element(ctx.db, ctx.view, *p).unwrap_or(*p))
        })
}

/// Record Kotlin invocation or constructor shape, varargs element type, and
/// solved per-argument parameter target types when opt-in lowering facts are
/// requested.
fn record_kotlin_invocation_facts<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    args: &[ExprId<'db>],
    substituted_params: Option<&[Type<'db>]>,
    substituted_vararg_elem: Option<Type<'db>>,
) {
    let params = substituted_params.unwrap_or(&candidate.params);
    for (&arg, &param) in args.iter().zip(params) {
        if ctx.lambda_value_exits.contains_key(&arg) {
            super::func::finish_bottom_lambda_target(ctx, arg, param);
        }
    }
    if args
        .iter()
        .any(|arg| ctx.lambda_value_exits.contains_key(arg))
        && super::kotlin_call::has_lambda_return_resolution(ctx, &candidate.name)
    {
        for (&arg, &param) in args.iter().zip(params) {
            super::integer_literal::finish_contextual_lambda(ctx, arg, param);
        }
    }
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
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| vlie_def::source_facade(ctx.db, sf))
            .map(|facade| (facade, item_index)),
        ResolvedName::Type(owner) => Some((owner, 0)),
        _ => None,
    };
    let is_constructor = candidate.method_name == vlie_def::CONSTRUCTOR_NAME
        || matches!(candidate.name, ResolvedName::Type(_));
    let vararg_elem = substituted_vararg_elem.or_else(|| candidate_vararg_element(ctx, candidate));
    if let Some(member) = member {
        let suspend = ctx
            .method_modifiers(member.0, member.1)
            .is_some_and(|modifiers| modifiers.contains(vlie_def::Modifiers::SUSPEND));
        ctx.kotlin_invocations.insert(
            expr_id,
            crate::context::KotlinInvocationFact {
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
    record_kotlin_argument_facts(ctx, expr_id, candidate, args, params, vararg_elem);
}

/// Record the effective parameter type of each argument, including for
/// function values that have no declaration to record as an invocation.
fn record_kotlin_argument_facts<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    args: &[ExprId<'db>],
    params: &[Type<'db>],
    vararg_elem: Option<Type<'db>>,
) {
    let mut arg_pairs = Vec::with_capacity(args.len());
    if candidate.kotlin_mapping.is_some() {
        for (&arg_expr, &param) in args.iter().zip(params.iter()) {
            arg_pairs.push((arg_expr, param));
        }
    } else {
        let fixed = if candidate.varargs {
            params.len().saturating_sub(1)
        } else {
            params.len()
        };
        for (i, &arg_expr) in args.iter().enumerate() {
            let param = if i < fixed {
                params.get(i).copied()
            } else {
                vararg_elem
            };
            if let Some(param) = param {
                arg_pairs.push((arg_expr, param));
            }
        }
    }
    ctx.call_arg_targets.insert(expr_id, arg_pairs);
}

/// Record what the call `expr_id` of `candidate` says about the variables of
/// the builder lambdas around it, for [`resolve_generic_method`]'s solve step
/// to read back once the outer call finishes (body-driven PCLA). kotlinc
/// completes the calls of such a lambda in one constraint system with the
/// outer call, so each of them bounds a variable, generic or not: by an
/// argument whose parameter names it (`add(x)` inside `buildList { add(x) }`),
/// by the parameter's type when the argument's names it,
/// by the receiver of a member extension that names it, and as the receiver
/// itself, when the extension's own type arguments decide its arguments.
fn record_builder_bounds<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
) {
    if (!super::flow::is_java(ctx) && !candidate.accessible)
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
            let resolved_arg = match super::integer_literal::given_type(ctx, arg_expr) {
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
            let deferred = !super::flow::is_java(ctx)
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
        if !super::flow::is_java(ctx) {
            let trial: Vec<_> = contributions
                .iter()
                .flat_map(|(_, _, _, _, bounds)| bounds.iter().copied())
                .collect();
            if ctx.pcla.argument_conflicts(ctx.db, &trial) {
                if ctx.in_progress.reported_calls.insert(expr_id) {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KInapplicableCandidate,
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
                    crate::context::DeferredAssignability {
                        expr: arg_expr,
                        actual: arg_concrete,
                        expected,
                        kind: crate::context::DeferredAssignabilityKind::Argument(expr_id),
                    },
                );
            }
            super::pcla::consume(ctx, arg_expr);
            record_postponed_bindings(ctx, arg_expr, bounds);
        }
    }
    if !super::flow::is_java(ctx)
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

/// Whether a receiver of type `actual`, whose variables the calls of a
/// builder lambda have bounded so far, can be the `formal` that `extension`
/// declares: a `Sink<α>` that took an `Int` is no `Sink<String>`.
fn builder_receiver_fits<'db>(
    ctx: &InferenceContext<'db>,
    extension: &super::candidate::Candidate<'db>,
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

/// Whether `call` (or any nested call joined inside it) carries a genuinely
/// erroneous or postponed argument of its own.
fn nested_call_has_error_arg<'db>(
    ctx: &InferenceContext<'db>,
    call: &super::solve::NestedCall<'db>,
) -> bool {
    let mut stack = vec![call];
    while let Some(cur) = stack.pop() {
        for (k, (_, arg)) in cur.pairs.iter().enumerate() {
            if let Some(j) = cur.joined.iter().find(|j| j.pair == k) {
                if let super::solve::JoinedKind::Call(inner) = &j.kind {
                    stack.push(inner);
                }
                continue;
            }
            if arg.has_error(ctx.db) || type_contains_any_postponed(ctx, *arg) {
                return true;
            }
        }
    }
    false
}

/// Finalize any partially completed nested Kotlin arguments passed to a
/// non-generic enclosing Kotlin call against its concrete parameter types,
/// recording their solved type arguments and expression types at every depth.
pub(super) fn finalize_nested_kotlin_args_against_params<'db>(
    ctx: &mut InferenceContext<'db>,
    params: &[Type<'db>],
    is_vararg: bool,
    args: &[ExprId<'db>],
) {
    if ctx.nested_calls.is_empty() {
        return;
    }
    let fixed = if is_vararg {
        params.len().saturating_sub(1)
    } else {
        params.len()
    };
    let vararg_elem =
        is_vararg
            .then(|| params.last())
            .flatten()
            .and_then(|p| match p.kind(ctx.db) {
                TypeKind::Array(elem) => Some(*elem),
                _ => None,
            });
    for (k, &arg_expr) in args.iter().enumerate() {
        let param = if k < fixed {
            params.get(k).copied()
        } else {
            vararg_elem
        };
        let Some(param) = param else {
            continue;
        };
        let targets: Vec<(ExprId<'db>, Type<'db>)> = if ctx.nested_calls.contains_key(&arg_expr) {
            vec![(arg_expr, param)]
        } else if let Some(leaves) = super::kotlin_call::branch_results(ctx, arg_expr) {
            leaves
                .into_iter()
                .filter(|(leaf, _)| ctx.nested_calls.contains_key(leaf))
                .map(|(leaf, nullable_target)| {
                    let target = if nullable_target {
                        crate::context::nullable_type(ctx.db, param)
                    } else {
                        param
                    };
                    (leaf, target)
                })
                .collect()
        } else {
            continue;
        };
        let mut solved_branch = false;
        for (leaf_expr, target_ty) in targets {
            let Some(nested) = ctx.nested_calls.get(&leaf_expr).cloned() else {
                continue;
            };
            let sol = super::solve::solve_joint(
                ctx,
                &super::solve::Problem {
                    call: Some(nested.call),
                    owner: nested.owner,
                    declared_bounds: nested.declared_bounds.clone(),
                    pairs: nested.pairs.clone(),
                    return_target: Some((nested.ret, target_ty)),
                    recorded: nested.recorded.clone(),
                    exact: nested.exact.clone(),
                    mode: crate::infer::CompletionMode::Kotlin(
                        crate::infer::KotlinCompletionMode::Full,
                    ),
                    exceptions: Default::default(),
                },
                &nested.joined,
                super::solve::Retry::Never,
            );
            if sol.inconsistent || sol.unsettled {
                continue;
            }
            if sol.types.iter().all(Option::is_some) {
                let resolved: Vec<Type<'db>> = sol.types.iter().filter_map(|t| *t).collect();
                ctx.in_progress
                    .method_type_args
                    .insert(leaf_expr, (nested.owner, resolved.clone()));
                let final_ret = substitute_type_params(ctx, nested.owner, nested.ret, &resolved);
                ctx.in_progress
                    .expr_tys
                    .insert(leaf_expr, InferTy::Resolved(final_ret));
                solved_branch = true;
            }
            super::kotlin_call::record_nested(ctx, leaf_expr, &sol);
            ctx.nested_calls.remove(&leaf_expr);
        }
        if solved_branch && !ctx.nested_calls.contains_key(&arg_expr) {
            super::kotlin_call::refresh_branch_expr(ctx, arg_expr);
        }
    }
}

/// The indices of the methods named `method_name` that `tid` itself
/// declares and doesn't hide, whatever declares `tid`: a source file, a
/// class file, a Kotlin file through its JVM projection, or a body for a
/// local or anonymous class.
pub(super) fn declared_methods_named<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    if vlie_hir::is_local_or_anonymous(ctx.db, tid) {
        return vlie_hir::local_or_anon_methods(ctx.db, tid)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, m)| m.name.as_str() == method_name)
            .map(|(index, _)| index)
            .collect();
    }
    if !matches!(
        tid.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) && !vlie_def::is_kotlin_builtin(tid.fqn_ref(ctx.db))
    {
        return Vec::new();
    }
    ctx.type_decl(tid)
        .members_named_in(
            ctx.db,
            ctx.file_import_map.language,
            &vlie_def::Name::new(method_name),
        )
        .iter()
        .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))
        .filter(|m| !ctx.is_hidden(tid, m.member_index))
        .map(|m| m.member_index)
        .collect()
}

/// The return type of the method `member_index` of `owner` when `site`
/// reaches it through a raw type, the erasure of its declared return type
/// (JLS 4.8), or `None` when the member keeps its declared type.
fn erased_by_raw_site<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    site: Option<Type<'db>>,
) -> Option<Type<'db>> {
    let candidate = ResolvedName::Member {
        owner,
        member_index,
    };
    if !super::overload::is_erased_by_raw_type(ctx, &candidate, false, site) {
        return None;
    }
    super::overload::erased_member_return(ctx, owner, member_index)
}

/// Solve a diamond `new Foo<>(args)`'s omitted class-level type arguments
/// (JLS §15.9.3): the diamond is inferred as a generic method whose type
/// parameters are the class's, whose parameters are the constructor's and
/// whose return type is the class itself, so the arguments and the target,
/// the expected type in `ctx`, both inform it. `new TreeSet<>(names)` takes
/// `E` from `names`, and `List<String> l = new ArrayList<>()` from the target.
///
/// The constructor is selected as a generic method is (§15.12.2), per
/// candidate and phase, a class that declares none having its default
/// constructor (§8.8.9), and its check phase is a generic method's
/// (§18.5.2): its lambdas and method references are attributed against it.
/// A type parameter nothing informs resolves as a generic method's does: to
/// its declared bound, or unresolved when it has none, but never left raw.
///
/// Returns `None` when `tid` has no class-level type parameters, no
/// constructor's arity matches, or `tid` is neither a source nor a class-file
/// class, leaving the creation without type arguments.
pub(super) fn resolve_diamond_constructor_type_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<Box<[TypeArg<'db>]>> {
    let made = typing_diamond_selection(ctx, expr_id, tid, args)?;
    solve_diamond(ctx, expr_id, made, args).map(|d| d.args)
}

/// What the diamond of an anonymous class creation gives its class.
pub(super) enum AnonymousDiamond<'db> {
    /// The class or interface the creation names, with its inferred
    /// arguments, or raw when the creation is unchecked.
    Supertype(Type<'db>),
    /// No supertype, because the diamond is an error (J10001).
    Rejected,
}

/// What the diamond of the anonymous class creation `expr_id` infers for
/// `named`, the class or interface it names, from the arguments and the
/// target as a plain diamond does (JLS 15.9.3). javac requires each inferred
/// argument to be denotable, because the anonymous class takes the type as
/// its supertype (`Attr.visitNewClass`, `Check.checkDiamondDenotable`). The
/// erased type of an unchecked creation has no argument to check.
pub(super) fn infer_anonymous_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    named: Type<'db>,
    args: &[ExprId<'db>],
) -> Option<AnonymousDiamond<'db>> {
    let TypeKind::Applied { base, outer, .. } = named.kind(ctx.db) else {
        return None;
    };
    let (base, outer) = (*base, *outer);
    let made = typing_diamond_selection(ctx, expr_id, base, args)?;
    let solved = solve_diamond(ctx, expr_id, made, args)?;
    if let Some(erased) = erased_unchecked_diamond(ctx, expr_id, base, args) {
        return Some(AnonymousDiamond::Supertype(erased));
    }
    if !solved.denotable {
        return Some(AnonymousDiamond::Rejected);
    }
    Some(AnonymousDiamond::Supertype(Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: solved.args,
            outer,
        },
        Nullability::NotNull,
    )))
}

/// The type of the diamond creation `expr_id` of the generic class `tid`
/// when it applies only by an unchecked conversion, or `None` when it
/// doesn't. The creation is an invocation of a generic method returning the
/// class (JLS 15.9.3), so such a one infers the class's arguments from its
/// own arguments alone, whatever its target, and has the erased class as its
/// type (JLS 15.12.2.6, 18.5.2.1). The inferred arguments, which the lints
/// read the constructor's parameters with, are recorded.
pub(super) fn erased_unchecked_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<Type<'db>> {
    if !super::flow::is_java(ctx)
        || !ctx.in_progress.invocations.contains_key(&expr_id)
        || !invocation_is_unchecked(ctx, expr_id)
    {
        return None;
    }
    ctx.push_expected(Expected::Nothing);
    let inferred = resolve_diamond_constructor_type_args(ctx, expr_id, tid, args);
    ctx.pop_expected();
    let solved = match inferred {
        Some(inferred) => inferred.iter().filter_map(TypeArg::inner).collect(),
        None => erased_type_params(ctx, tid),
    };
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&expr_id) {
        invocation.method_type_params = Some(tid);
    }
    ctx.in_progress
        .method_type_args
        .insert(expr_id, (tid, solved));
    Some(crate::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        tid,
        Nullability::NotNull,
    ))
}

/// The erasure of each type parameter of the class `tid`: what JLS 18.4
/// resolves a variable to that nothing bounds but its declaration.
fn erased_type_params<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Vec<Type<'db>> {
    let count = vlie_hir::class_type_params(ctx.db, ctx.view, tid).len();
    (0..count)
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            let param = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                Nullability::NotNull,
            );
            super::overload::erasure(ctx, param)
        })
        .collect()
}

/// What [`solve_diamond`] concluded for the constructor it settled on.
struct DiamondSolve<'db> {
    /// The class's type arguments.
    args: Box<[TypeArg<'db>]>,
    /// Whether every argument is denotable (`Check.checkDenotable`).
    denotable: bool,
}

/// Whether a diamond creation `new Foo<>(args)` of the generic class `tid`
/// fails applicability inference (JLS 15.9.3, 18.5.1): every arity-matching
/// constructor gives a contradictory bound set when solved read-only against
/// `args` with `return_target: None`. `new Box<>("")` of a `Box<T extends
/// Number>` bounds `T` by `String` from below and `Number` from above;
/// `new Pair<>(ints, strings)` of a `Pair(List<T>, List<T>)` makes `T` equal
/// two types. javac reports it as `cant.apply.diamond.1`, J10001.
///
/// An argument that is a poly expression, whose type depends on the
/// constructor chosen, or whose type isn't known, could be what the
/// contradiction is really about, so a creation with one fails nothing.
pub(super) fn diamond_applicability_fails<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> bool {
    let mut arg_tys = Vec::with_capacity(args.len());
    for &a in args {
        if is_poly_argument(ctx, a)
            || matches!(
                ctx.bwsm.body.exprs[a],
                Expr::Lambda { .. } | Expr::MethodRef { .. } | Expr::If { .. } | Expr::Match { .. }
            )
        {
            return false;
        }
        let ty = ctx.expr_ty(a);
        let ty = ctx.table.resolve_completely(ty, None, ctx.db);
        if ty.has_error(ctx.db) {
            return false;
        }
        arg_tys.push(ty);
    }
    let candidates: Vec<super::candidate::Candidate<'db>> = if let Some(made) =
        ctx.diamond_selections.get(&expr_id)
        && made.tid == tid
    {
        made.selection.candidates().to_vec()
    } else {
        let Some((_, lists)) = diamond_constructor_candidates(ctx, tid, args.is_empty(), None)
        else {
            return false;
        };
        let simple_creation = matches!(ctx.bwsm.body.exprs[expr_id], Expr::New { .. });
        let Some(constructors) = creation_constructors(ctx, tid, simple_creation) else {
            return false;
        };
        let accessible = constructors.candidates;
        let invocable: Vec<_> = lists
            .iter()
            .filter(|c| matches!(c.name, ResolvedName::Type(_)) || accessible.contains(&c.name))
            .cloned()
            .collect();
        if invocable.is_empty() {
            lists
        } else {
            invocable
        }
    };
    let mut tested_any = false;
    for candidate in &candidates {
        let arity_matches = if candidate.varargs {
            args.len() + 1 >= candidate.params.len()
        } else {
            args.len() == candidate.params.len()
        };
        if !arity_matches {
            continue;
        }
        tested_any = true;
        let Some(own) = candidate.type_params.as_ref() else {
            return false;
        };
        let pairs =
            super::solve::argument_pairs(ctx, &candidate.params, &arg_tys, candidate.varargs);
        let sol = super::solve::solve(
            ctx,
            &super::solve::Problem {
                call: None,
                owner: own.owner,
                declared_bounds: own.bounds.clone(),
                pairs,
                return_target: None,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: crate::infer::CompletionMode::Full,
                exceptions: Default::default(),
            },
        );
        if !sol.inconsistent {
            return false;
        }
    }
    tested_any
}

/// The leaf arms of `arg`, each with its type, when it is a reference
/// conditional expression (JLS 15.25): one whose arms aren't both numeric or
/// both boolean. Such a conditional is a poly expression in an invocation
/// context, and `‹e1 ? e2 : e3 → T›` reduces to `‹e2 → T›` and `‹e3 → T›`
/// (JLS 18.2.1), a nested conditional arm reducing in turn. `None` for any
/// other argument, or an arm whose type isn't known.
fn reference_conditional_arms<'db>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, Type<'db>)>> {
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[arg]
    else {
        return None;
    };
    let mut leaves = Vec::new();
    let mut stack = vec![else_branch, then_branch];
    while let Some(e) = stack.pop() {
        match ctx.bwsm.body.exprs[e] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                stack.push(else_branch);
                stack.push(then_branch);
            }
            _ => {
                let ty = ctx.expr_ty(e);
                let ty = ctx.table.resolve_completely(ty, None, ctx.db);
                // A generic call or diamond that keeps its problem for the
                // enclosing invocation is typed by the joint solve, whatever
                // its standalone type left unknown.
                if ty.has_error(ctx.db) && !ctx.nested_calls.contains_key(&e) {
                    return None;
                }
                leaves.push((e, ty));
            }
        }
    }
    is_reference_conditional(ctx, &leaves).then_some(leaves)
}

/// [`reference_conditional_arms`] for a caller that can't resolve a type
/// still being inferred: an operand whose type isn't resolved yet makes it
/// `None`.
pub(super) fn conditional_operand_types<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, Type<'db>)>> {
    if !matches!(ctx.bwsm.body.exprs[arg], Expr::If { .. }) {
        return None;
    }
    let mut leaves = Vec::new();
    let mut stack = vec![arg];
    while let Some(e) = stack.pop() {
        match ctx.bwsm.body.exprs[e] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                stack.push(else_branch);
                stack.push(then_branch);
            }
            Expr::If { .. } => return None,
            _ => match ctx.expr_ty(e) {
                InferTy::Resolved(ty)
                    if !ty.has_error(ctx.db) || ctx.nested_calls.contains_key(&e) =>
                {
                    leaves.push((e, ty));
                }
                // A literal's type is its default one, known whatever the
                // inference still open (JLS 15.8.1).
                literal @ (InferTy::IntLiteral
                | InferTy::LongLiteral
                | InferTy::FloatLiteral
                | InferTy::DoubleLiteral) => {
                    leaves.push((e, super::overload::arg_type(ctx, &literal)));
                }
                _ => return None,
            },
        }
    }
    is_reference_conditional(ctx, &leaves).then_some(leaves)
}

/// Whether a conditional whose leaf operands have the types in `leaves` is a
/// reference conditional (JLS 15.25): its operands aren't all numeric, nor
/// all boolean.
fn is_reference_conditional<'db>(
    ctx: &InferenceContext<'db>,
    leaves: &[(ExprId<'db>, Type<'db>)],
) -> bool {
    let unboxed = |(_, t): &(ExprId<'db>, Type<'db>)| super::flow::unboxed_primitive(ctx.db, *t);
    let boolean = vlie_types::PrimitiveType::Boolean;
    let numeric = leaves
        .iter()
        .all(|leaf| unboxed(leaf).is_some_and(|p| p != boolean));
    let booleans = leaves.iter().all(|leaf| unboxed(leaf) == Some(boolean));
    !numeric && !booleans
}

/// Build the JLS 15.9.3 synthetic generic constructor candidates for a diamond
/// instantiation of `tid`.
///
/// Each constructor receives its own distinct synthetic `TypeId` owner keyed by
/// `(class, member_index)` (and `"default"` for an implicit default constructor)
/// so JLS 18.5.4 `more_specific` keeps candidate `a`'s type parameters rigid
/// while opening candidate `b`'s as independent inference variables (BUG-1015).
/// Returns `(class_type_param_count, candidates)`.
fn diamond_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    allow_default: bool,
    outer: Option<Type<'db>>,
) -> Option<(usize, Vec<super::candidate::Candidate<'db>>)> {
    use vlie_def::MemberDeclKind;

    // A constructor's parameter types: a class file's from its signature, a
    // source class's from its own declaration, read in its own file's scope.
    // A source constructor is variable-arity when its last parameter is, a
    // class-file one when its member is (`ACC_VARARGS`).
    type CtorTypeParams = Vec<(smol_str::SmolStr, Vec<vlie_def::TypeRef>)>;
    type SourceCtors<'db> = (
        std::sync::Arc<vlie_resolve::FileImportMap<'db>>,
        Vec<(u32, CtorTypeParams, Vec<vlie_def::TypeRef>, bool)>,
    );
    let db = ctx.db;
    let source_ctors_of =
        |file: vlie_salsa::FileId, cls: &vlie_def::ClassItem| -> Option<SourceCtors<'db>> {
            let ctors = cls
                .members
                .iter()
                .enumerate()
                .filter_map(|(i, m)| match m {
                    vlie_def::MemberItem::Constructor(c) => Some((
                        i as u32,
                        c.type_params
                            .iter()
                            .map(|tp| (tp.name.as_str().into(), tp.bounds.to_vec()))
                            .collect(),
                        c.params.iter().map(|p| p.type_ref.clone()).collect(),
                        c.params
                            .last()
                            .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG)),
                    )),
                    _ => None,
                })
                .collect();
            Some((
                vlie_resolve::file_import_map(db, db.lookup_file(file)?),
                ctors,
            ))
        };
    // A local class's declaration is its record in the declaring body,
    // re-extracted whole, and is read in its declaring file's scope.
    let source_ctors: Option<SourceCtors<'db>> = match tid.origin(ctx.db) {
        DeclOrigin::Bytecode => None,
        DeclOrigin::Source(file) => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            let cls = vlie_def::class_item_for_fqn(tree, &tid.fqn(ctx.db))?;
            Some(source_ctors_of(file, cls)?)
        }
        DeclOrigin::Local { file, .. } => Some(source_ctors_of(
            file,
            &vlie_hir::local_class_item(ctx.db, tid)?,
        )?),
        _ => return None,
    };
    let decl = ctx.type_decl(tid);
    let owner_fim = source_ctors.as_ref().map(|(fim, _)| fim.clone());
    let class_params = vlie_hir::class_type_params(ctx.db, ctx.view, tid);
    let Ok(cls_count_u16) = u16::try_from(class_params.len()) else {
        return None;
    };
    let cls_param_names_owned: Vec<(String, u16)> = class_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.to_string(), u16::try_from(i).ok()?)))
        .collect();
    if cls_param_names_owned.is_empty() {
        return None;
    }
    let cls_param_names: Vec<(&str, u16)> = cls_param_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let fqn = tid.fqn(ctx.db);
    let origin_tag = format!("{:?}", tid.origin_ref(ctx.db));

    // `(member_index, ctor_type_params, parameters, variable arity)` of each
    // constructor (JLS 15.9.3: a diamond's synthetic generic method declares
    // both the class's type parameters and the constructor's own).
    let signatures: Vec<(u32, CtorTypeParams, Vec<vlie_def::TypeRef>, bool)> = match &source_ctors {
        Some((_, ctors)) => ctors
            .iter()
            .map(|(i, tps, refs, vararg)| (*i, tps.clone(), refs.clone(), *vararg))
            .collect(),
        None => decl
            .members(ctx.db)
            .iter()
            .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
            .map(|m| {
                let ctor_tps = decl
                    .member_generic_signature(db, m.member_index)
                    .map(|tps| {
                        tps.iter()
                            .map(|tp| (tp.name.as_str().into(), tp.bounds.to_vec()))
                            .collect()
                    })
                    .unwrap_or_default();
                let params = (!super::flow::is_java(ctx))
                    .then(|| decl.kotlin_value_parameters(m.member_index))
                    .flatten()
                    .unwrap_or_else(|| decl.member_param_type_refs(db, m.member_index).to_vec());
                (
                    m.member_index,
                    ctor_tps,
                    params,
                    m.modifiers.contains(vlie_def::Modifiers::VARARG),
                )
            })
            .collect(),
    };
    // A class file lists its default constructor; a source class that
    // declares no constructor has one with no parameters (§8.8.9), and so
    // does an interface an anonymous class implements, of either origin,
    // for the diamond's inference (§15.9.3).
    let interface = matches!(
        decl.kind(ctx.db),
        vlie_def::DeclKind::Interface | vlie_def::DeclKind::FunInterface
    );
    let default_constructor = allow_default
        && (interface || matches!(&source_ctors, Some((_, ctors)) if ctors.is_empty()));
    let fim = owner_fim.unwrap_or_else(|| ctx.file_import_map.clone());

    // A source constructor's types are written inside its class, so a member
    // type of the class or of a class around it is in scope there (JLS 6.3):
    // `A(W<K, V> delegate)` in `Outer` names `Outer.W`. A class file names
    // every class by its binary name.
    let no_names: &[(&str, u16)] = &[];
    let in_class = source_ctors.is_some().then_some((no_names, tid));
    let cls_count = cls_param_names_owned.len();
    let resolve = |r: &vlie_def::TypeRef, names: &[(&str, u16)], owner| {
        let ty = resolve_type_ref_with_type_params(ctx.db, &fim, r, names, owner, in_class);
        crate::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
    };

    let build_owner = |tag: &str| {
        let mut segments: Vec<smol_str::SmolStr> = Vec::with_capacity(fqn.class_path.len() + 2);
        segments.extend(fqn.class_path.iter().cloned());
        segments.push(smol_str::SmolStr::new(&origin_tag));
        segments.push(smol_str::SmolStr::new(tag));
        let pkg = if fqn.package.is_empty() {
            smol_str::SmolStr::new_static("<ctor-subst>")
        } else {
            smol_str::format_smolstr!("<ctor-subst>.{}", fqn.package)
        };
        TypeId::new(
            ctx.db,
            DeclOrigin::Error,
            FqName::new(pkg, segments.into_boxed_slice()),
        )
    };
    let build_class_bounds = |owner: TypeId<'db>| -> Vec<Vec<Type<'db>>> {
        class_params
            .iter()
            .map(|tp| {
                tp.bounds
                    .iter()
                    .map(|b| resolve(b, &cls_param_names, owner))
                    .collect()
            })
            .collect()
    };
    let build_result = |owner: TypeId<'db>| -> Type<'db> {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: (0..cls_count_u16)
                    .map(|index| {
                        TypeArg::Invariant(Type::new(
                            ctx.db,
                            TypeKind::TypeParam { owner, index },
                            Nullability::NotNull,
                        ))
                    })
                    .collect(),
                outer,
            },
            Nullability::NotNull,
        )
    };
    let cls_names: Box<[smol_str::SmolStr]> = cls_param_names_owned
        .iter()
        .map(|(name, _)| smol_str::SmolStr::new(name))
        .collect();
    let throws = super::candidate::class_file_thrown_params(ctx, tid, &class_params);
    let constructor = |name: ResolvedName<'db>,
                       own_params: super::candidate::OwnTypeParams<'db>,
                       result: Type<'db>,
                       params: Vec<Type<'db>>,
                       varargs: bool,
                       accessible: bool| {
        super::candidate::Candidate {
            name,
            method_name: smol_str::SmolStr::new(vlie_def::CONSTRUCTOR_NAME),
            type_params: Some(own_params),
            params,
            kotlin_mapping: None,
            result: super::candidate::CandidateResult::declared(result),
            varargs,
            polymorphic_signature: false,
            throws: throws.clone(),
            thrown: Vec::new(),
            accessible,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: super::candidate::TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        }
    };
    let cls_rigid: Vec<Type<'db>> = (0..cls_count_u16)
        .map(|index| {
            Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                Nullability::NotNull,
            )
        })
        .collect();
    let mut lists: Vec<super::candidate::Candidate<'db>> = signatures
        .into_iter()
        .filter_map(|(member_index, ctor_tps, refs, varargs)| {
            let tag = member_index.to_string();
            let ctor_owner = build_owner(&tag);
            let declared_bounds = build_class_bounds(ctor_owner);
            let own_type = build_result(ctor_owner);
            let name = ResolvedName::Member {
                owner: tid,
                member_index,
            };
            let accessible =
                super::candidate::Candidate::of(ctx, &name, super::candidate::Site::Declared)
                    .is_none_or(|c| c.accessible);
            if ctor_tps.is_empty() {
                let params = refs
                    .iter()
                    .map(|p| resolve(p, &cls_param_names, ctor_owner))
                    .collect();
                Some(constructor(
                    name,
                    super::candidate::OwnTypeParams {
                        owner: ctor_owner,
                        names: cls_names.clone(),
                        bounds: declared_bounds,
                        rigid_params: Some(cls_rigid.clone().into_boxed_slice()),
                    },
                    own_type,
                    params,
                    varargs,
                    accessible,
                ))
            } else {
                // JLS 15.9.3: the synthetic generic method declares the class's
                // type parameters `0..cls_count` followed by the constructor's
                // `cls_count..`, with constructor type parameters shadowing
                // class type parameters of the same name (JLS 6.4.1).
                let ctor_count_u16 = u16::try_from(ctor_tps.len()).ok()?;
                cls_count_u16.checked_add(ctor_count_u16)?;
                let ctor_names_owned: Vec<(String, u16)> = ctor_tps
                    .iter()
                    .enumerate()
                    .filter_map(|(j, (name, _))| {
                        let idx = cls_count_u16.checked_add(u16::try_from(j).ok()?)?;
                        Some((name.to_string(), idx))
                    })
                    .collect();
                let lookup: Vec<(&str, u16)> = ctor_names_owned
                    .iter()
                    .map(|(s, i)| (s.as_str(), *i))
                    .chain(cls_param_names.iter().copied())
                    .collect();
                let mut combined_bounds = declared_bounds;
                for (_, tp_bounds) in &ctor_tps {
                    combined_bounds.push(
                        tp_bounds
                            .iter()
                            .map(|b| resolve(b, &lookup, ctor_owner))
                            .collect(),
                    );
                }
                let combined_names: Box<[smol_str::SmolStr]> = cls_param_names_owned
                    .iter()
                    .chain(ctor_names_owned.iter())
                    .map(|(name, _)| smol_str::SmolStr::new(name))
                    .collect();
                let real_ctor_owner =
                    vlie_hir::method_type_param_owner(ctx.db, ctx.file, tid, member_index)?;
                let rigid_params: Box<[Type<'db>]> = cls_rigid
                    .iter()
                    .copied()
                    .chain((0..ctor_count_u16).map(|index| {
                        Type::new(
                            ctx.db,
                            TypeKind::TypeParam {
                                owner: real_ctor_owner,
                                index,
                            },
                            Nullability::NotNull,
                        )
                    }))
                    .collect();
                let params = refs
                    .iter()
                    .map(|p| resolve(p, &lookup, ctor_owner))
                    .collect();
                Some(constructor(
                    name,
                    super::candidate::OwnTypeParams {
                        owner: ctor_owner,
                        names: combined_names,
                        bounds: combined_bounds,
                        rigid_params: Some(rigid_params),
                    },
                    own_type,
                    params,
                    varargs,
                    accessible,
                ))
            }
        })
        .collect();
    if default_constructor {
        let default_owner = build_owner("default");
        lists.push(constructor(
            ResolvedName::Type(tid),
            super::candidate::OwnTypeParams {
                owner: default_owner,
                names: cls_names,
                bounds: build_class_bounds(default_owner),
                rigid_params: Some(cls_rigid.into_boxed_slice()),
            },
            build_result(default_owner),
            Vec::new(),
            false,
            true,
        ));
    }
    Some((cls_count, lists))
}

/// The one overload selection of a diamond creation of the generic class
/// `tid` (JLS 15.9.3) among its constructors read as generic methods over
/// the class's type parameters (`diamond_constructor_candidates`), for
/// arguments of the types `arg_types`: the diamond's typing makes it and
/// solves the constructor it selects, and the creation's diagnosis reads the
/// one the typing made last (`made_diamond_selection`).
pub(crate) struct DiamondSelection<'db> {
    tid: TypeId<'db>,
    arg_types: Vec<Type<'db>>,
    cls_count: usize,
    pub(super) selection: super::overload::CallSelection<'db>,
}

/// The selection the typing of the diamond creation `expr_id` of `tid`
/// solves through, taken out of the context for the caller to put back:
/// the one it made, while its arguments keep the types it was made for, and
/// a new one when they don't. A body the walk attributes again, a lambda's
/// against another function type, can type an argument anew, which is a new
/// selection (JLS 15.12.2). `None` when `tid` has no class type parameters
/// or isn't a source or class-file class.
fn typing_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSelection<'db>> {
    let arg_types = diamond_arg_types(ctx, args);
    if let Some(made) = ctx.diamond_selections.remove(&expr_id)
        && made.tid == tid
        && made.arg_types == arg_types
    {
        return Some(made);
    }
    select_diamond(ctx, expr_id, tid, args, arg_types)
}

/// The selection the typing of the diamond creation `expr_id` of `tid` made
/// last, taken out of the context for the caller to put back, which the
/// creation's diagnosis reads as it stands, so the creation is diagnosed
/// against the selection it was typed through. A new one only when the
/// typing made none.
fn made_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSelection<'db>> {
    match ctx.diamond_selections.remove(&expr_id) {
        Some(made) if made.tid == tid => Some(made),
        _ => {
            let arg_types = diamond_arg_types(ctx, args);
            select_diamond(ctx, expr_id, tid, args, arg_types)
        }
    }
}

/// Each argument's type as a diamond's selection reads it.
fn diamond_arg_types<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Vec<Type<'db>> {
    args.iter()
        .map(|&a| super::overload::arg_type(ctx, &ctx.expr_ty(a)))
        .collect()
}

/// The selection of the diamond creation `expr_id` of `tid` for arguments of
/// the types `arg_types`.
///
/// The candidates are the constructors an invocation of `tid` takes
/// ([`creation_constructors`]), the accessible ones, and when the class
/// declares none, its default one; when none is accessible the creation's
/// diagnosis reports the access, and every constructor stays a candidate
/// so the creation is still typed.
fn select_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
    arg_types: Vec<Type<'db>>,
) -> Option<DiamondSelection<'db>> {
    let (cls_count, lists) = diamond_constructor_candidates(ctx, tid, args.is_empty(), None)?;
    let simple_creation = matches!(ctx.bwsm.body.exprs[expr_id], Expr::New { .. });
    let accessible = creation_constructors(ctx, tid, simple_creation)?.candidates;
    let invocable: Vec<_> = lists
        .iter()
        .filter(|c| matches!(c.name, ResolvedName::Type(_)) || accessible.contains(&c.name))
        .cloned()
        .collect();
    let lists = if invocable.is_empty() {
        lists
    } else {
        invocable
    };
    let selection = super::overload::CallSelection::among(ctx, lists, &arg_types, args);
    Some(DiamondSelection {
        tid,
        arg_types,
        cls_count,
        selection,
    })
}

/// The class type arguments of the diamond creation `expr_id`, inferred
/// through the constructor its selection `made` chose against the expected
/// type in `ctx`, with whether the constructor's bound set was consistent.
/// `made` is put back in the context.
fn solve_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    made: DiamondSelection<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSolve<'db>> {
    let arg_tys: Vec<Type<'db>> = args
        .iter()
        .map(|a| {
            let ty = ctx.expr_ty(*a);
            ctx.table.resolve_completely(ty, None, ctx.db)
        })
        .collect();
    // With no applicable constructor, which the creation reports, the one
    // recovery takes among the same candidates still gives the class's type
    // arguments, so the creation is never left raw.
    let cls_count = made.cls_count;
    let selected = made.selection.typed_candidate(args.len()).cloned();
    ctx.diamond_selections.insert(expr_id, made);
    let selected = selected?;
    // The check phase is a generic method's (JLS 18.5.2): its lambdas and
    // method references are attributed against the chosen constructor, and
    // in argument position with no proper target it keeps its context open
    // for the enclosing invocation.
    let inferred = super::java_call::infer_generic_invocation(
        ctx,
        expr_id,
        &selected,
        &arg_tys,
        args,
        super::overload::Applicability::Applies,
    )?;
    Some(DiamondSolve {
        args: inferred
            .type_args
            .into_iter()
            .take(cls_count)
            .map(TypeArg::Invariant)
            .collect(),
        denotable: inferred.denotable.into_iter().take(cls_count).all(|d| d),
    })
}

/// `supers`, a supertype chain, with each supertype that `declares` a member
/// moved after every later one that extends it and declares one too.
/// A method another supertype overrides is not inherited (JLS 8.4.8,
/// 9.4.1): `HttpClient extends Closeable, LifeCycle`, where
/// `LifeCycle.close()` overrides `Closeable.close()`, has `LifeCycle`'s,
/// which declares no `IOException`.
pub(super) fn overriders_first<'db>(
    ctx: &InferenceContext<'db>,
    supers: &[Type<'db>],
    declares: &dyn Fn(TypeId<'db>) -> bool,
) -> Vec<Type<'db>> {
    let base = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    let declaring: FxHashSet<Type<'db>> = supers
        .iter()
        .copied()
        .filter(|t| base(*t).is_some_and(declares))
        .collect();
    if declaring.len() < 2 {
        return supers.to_vec();
    }
    let super_bases: FxHashMap<Type<'db>, FxHashSet<TypeId<'db>>> = declaring
        .iter()
        .map(|&ty| {
            let bases = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty)
                .iter()
                .filter_map(|s| base(*s))
                .collect();
            (ty, bases)
        })
        .collect();
    let mut order = supers.to_vec();
    for _ in 0..order.len() {
        let mut moved = false;
        for i in 0..order.len() {
            if !declaring.contains(&order[i]) {
                continue;
            }
            let Some(b) = base(order[i]) else {
                continue;
            };
            let last_overrider = (i + 1..order.len()).rev().find(|&j| {
                super_bases
                    .get(&order[j])
                    .is_some_and(|bases| bases.contains(&b))
            });
            if let Some(j) = last_overrider {
                let ty = order.remove(i);
                order.insert(j, ty);
                moved = true;
                break;
            }
        }
        if !moved {
            break;
        }
    }
    order
}

/// Whether `class` or one of its superclasses in `supers` replaces the member
/// `declaration`, an owner and an index, of its own superclass by one it
/// gains by delegating an interface.
pub(super) fn replaced_by_delegation<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    supers: &[Type<'db>],
    declaration: (TypeId<'db>, u32),
) -> bool {
    !super::flow::is_java(ctx)
        && supers
            .iter()
            .filter_map(|t| match t.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .chain([class])
            .any(|c| {
                crate::override_table::replaced_by_delegation(ctx.db, ctx.view, c, declaration)
            })
}

/// Whether the class `tid` declares a method named `name` itself.
pub(super) fn declares_method_named(
    ctx: &InferenceContext<'_>,
    tid: TypeId<'_>,
    name: &str,
) -> bool {
    let name = vlie_def::Name::new(name);
    ctx.type_decl(tid)
        .members_named_in(ctx.db, ctx.file_import_map.language, &name)
        .iter()
        .any(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))
}

/// The type of the call `expr_id` of `method_name` through a receiver of
/// the class `tid` with the arguments `receiver_args`, selected once among
/// the methods of the name `tid` has, its own and inherited ones together,
/// and typed as a member of the supertype that declares it. `None` when
/// `tid` has no method of the name, and callers fall back to scope-based
/// resolution.
///
/// `site` is the receiver's type as written, enclosing type included, which
/// decides whether the member found is one of a raw type (JLS 4.8); `None`
/// for a receiver that names no generic class, such as `Object`.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub(super) fn lookup_method_in_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    method_name: &str,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    receiver_args: &[TypeArg<'db>],
    call_type_args: &[vlie_def::TypeRef],
    site: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let call = ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys,
        type_args: call_type_args,
        pass: Pass::Final,
    };
    let lookup = SelectionLookup::new(ctx, &call, tid, receiver_args, site);
    type_through_receiver(ctx, &lookup)
}

/// The type of the call `lookup` through its receiver, by its language's
/// selection among the methods of the name the receiver's class has: a
/// class's methods of a name are its own and the ones it inherits and
/// doesn't override, all candidates together (JLS 15.12.2.1), so the call
/// selects once among them all and types the method selected, with the
/// arguments its declaring supertype takes. fastutil's `Long2LongMap`
/// declares a deprecated `put(Long, Long)` and inherits `put(long, long)`,
/// which a `put(key, value)` of two `long`s calls in the strict phase, and
/// of abstract methods of one signature the one with the most specific
/// return type is selected (JLS 15.12.2.5), as the AWS SDK's
/// `GetObjectResponse.Builder.build()` is a `GetObjectResponse`. A Java
/// call's diagnosis reads the same selection; a Kotlin call that finds no
/// member it applies to answers with the best-effort type
/// [`super::kotlin_call::ArityFallback::Allowed`] gives.
fn type_through_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &SelectionLookup<'_, 'db>,
) -> Option<InferTy<'db>> {
    if super::flow::is_java(ctx) {
        super::java_call::type_receiver_selection(ctx, lookup)
    } else {
        super::kotlin_call::type_receiver_call(
            ctx,
            lookup,
            super::kotlin_call::ArityFallback::Allowed,
        )
    }
}

/// A call through a receiver whose class is `tid` with the arguments
/// `receiver_args`, as each language's selection through a receiver reads
/// it ([`super::java_call::type_receiver_selection`],
/// [`super::kotlin_call::type_receiver_call`]).
pub(super) struct SelectionLookup<'a, 'db> {
    pub(super) call: &'a ReceiverCall<'a, 'db>,
    pub(super) tid: TypeId<'db>,
    pub(super) receiver_args: Box<[TypeArg<'db>]>,
    /// The receiver's enclosing type, whose arguments the members of an inner
    /// class read for the enclosing classes' type variables.
    pub(super) outer: Option<Type<'db>>,
    /// The class type the call selects through, which its diagnosis names.
    pub(super) site: Type<'db>,
    /// The receiver's type as written; see [`lookup_method_in_type`].
    pub(super) written: Option<Type<'db>>,
    /// The receiver's supertypes, the receiver captured first
    /// (`capture_receiver`) so a `?` argument carries the receiver's own
    /// declared bound into the ancestor that declares the member, its
    /// arguments propagated so an inherited member of a generic ancestor is
    /// substituted. The receiver's own class sees the raw arguments, since it
    /// capture-converts against the right owner already.
    pub(super) supers: Vec<Type<'db>>,
    /// Whether the call selects in a class through its name, which reaches no
    /// instance member (`class_qualifier`).
    pub(super) through_class_name: bool,
}

impl<'a, 'db> SelectionLookup<'a, 'db> {
    /// The lookup of `call` through the class `tid` with the arguments
    /// `receiver_args`, `site` the receiver's type as written.
    fn new(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        tid: TypeId<'db>,
        receiver_args: &[TypeArg<'db>],
        site: Option<Type<'db>>,
    ) -> Self {
        let outer = match site.map(|site| site.kind(ctx.db)) {
            Some(TypeKind::Applied { base, outer, .. }) if *base == tid => *outer,
            _ => None,
        };
        let receiver_ty = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: receiver_args.into(),
                outer,
            },
            Nullability::NotNull,
        );
        let supers = crate::supertypes::parameterized_supertypes(
            ctx.db,
            ctx.view,
            super::resolve::capture_receiver(ctx, receiver_ty),
        )
        .to_vec();
        Self {
            call,
            tid,
            receiver_args: receiver_args.into(),
            outer,
            site: site.unwrap_or(receiver_ty),
            written: site,
            supers,
            through_class_name: false,
        }
    }

    /// The lookup of `call` through the class type `site`; `None` when
    /// `site` is no class type.
    pub(super) fn at_site(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        site: Type<'db>,
    ) -> Option<Self> {
        let TypeKind::Applied { base, args, .. } = site.kind(ctx.db) else {
            return None;
        };
        Some(Self::new(ctx, call, *base, args, Some(site)))
    }

    /// The lookup of `call` in the class of `class` through its name, which
    /// reaches no instance member.
    fn at_class_name(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        class: Type<'db>,
    ) -> Option<Self> {
        Self::at_site(ctx, call, class).map(|lookup| Self {
            through_class_name: true,
            ..lookup
        })
    }

    /// The receiver's class type with its arguments, enclosing type left out.
    pub(super) fn receiver_type(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: self.tid,
                args: self.receiver_args.clone(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }
}

/// The package of the file under inference, dotted.
pub(super) fn from_package(ctx: &InferenceContext<'_>) -> String {
    ctx.fim()
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default()
}

/// Which parameter the last argument of the Kotlin call `call` is passed to:
/// the last one for a lambda written after the parentheses.
pub(super) fn last_argument_of<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
) -> vlie_def::LastArgument {
    if ctx.bwsm.source_map.has_trailing_lambda(&call) {
        vlie_def::LastArgument::ToLastParameter
    } else {
        vlie_def::LastArgument::InOrder
    }
}

/// The per-argument named-argument labels of the `Call` at `expr_id` (see
/// [`vlie_hir::Expr::Call::arg_names`]), or empty when `expr_id` is not a `Call`
/// (never the case for a call-application diagnostic call site, but keeps this
/// total).
pub(super) fn call_arg_names<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Box<[Option<smol_str::SmolStr>]> {
    match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir::Expr::Call { arg_names, .. } => arg_names.clone(),
        _ => Box::new([]),
    }
}

/// Record structural self-recursion and diagnose a recursive inline call.
pub(super) fn check_self_recursion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
) {
    // Structural self-recursion fact: the resolved callee is the function that
    // contains this call. Recorded for both K11001 (below) and K11010
    // `TailRecursionInTry`, computed downstream in `vlie-cfg` from this set —
    // no argument typing involved, so no Kotlin false-positive risk.
    let is_self_recursive = resolved_is_enclosing_fn(ctx, best);
    if is_self_recursive {
        ctx.in_progress.self_recursive_calls.insert(expr_id);
    }

    // K11001: a Kotlin `inline` function that calls itself cannot be expanded at the
    // call site. Emit when the resolved target is the enclosing function and it is
    // `inline`. Structural (no argument typing), so no Kotlin false-positive risk.
    if super::resolve::enclosing_is_inline(ctx) && is_self_recursive {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(
                vlie_common::DiagnosticKind::KRecursionInInline,
                ctx.expr_diagnostic_range(expr_id),
            ));
    }
}

/// Whether `resolved` refers to the function currently under inference — the basis
/// for detecting a self-recursive call (K11001, K11010). Handles a top-level
/// function and a direct method of a top-level class; anonymous-class members
/// never match.
fn resolved_is_enclosing_fn<'db>(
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
                    super::resolve::enclosing_class_type(ctx).kind(ctx.db),
                    TypeKind::Applied { base, .. } if *base == *owner
                )
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;

    fn body_diagnostics(
        db: &dyn vlie_salsa::Db,
        sf: vlie_salsa::SourceFile,
        top_level: u32,
        member_index: u32,
    ) -> Vec<vlie_common::Diagnostic> {
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(top_level),
            member_index,
        );
        crate::inference_cyclic(db, func).diagnostics.to_vec()
    }

    #[test]
    fn kotlin_fun_interface_sam_constructor_wrong_arity_emits_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "fun interface Action { fun run() }\n\
             fun zero() { Action() }\n\
             fun two() { Action({}, {}) }",
        );
        db.seal_workspace();
        let zero_diags = body_diagnostics(db.db(), sf, 1, 0);
        assert!(
            zero_diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
            "0-arg fun interface SAM constructor must emit K11002, got {zero_diags:?}"
        );
        let two_diags = body_diagnostics(db.db(), sf, 2, 0);
        assert!(
            two_diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
            "2-arg fun interface SAM constructor must emit K11002, got {two_diags:?}"
        );
    }

    #[test]
    fn nested_diamonds_on_sibling_nested_classes_do_not_collide_ctor_owner() {
        let (mut db, sf) = TestDb::single_java(
            "class Outer {\n\
                 static class A<T> { A(T t) {} }\n\
                 static class B<U> { B(U u) {} }\n\
             }\n\
             class Use {\n\
                 Outer.A<Outer.B<String>> f(String s) {\n\
                     return new Outer.A<>(new Outer.B<>(s));\n\
                 }\n\
             }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String extends Object {}");
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 1, 0);
        assert!(
            diags.is_empty(),
            "nested sibling diamonds must not collide on synthetic ctor_owner, got {diags:?}"
        );
    }

    #[test]
    fn explicit_this_receiver_inline_self_recursion_reports_recursion_in_inline() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class C {\n\
                 inline fun f() { this.f() }\n\
             }",
        );
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 0, 0);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KRecursionInInline),
            "explicit `this.f()` in inline fun must report recursion in inline, got {diags:?}"
        );
    }

    #[test]
    fn kotlin_explicit_type_arg_finalizes_nested_generic_branch_arg() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface MyList<out T>\n\
             class Item\n\
             class Ops {\n\
                 fun <E> emptyList(): MyList<E> = emptyList()\n\
             }\n\
             fun <T> take(x: T) {}\n\
             fun f(c: Boolean, ops: Ops) {\n\
                 take<MyList<Item>>(if (c) ops.emptyList() else ops.emptyList())\n\
             }",
        );
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 4, 0);
        assert!(
            diags.is_empty(),
            "explicit type arg must finalize nested generic branch args without K10003, got {diags:?}"
        );
    }
}
