// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_def::TypeRef;
use vlie_hir::{Expr, ExprId, ReturnScope};
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::context::{
    CallbackInputs, Expected, InferenceContext, LambdaFrame, LambdaReturnFrame,
    resolve_type_ref_impl, resolve_type_ref_with_type_params,
};
use crate::infer::{Bound, BoundKind};

use super::call::{substitute_type_params, type_arg_inner};
use super::candidate::{Candidate, CandidateResult, Site, expression_body_result};
use super::drive::{PostStep, Step, push_post};
use super::expr::infer_expr;
use super::flow::infer_pat;
use super::new_overload::ReferencedAfter;

/// The codes a lambda body that misses its target's result is reported under.
const LAMBDA_BODY_KINDS: [vlie_common::DiagnosticKind; 5] = [
    vlie_common::DiagnosticKind::LambdaReturnNotConvertible,
    vlie_common::DiagnosticKind::LambdaReturnLossyConversion,
    vlie_common::DiagnosticKind::LambdaReturnsValueForVoid,
    vlie_common::DiagnosticKind::LambdaMissingReturnValue,
    vlie_common::DiagnosticKind::LambdaConditionalBodyForVoid,
];

// ── Method references (#136 2b) ────────────────────────────────────────────

/// Infer the type of a method reference (`receiver::method`, `Type::method`,
/// or `Type::staticMethod`).
///
/// If the expected context provides a SAM (functional) interface type, the
/// reference's arity is matched against the SAM signature (accounting for
/// bound vs. unbound vs. static reference shapes) and the SAM interface
/// type itself is returned, mirroring lambda Case B's SAM branch. Otherwise
/// a `TypeKind::Function` is constructed directly from the resolved
/// method's signature.
/// Resolve a method reference given that its receiver (if any) has already been
/// evaluated (its type read from [`InferenceContext::expr_ty`]).
pub(super) fn infer_method_ref_combine<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    type_ref: Option<&TypeRef>,
    method_name: &str,
) -> InferTy<'db> {
    if method_name == vlie_hir::MISSING_NAME {
        return ctx.error_ty();
    }
    if !super::flow::is_java(ctx) {
        return super::callable_ref::infer_kotlin_callable_ref(
            ctx,
            expr_id,
            receiver,
            type_ref,
            method_name,
        );
    }
    if ctx.record_lowering_facts {
        ctx.intrinsic_signatures.remove(&expr_id);
    }
    // An array constructor reference, `T[]::new`, is the function `int -> T[]`
    // (JLS 15.13.1): an array type has no constructor members to look up, so
    // the owner search below would find nothing and type it `Object`.
    if receiver.is_none()
        && method_name == "new"
        && let Some(array @ TypeRef::Array { .. }) = type_ref.map(TypeRef::unannotated)
    {
        let ret =
            super::resolve::resolve_type_ref_in_body_scope(ctx, array, ctx.expr_position(expr_id));
        let int = ctx.value_type(vlie_types::PrimitiveType::Int);
        if ctx.record_lowering_facts {
            ctx.intrinsic_signatures.insert(
                expr_id,
                Type::new(
                    ctx.db,
                    TypeKind::Function {
                        receiver: None,
                        params: Box::new([int]),
                        ret,
                        suspend: false,
                    },
                    Nullability::Unknown,
                ),
            );
        }
        return InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: vec![int].into(),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        ));
    }

    let resolved = receiver.map(|r| {
        let ty = ctx.expr_ty(r);
        ctx.table.resolve_completely(ty, None, ctx.db)
    });
    // Retyping an argument against the selected SAM can reuse the site if
    // its qualifier still has the same type. This also keeps T::m unbound
    // after the path has been attributed as the type variable T.
    let site = ctx
        .reference_sites
        .remove(&expr_id)
        .filter(|site| resolved.is_none_or(|ty| ty == site.self_ty))
        .or_else(|| ReferenceSite::compute(ctx, expr_id, resolved));
    let Some(site) = site else {
        return ctx.error_ty();
    };

    let tid = site.tid;
    let bound = site.bound;
    if let Some(r) = receiver
        && !bound
        && matches!(site.self_ty.kind(ctx.db), TypeKind::TypeParam { .. })
    {
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(site.self_ty));
    }
    let qualifier_ty = (!bound).then_some(site.qualifier);
    if method_name == "new"
        && let Some(qualifier) = qualifier_ty
    {
        ctx.in_progress.type_ref_resolutions.insert(
            vlie_hir::TypeRefSource::ConstructorReference { expr: expr_id },
            qualifier,
        );
    }
    ctx.reference_sites.insert(expr_id, site.clone());

    // If the expected context is a SAM interface, try to match the
    // reference's arity against it directly (no separate signature lookup
    // needed beyond confirming a same-arity method exists).
    if let Some(InferTy::Resolved(expected_ty)) = ctx.current_expected().cloned()
        && let Some((sam_params, _sam_ret)) = extract_sam_signature(expected_ty, ctx)
    {
        // By arity alone: only the recovery when the §15.13.1 search below
        // finds nothing applicable (an incomplete classpath, say) — typing the
        // reference by some same-arity member beats typing it by none.
        // Whether a method of the name has an arity JLS 15.13.1 lets this
        // reference use: the SAM's own arity for a bound reference or a
        // static method, one less for an unbound instance method. The
        // recovery below also takes the other staticness, so it can't
        // decide J08010. An unbound reference takes the receiver as the
        // SAM's first parameter, so a SAM with none admits no unbound one.
        let unbound_arity = sam_params.len().checked_sub(1);
        let declarable_arity = if bound {
            site.member_of_arity(sam_params.len(), None).is_some()
        } else {
            site.member_of_arity(sam_params.len(), Some(true))
                .or_else(|| unbound_arity.and_then(|n| site.member_of_arity(n, Some(false))))
                .is_some()
        };
        let arity_match = if bound {
            site.member_of_arity(sam_params.len(), None)
        } else {
            // A type-qualified reference (`Type::method`) is ambiguous
            // between an unbound instance method (its own arity is the SAM's
            // arity minus the implicit receiver) and a genuinely static one
            // (arity matches the SAM directly) until a candidate is actually
            // found — arity alone can't tell which, and trying the unbound
            // interpretation's arity unconditionally first previously picked
            // an unrelated static overload at that arity when one existed
            // (`Tuple::of` targeting a 2-param SAM matched the static
            // `Tuple.of(T1)` 1-param overload instead of `Tuple.of(T1, T2)`).
            // Require staticness to agree with each interpretation's own
            // arity; only fall back to an unconstrained match if neither
            // resolves.
            site.member_of_arity(sam_params.len(), Some(true))
                .or_else(|| unbound_arity.and_then(|n| site.member_of_arity(n, Some(false))))
                .or_else(|| unbound_arity.and_then(|n| site.member_of_arity(n, None)))
        }
        .or_else(|| site.member_of_arity(sam_params.len(), None));
        // A Java reference with no declarable arity has no compile-time
        // declaration, so recovery must not supply one; it falls to J08010.
        let recovery = if method_name != "new" && !declarable_arity {
            None
        } else {
            arity_match
        };
        let declaration = site.declaration(ctx, &sam_params);
        let selected = matches!(&declaration, Declaration::Found(..));
        let member_idx = match declaration {
            Declaration::Found(owner, index) => Some((owner, index)),
            Declaration::Missing => recovery,
            Declaration::Ambiguous => None,
        };
        if !bound && method_name != "new" {
            let raw = site.searches_raw_type(ctx, member_idx, &sam_params);
            ctx.in_progress
                .raw_method_ref_qualifiers
                .insert(expr_id, raw);
        }
        // An explicitly parameterized constructor reference states its own
        // result type outright: `ArrayList<Double>::new` produces
        // `ArrayList<Double>`. The signature lookup builds a constructor's
        // return type from the owner alone, dropping those arguments to a
        // raw `ArrayList`, and a classpath owner has no method-level type
        // parameters to solve from either — so vavr's
        // `collect(ArrayList<Double>::new, ArrayList::add, ArrayList::addAll)`
        // left `<R>` unsolved and every call on the result read as
        // unresolved. A *raw* `ArrayList::new` is excluded: its arguments
        // genuinely need inferring, which this shortcut cannot do.
        let ctor_result = (method_name == "new")
            .then_some(qualifier_ty)
            .flatten()
            .filter(
                |q| matches!(q.kind(ctx.db), TypeKind::Applied { args, .. } if !args.is_empty()),
            );
        if let Some(ret) = ctor_result
            && sam_return_is_unsolved(ctx, expected_ty)
        {
            if let Some((owner_tid, member_idx)) = member_idx {
                ctx.in_progress
                    .method_ref_resolutions
                    .insert(expr_id, Some((owner_tid, member_idx)));
            }
            return InferTy::Resolved(Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: sam_params.into(),
                    ret,
                    suspend: false,
                },
                Nullability::NotNull,
            ));
        }
        if let Some((owner_tid, member_idx)) = member_idx {
            ctx.in_progress
                .method_ref_resolutions
                .insert(expr_id, Some((owner_tid, member_idx)));
            // javac's referent signature is the selected member's own
            // parameter list (an unbound receiver is not a formal).
            // The member-of-arity recovery has no selected declaration.
            if ctx.record_lowering_facts && selected {
                let signature = if method_name == "new" {
                    constructor_ref_signature(ctx, owner_tid, member_idx, &sam_params)
                } else {
                    let explicit = method_ref_type_args(ctx, expr_id);
                    let member_of =
                        (bound || site.self_ty != site.qualifier).then_some(site.qualifier);
                    referenced_method(ctx, owner_tid, member_idx, &sam_params, bound, member_of)
                        .filter(|method| {
                            method.declared_bounds.is_empty()
                                || explicit.len() == method.declared_bounds.len()
                        })
                        .map(|method| {
                            let (mut params, ret) = method.instantiate(ctx, &sam_params, &explicit);
                            if method.receiver.is_some() {
                                params.remove(0);
                            }
                            (params, ret)
                        })
                };
                if let Some((params, ret)) = signature {
                    let signature = Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: None,
                            params: params.into(),
                            ret,
                            suspend: false,
                        },
                        Nullability::Unknown,
                    );
                    ctx.intrinsic_signatures.insert(expr_id, signature);
                }
            }
            // When the target SAM's own return position is still unsolved —
            // it is the *outer* call's type parameter, as in vavr's
            // `<R> Iterator<R> yield(BiFunction<? super T1, ? super T2, ?
            // extends R>)` — echoing `expected_ty` straight back tells that
            // call nothing it did not already assume, so `R` stays `Error`
            // and every use of the result collapses. Describe the reference
            // by the referenced method's *real* signature instead, with its
            // own type parameters solved from the SAM's parameter types
            // (JLS §18.5.2): `Tuple::of` against
            // `BiFunction<? super Integer, ? super Month, ? extends R>`
            // yields `(Integer, Month) -> Tuple2<Integer, Month>`, which is
            // what `R` must be inferred from.
            // Only when the reference's own signature is actually more
            // informative — its return type fully resolved. A SAM return can
            // also read as `Error` because the target's own return *type
            // name* did not resolve (no classpath), and there the reference's
            // return will not resolve either; replacing the clean interface
            // type with an equally uninformative function type would lose
            // information rather than add it.
            // The receiver an unbound reference's own signature takes (JLS
            // 15.13.1): a parameterized qualifier is the type searched, so it
            // is the receiver as written. An exact reference whose target's
            // first parameter is still unsolved takes its qualifier too,
            // which is what bounds that parameter (JLS 18.2.1's
            // `‹P1 <: ReferenceType›`): `pick(String::length)` against
            // `<F> F pick(Function<? super F, ?>)` gives `F` `String`.
            let searched = qualifier_ty.filter(|q| {
                !bound
                    && method_name != "new"
                    && match q.kind(ctx.db) {
                        TypeKind::Applied { args, outer, .. }
                            if !args.is_empty()
                                || (outer.is_some()
                                    && !crate::supertypes::is_raw_class_type(
                                        ctx.db, ctx.view, *q,
                                    )) =>
                        {
                            true
                        }
                        TypeKind::Applied { .. } => {
                            !crate::supertypes::is_raw_class_type(ctx.db, ctx.view, *q)
                                && sam_params
                                    .first()
                                    .is_some_and(|p| type_is_unsolved(ctx, *p))
                                && site.is_exact()
                        }
                        _ => false,
                    }
            });
            let by_signature = sam_return_is_unsolved(ctx, expected_ty) || searched.is_some();
            let explicit = method_ref_type_args(ctx, expr_id);
            let referenced = (by_signature && method_name != "new")
                .then(|| {
                    let member_of = if bound || site.self_ty != site.qualifier {
                        Some(site.qualifier)
                    } else {
                        searched
                    };
                    let mut method = referenced_method(
                        ctx,
                        owner_tid,
                        member_idx,
                        &sam_params,
                        bound,
                        member_of,
                    )?;
                    if method.receiver.is_some() && site.self_ty != site.qualifier {
                        method.receiver = Some(site.self_ty);
                    }
                    Some(method)
                })
                .flatten();
            // An inexact reference to a generic method in argument position
            // joins the enclosing invocation's solve (ADR-0652).
            match &referenced {
                Some(m)
                    if explicit.is_empty()
                        && ctx.call_arguments.contains(&expr_id)
                        && m.joins(ctx)
                        && !m.params.iter().chain([&m.ret]).any(|t| t.has_error(ctx.db)) =>
                {
                    ctx.nested_method_refs.insert(expr_id, m.clone());
                }
                _ => {
                    ctx.nested_method_refs.remove(&expr_id);
                }
            }
            if by_signature
                && let Some((params, ret)) = if method_name == "new" {
                    constructor_ref_signature(ctx, owner_tid, member_idx, &sam_params)
                } else {
                    referenced.map(|m| {
                        let (params, ret) = m.instantiate(ctx, &sam_params, &explicit);
                        let ret = method_ref_declared_result(ctx, tid, owner_tid, method_name, ret);
                        (params, ret)
                    })
                }
                && !type_is_unsolved(ctx, ret)
            {
                return InferTy::Resolved(Type::new(
                    ctx.db,
                    TypeKind::Function {
                        receiver: None,
                        params: params.into(),
                        ret,
                        suspend: false,
                    },
                    Nullability::NotNull,
                ));
            }
            return InferTy::Resolved(expected_ty);
        }
        // A class that declares no constructor has its default one (JLS
        // 8.8.9), no member of the class, which a `new` reference with no
        // parameters denotes: the reference has its target's type (JLS
        // 15.13.2) whose result it creates.
        if method_name == "new"
            && sam_params.is_empty()
            && member_signature(ctx, tid, method_name)
                .is_some_and(|m| m.member_index.is_none() && m.params.is_empty())
            && !sam_return_is_unsolved(ctx, expected_ty)
        {
            return InferTy::Resolved(expected_ty);
        }
        // JLS 15.13.1: a Java method reference whose qualifier's methods of
        // that name all take another number of parameters than the target's,
        // counting the receiver of an unbound one, finds no compile-time
        // declaration. Reported only when every supertype of the qualifier
        // resolved and no method of the name is variable-arity, which can
        // take any longer list.
        if method_name != "new"
            && !declarable_arity
            && let Some(qualifier) = qualifier_ty
            && !qualifier.has_error(ctx.db)
            && !expected_ty.has_error(ctx.db)
            && super::resolve::supertypes_fully_resolved(ctx, qualifier)
            && site.any_accessible
            && !site.any_variable_arity()
        {
            let owner = ctx.type_printer().display_type(qualifier);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::MethodReferenceNotApplicable,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new(method_name),
                        smol_str::SmolStr::new(owner),
                    ],
                ));
            return InferTy::Resolved(expected_ty);
        }
    }

    // JLS 15.13.1: with no target, a Java method reference has a type of its
    // own only when it is exact, its qualifier having exactly one accessible
    // method of the name. An inexact one waits for its target, so it is not
    // typed by whichever overload a search happens to meet first, such as
    // `ArrayList`'s private three-parameter `add` for `result::add`.
    if method_name != "new" && !site.is_exact() {
        return InferTy::Resolved(Type::new_error(ctx.db));
    }
    match member_signature(ctx, tid, method_name) {
        Some(RefMember {
            owner: owner_tid,
            params,
            result,
            is_static,
            member_index: member_idx,
        }) => {
            // Record the method reference resolution; an implicit
            // constructor is no member to record.
            if let Some(member_idx) = member_idx {
                ctx.in_progress
                    .method_ref_resolutions
                    .insert(expr_id, Some((owner_tid, member_idx)));
            }
            // The declaring class's type parameters take the arguments of the
            // type the method is a member of: `Try<Set<String>>`'s for a
            // bound `attempt::get`, or a parameterized qualifier's.
            let member_of = (bound || site.self_ty != site.qualifier
                || matches!(site.qualifier.kind(ctx.db), TypeKind::Applied { args, .. } if !args.is_empty()))
                .then_some(site.qualifier);
            // With nothing to give them, they stay unknown, as `Error`.
            let class_count = vlie_hir::class_type_params(ctx.db, ctx.view, owner_tid).len();
            let class_args = match member_class_args(ctx, owner_tid, member_of) {
                args if args.len() == class_count && !is_static => args,
                _ => vec![Type::new_error(ctx.db); class_count],
            };
            let substitute = |t: Type<'db>| {
                if class_args.is_empty() {
                    t
                } else {
                    substitute_type_params(ctx, owner_tid, t, &class_args)
                }
            };
            let params: Vec<Type<'db>> = params.into_iter().map(substitute).collect();
            let ret = substitute(result.read(ctx));
            let params: Vec<Type<'db>> = if !bound && !is_static {
                // The receiver of T::m is T itself even when B declares m.
                std::iter::once(site.self_ty).chain(params).collect()
            } else {
                params
            };
            InferTy::Resolved(Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: params.into(),
                    ret,
                    suspend: false,
                },
                Nullability::NotNull,
            ))
        }
        // A reference whose method can't be read has no type to give, and an
        // `Object` would meet no function type and pin the call it is passed
        // to (invariant 1).
        None => ctx.error_ty(),
    }
}

/// Whether the Java method reference `expr_id` has a method of a number of
/// parameters a function type of `arity` parameters can use (JLS 15.12.2.1):
/// `arity` itself for a bound reference, a constructor reference or a static
/// method, one less for an unbound instance method. A variable-arity method
/// takes at least its fixed parameters, whether a source parameter or a
/// class file's `ACC_VARARGS` says so. `None` when the qualifier's type isn't known, or has
/// no method of the name, or names an interface for `new`: those find no
/// compile-time declaration for any arity, which isn't an arity's fault, so
/// the reference can't rule a target out.
pub(super) fn method_ref_admits_arity<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    arity: usize,
) -> Option<bool> {
    if let MethodRefOwner::Array = method_ref_owner(ctx, expr_id)? {
        return Some(arity == 1);
    }
    let site = reference_site(ctx, expr_id)?;
    let no_declaration = if site.name == "new" {
        ctx.type_decl(site.tid).kind(ctx.db).is_interface_like()
    } else {
        site.candidates.is_empty()
    };
    if no_declaration {
        return None;
    }
    if site.bound {
        // JLS §15.13.1: a bound method reference (`expr::m`) denotes only an
        // instance method, never a `static` method.
        return Some(site.has_arity(arity, Some(false)));
    }
    if site.name == "new" {
        return Some(site.has_arity(arity, None));
    }
    Some(
        site.has_arity(arity, Some(true))
            || arity
                .checked_sub(1)
                .is_some_and(|n| site.has_arity(n, Some(false))),
    )
}

/// The name of the class or interface a Java method reference's qualifier
/// names or has as its type; `None` for an array type or an unknown one.
pub(super) fn method_ref_owner_name<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<String> {
    match method_ref_owner(ctx, expr_id)? {
        MethodRefOwner::Array => None,
        MethodRefOwner::Type { tid, .. } => Some(
            tid.fqn(ctx.db)
                .class_path
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
    }
}

/// What a method reference's qualifier names, as far as its applicability
/// is concerned.
pub(super) enum MethodRefOwner<'db> {
    /// An array type, whose `new` is the one function `int -> T[]`.
    Array,
    /// A class or interface, `bound` when an expression supplies the
    /// receiver, with the method's name.
    Type {
        tid: TypeId<'db>,
        bound: bool,
        name: smol_str::SmolStr,
    },
}

/// The qualifier of the method reference `expr_id`, or `None` when its type
/// isn't known yet.
pub(super) fn method_ref_owner<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<MethodRefOwner<'db>> {
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    if method_name == vlie_hir::MISSING_NAME {
        return None;
    }
    if receiver.is_none()
        && matches!(
            type_ref.as_ref().map(TypeRef::unannotated),
            Some(TypeRef::Array { .. })
        )
    {
        return Some(MethodRefOwner::Array);
    }
    let site = reference_site(ctx, expr_id)?;
    Some(MethodRefOwner::Type {
        tid: site.tid,
        bound: site.bound,
        name: method_name.clone(),
    })
}

/// The type the method reference `expr_id` searches (JLS 15.13.1): its
/// receiver expression's type, or the type its qualifier names, type
/// arguments included, with whether an expression supplies the receiver.
/// `None` for an array type, or a receiver whose type isn't known yet.
pub(super) fn method_ref_qualifier<'db>(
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
                let named = TypeRef::named([], vlie_def::Name::new(name.clone()));
                let param = super::resolve::resolve_type_ref_in_body_scope(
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
            super::resolve::resolve_type_ref_in_body_scope(ctx, tr, ctx.expr_position(expr_id)),
            false,
        )),
    }
}

/// The type arguments the method reference `expr_id` writes after its `::`
/// (JLS 15.13), resolved in the scope they are written in, as an
/// invocation's explicit type arguments are (JLS 6.5.5.1); empty when it
/// elides them.
fn method_ref_type_args<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> Vec<Type<'db>> {
    match &ctx.bwsm.body.exprs[expr_id] {
        Expr::MethodRef { type_args, .. } => type_args
            .iter()
            .map(|tr| {
                super::resolve::resolve_type_ref_in_body_scope(ctx, tr, ctx.expr_position(expr_id))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The lookup of one method reference (JLS 15.13.1), computed once where the
/// reference is attributed and read by every rule about it (ADR-0705):
/// whether it is exact, the members it may denote, its compile-time
/// declaration for a function type, and an exact reference's own parameter
/// and result types. It holds only what no function type changes; the
/// declaration for a function type is searched from it on demand, so nothing
/// one candidate's target decides is kept for another.
#[derive(Clone, Debug)]
pub(crate) struct ReferenceSite<'db> {
    /// The class searched for a single qualifier or the first contributing bound.
    pub(crate) tid: TypeId<'db>,
    /// Whether an expression supplies the receiver.
    pub(crate) bound: bool,
    /// The method's name, `new` for a constructor reference.
    pub(crate) name: smol_str::SmolStr,
    /// The qualifier as written, including the symbolic receiver of T::m.
    self_ty: Type<'db>,
    /// The applied type or intersection searched for members.
    pub(crate) qualifier: Type<'db>,
    /// The members the reference may denote, see [`method_ref_candidates`].
    pub(crate) candidates: Vec<vlie_resolve::ResolvedName<'db>>,
    /// What the arity rules read of each of `candidates` whose declaration
    /// can be read, in their order.
    arities: Vec<MemberArity<'db>>,
    /// Whether any of `arities` is accessible, which decides what
    /// [`ReferenceSite::considers`] excludes.
    any_accessible: bool,
    /// The one method of an exact reference; `None` for an inexact one.
    exact: Option<ExactMethod<'db>>,
}

/// What JLS 15.12.2.1's and 15.13.1's arity rules read of a member a
/// reference may denote, from its one candidate as declared, whichever
/// origin declares it.
#[derive(Copy, Clone, Debug)]
struct MemberArity<'db> {
    /// The member's class and index.
    member: (TypeId<'db>, u32),
    /// How many parameters it declares.
    arity: usize,
    /// Whether it is variable arity.
    varargs: bool,
    /// Whether it is static; a constructor counts as either.
    is_static: Option<bool>,
    /// Whether the code the reference is written in may use it (JLS 6.6).
    accessible: bool,
}

/// An exact reference's one method, read as a member of the type searched,
/// the receiver's type arguments substituted (JLS 15.13.1, 4.5.2).
#[derive(Clone, Debug)]
struct ExactMethod<'db> {
    /// Its parameter types and receiver, when each parameter is a type no
    /// function type changes.
    params: Option<ExactMethodRef<'db>>,
    /// Its result, when that is a type no function type changes.
    result: Option<Type<'db>>,
}

/// The compile-time declaration a method reference has for one function type
/// (JLS 15.13.1).
#[derive(Copy, Clone, Debug)]
pub(crate) enum Declaration<'db> {
    /// The method the reference denotes.
    Found(TypeId<'db>, u32),
    /// No method of the name applies to the function type's parameters.
    Missing,
    /// An unbound reference's first search finds a method and its second
    /// finds one too, and neither of JLS 15.13.1's rules picks one: javac's
    /// `invalid.mref` with `ref.ambiguous`.
    Ambiguous,
}

impl<'db> Declaration<'db> {
    /// The method found, `None` when there is none or the searches disagree.
    pub(crate) fn found(self) -> Option<(TypeId<'db>, u32)> {
        match self {
            Declaration::Found(owner, index) => Some((owner, index)),
            Declaration::Missing | Declaration::Ambiguous => None,
        }
    }
}

/// What `arities`, those of the methods `name` of `qualifier`, become with
/// the overloads that a change gives the reference to them. The declaration
/// that it has for a function type isn't searched among those.
fn arities_after<'db>(
    ctx: &InferenceContext<'db>,
    (self_ty, qualifier): (Type<'db>, Type<'db>),
    name: &str,
    mut arities: Vec<MemberArity<'db>>,
) -> Vec<MemberArity<'db>> {
    let members: Vec<_> = arities
        .iter()
        .map(|arity| vlie_hir::MemberId::new(arity.member.0, arity.member.1))
        .collect();
    let (Some(changes), Some(after)) = (
        &ctx.changed_signatures,
        ReferencedAfter::of(ctx, name, qualifier, &members),
    ) else {
        return arities;
    };
    if let Some(members) = after
        .renamed
        .and_then(|name| reference_members(ctx, self_ty, name))
    {
        arities.extend(
            members
                .candidates
                .iter()
                .filter_map(|candidate| MemberArity::of(ctx, candidate, name)),
        );
    }
    arities.retain(|arity| {
        let (owner, index) = arity.member;
        !changes
            .followed
            .contains(&vlie_hir::MemberId::new(owner, index))
    });
    arities.extend(after.overloads.into_iter().map(|overload| {
        let member = overload.member;
        MemberArity {
            member: (member.owner, member.index),
            arity: overload.parameters.len(),
            varargs: overload.variadic,
            is_static: overload
                .name
                .as_ref()
                .map(|_| member_is_static_ref(ctx, member.owner, member.index)),
            accessible: super::candidate::Candidate::new_overload(
                ctx,
                overload,
                super::candidate::Site::Declared,
            )
            .is_none_or(|candidate| candidate.accessible),
        }
    }));
    arities
}

impl<'db> MemberArity<'db> {
    /// What the arity rules read of `candidate`, a method that a reference
    /// by `name` can mean.
    fn of(
        ctx: &InferenceContext<'db>,
        candidate: &vlie_resolve::ResolvedName<'db>,
        name: &str,
    ) -> Option<Self> {
        let vlie_resolve::ResolvedName::Member {
            owner,
            member_index,
        } = candidate
        else {
            return None;
        };
        let declared =
            super::candidate::Candidate::of(ctx, candidate, super::candidate::Site::Declared)?;
        Some(MemberArity {
            member: (*owner, *member_index),
            arity: declared.params.len(),
            varargs: declared.varargs,
            is_static: (name != "new").then(|| member_is_static_ref(ctx, *owner, *member_index)),
            accessible: declared.accessible,
        })
    }
}

impl<'db> ReferenceSite<'db> {
    /// Build the same target-independent site for attribution and overload checks.
    fn compute(
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        resolved_receiver: Option<Type<'db>>,
    ) -> Option<Self> {
        let Expr::MethodRef {
            method_name: name, ..
        } = &ctx.bwsm.body.exprs[expr_id]
        else {
            return None;
        };
        let (self_ty, bound) = method_ref_qualifier(ctx, expr_id, resolved_receiver)?;
        let ReferenceMembers {
            tid,
            qualifier,
            candidates,
        } = reference_members(ctx, self_ty, name)?;
        let arities = candidates
            .iter()
            .filter_map(|candidate| MemberArity::of(ctx, candidate, name))
            .collect();
        let arities = arities_after(ctx, (self_ty, qualifier), name, arities);
        let mut exact = if name == "new" {
            exact_constructor(ctx, expr_id, tid, bound, qualifier, &candidates, &arities)
        } else {
            exact_method(ctx, expr_id, (tid, bound, qualifier), name, &arities)
        };
        if self_ty != qualifier
            && let Some(params) = exact.as_mut().and_then(|method| method.params.as_mut())
            && params.receiver.is_some()
        {
            params.receiver = Some(self_ty);
        }
        let any_accessible = arities.iter().any(|m| m.accessible);
        Some(ReferenceSite {
            tid,
            bound,
            self_ty,
            name: name.clone(),
            qualifier,
            candidates,
            arities,
            any_accessible,
            exact,
        })
    }

    /// Whether the arity rules consider the member `m`: when any candidate
    /// is accessible, an inaccessible one is excluded (JLS 15.13.1,
    /// 15.12.2.1); when none is, every one stays, so the access check can
    /// still report J04001.
    fn considers(&self, m: &MemberArity<'db>) -> bool {
        !self.any_accessible || m.accessible
    }

    /// The first member the reference may denote that declares `arity`
    /// parameters, static or not as `require_static` asks when it asks,
    /// among those it [considers](Self::considers).
    fn member_of_arity(
        &self,
        arity: usize,
        require_static: Option<bool>,
    ) -> Option<(TypeId<'db>, u32)> {
        self.arities
            .iter()
            .find(|m| {
                self.considers(m)
                    && m.arity == arity
                    && require_static
                        .zip(m.is_static)
                        .is_none_or(|(want, is)| want == is)
            })
            .map(|m| m.member)
    }

    /// Whether a member the reference may denote admits `arity` arguments,
    /// including variable arity, static or not as `require_static` asks; a
    /// class that declares no constructor has the implicit one, which takes
    /// none (JLS 8.8.9).
    fn has_arity(&self, arity: usize, require_static: Option<bool>) -> bool {
        self.arities.iter().any(|m| {
            self.considers(m)
                && arity_admits(m.arity, m.varargs, arity)
                && require_static
                    .zip(m.is_static)
                    .is_none_or(|(want, is)| want == is)
        }) || (self.name == "new" && self.candidates.is_empty() && arity == 0)
    }

    /// Whether a member the reference [considers](Self::considers) is
    /// variable arity, and so takes any number of arguments from its fixed
    /// arity up.
    fn any_variable_arity(&self) -> bool {
        self.arities.iter().any(|m| m.varargs && self.considers(m))
    }

    /// Whether the unbound Java reference searches a raw type (JLS 15.13.1):
    /// its qualifier is raw, it denotes the instance method `member`, and
    /// the function type's first parameter, the receiver, reaches the
    /// qualifier's class only raw, so no parameterization of that class is a
    /// supertype of it. A `List::size` targeting a `Function<List<String>,
    /// Integer>` searches `List<String>` instead, and one targeting a
    /// `Function<List, Integer>` searches `List`.
    fn searches_raw_type(
        &self,
        ctx: &InferenceContext<'db>,
        member: Option<(TypeId<'db>, u32)>,
        sam_params: &[Type<'db>],
    ) -> bool {
        let db = ctx.db;
        let instance = member.is_some_and(|(owner, index)| {
            ctx.method_modifiers(owner, index)
                .is_some_and(|m| !m.contains(vlie_def::Modifiers::STATIC))
        });
        instance
            && !self.bound
            && crate::supertypes::is_raw_class_type(db, ctx.view, self.qualifier)
            && sam_params.first().is_some_and(|&receiver| {
                super::overload::member_of_raw_type(ctx, self.tid, receiver)
            })
    }

    /// The type searched: the receiver expression's type, or the type the
    /// qualifier names, its type arguments included.
    pub(crate) fn qualifier(&self) -> Type<'db> {
        self.qualifier
    }

    /// Whether the reference is exact (JLS 15.13.1): one accessible
    /// non-varargs method or constructor (with explicit type arguments if
    /// generic, and no raw qualifier).
    fn is_exact(&self) -> bool {
        self.exact.is_some()
    }

    /// The compile-time declaration for a function type whose parameter
    /// types are `params` (JLS 15.13.1): the member a 15.12.2 invocation with
    /// those argument types chooses. A bound reference and a constructor
    /// reference are searched once. A type-qualified Java reference is
    /// searched twice, first with every parameter, then, when the first
    /// parameter is a subtype of the qualifier's class, as an instance
    /// invocation on it with the rest; a raw qualifier's second search looks
    /// in the parameterization of the qualifier's class the first parameter
    /// has. The first search's method is the declaration when it is static
    /// and the second finds no instance method, the second's when it is an
    /// instance method and the first finds no static one; two methods found
    /// otherwise are ambiguous.
    pub(crate) fn declaration(
        &self,
        ctx: &InferenceContext<'db>,
        params: &[Type<'db>],
    ) -> Declaration<'db> {
        let is_static =
            |(owner, index): (TypeId<'db>, u32)| member_is_static_ref(ctx, owner, index);
        let is_accessible = |owner: TypeId<'db>, index: u32| {
            self.arities
                .iter()
                .find(|m| m.member == (owner, index))
                .is_none_or(|m| self.considers(m))
        };
        let candidates_of = |require_static: Option<bool>| -> Vec<vlie_resolve::ResolvedName<'db>> {
            self.candidates
                .iter()
                .filter(|c| match c {
                    vlie_resolve::ResolvedName::Member {
                        owner,
                        member_index,
                    } => {
                        is_accessible(*owner, *member_index)
                            && require_static
                                .is_none_or(|s| is_static((*owner, *member_index)) == s)
                    }
                    _ => false,
                })
                .cloned()
                .collect()
        };
        // A Java search that finds two maximally specific methods no rule
        // picks between finds no declaration (JLS 15.13.1).
        let ambiguous = |args: &[Type<'db>],
                         require_static: Option<bool>,
                         receiver: Option<Type<'db>>| {
            let arg_tys: Vec<InferTy<'db>> = args.iter().map(|t| InferTy::Resolved(*t)).collect();
            super::overload::search_is_ambiguous(
                ctx,
                &candidates_of(require_static),
                &arg_tys,
                receiver,
            )
        };
        let search = |args: &[Type<'db>],
                      require_static: Option<bool>,
                      receiver: Option<Type<'db>>| {
            let candidates = candidates_of(require_static);
            if candidates.is_empty() {
                return None;
            }
            let arg_tys: Vec<InferTy<'db>> = args.iter().map(|t| InferTy::Resolved(*t)).collect();
            let selected = super::overload::select_best_candidate(
                ctx,
                &candidates,
                &arg_tys,
                &[],
                false,
                receiver,
                &[],
            );
            match selected? {
                vlie_resolve::ResolvedName::Member {
                    owner,
                    member_index,
                } => Some((owner, member_index)),
                _ => None,
            }
        };
        let found = |m: Option<(TypeId<'db>, u32)>| {
            m.map_or(Declaration::Missing, |(owner, index)| {
                Declaration::Found(owner, index)
            })
        };
        // A constructor's parameters take the arguments of a raw class from
        // the function type, so its qualifier substitutes nothing.
        let receiver = (self.name != "new").then_some(self.qualifier);
        if self.bound || self.name == "new" {
            if ambiguous(params, None, receiver) {
                return Declaration::Ambiguous;
            }
            return found(search(params, None, receiver));
        }
        let Some((&first_param, rest)) = params.split_first() else {
            if ambiguous(params, None, receiver) {
                return Declaration::Ambiguous;
            }
            return found(search(params, None, receiver));
        };
        let second_receiver = Some(self.second_search_type(ctx, first_param));
        let second_runs = self.second_search_runs(ctx, first_param);
        let second = |require_static: Option<bool>| {
            second_runs
                .then(|| search(rest, require_static, second_receiver))
                .flatten()
        };
        let first_match = search(params, None, receiver);
        let second_match = second(None);
        let first_ambiguous = ambiguous(params, None, receiver);
        let second_ambiguous = second_runs && ambiguous(rest, None, second_receiver);
        if first_ambiguous {
            if let Some((owner, idx)) = second_match
                && !is_static((owner, idx))
                && !ambiguous(params, Some(true), receiver)
                && search(params, Some(true), receiver).is_none()
            {
                return Declaration::Found(owner, idx);
            }
            return Declaration::Ambiguous;
        }
        if second_ambiguous {
            if let Some((owner, idx)) = first_match
                && is_static((owner, idx))
                && !ambiguous(rest, Some(false), second_receiver)
                && second(Some(false)).is_none()
            {
                return Declaration::Found(owner, idx);
            }
            return Declaration::Ambiguous;
        }
        match (first_match, second_match) {
            (Some(first), _) if is_static(first) && second(Some(false)).is_none() => {
                Declaration::Found(first.0, first.1)
            }
            (_, Some(second))
                if !is_static(second) && search(params, Some(true), receiver).is_none() =>
            {
                Declaration::Found(second.0, second.1)
            }
            (Some(_), Some(_)) => Declaration::Ambiguous,
            _ => Declaration::Missing,
        }
    }

    /// Whether the second search of an unbound reference runs for a function
    /// type whose first parameter is `first` (JLS 15.13.1): `first` may be a
    /// subtype of the qualifier's class ([`proper_may_be_subclass_of`]).
    fn second_search_runs(&self, ctx: &InferenceContext<'db>, first: Type<'db>) -> bool {
        proper_may_be_subclass_of(ctx, first, self.tid)
    }

    /// The type an unbound reference's second search looks in for a function
    /// type whose first parameter is `first` (JLS 15.13.1): for a raw
    /// qualifier, `first` when it reaches the qualifier's class, whose
    /// parameterization of that class then gives the members their types,
    /// as javac's `asSuper` of the first parameter does; the qualifier
    /// otherwise.
    fn second_search_type(&self, ctx: &InferenceContext<'db>, first: Type<'db>) -> Type<'db> {
        let db = ctx.db;
        if !crate::supertypes::is_raw_class_type(db, ctx.view, self.qualifier) {
            return self.qualifier;
        }
        let mut pending = vec![first];
        let mut seen = FxHashSet::default();
        while let Some(t) = pending.pop() {
            if !seen.insert(t) {
                continue;
            }
            match t.kind(db) {
                TypeKind::Applied { base, .. } if *base == self.tid => return t,
                TypeKind::Applied { .. } => {
                    if let Some(&sup) = crate::supertypes::parameterized_supertypes(
                        db, ctx.view, t,
                    )
                    .iter()
                    .find(|s| {
                        matches!(s.kind(db), TypeKind::Applied { base, .. } if *base == self.tid)
                    }) {
                        return sup;
                    }
                }
                TypeKind::Captured { upper, .. } => {
                    pending.push(t.captured_upper(db).unwrap_or(*upper));
                }
                TypeKind::Intersection(parts) => {
                    pending.extend(parts.iter().rev().copied());
                }
                TypeKind::TypeParam { owner, index }
                    if super::resolve::rigid_type_param_owners(ctx).contains(owner) =>
                {
                    if let Some(bounds) = crate::declared_bounds::declared_bounds_as_written(
                        db, ctx.view, *owner, *index,
                    ) {
                        pending.extend(bounds.into_iter().rev());
                    }
                }
                _ => {}
            }
        }
        self.qualifier
    }
}

/// The site of the method reference `expr_id`: the one its attribution
/// stored, or for a reference not attributed yet, the one its qualifier as
/// typed so far gives, which is stored nowhere. `None` for an array
/// constructor reference or an unknown qualifier.
pub(crate) fn reference_site<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<std::borrow::Cow<'a, ReferenceSite<'db>>> {
    if let Some(site) = ctx.reference_sites.get(&expr_id) {
        return Some(std::borrow::Cow::Borrowed(site));
    }
    ReferenceSite::compute(ctx, expr_id, None).map(std::borrow::Cow::Owned)
}

/// The array type an array constructor reference `ArrayType::new` creates
/// (JLS 15.13.1): `Some(T[])` when `expr_id` has that form and its array type
/// resolves without error; `None` otherwise. An array constructor reference is
/// always exact.
fn array_constructor_ref_type<'db>(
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
    let ret =
        super::resolve::resolve_type_ref_in_body_scope(ctx, array, ctx.expr_position(expr_id));
    (!ret.has_error(ctx.db)).then_some(ret)
}

/// Whether the method reference `expr_id` is exact (JLS 15.13.1).
pub(super) fn method_ref_is_exact<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    array_constructor_ref_type(ctx, expr_id).is_some()
        || reference_site(ctx, expr_id).is_some_and(|site| site.is_exact())
}

/// The declared result of the exact method reference `expr_id`, when it is
/// `void`, a primitive or a class or array type with no type variable in it:
/// what the reference returns whatever function type it meets (JLS 15.13.2),
/// so `counter::incrementAndGet` gives `int` and fits no `ListenableFuture`.
pub(super) fn exact_method_ref_result<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<Type<'db>> {
    if let Some(ret) = array_constructor_ref_type(ctx, expr_id) {
        return concrete(ctx, ret).then_some(ret);
    }
    reference_site(ctx, expr_id)?.exact.as_ref()?.result
}

/// The result the method `owner` declares as `declared` has at a reference
/// `Q::method_name` or `q::method_name` whose qualifier's class is
/// `site_tid`: `declared` itself, except that `Object.getClass()` is
/// `Class<? extends |Q|>` there (JLS 4.3.2, 15.13.2), as javac's
/// `Attr.visitReference` adjusts a reference's result with
/// `adjustMethodReturnType`, the rule that types a `getClass()` call. Every
/// read of a reference's declared result goes through here, so inference,
/// overload selection and the result check see one type.
pub(super) fn method_ref_declared_result<'db>(
    ctx: &InferenceContext<'db>,
    site_tid: TypeId<'db>,
    owner: TypeId<'db>,
    method_name: &str,
    declared: Type<'db>,
) -> Type<'db> {
    let is_object = owner.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject);
    if method_name != "getClass" || !is_object || !super::flow::is_java(ctx) {
        return declared;
    }
    let site =
        crate::supertypes::erased_class_type(ctx.db, ctx.view, site_tid, Nullability::NotNull);
    super::call::get_class_at(ctx, declared, site)
}

/// Whether `t` is a primitive, or a class, array, or rigid enclosing type
/// variable with no open/target-dependent type variable in it — a type no
/// function type a reference meets can change (JLS 15.13.1).
fn concrete<'db>(ctx: &InferenceContext<'db>, t: Type<'db>) -> bool {
    match t.kind(ctx.db) {
        TypeKind::Primitive(_) => true,
        TypeKind::TypeParam { owner, .. } => {
            super::resolve::rigid_type_param_owners(ctx).contains(owner)
        }
        TypeKind::Applied { args, outer, .. } => {
            outer.is_none_or(|o| concrete(ctx, o))
                && args
                    .iter()
                    .filter_map(super::call::type_arg_inner)
                    .all(|a| concrete(ctx, a))
        }
        TypeKind::Array(e) => concrete(ctx, *e),
        _ => false,
    }
}

/// Whether the member at `member_index` of `owner` is a static method.
pub(super) fn member_is_static_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    ctx.method_modifiers(owner, member_index)
        .is_some_and(|m| m.contains(vlie_def::Modifiers::STATIC))
}

/// Whether `first`, a function type's first parameter, may be a subtype of
/// the class `class` whatever the variables it names still open resolve to,
/// which decides an unbound method reference's receiver (JLS 15.13.1). A
/// primitive never is; a type that isn't known yet, or names a type
/// variable, isn't ruled out. An applied class/interface type is checked by
/// its erased class even when its type arguments still carry unsolved
/// variables, because `Iterable<U>` can never be a subtype of `Vector`, and
/// an array likewise whatever its element, because an array is a subtype of
/// `Object`, `Cloneable` and `Serializable` alone (JLS 4.10.3): javac's `T[]`
/// against `Foo` fails with `T` still open. A class that didn't resolve, or
/// an array of one, isn't ruled out, as javac reports nothing at a reference
/// whose function type names it.
pub(super) fn may_be_subclass_of<'db>(
    ctx: &InferenceContext<'db>,
    first: Type<'db>,
    class: TypeId<'db>,
) -> bool {
    let class =
        || crate::supertypes::erased_class_type(ctx.db, ctx.view, class, Nullability::Unknown);
    match first.kind(ctx.db) {
        TypeKind::Primitive(_) => false,
        TypeKind::Applied { base, .. } if base.origin(ctx.db) == DeclOrigin::Error => true,
        TypeKind::Array(_) if first.has_error(ctx.db) => true,
        TypeKind::Applied { base, .. } => {
            let first_erased =
                crate::supertypes::erased_class_type(ctx.db, ctx.view, *base, Nullability::Unknown);
            crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view)
                .is_subtype(first_erased, class())
        }
        TypeKind::Array(_) => crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view)
            .is_subtype(first.with_nullability_stripped(ctx.db), class()),
        _ => true,
    }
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
pub(super) fn proper_may_be_subclass_of<'db>(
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
                if super::resolve::rigid_type_param_owners(ctx).contains(owner) =>
            {
                match crate::declared_bounds::declared_bounds_as_written(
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

/// The parameters an exact method reference's one method declares, when
/// each is a type no target changes, and the class the first parameter of
/// an unbound reference must reach: what JLS 18.2.1 checks the function
/// type's parameters against while the reference is pertinent to
/// applicability (JLS 15.12.2.2), as javac's `Attr.checkExConstraints` and
/// `Resolve` read an exact reference during overload resolution.
#[derive(Clone, Debug)]
pub(super) struct ExactMethodRef<'db> {
    /// The method's parameter types, in order.
    pub(super) params: Box<[Type<'db>]>,
    /// For a reference `Type::instanceMethod`, the class whose instance the
    /// function type's first parameter supplies; `None` for a static method
    /// or a bound receiver.
    pub(super) receiver: Option<Type<'db>>,
}

/// The function type the exact method reference `expr_id` has whatever its
/// target (JLS 15.13.1, 18.2.1): its method's parameters, an unbound
/// reference's receiver first, and its result, `Error` where that names a
/// type variable a target substitutes. `None` for an inexact reference or
/// one whose parameters a target changes.
pub(super) fn exact_method_ref_function_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<Type<'db>> {
    if let Some(ret) = array_constructor_ref_type(ctx, expr_id) {
        let int = ctx.value_type(vlie_types::PrimitiveType::Int);
        return Some(Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([int]),
                ret: if concrete(ctx, ret) {
                    ret
                } else {
                    Type::new_error(ctx.db)
                },
                suspend: false,
            },
            Nullability::NotNull,
        ));
    }
    let site = reference_site(ctx, expr_id)?;
    let exact = site.exact.as_ref()?;
    let params = exact.params.as_ref()?;
    Some(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params: params
                .receiver
                .into_iter()
                .chain(params.params.iter().copied())
                .collect(),
            ret: exact.result.unwrap_or_else(|| Type::new_error(ctx.db)),
            suspend: false,
        },
        Nullability::NotNull,
    ))
}

/// [`ExactMethodRef`] of `expr_id`, `None` for an inexact reference, a generic
/// method or constructor, a parameter whose type names a type variable the
/// receiver or qualifier doesn't give, or an unbound reference whose qualifier
/// names a type variable.
pub(super) fn exact_method_ref_params<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ExactMethodRef<'db>> {
    if array_constructor_ref_type(ctx, expr_id).is_some() {
        let int = ctx.value_type(vlie_types::PrimitiveType::Int);
        return Some(ExactMethodRef {
            params: Box::new([int]),
            receiver: None,
        });
    }
    reference_site(ctx, expr_id)?.exact.as_ref()?.params.clone()
}

/// The one constructor of the reference `expr_id` (`ClassType::[TypeArgs]new`)
/// when it is exact (JLS 15.13.1): `qualifier`, of concrete class `tid`, is
/// neither raw nor a non-static member type of a raw type, and `tid` has
/// either exactly one accessible non-varargs constructor (with explicit type
/// arguments after `::` if generic) or, for a source class declaring no
/// constructors, its implicit zero-argument default constructor (JLS 8.8.9).
/// Records are left inexact because their implicit canonical constructor is
/// not carried in `decl.members()`.
fn exact_constructor<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    bound: bool,
    qualifier: Type<'db>,
    candidates: &[vlie_resolve::ResolvedName<'db>],
    arities: &[MemberArity<'db>],
) -> Option<ExactMethod<'db>> {
    let db = ctx.db;
    if bound || vlie_hir::is_local_or_anonymous(db, tid) {
        return None;
    }
    let decl = ctx.type_decl(tid);
    if !decl.kind(db).is_class_like() || decl.modifiers(db).contains(vlie_def::Modifiers::ABSTRACT)
    {
        return None;
    }
    if super::flow::is_java(ctx) && crate::supertypes::is_raw_class_type(db, ctx.view, qualifier) {
        return None;
    }
    let result = concrete(ctx, qualifier).then_some(qualifier);
    if candidates.is_empty() {
        // JLS 8.8.9: a source class that declares no constructor has an
        // implicit zero-argument default constructor. Every concrete class
        // file emits `<init>` explicitly, so an empty bytecode candidate list
        // indicates an incomplete stub rather than an implicit constructor.
        if !matches!(tid.origin(db), DeclOrigin::Source(_)) {
            return None;
        }
        return Some(ExactMethod {
            params: Some(ExactMethodRef {
                params: Box::new([]),
                receiver: None,
            }),
            result,
        });
    }
    let mut ctors = arities
        .iter()
        .filter(|a| a.accessible)
        .map(|a| a.member)
        .filter(|&(owner, member_index)| {
            ctx.type_decl(owner)
                .member(db, member_index)
                .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }))
        });
    let (owner, member_index) = ctors.next()?;
    if ctors.next().is_some() {
        return None;
    }
    let member = ctx.type_decl(owner).member(db, member_index)?;
    let read = crate::member_parameters::member_parameters(db, ctx.fim(), tid, owner, member_index);
    if super::flow::is_java(ctx) {
        let variable_arity = read.as_ref().map_or_else(
            || member.modifiers.contains(vlie_def::Modifiers::VARARG),
            |r| r.varargs,
        );
        let generic = read.as_ref().is_some_and(|r| r.is_generic());
        if variable_arity || (generic && method_ref_type_args(ctx, expr_id).is_empty()) {
            return None;
        }
    }
    let class_args = super::resolve::java_captured_type_args(ctx, tid, qualifier);
    let params = read
        .filter(|r| !r.varargs && !r.is_generic())
        .map(|r| -> Box<[Type<'db>]> {
            r.types
                .iter()
                .map(|&t| match &class_args {
                    Some(args) => substitute_type_params(ctx, tid, t, args),
                    None => t,
                })
                .collect()
        })
        .filter(|types| types.iter().all(|t| concrete(ctx, *t)))
        .map(|params| ExactMethodRef {
            params,
            receiver: None,
        });
    Some(ExactMethod { params, result })
}

/// The one method of the reference `expr_id` when it is exact (JLS
/// 15.13.1): `qualifier`, of class `tid`, has exactly one method of the name
/// that the class and package the reference is written in can access. A
/// Java reference is exact only when, besides, that method isn't variable
/// arity, a generic one is given type arguments after the `::`, and a type
/// qualifier isn't raw.
///
/// The method's types are read as a member of `qualifier`: a bound
/// receiver's or a parameterized qualifier's type arguments replace its
/// class's type variables, so `r::set` with an `AtomicReference<Integer> r`
/// takes an `Integer`. `arities` are the site's candidates, so exactness
/// counts the same members every other rule of the site reads.
fn exact_method<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    (tid, bound, qualifier): (TypeId<'db>, bool, Type<'db>),
    name: &str,
    arities: &[MemberArity<'db>],
) -> Option<ExactMethod<'db>> {
    let db = ctx.db;
    let mut methods = arities
        .iter()
        .filter(|a| a.accessible)
        .map(|a| a.member)
        .filter(|&(owner, member_index)| ctx.method_modifiers(owner, member_index).is_some());
    let (owner, member_index) = methods.next()?;
    if methods.next().is_some() {
        return None;
    }
    let is_static = member_is_static_ref(ctx, owner, member_index);
    let read = crate::member_parameters::member_parameters(db, ctx.fim(), tid, owner, member_index);
    if super::flow::is_java(ctx) {
        let variable_arity = read.as_ref().map_or_else(
            || {
                ctx.type_decl(owner)
                    .member(db, member_index)
                    .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::VARARG))
            },
            |r| r.varargs,
        );
        let generic = read.as_ref().is_some_and(|r| r.is_generic());
        let raw = !bound && crate::supertypes::is_raw_class_type(db, ctx.view, qualifier);
        if variable_arity || (generic && method_ref_type_args(ctx, expr_id).is_empty()) || raw {
            return None;
        }
    }
    // The receiver's type arguments, captured (JLS 15.13.1, 5.1.10), for the
    // class's type variables; a static method names none of them.
    let receiver_args = |class: TypeId<'db>| {
        (!is_static)
            .then(|| super::resolve::java_captured_type_args(ctx, class, qualifier))
            .flatten()
    };
    let as_member = |class: TypeId<'db>, args: &Option<Vec<Type<'db>>>, t: Type<'db>| match args {
        Some(args) => substitute_type_params(ctx, class, t, args),
        None => t,
    };
    let class_args = receiver_args(tid);
    let params = read
        .filter(|r| !r.varargs && !r.is_generic())
        .map(|r| -> Box<[Type<'db>]> {
            r.types
                .iter()
                .map(|&t| as_member(tid, &class_args, t))
                .collect()
        })
        .filter(|types| types.iter().all(|t| concrete(ctx, *t)))
        .and_then(|params| {
            let receiver = if bound || is_static {
                None
            } else if concrete(ctx, qualifier) {
                // The receiver is the qualifier as written, including the
                // enclosing arguments of a non-generic member class (JLS 15.13.1).
                Some(Type::new(
                    db,
                    qualifier.kind(db).clone(),
                    Nullability::Unknown,
                ))
            } else if vlie_hir::class_type_params(db, ctx.view, tid).is_empty() {
                Some(crate::supertypes::erased_class_type(
                    db,
                    ctx.view,
                    tid,
                    Nullability::Unknown,
                ))
            } else {
                return None;
            };
            Some(ExactMethodRef { params, receiver })
        });
    let result = match super::resolve::member_type_from_index(ctx, owner, member_index) {
        InferTy::Resolved(ty) => {
            let ty = as_member(owner, &receiver_args(owner), ty);
            let ty = method_ref_declared_result(ctx, tid, owner, name, ty);
            // `void` is a result no function type changes either.
            (concrete(ctx, ty) || crate::kotlin_view::is_unit(db, ctx.view, ty)).then_some(ty)
        }
        _ => None,
    };
    Some(ExactMethod { params, result })
}

/// The methods that the reference `expr_id` could denote if it wrote `name`.
pub(super) fn reference_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Vec<vlie_resolve::ResolvedName<'db>> {
    method_ref_qualifier(ctx, expr_id, None)
        .and_then(|(self_ty, _)| reference_members(ctx, self_ty, name))
        .map(|members| members.candidates)
        .unwrap_or_default()
}

/// Every member a reference qualified by `tid` could denote: the methods
/// named `method_name` on `tid` and those it inherits from its supertypes,
/// or, for `new`, `tid`'s own constructors, which are not inherited. A
/// supertype's private method is no member of `tid` (JLS 8.2).
fn method_ref_candidates<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<vlie_resolve::ResolvedName<'db>> {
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
                            .is_none_or(|m| m.visibility != vlie_def::Visibility::Private)
                })
                .map(move |member_index| (owner, member_index))
        })
        .collect();
    if found.len() <= 1 {
        return found
            .into_iter()
            .map(|(owner, member_index)| vlie_resolve::ResolvedName::Member {
                owner,
                member_index,
            })
            .collect();
    }
    let mut supertypes_by_owner: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> =
        FxHashMap::default();
    let mut interface_by_owner: FxHashMap<TypeId<'db>, bool> = FxHashMap::default();
    for &(owner, _) in &found {
        interface_by_owner.entry(owner).or_insert_with(|| {
            matches!(
                ctx.type_decl(owner).kind(ctx.db),
                vlie_def::DeclKind::Interface
                    | vlie_def::DeclKind::FunInterface
                    | vlie_def::DeclKind::AnnotationDecl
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
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, sub_ty)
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
                .is_none_or(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
            let is_concrete_instance = member.as_ref().is_some_and(|m| {
                !m.modifiers.contains(vlie_def::Modifiers::STATIC)
                    && !m.modifiers.contains(vlie_def::Modifiers::ABSTRACT)
            });
            let is_interface = interface_by_owner.get(&owner).copied().unwrap_or(false);
            let erasures = (!is_static).then(|| {
                crate::member_parameters::erased_parameter_names(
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
        .map(|candidate| vlie_resolve::ResolvedName::Member {
            owner: candidate.owner,
            member_index: candidate.index,
        })
        .collect()
}

/// Precomputed override metadata for one method-reference candidate.
struct CandidateOverrideInfo<'db> {
    owner: TypeId<'db>,
    index: u32,
    is_static: bool,
    is_concrete_instance: bool,
    is_interface: bool,
    erasures: Option<Box<[String]>>,
}

/// Whether the instance method `candidate` is overridden by another of `found`,
/// declared by a subtype of its owner, whose parameters have the same
/// erasures as members of `tid`: an overridden method is no member of `tid`
/// (JLS 8.4.8, 9.4.1), so `ClassType::getSymbol` denotes `ClassType`'s
/// abstract redeclaration and not the superinterface's default it overrides,
/// as javac's `Resolve.findMethod` skips an overridden method.
fn overridden_in<'db>(
    candidate: &CandidateOverrideInfo<'db>,
    found: &[CandidateOverrideInfo<'db>],
    supertypes_by_owner: &FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>>,
) -> bool {
    if candidate.is_static {
        return false;
    }
    let Some(own) = candidate.erasures.as_deref() else {
        return false;
    };
    let overridden_by_subtype = |target_owner: TypeId<'db>| {
        found.iter().any(|sub| {
            sub.owner != target_owner
                && !sub.is_static
                && supertypes_by_owner
                    .get(&sub.owner)
                    .is_some_and(|sups| sups.contains(&target_owner))
                && sub.erasures.as_deref() == Some(own)
        })
    };
    if overridden_by_subtype(candidate.owner) {
        return true;
    }
    // JLS 8.4.8: a concrete superclass method overrides any superinterface
    // method with the same erased signature in `tid`, unless a closer subclass
    // method overrides that superclass method (BUG-1002).
    if candidate.is_interface {
        return found.iter().any(|sub| {
            sub.owner != candidate.owner
                && !sub.is_interface
                && sub.is_concrete_instance
                && sub.erasures.as_deref() == Some(own)
                && !overridden_by_subtype(sub.owner)
        });
    }
    false
}

/// The indices of `tid`'s own members named `method_name` (constructors for
/// `new`).
pub(super) fn member_indices<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    let available = |index: u32| {
        vlie_resolve::is_kotlin_member_available(
            ctx.db,
            tid,
            index,
            ctx.file,
            vlie_def::KotlinApiUseSite::Read,
        )
    };
    if matches!(
        tid.origin(ctx.db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir::local_or_anon_members(ctx.db, tid)
            .map(|members| {
                members
                    .iter()
                    .enumerate()
                    .filter(|(i, member)| {
                        available(*i as u32)
                            && match member {
                                vlie_def::MemberItem::Constructor(_) => method_name == "new",
                                vlie_def::MemberItem::Method(m) => m.name.as_str() == method_name,
                                _ => false,
                            }
                    })
                    .map(|(i, _)| i as u32)
                    .collect()
            })
            .unwrap_or_default();
    }
    let decl = ctx.type_decl(tid);
    // A Kotlin file's facade answers through its declaration, which names
    // each top-level function as Java does.
    if let DeclOrigin::Source(file_id) = tid.origin(ctx.db)
        && !decl.is_kotlin_file_facade(ctx.db)
    {
        use vlie_def::{MemberItem, class_item_for_fqn};
        let Some(sf) = ctx.db.lookup_file(file_id) else {
            return Vec::new();
        };
        let Some(cls) = class_item_for_fqn(ctx.declarations(sf), &tid.fqn(ctx.db)) else {
            return Vec::new();
        };
        return cls
            .members
            .iter()
            .enumerate()
            .filter(|(i, member)| {
                available(*i as u32)
                    && match member {
                        MemberItem::Constructor(_) => method_name == "new",
                        MemberItem::Method(m) => m.name.as_str() == method_name,
                        _ => false,
                    }
            })
            .map(|(i, _)| i as u32)
            .collect();
    }
    use vlie_def::MemberDeclKind;
    if method_name == "new" {
        return decl
            .members(ctx.db)
            .iter()
            .filter(|m| {
                matches!(m.kind, MemberDeclKind::Constructor { .. }) && available(m.member_index)
            })
            .map(|m| m.member_index)
            .collect();
    }
    decl.members_named_in(
        ctx.db,
        ctx.file_import_map.language,
        &vlie_def::Name::new(method_name),
    )
    .iter()
    .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }) && available(m.member_index))
    .map(|m| m.member_index)
    .collect()
}

/// All methods visible through a qualifier, before applying a target type.
struct ReferenceMembers<'db> {
    tid: TypeId<'db>,
    qualifier: Type<'db>,
    candidates: Vec<ResolvedName<'db>>,
}

/// Keep each bound's type arguments together with its owner. Only bounds
/// contributing methods participate in substitution. The combined candidate
/// set lets the ordinary overload search compare methods across bounds.
fn reference_members<'db>(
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
            super::call::type_param_member_bounds(ctx, *owner, *index)
        }
        TypeKind::Intersection(_) => {
            crate::declared_bounds::applied_bound_parts_in_view(ctx.db, ctx.view, upper)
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

/// `tid` itself, followed by its transitive supertypes (as bare owner
/// `TypeId`s, dropping their own type arguments) — the search order a
/// method-reference qualifier's own inherited-but-not-overridden members
/// must be found in. A method reference (`super::foo`, `SubclassType::foo`,
/// an already-resolved `obj::foo`) may name a method declared several hops
/// up the chain, not just one `tid` declares directly — without this, only
/// `tid`'s own direct members were ever considered, so `super::foo` failed
/// to resolve whenever `foo` was declared on an ancestor further up than
/// the immediate superclass (vavr's
/// `AbstractSortedSetTest.shouldThrow...`-shaped false positive, where the
/// referenced method is declared 4 hops above the immediate superclass).
fn owner_chain<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let receiver_ty = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    // Java sees one class for the parts of a Kotlin multi-file facade.
    let mut chain = vlie_def::source_facade_parts(ctx.db, tid);
    let mut seen: FxHashSet<TypeId<'db>> = chain.iter().copied().collect();
    // A class reached along two paths, as `Object` is through a superclass
    // and through an interface, is one owner, so each of its methods is one
    // member of `tid` and a reference to it stays exact (JLS 15.13.1).
    for super_ty in
        crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_ty).iter()
    {
        if let TypeKind::Applied { base, .. } = super_ty.kind(ctx.db)
            && seen.insert(*base)
        {
            chain.push(*base);
        }
    }
    chain
}

/// Whether `expected`'s single-abstract-method return position is still an
/// unsolved inference marker — the caller's own type parameter, not yet
/// bound to anything. Only then is it worth describing a method reference by
/// its own signature rather than by the target type (see
/// [`infer_method_ref_combine`]).
pub(super) fn sam_return_is_unsolved<'db>(
    ctx: &InferenceContext<'db>,
    expected: Type<'db>,
) -> bool {
    let Some((_, ret)) = extract_sam_signature(expected, ctx) else {
        return false;
    };
    type_is_unsolved(ctx, ret)
}

/// Whether `t` still carries an unresolved marker anywhere in its structure
/// — an error or a class that didn't resolve, a non-enclosing type
/// parameter, or a postponed inference variable. Rigid type parameters of
/// enclosing classes or the enclosing method are fixed in scope and
/// therefore solved.
pub(super) fn type_is_unsolved<'db>(ctx: &InferenceContext<'db>, t: Type<'db>) -> bool {
    let rigid = super::resolve::rigid_type_param_owners(ctx);
    t.has_error(ctx.db)
        || t.has_infer_var(ctx.db)
        || t.mentions_type_param_where(ctx.db, &|owner, _| !rigid.contains(&owner))
}

/// The type an instance method of a reference is a member of: `member_of`
/// when the caller knows it, and for an unbound reference otherwise the SAM's
/// first parameter, its receiver. A static method has none.
fn member_receiver<'db>(
    instance: bool,
    unbound_instance: bool,
    member_of: Option<Type<'db>>,
    sam_params: &[Type<'db>],
) -> Option<Type<'db>> {
    if !instance {
        return None;
    }
    member_of.or_else(|| {
        unbound_instance
            .then(|| sam_params.first().copied())
            .flatten()
    })
}

/// The arguments `receiver` gives `owner`'s class-level type parameters,
/// `Traversable<Integer>`'s for a `List<Integer>` receiver whose `product()`
/// `Traversable` declares, read off `parameterized_supertypes` so an ancestor
/// that reorders or drops arguments stays correct. Empty when there is no
/// receiver or it reaches `owner` raw.
fn member_class_args<'db>(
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
        crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, recv)
            .iter()
            .copied()
            .find(is_owner)
    });
    match applied.map(|a| a.kind(ctx.db).clone()) {
        Some(TypeKind::Applied { args, .. }) => {
            // A wildcard receiver gives a member its declared capture bound
            // (JLS 5.1.10, 15.13.1), not an unconditional Object.
            super::resolve::type_args_as_solved(ctx, owner, &args)
        }
        _ => Vec::new(),
    }
}

/// The signature a method reference converts to, described by the method it
/// actually names rather than by the target type: its declared parameter and
/// return types, with the owner's class-level type parameters taken from the
/// type the method is a member of and the method's own type parameters
/// solved from the SAM's remaining parameters (JLS §18.5.2). That type is
/// `member_of`: a bound reference's receiver expression's type, or an unbound
/// reference's parameterized qualifier; an unbound reference with neither
/// takes the SAM's first parameter, its receiver.
///
/// `Tuple::of` (`static <T1, T2> Tuple2<T1, T2> of(T1, T2)`) against a
/// `BiFunction<? super Integer, ? super Month, ?>` target yields
/// `(Integer, Month) -> Tuple2<Integer, Month>`; `Seq::product`
/// (`Number product()`, inherited) against a
/// `Function<? super List<Integer>, ?>` target yields
/// `(List<Integer>) -> Number`.
///
/// Read as a [`ReferencedMethod`], which [`ReferencedMethod::instantiate`]
/// turns into the signature, from the method's one [`Candidate`] as
/// declared, whichever origin declares it. `None` for a declaration that
/// doesn't state its return type, a Kotlin function whose body gives it or a
/// class file's `@InlineOnly` one, whose result the reference can't be
/// described by.
///
/// [`Candidate`]: super::candidate::Candidate
fn referenced_method<'db>(
    ctx: &InferenceContext<'db>,
    owner_tid: TypeId<'db>,
    member_idx: u32,
    sam_params: &[Type<'db>],
    bound: bool,
    member_of: Option<Type<'db>>,
) -> Option<ReferencedMethod<'db>> {
    let name = ResolvedName::Member {
        owner: owner_tid,
        member_index: member_idx,
    };
    let declared = super::candidate::Candidate::of(ctx, &name, super::candidate::Site::Declared)?;
    // A member of a Kotlin file's facade is a top-level function, static to
    // Java, whose result an expression body may give. A generic one keeps
    // the target's own signature.
    if ctx.type_decl(owner_tid).is_kotlin_file_facade(ctx.db) {
        let DeclOrigin::Source(file_id) = owner_tid.origin(ctx.db) else {
            return None;
        };
        if declared.is_generic() {
            return None;
        }
        let InferTy::Resolved(ret) =
            super::resolve::top_level_fn_return_type(ctx, file_id, member_idx)
        else {
            return None;
        };
        return (declared.params.len() == sam_params.len()).then_some(ReferencedMethod {
            owner: owner_tid,
            declared_bounds: Vec::new(),
            params: declared.params,
            ret,
            receiver: None,
        });
    }
    let signature =
        crate::member_parameters::declared_signature(ctx.db, ctx.view, owner_tid, member_idx)?;
    if signature.constructor || signature.ret.is_none() && !signature.expression_body {
        return None;
    }
    let is_static = ctx
        .type_decl(owner_tid)
        .member(ctx.db, member_idx)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
    // An unbound instance reference converts to a SAM whose first parameter
    // is the receiver, so the declared parameters line up with the tail.
    let (unbound_receiver, actuals) = if !bound && !is_static {
        let (&first, rest) = sam_params.split_first()?;
        (Some(member_of.unwrap_or(first)), rest)
    } else {
        (None, sam_params)
    };
    let unbound_instance = unbound_receiver.is_some();
    if !arity_admits(declared.params.len(), declared.varargs, actuals.len()) {
        return None;
    }
    // The class's type variables take the arguments of the type the method
    // is a member of; with nothing to give them, they stay unknown, as
    // `Error`.
    let receiver = member_receiver(!is_static, unbound_instance, member_of, sam_params);
    if receiver.is_some_and(|recv| super::overload::member_of_raw_type(ctx, owner_tid, recv)) {
        let erase = |ty| super::overload::erasure(ctx, ty);
        let params = declared.params.into_iter().map(erase).collect();
        return Some(ReferencedMethod {
            owner: owner_tid,
            declared_bounds: Vec::new(),
            params: invoked_params(ctx, params, declared.varargs, actuals)?,
            ret: erase(declared.result.read(ctx)),
            receiver: unbound_receiver,
        });
    }
    let cls_solved = member_class_args(ctx, owner_tid, receiver);
    let class_count = vlie_hir::class_type_params(ctx.db, ctx.view, owner_tid).len();
    let class_args = if cls_solved.is_empty() {
        vec![Type::new_error(ctx.db); class_count]
    } else {
        cls_solved
    };
    let substitute = |t: Type<'db>| -> Type<'db> {
        if class_args.is_empty() {
            t
        } else {
            substitute_type_params(ctx, owner_tid, t, &class_args)
        }
    };
    let (own_owner, declared_bounds) = match declared.type_params {
        Some(own) => (
            own.owner,
            own.bounds
                .into_iter()
                .map(|bounds| bounds.into_iter().map(substitute).collect())
                .collect(),
        ),
        None => (owner_tid, Vec::new()),
    };
    let params: Vec<Type<'db>> = declared.params.into_iter().map(substitute).collect();
    Some(ReferencedMethod {
        owner: own_owner,
        declared_bounds,
        params: invoked_params(ctx, params, declared.varargs, actuals)?,
        ret: substitute(declared.result.read(ctx)),
        receiver: unbound_receiver,
    })
}

/// The method a method reference denotes (JLS 15.13.1), as the function
/// type's parameters invoke it: its parameters, aligned with those past an
/// unbound reference's receiver, and its return type, both in the method's
/// own type parameters, owned by `owner`, with its class's type parameters
/// taken from the type it is a member of. Instantiated apart
/// ([`ReferencedMethod::instantiate`]) or, for an inexact reference to a
/// generic method in argument position, joined to the enclosing invocation's
/// solve (ADR-0652, JLS 18.2.1).
#[derive(Clone, Debug)]
pub(crate) struct ReferencedMethod<'db> {
    /// The owner of the method's type-parameter placeholders.
    pub(crate) owner: TypeId<'db>,
    /// Each of the method's own type parameters' declared bounds; empty for
    /// a method that isn't generic.
    pub(crate) declared_bounds: Vec<Vec<Type<'db>>>,
    /// The parameter types the function type's parameters meet, past the
    /// receiver of an unbound reference.
    pub(crate) params: Vec<Type<'db>>,
    /// The declared return type.
    pub(crate) ret: Type<'db>,
    /// The receiver an unbound reference's function type takes first.
    pub(crate) receiver: Option<Type<'db>>,
}

impl<'db> ReferencedMethod<'db> {
    /// The function type's parameters this method's own parameters meet.
    pub(crate) fn actuals<'a>(&self, sam_params: &'a [Type<'db>]) -> &'a [Type<'db>] {
        if self.receiver.is_some() {
            sam_params.get(1..).unwrap_or_default()
        } else {
            sam_params
        }
    }

    /// The signature the reference has for the function type's parameters
    /// `sam_params`: the method's own type parameters are `explicit`, the
    /// type arguments written after the `::` (JLS 15.13.1), or else solved
    /// from `sam_params` alone, as an invocation with those argument types.
    fn instantiate(
        &self,
        ctx: &InferenceContext<'db>,
        sam_params: &[Type<'db>],
        explicit: &[Type<'db>],
    ) -> (Vec<Type<'db>>, Type<'db>) {
        let actuals = self.actuals(sam_params);
        let solved: Vec<Type<'db>> = if self.declared_bounds.is_empty() {
            Vec::new()
        } else {
            let exact = if explicit.len() == self.declared_bounds.len() {
                explicit
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (u16::try_from(i).unwrap_or(u16::MAX), *t))
                    .collect()
            } else {
                Vec::new()
            };
            super::solve::solve(
                ctx,
                &super::solve::Problem {
                    call: None,
                    owner: self.owner,
                    declared_bounds: self.declared_bounds.clone(),
                    pairs: self
                        .params
                        .iter()
                        .copied()
                        .zip(actuals.iter().copied())
                        .collect(),
                    return_target: None,
                    recorded: Vec::new(),
                    exact,
                    mode: crate::infer::CompletionMode::Full,
                    exceptions: Default::default(),
                },
            )
            .types_or_error(ctx.db)
        };
        let subst = |t: Type<'db>| -> Type<'db> {
            if solved.is_empty() {
                t
            } else {
                substitute_type_params(ctx, self.owner, t, &solved)
            }
        };
        let mut params = referenced_params(self.params.clone(), actuals, &solved, subst);
        if let Some(receiver) = self.receiver {
            params.insert(0, receiver);
        }
        (params, subst(self.ret))
    }

    /// Whether the method is generic and its return type names one of its
    /// own type parameters, so an inexact reference to it joins the
    /// enclosing inference (JLS 18.2.1).
    fn joins(&self, ctx: &InferenceContext<'db>) -> bool {
        (0..self.declared_bounds.len()).any(|i| {
            self.ret
                .mentions_type_param(ctx.db, self.owner, u16::try_from(i).unwrap_or(u16::MAX))
        })
    }
}

/// Whether a method of `declared` parameters, the last a variable-arity one
/// when `variable_arity`, can take `actuals` arguments (JLS 15.12.2.1).
fn arity_admits(declared: usize, variable_arity: bool, actuals: usize) -> bool {
    actuals == declared || (variable_arity && actuals >= declared.saturating_sub(1))
}

/// The parameter types a method reference's method is invoked with for the
/// function type's parameters `actuals`: `declared` itself at its own arity,
/// unless a variable-arity method's trailing array doesn't take the last of
/// them, and otherwise, for a variable-arity method, its fixed parameters
/// followed by the trailing array's component type for each further one, as
/// javac's method reference resolution goes on to the variable-arity phase
/// when the fixed-arity ones find nothing (JLS 15.13.1, 15.12.2.4): junit's
/// `Arguments::of`, an `of(Object...)`, meets a `Function<? super T, ?
/// extends R>` and gives `R` its `Arguments`.
fn invoked_params<'db>(
    ctx: &InferenceContext<'db>,
    declared: Vec<Type<'db>>,
    variable_arity: bool,
    actuals: &[Type<'db>],
) -> Option<Vec<Type<'db>>> {
    let fixed_arity_applies = || {
        !variable_arity
            || matches!(
                (declared.last(), actuals.last()),
                (Some(param), Some(arg))
                    if crate::SubtypeChecker::new(ctx.db, ctx.view).is_assignable(*arg, *param)
            )
    };
    if declared.len() == actuals.len() && fixed_arity_applies() {
        return Some(declared);
    }
    if !variable_arity {
        return None;
    }
    let actuals = actuals.len();
    let (last, fixed) = declared.split_last()?;
    let TypeKind::Array(element) = last.kind(ctx.db) else {
        return None;
    };
    let mut expanded = fixed.to_vec();
    expanded.resize(actuals.max(fixed.len()), *element);
    (expanded.len() == actuals).then_some(expanded)
}

/// The parameter types a method reference to a method with `declared`
/// parameters takes, given the function type's `actuals`. A generic method's
/// own type parameters were solved from `actuals` (JLS 15.13.1), and a
/// capture of a wildcard among them closes to its bound in `solved`, so its
/// declared parameter substituted (`Class<Object>` for `Argument::of`'s
/// `Class<T>` from a `Class<?>`) is no longer the type it was applicable to.
/// The reference takes the function type's own parameters there, which its
/// method accepts by that solve (JLS 15.13.2).
fn referenced_params<'db>(
    declared: Vec<Type<'db>>,
    actuals: &[Type<'db>],
    solved: &[Type<'db>],
    subst: impl Fn(Type<'db>) -> Type<'db>,
) -> Vec<Type<'db>> {
    if solved.is_empty() {
        declared.into_iter().map(subst).collect()
    } else {
        actuals.to_vec()
    }
}

/// The signature a constructor reference `C::new` converts to, read from the
/// constructor at `member_idx` of `tid` that the reference names: its
/// declared parameters, and the class it creates as its result (JLS
/// 15.13.1). A generic class's type arguments are inferred from the function
/// type's parameters as a diamond's are from its arguments (JLS 15.13.1,
/// 15.9.3), so `Box::new` against a `Function<String, R>` creates a
/// `Box<String>`; one the parameters leave open is unknown. This is what
/// the enclosing call's variable in the function type's result is inferred
/// from: javac's `Attr.checkReferenceCompatible` takes a `NEW` reference's
/// result as the qualifier's type, or, for a raw generic qualifier, as the
/// return type of the constructor resolution chose, and makes it compatible
/// with the function type's return, inference variables included.
///
/// `None` for a constructor with type parameters of its own, an unknown
/// origin, or a parameter count the function type doesn't match.
fn constructor_ref_signature<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    member_idx: u32,
    sam_params: &[Type<'db>],
) -> Option<(Vec<Type<'db>>, Type<'db>)> {
    let db = ctx.db;
    let class_params = vlie_hir::class_type_params(db, ctx.view, tid);
    let names_owned: Vec<(String, u16)> = class_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
        .collect();
    let names: Vec<(&str, u16)> = names_owned.iter().map(|(s, i)| (s.as_str(), *i)).collect();
    // The class's type parameters stand as placeholders under the
    // constructor's own canonical owner so they stay distinct from any rigid
    // enclosing type parameter of `tid` during inference.
    let cls_owner =
        vlie_hir::method_type_param_owner_in_view(db, ctx.view, tid, member_idx).unwrap_or(tid);
    let no_names: &[(&str, u16)] = &[];
    let (fim, refs, bounds, vararg, in_class) = match tid.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            let tree = ctx.declarations(sf);
            let cls = vlie_def::class_item_for_fqn(tree, &tid.fqn(db))?;
            let vlie_def::MemberItem::Constructor(c) = cls.members.get(member_idx as usize)? else {
                return None;
            };
            if !c.type_params.is_empty() {
                return None;
            }
            (
                vlie_resolve::import_map::file_import_map(db, sf),
                c.params
                    .iter()
                    .map(|p| p.type_ref.clone())
                    .collect::<Vec<_>>(),
                cls.type_params
                    .iter()
                    .map(|tp| tp.bounds.to_vec())
                    .collect::<Vec<_>>(),
                c.params
                    .last()
                    .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG)),
                Some((no_names, tid)),
            )
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(tid);
            let member = decl.members(db).get(member_idx as usize)?.clone();
            if !matches!(member.kind, vlie_def::MemberDeclKind::Constructor { .. })
                || decl.member_declares_type_params(db, member_idx)
            {
                return None;
            }
            (
                ctx.file_import_map.clone(),
                decl.member_param_type_refs(db, member_idx).to_vec(),
                decl.type_params(db)
                    .iter()
                    .map(|tp| tp.bounds.to_vec())
                    .collect::<Vec<_>>(),
                member.modifiers.contains(vlie_def::Modifiers::VARARG),
                None,
            )
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let sf = db.lookup_file(file)?;
            let members = vlie_hir::local_or_anon_members(db, tid)?;
            let vlie_def::MemberItem::Constructor(c) = members.get(member_idx as usize)? else {
                return None;
            };
            if !c.type_params.is_empty() {
                return None;
            }
            (
                vlie_resolve::import_map::file_import_map(db, sf),
                c.params
                    .iter()
                    .map(|p| p.type_ref.clone())
                    .collect::<Vec<_>>(),
                class_params
                    .iter()
                    .map(|tp| tp.bounds.to_vec())
                    .collect::<Vec<_>>(),
                c.params
                    .last()
                    .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG)),
                None,
            )
        }
        _ => return None,
    };
    let resolve = |r: &TypeRef| {
        let ty = resolve_type_ref_with_type_params(db, &fim, r, &names, cls_owner, in_class);
        crate::context::canonicalize_type_in_view(db, ctx.view, ty)
    };
    let declared: Vec<Type<'db>> = refs.iter().map(resolve).collect();
    if declared.len() != sam_params.len() && !vararg {
        return None;
    }
    let pairs = super::solve::argument_pairs(ctx, &declared, sam_params, vararg);
    // A type argument the parameters don't inform is the enclosing call's to
    // infer from the class's target (JLS 15.13.1 infers it as for a diamond,
    // whose target this reference's result is), so it stays unknown here
    // rather than taking its declared bound.
    let solved: Vec<Type<'db>> = if names.is_empty() {
        Vec::new()
    } else {
        let sol = super::solve::solve(
            ctx,
            &super::solve::Problem {
                call: None,
                owner: cls_owner,
                declared_bounds: bounds
                    .iter()
                    .map(|bs| bs.iter().map(resolve).collect())
                    .collect(),
                pairs,
                return_target: None,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: crate::infer::CompletionMode::Full,
                exceptions: Default::default(),
            },
        );
        sol.types
            .iter()
            .zip(&sol.informed)
            .map(|(t, informed)| match t {
                Some(t) if *informed && !sol.inconsistent => *t,
                _ => Type::new_error(db),
            })
            .collect()
    };
    let ret = Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: solved.iter().map(|t| TypeArg::Invariant(*t)).collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let subst = |t: Type<'db>| {
        if solved.is_empty() {
            t
        } else {
            substitute_type_params(ctx, cls_owner, t, &solved)
        }
    };
    let vararg_takes_element = vararg
        && declared.len() == sam_params.len()
        && declared
            .last()
            .zip(sam_params.last())
            .is_some_and(|(&last, &arg)| {
                let mut checker = crate::SubtypeChecker::new(db, ctx.view);
                !checker.is_assignable(arg, subst(last))
            });
    let params = if vararg && (declared.len() != sam_params.len() || vararg_takes_element) {
        sam_params.to_vec()
    } else {
        referenced_params(declared, sam_params, &solved, subst)
    };
    Some((params, ret))
}

/// What a constructor reference `C::new` to the class `tid` creates: a
/// generic class's type arguments are inferred as a diamond's are (JLS
/// 15.13.1), never left raw, so the ones not inferred here are unknown.
fn constructor_ref_result<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
    let count = ctx.type_decl(tid).type_params(ctx.db).len();
    let args: Box<[TypeArg<'db>]> = (0..count)
        .map(|_| TypeArg::Invariant(Type::new_error(ctx.db)))
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The method or constructor a method reference names, as
/// [`member_signature`] reads it.
struct RefMember<'db> {
    owner: TypeId<'db>,
    params: Vec<Type<'db>>,
    result: CandidateResult<'db>,
    is_static: bool,
    /// `None` for an implicit constructor, which is no member.
    member_index: Option<u32>,
}

fn member_signature<'db>(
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

/// The result a method reference reads off a bytecode member: its return
/// type, resolved by `resolve`. A class file's method always states one,
/// `void` included, so a member with none has an unknown result, `Error`,
/// never `Unit`.
fn bytecode_member_result<'db>(
    db: &'db dyn vlie_salsa::Db,
    return_type: Option<TypeRef>,
    resolve: impl FnOnce(TypeRef) -> Type<'db>,
) -> Type<'db> {
    return_type.map_or_else(|| Type::new_error(db), resolve)
}

/// [`member_signature`]'s single-owner search, with no supertype walk — see
/// [`member_signature`] for the inherited-member fallback built on top of
/// this.
fn member_signature_direct<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Option<(Vec<Type<'db>>, CandidateResult<'db>, bool, Option<u32>)> {
    // Keep `tid`'s type parameters as variables so the caller can substitute
    // the declaring class's type arguments.
    let cls_param_names_owned: Vec<(String, u16)> =
        vlie_hir::class_type_params(ctx.db, ctx.view, tid)
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
            .collect();
    let cls_param_names: Vec<(&str, u16)> = cls_param_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let declaring = match tid.origin(ctx.db) {
        DeclOrigin::Source(file) => Some(vlie_resolve::file_import_map(
            ctx.db,
            ctx.db.lookup_file(file)?,
        )),
        _ => None,
    };
    let fim = declaring.as_deref().unwrap_or_else(|| ctx.fim());
    let resolve_ref = |r: &vlie_def::TypeRef| -> Type<'db> {
        let ty = if cls_param_names.is_empty() {
            resolve_type_ref_impl(ctx.db, fim, r)
        } else {
            resolve_type_ref_with_type_params(ctx.db, fim, r, &cls_param_names, tid, None)
        };
        crate::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
    };

    if let DeclOrigin::Source(file_id) = tid.origin(ctx.db) {
        use vlie_def::{MemberItem, Modifiers, class_item_for_fqn};
        let sf = ctx.db.lookup_file(file_id)?;
        let tree = ctx.declarations(sf);
        let owner_fqn = tid.fqn(ctx.db);
        let cls = class_item_for_fqn(tree, &owner_fqn)?;
        for (idx, member) in cls.members.iter().enumerate() {
            if method_name == "new"
                && let MemberItem::Constructor(c) = member
            {
                let params: Vec<Type<'db>> =
                    c.params.iter().map(|p| resolve_ref(&p.type_ref)).collect();
                return Some((
                    params,
                    CandidateResult::declared(constructor_ref_result(ctx, tid)),
                    true,
                    Some(idx as u32),
                ));
            }
            if let MemberItem::Method(m) = member
                && m.name.as_str() == method_name
            {
                let params: Vec<Type<'db>> = m
                    .params
                    .iter()
                    .map(|p| {
                        super::property::omitted_member_type(ctx, tid, idx as u32, &p.type_ref)
                            .unwrap_or_else(|| resolve_ref(&p.type_ref))
                    })
                    .collect();
                let ret = match &m.return_type {
                    Some(ret) => CandidateResult::declared(resolve_ref(ret)),
                    // A Kotlin expression body gives the function its type.
                    None if m.has_expression_body => expression_body_result(ctx, tid, idx as u32)
                        .unwrap_or_else(|| CandidateResult::declared(Type::new_error(ctx.db))),
                    None => CandidateResult::declared(ctx.unit_type()),
                };
                let is_static = m.modifiers.contains(Modifiers::STATIC);
                return Some((params, ret, is_static, Some(idx as u32)));
            }
        }
        // A class that declares no constructor has the default one, which
        // takes no argument (JLS 8.8.9), and a record the canonical one,
        // which takes its components (JLS 8.10.4). Neither is a member.
        if method_name == "new"
            && !cls
                .members
                .iter()
                .any(|m| matches!(m, MemberItem::Constructor(_)))
        {
            let params: Vec<Type<'db>> = match cls.kind {
                vlie_def::ClassKind::Class => Vec::new(),
                vlie_def::ClassKind::Record => cls
                    .record_components
                    .iter()
                    .map(|p| resolve_ref(&p.type_ref))
                    .collect(),
                _ => return None,
            };
            let result = CandidateResult::declared(constructor_ref_result(ctx, tid));
            return Some((params, result, true, None));
        }
        return None;
    }

    use vlie_def::MemberDeclKind;
    let decl = ctx.type_decl(tid);
    if method_name == "new" {
        let m = decl
            .members(ctx.db)
            .iter()
            .find(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))?
            .clone();
        let params: Vec<Type<'db>> = decl
            .member_param_type_refs(ctx.db, m.member_index)
            .iter()
            .map(resolve_ref)
            .collect();
        return Some((
            params,
            CandidateResult::declared(constructor_ref_result(ctx, tid)),
            true,
            Some(m.member_index),
        ));
    }
    let m = decl
        .members_named_in(
            ctx.db,
            ctx.file_import_map.language,
            &vlie_def::Name::new(method_name),
        )
        .iter()
        .find(|m| matches!(m.kind, MemberDeclKind::Method { .. }))?
        .clone();
    let params: Vec<Type<'db>> = decl
        .member_param_type_refs(ctx.db, m.member_index)
        .iter()
        .map(resolve_ref)
        .collect();
    let ret_ref = decl.member_type_ref(ctx.db, m.member_index);
    let ret = bytecode_member_result(ctx.db, ret_ref, |r| resolve_ref(&r));
    let is_static = m.modifiers.contains(vlie_def::Modifiers::STATIC);
    let result = CandidateResult::declared(ret);
    Some((params, result, is_static, Some(m.member_index)))
}

// ── Lambda inference ─────────────────────────────────────────────────────

/// The type a lambda's result has where it informs a variable of the
/// function type's result: a numeric literal's standalone type, `int` for
/// Java's `p -> 1` (JLS 15.28) and `Int` for Kotlin's `{ p: Int -> 1 }`,
/// which the inference boxes, so `ss.map(p -> 1)`
/// is a `Stream<Integer>` and not a stream of nothing known. Only the slot
/// a postponed or unknown variable holds is refined from it; a proper
/// result still checks the literal against itself, constant narrowing
/// included.
pub(super) fn standalone_result<'db>(
    ctx: &InferenceContext<'db>,
    ty: InferTy<'db>,
) -> InferTy<'db> {
    match ty {
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => InferTy::Resolved(super::overload::arg_type(ctx, &ty)),
        other => other,
    }
}

/// The type a Kotlin lambda's numeric literal result `literal` has against
/// the function type's expected result `expected`: that type when the
/// literal fits it, `Long` for `{ 1 }` passed as a `() -> Long`, as Case B
/// gives it, and else the Kotlin class of the literal's own type, `Int` for
/// `{ other: Int -> 0 }`, the class a written `Int` names. (A Java literal
/// result has its own type, [`standalone_result`].)
fn kotlin_literal_result<'db>(
    ctx: &mut InferenceContext<'db>,
    literal: InferTy<'db>,
    expected: Option<Type<'db>>,
) -> Type<'db> {
    let db = ctx.db;
    let expected = expected.map(|t| {
        let primitive = crate::kotlin_view::primitive_of_kotlin_class(db, t)
            .map_or(t, |p| Type::new_primitive(db, p));
        (t, primitive)
    });
    let own = ctx.table.resolve_completely(
        literal,
        expected
            .map(|(_, primitive)| InferTy::Resolved(primitive))
            .as_ref(),
        db,
    );
    match expected {
        Some((t, primitive)) if own == primitive => t,
        _ => match own.kind(db) {
            TypeKind::Primitive(p) => crate::kotlin_view::value_type(db, ctx.view, *p),
            _ => own,
        },
    }
}

/// Whether the Kotlin lambda literal `lambda` gives `Unit` whatever its last
/// statement is, because the function type expected of it has the result
/// `ret`, which is `Unit`. An anonymous function has the result it declares.
fn coerces_to_unit<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>, ret: Type<'db>) -> bool {
    !super::flow::is_java(ctx)
        && !ctx.bwsm.is_function_expression(lambda)
        && (crate::kotlin_view::is_unit(ctx.db, ctx.view, ret)
            || (ret.nullability(ctx.db) != vlie_types::Nullability::Nullable
                && ret.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinUnit))
            || (ret.nullability(ctx.db) != vlie_types::Nullability::Nullable
                && matches!(ret.kind(ctx.db), TypeKind::InferVar {
                    id, flavour: vlie_types::InferVarFlavour::BuilderReceiver,
                } if ctx.pcla.has_unit_upper_bound(ctx.db, *id))))
}

/// A proper target supplies a bottom-bodied lambda's result, and a revised
/// function-shaped result of a postponed callback supplies the descriptor of
/// its returned lambda. The attributed body contributes its own return
/// constraint independently.
fn uses_contextual_function_result<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    actual: Type<'db>,
) -> bool {
    !super::flow::is_java(ctx)
        && !ctx.bwsm.is_function_expression(lambda)
        && (actual.is_nothing(ctx.db) && !target.has_infer_var(ctx.db) && !target.has_error(ctx.db)
            || target.has_infer_var(ctx.db)
                && matches!(target.kind(ctx.db), TypeKind::Function { .. })
                && matches!(actual.kind(ctx.db), TypeKind::Function { .. })
                && !actual.has_error(ctx.db)
                && crate::SubtypeChecker::new(ctx.db, ctx.view).is_assignable(actual, target))
}

/// A callback whose body cannot return has the result of its completed
/// contextual function type. Its body continues to record `Nothing`, and
/// completion uses that bottom bound before publishing this descriptor.
pub(super) fn finish_bottom_lambda_target<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
) {
    let TypeKind::Function {
        ret: target_ret, ..
    } = target.kind(ctx.db)
    else {
        return;
    };
    let InferTy::Resolved(actual) = ctx.expr_ty(lambda) else {
        return;
    };
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = actual.kind(ctx.db)
    else {
        return;
    };
    if !ret.is_nothing(ctx.db) || !uses_contextual_function_result(ctx, lambda, *target_ret, *ret) {
        return;
    }
    let updated = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: *receiver,
            params: params.clone(),
            ret: *target_ret,
            suspend: *suspend,
        },
        actual.nullability(ctx.db),
    );
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(updated));
}

/// Whether a Kotlin `fun` expression or local `fun` is written with a block
/// body (`fun f() { ... }`) rather than an expression body (`fun f() = e`).
/// The source node decides, because an expression body such as
/// `when (val x = e) { ... }` also lowers to a synthetic `Expr::Block`.
fn is_block_body<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return false;
    };
    ctx.bwsm
        .source_map
        .expr_source(body)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_BLOCK)
}

/// The receiver type `fun A.f()` or `fun A.()` writes.
fn written_receiver<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> Option<Type<'db>> {
    let Expr::Lambda {
        signature: Some(signature),
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return None;
    };
    let receiver = signature.receiver_type.as_ref()?;
    let at = ctx.expr_position(lambda);
    Some(super::resolve::resolve_type_ref_in_body_scope(
        ctx, receiver, at,
    ))
}

/// The type of the parameter `param` of a function literal with `signature`,
/// written as `written`: a `vararg` parameter is the array of its arguments.
fn parameter_type<'db>(
    ctx: &InferenceContext<'db>,
    signature: Option<&vlie_hir::FunctionSignature<'db>>,
    param: vlie_hir::PatId<'db>,
    written: Type<'db>,
) -> Type<'db> {
    if signature.is_some_and(|signature| signature.vararg == Some(param)) {
        crate::kotlin_view::vararg_parameter(ctx.db, ctx.view, written)
    } else {
        written
    }
}

/// A context anonymous function is a function value. Its written context
/// parameters precede its ordinary parameters in the structural function
/// type, just as a written context function type does. Named local functions
/// keep their declaration's positional call signature.
fn anonymous_context_params<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> &'a [(vlie_hir::PatId<'db>, TypeRef)] {
    if ctx
        .bwsm
        .source_map
        .expr_source(lambda)
        .and_then(|ptr| ptr.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_ANONYMOUS_FUN_EXPR)
        && let Expr::Lambda {
            signature: Some(signature),
            ..
        } = &ctx.bwsm.body.exprs[lambda]
    {
        &signature.context_params
    } else {
        &[]
    }
}

fn value_function_params<'db>(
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
            if let vlie_hir::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[*pat]
                && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding)
            {
                return *ty;
            }
            super::resolve::resolve_type_ref_in_body_scope(ctx, written, ctx.expr_position(lambda))
        })
        .chain(params)
        .collect()
}

/// The function type a Kotlin local function's own signature gives, for the
/// calls its body makes to it. `None` when an expression body leaves the
/// result to be inferred, which such a call can't take part in.
pub(super) fn declared_function_type<'db>(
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
    let resolve = |tr| super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at);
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

/// The `label@` a function literal is written under.
pub(super) fn lambda_label<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> Option<vlie_hir::LabelId> {
    match &ctx.bwsm.body.exprs[lambda] {
        Expr::Lambda { label, .. } => *label,
        _ => None,
    }
}

/// Bind the context parameters written by a local or anonymous function
/// before any default expressions or its body are inferred.
fn bind_lambda_context_params<'db>(ctx: &mut InferenceContext<'db>, lambda: ExprId<'db>) {
    let hir = ctx.bwsm.clone();
    if let Expr::Lambda {
        signature: Some(signature),
        ..
    } = &hir.body.exprs[lambda]
    {
        let at = ctx.expr_position(lambda);
        super::entry::bind_context_params(ctx, &signature.context_params, at);
    }
}

/// Save the facts available on entry and collect local returns for this body.
pub(super) fn begin_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
    in_place: Option<vlie_def::InvocationKind>,
    target: Expected<'db>,
) {
    if in_place == Some(vlie_def::InvocationKind::AtLeastOnce)
        || (ctx.in_place_closures.contains(&lambda) && in_place.is_none())
    {
        super::flow::clear_assigned_narrowings(ctx, body);
    }
    if ctx.in_place_closures.contains(&lambda) {
        ctx.refinements.record_invocation(lambda);
    }
    ctx.refinements.defer_continuation();
    ctx.refinements.enter_callable();
    let scope = if super::flow::is_java(ctx) {
        ReturnScope::JavaLambda
    } else {
        ctx.bwsm
            .kotlin_return_scope(lambda, ctx.implicit_lambda_labels.get(&lambda))
    };
    ctx.lambda_return_frames.push(LambdaReturnFrame {
        lambda,
        scope,
        target,
        invocation: in_place,
        return_exits: Vec::new(),
        returns: Vec::new(),
    });
}

/// Join local returns and normal completion. An in-place Kotlin lambda
/// intersects this exit with entry; an escaping one restores entry and
/// its captured writes are judged by the capture stability scan. Java
/// keeps the conservative join.
pub(super) fn finish_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    raw_body_ty: InferTy<'db>,
) -> InferTy<'db> {
    let popped = ctx.lambda_return_frames.pop();
    debug_assert!(
        popped.as_ref().is_some_and(|f| f.lambda == lambda),
        "finish_lambda_body pairs with begin_lambda_body"
    );
    let Some(frame) = popped else {
        return raw_body_ty;
    };
    let raw_body_diverges = !ctx.refinements.has_normal_flow();
    let mut normal_exit = (!raw_body_diverges).then(|| ctx.refinements.freeze_point());
    for exit in &frame.return_exits {
        if ctx.refinements.reaches(exit.node) {
            normal_exit = Some(match normal_exit {
                Some(prev) => ctx.refinements.join_nodes(prev, exit.node),
                None => exit.node,
            });
        }
    }
    ctx.refinements.record_lambda_exit(lambda, normal_exit);
    let entry = ctx.refinements.take_continuation();
    let runs_in_place = !super::flow::is_java(ctx) && ctx.in_place_closures.contains(&lambda);
    if !runs_in_place {
        ctx.refinements.follow_point(entry);
    } else if let Some(exit) = normal_exit {
        ctx.refinements.join_invocation_exit(entry, exit);
    } else {
        ctx.refinements.follow_point(entry);
        if matches!(
            frame.invocation,
            Some(vlie_def::InvocationKind::ExactlyOnce | vlie_def::InvocationKind::AtLeastOnce)
        ) {
            ctx.refinements.end_normal_flow();
        }
    }
    if super::flow::is_java(ctx) {
        return raw_body_ty;
    }
    // A block-bodied Kotlin `fun` completes with `Unit`: its last statement
    // is not its result, unlike a lambda literal's or an expression body's.
    let completes_with_unit = !raw_body_diverges
        && matches!(frame.scope, ReturnScope::KotlinFunction { .. })
        && is_block_body(ctx, lambda);
    let has_bare_return =
        !frame.returns.is_empty() && frame.returns.iter().all(|(value, _)| value.is_none());
    let coerces_open_result = !raw_body_diverges
        && !ctx.bwsm.is_function_expression(lambda)
        && (has_bare_return
            || matches!(frame.target.ty(), Some(InferTy::Resolved(ret))
            if ret.has_infer_var(ctx.db) && coerces_to_unit(ctx, lambda, *ret)));
    // A bare local return gives a lambda a Unit result. Its normal tail is
    // still attributed, so any incomplete call there must receive that
    // target before its value is discarded by Unit coercion.
    if coerces_open_result && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] {
        let tail = super::kotlin_call::lambda_tail(ctx, body);
        let unit = ctx.unit_type();
        super::call::finalize_nested_kotlin_args_against_params(ctx, &[unit], false, &[tail]);
    }
    let normal_ty = match ctx.bwsm.body.exprs[lambda] {
        _ if completes_with_unit || coerces_open_result => InferTy::Resolved(ctx.unit_type()),
        Expr::Lambda { body, .. } => {
            settle_lambda_result(ctx, body, frame.target.ty()).unwrap_or(raw_body_ty)
        }
        _ => raw_body_ty,
    };
    let returns: Vec<ExprId<'db>> = frame.returns.iter().filter_map(|(expr, _)| *expr).collect();
    let mut tails = Vec::new();
    if !raw_body_diverges
        && !completes_with_unit
        && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda]
    {
        collect_normal_exit_exprs(&ctx.bwsm.body, body, &mut tails);
    }
    let frame_target = match &frame.target {
        Expected::Type(ty) | Expected::Inferred(ty) => Some(ty.clone()),
        _ => None,
    };
    ctx.lambda_value_exits.insert(
        lambda,
        crate::context::LambdaValueExits {
            returns,
            tails,
            frame_target,
        },
    );
    let mut result_exprs: Vec<_> = frame.returns.iter().map(|(expr, _)| *expr).collect();
    if !raw_body_diverges {
        let tail = match ctx.bwsm.body.exprs[lambda] {
            Expr::Lambda { body, .. } if !completes_with_unit && !coerces_open_result => {
                Some(super::kotlin_call::lambda_tail(ctx, body))
            }
            _ => None,
        };
        result_exprs.push(tail);
    }
    let sam_argument = ctx.call_arguments.contains(&lambda)
        && ctx.lambda_frames.last().is_some_and(|(expr, frame)| {
            *expr == lambda && matches!(frame, LambdaFrame::Sam { .. })
        });
    if sam_argument
        || result_exprs
            .iter()
            .flatten()
            .any(|&expr| super::kotlin_call::is_incomplete_result(ctx, expr))
    {
        ctx.kotlin_joined_lambda_results
            .insert(lambda, result_exprs);
    }
    if frame.returns.is_empty() {
        return normal_ty;
    }
    let mut results = Vec::with_capacity(frame.returns.len() + 1);
    if !raw_body_diverges {
        results.push(normal_ty);
    }
    for (_, ret_ty) in frame.returns {
        // A `return` value has no expected type here beyond its own, so a
        // numeric literal takes its default type (`return 1` is an `Int`).
        results.push(standalone_result(ctx, ret_ty));
    }
    super::branch_join::of_types(ctx, results)
}

/// Settle the unstable smart cast of `body`, the value a function literal
/// gives where `target` is expected of it. Returns the declared type of
/// what it reads when it is given by that, as one with no expected type, or
/// one the call around the literal has yet to infer, is.
fn settle_lambda_result<'db>(
    ctx: &mut InferenceContext<'db>,
    body: ExprId<'db>,
    target: Option<&InferTy<'db>>,
) -> Option<InferTy<'db>> {
    use super::unstable_smartcast::{Settled, settle_for_target, take_declared};
    match target {
        Some(&InferTy::Resolved(target))
            if !target.has_type_param(ctx.db) && !target.has_infer_var(ctx.db) =>
        {
            match settle_for_target(ctx, body, target) {
                Settled::AsDeclared(declared) => Some(InferTy::Resolved(declared)),
                Settled::AsRead | Settled::Reported => None,
            }
        }
        _ => take_declared(ctx, body).then(|| ctx.expr_ty(body)),
    }
}

/// The index of the active function literal frame the `return` expression
/// `ret_expr` returns from, `None` when that is the function under inference.
fn return_frame<'db>(ctx: &InferenceContext<'db>, ret_expr: ExprId<'db>) -> Option<usize> {
    ctx.bwsm.returned_scope(
        ret_expr,
        ctx.lambda_return_frames.iter().map(|frame| &frame.scope),
    )
}

/// Collect the normal value-producing tail expressions of `expr` within a
/// single callable body, descending through control-flow wrappers (`Block`,
/// `If`, `Match`, `Try` body and catches, `Annotated`) without entering
/// nested callables or diverging jumps (`Return`, `Throw`, loops). A
/// branching expression comes before its branches, because a smart cast
/// that decides its type waits on the whole expression.
fn collect_normal_exit_exprs<'db>(
    body: &vlie_hir::Body<'db>,
    expr: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    let mut stack = vec![expr];
    while let Some(current) = stack.pop() {
        match &body.exprs[current] {
            Expr::Block {
                tail: Some(tail), ..
            } => stack.push(*tail),
            Expr::Block { tail: None, .. }
            | Expr::Return { .. }
            | Expr::Throw(_)
            | Expr::Break { .. }
            | Expr::Continue { .. }
            | Expr::Loop { .. } => {}
            Expr::If {
                then_branch,
                else_branch,
                ..
            } => {
                out.push(current);
                if let Some(eb) = else_branch {
                    stack.push(*eb);
                }
                stack.push(*then_branch);
            }
            Expr::Match { arms, .. } => {
                out.push(current);
                for arm in arms.iter().rev() {
                    stack.push(arm.body);
                }
            }
            Expr::Try {
                body: try_body,
                catches,
                ..
            } => {
                out.push(current);
                for catch in catches.iter().rev() {
                    stack.push(catch.body);
                }
                stack.push(*try_body);
            }
            Expr::Annotated { expr: inner, .. } => {
                stack.push(*inner);
            }
            _ => out.push(current),
        }
    }
}

/// Record a `return` expression against the innermost matching active lambda
/// or anonymous-function frame, if any. Returns `Some(lambda)` with the
/// owning callable when the return targets an active callable frame, or `None`
/// when it targets the root function.
pub(super) fn record_local_lambda_return<'db>(
    ctx: &mut InferenceContext<'db>,
    ret_expr: ExprId<'db>,
    value_ty: Option<InferTy<'db>>,
) -> Option<ExprId<'db>> {
    let matched_idx = return_frame(ctx, ret_expr)?;
    let snapshot = ctx
        .refinements
        .has_normal_flow()
        .then(|| ctx.refinements.freeze_point());
    let try_depth = ctx.refinements.try_depth();
    let ret_ty = value_ty.unwrap_or_else(|| InferTy::Resolved(ctx.unit_type()));
    let value = match ctx.bwsm.body.exprs[ret_expr] {
        Expr::Return { value, .. } => value,
        _ => None,
    };
    let frame = &mut ctx.lambda_return_frames[matched_idx];
    let owner = frame.lambda;
    if let Some(snapshot) = snapshot {
        frame.return_exits.push(crate::context::LambdaReturnExit {
            try_depth,
            node: snapshot,
            through_finally: false,
        });
    }
    frame.returns.push((value, ret_ty));
    Some(owner)
}

/// Infer a lambda body while tracking lambda nesting, so `return` statements
/// inside it are not checked against the enclosing method's return type
/// (a `return` in a lambda returns from the lambda).
fn infer_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
) -> InferTy<'db> {
    bind_lambda_context_params(ctx, lambda);
    ctx.lambda_depth += 1;
    let target = ctx.return_target();
    let in_place = ctx.in_place_lambdas.get(&lambda).copied();
    begin_lambda_body(ctx, lambda, body, in_place, target.into());
    let raw_ty = infer_expr(ctx, body);
    let ty = finish_lambda_body(ctx, lambda, raw_ty);
    ctx.lambda_depth -= 1;
    ty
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
fn lambda_block_return_value_type<'db>(
    ctx: &mut InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<InferTy<'db>> {
    // Java-only: a Kotlin lambda literal's `return` is a *non-local* return
    // from the enclosing function (needs a label otherwise), not the
    // lambda's own value — Kotlin's own last-expression-is-the-value rule
    // already gives `Expr::Block`'s tail the right answer.
    if !super::flow::is_java(ctx) || !matches!(ctx.bwsm.body.exprs[body], Expr::Block { .. }) {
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
        .any(|v| super::call::is_poly_argument(ctx, *v));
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
                    crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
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
            let lub = crate::SubtypeChecker::new(ctx.db, ctx.view).jls_lub(&boxed);
            Some(InferTy::Resolved(lub))
        })
    })
}

/// The one type every result expression of a lambda body has, compared
/// with nullability stripped throughout, or `None` when two differ.
fn agreed_return_type<'db>(
    ctx: &InferenceContext<'db>,
    types: &[Type<'db>],
) -> Option<InferTy<'db>> {
    let mut agreed: Option<(Type<'db>, Type<'db>)> = None;
    for &t in types {
        // Structural agreement only, nullability stripped throughout (not
        // just at the top level: two branches independently solving the
        // same generic factory call in different argument order —
        // `Tuple.of(t._1, t._2, m1, m2)` vs `Tuple.of(m1, m2, t._3, t._4)`
        // — can disagree on a *nested* type argument's inferred
        // nullability without disagreeing on the type that actually
        // matters here, and Java's type system reads no nullability).
        let stripped = t.with_nullability_stripped(ctx.db);
        match agreed {
            None => agreed = Some((t, stripped)),
            Some((_, prev)) if prev == stripped => {}
            Some(_) => return None,
        }
    }
    agreed.map(|(t, _)| InferTy::Resolved(t))
}

/// The return type of a Java block lambda whose body has no result expression
/// at all, or `None` when the block's own `Unit` is already the right answer.
///
/// JLS §15.27.2 splits these two cases and they need opposite treatment. A body
/// with no `return Expression;` is *void-compatible* when it can complete
/// normally — `{ int x = 1; }`, every `Runnable` in the corpus — and `void` is
/// genuinely its return type, which is what `Expr::Block`'s `Unit` already
/// says. The same body is instead *value-compatible* when it cannot complete
/// normally — `{ throw new Error(); }`, `{ while (true) { } }` — and is then
/// compatible with *every* function type: §18.2.1 reduces
/// ‹LambdaExpression → T› to one constraint per result expression, so a body
/// with none reduces to `true` and says nothing whatsoever about the return
/// type. `Unit` is a wrong fact there, not a missing one: carried into the
/// lambda's recorded function type it binds the callee's return-position type
/// parameter to `void`, which then fails that parameter's own declared bound
/// (J10003) — vavr's `Function0.lift(() -> { while(true); })` and
/// `Either.map(v -> { throw new IllegalStateException(); })`.
///
/// The bottom type is what says "nothing" in this lattice: `Never` is a subtype
/// of every type (`SubtypeChecker`'s rule 3), so it satisfies any bound and
/// leaves the variable free to solve from its other bounds — the declared one,
/// per §18.1.3/§18.4 — which is the instantiation javac arrives at. It is also
/// simply the truth about a function that never returns, and the type this walk
/// already assigns the diverging expression itself.
///
/// "Cannot complete normally" is read off that recorded type rather than
/// recomputed: §14.21 says a non-empty block cannot complete normally iff its
/// last statement cannot, and inference already types a diverging statement
/// non-null `Never` — the signal `flow::is_never` reads to decide an `if`/`else`
/// arm diverges. A block with a tail expression has a value already and never
/// reaches here.
fn lambda_block_divergent_type<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<InferTy<'db>> {
    super::overload::block_cannot_complete_normally(ctx, body)
        .then(|| InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)))
}

/// The result expressions of a Java lambda whose body is `body` (JLS
/// 15.27.2): an expression body itself, or the value of each `return` of a
/// value-compatible block body. `None` for a block with no `return` value or
/// with a `return;`.
pub(super) fn lambda_result_expressions<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<Vec<ExprId<'db>>> {
    if !matches!(ctx.bwsm.body.exprs[body], Expr::Block { .. }) {
        return Some(vec![body]);
    }
    let mut values = Vec::new();
    let mut saw_valueless_return = false;
    collect_reachable_return_values(ctx, body, &mut values, &mut saw_valueless_return);
    (!values.is_empty() && !saw_valueless_return).then_some(values)
}

/// Every `return`'s *value* expression reachable from `root` without
/// crossing into a nested lambda's own body — see
/// [`lambda_block_return_value_type`]'s doc comment for why this walk exists,
/// and `collect_reachable_returns` (`walk/overload.rs`) for the identical
/// traversal shape it mirrors.
/// Sets `saw_valueless_return` when it passes a bare `return;`, which decides
/// nothing about the value type but does decide, per JLS §15.27.2, that the
/// body is void-compatible rather than value-compatible.
fn collect_reachable_return_values<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
    saw_valueless_return: &mut bool,
) {
    use vlie_hir::{HirNode, each_child};
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            match &ctx.bwsm.body.exprs[id] {
                Expr::Return { value: Some(v), .. } => {
                    out.push(*v);
                    continue;
                }
                Expr::Return { value: None, .. } => {
                    *saw_valueless_return = true;
                    continue;
                }
                Expr::Lambda { .. } => continue,
                _ => {}
            }
        }
        each_child(&ctx.bwsm.body, node, |child| stack.push(child));
    }
}

/// What a Kotlin `return` expects of its value: the declared result of the
/// function under inference, or the one of the function literal it returns
/// from.
pub(super) fn kotlin_return_target<'db>(
    ctx: &InferenceContext<'db>,
    ret_expr: ExprId<'db>,
) -> Expected<'db> {
    match return_frame(ctx, ret_expr) {
        Some(frame) => ctx.lambda_return_frames[frame].target.clone(),
        None => Expected::of_argument(ctx.return_targets.first().cloned().flatten()),
    }
}

/// Bind a Kotlin lambda's implicit `it` parameter and implicit receiver once,
/// in one place, before its body is walked. Both inline evaluation
/// ([`schedule_lambda`]) and Phase 2 deferred evaluation
/// ([`infer_lambda_deferred`]) enter through here so `Expr::This`,
/// `this@label`, bare property paths (`infer_path`), bare calls and deferred
/// lambdas read the same binding.
fn bind_lambda_implicit_scope<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
    receiver: Option<Type<'db>>,
    taken: Option<&[Type<'db>]>,
) -> Option<Type<'db>> {
    let implicit_param = super::implicit_it::enter(ctx, lambda, taken);
    // What the lambda gives its body is keyed by its own scope, which the
    // scope index finds from anywhere in the body.
    if let Some(recv) = receiver
        && let Some(scope) = ctx
            .bwsm
            .scopes
            .expr_scopes
            .get(&body)
            .and_then(|&scope| ctx.bwsm.scopes.lambda_scopes(scope).next())
    {
        let receiver = crate::context::LambdaReceiver { lambda, ty: recv };
        super::pcla::bind_receiver(ctx, scope, receiver);
    }
    implicit_param
}

/// Schedule a lambda in the non-recursive walk.
///
/// Cases A (all param types explicit) and B (param types from the expected
/// function/SAM type) evaluate the body inline, so they bind the implicit
/// `it`/receiver scope and parameters, then schedule the body (with the
/// return type as expected and the lambda-nesting depth raised and a
/// [`LambdaFrame`] pushed for its duration), then build the function type in
/// [`post_lambda`]. Case C defers the body to Phase 2
/// ([`infer_lambda_deferred`]), which binds the implicit `it`/receiver scope
/// once the lambda's target is unified and runs as a separate top-level walk.
pub(super) fn schedule_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    params: &[vlie_hir::PatId<'db>],
    param_types: &[Option<vlie_def::TypeRef>],
    return_type: Option<&vlie_def::TypeRef>,
    body: ExprId<'db>,
) {
    bind_lambda_context_params(ctx, expr_id);
    let context_count = anonymous_context_params(ctx, expr_id).len();
    // `param_types.len() == params.len()` guards against `param_types`
    // having fewer entries than `params` (a lambda with implicit-typed
    // parameters `c -> ...`) — `Iterator::all` is vacuously true on a
    // shorter-than-`params` slice, which would wrongly take the
    // all-types-known Case A below with zero parameters actually bound. A
    // `var` parameter is implicitly typed (JLS 15.27.1), its type the
    // target's like a bare one's.
    let all_explicit = param_types.len() == params.len()
        && param_types
            .iter()
            .all(|pt| pt.as_ref().is_some_and(|t| !t.is_var()));

    // The receiver a Kotlin anonymous or local function writes is its own,
    // whatever its context expects.
    let written_recv = written_receiver(ctx, expr_id);
    // A param-less lambda (`{ add(x) }`) makes `all_explicit` vacuously true,
    // so Case A must still pick up a receiver from the expected type — the
    // exact shape a zero-parameter builder lambda (`buildList { add(x) }`)
    // takes. Bind it into `lambda_receiver_scopes` so `this`, `this@label`,
    // bare property paths and bare calls resolve against it (see that field's
    // doc comment).
    let mut expected_fn = match ctx.expected() {
        Expected::CallbackInputs(inputs) => Some((
            inputs.receiver,
            inputs.params.to_vec(),
            None,
            inputs.suspend,
        )),
        _ => ctx
            .current_expected()
            .and_then(|e| extract_function_type(e, ctx))
            .map(|(receiver, params, ret, suspend)| (receiver, params, Some(ret), suspend)),
    };
    // A lambda can spell the expected extension receiver as its first value
    // parameter. Its parameter list then describes the ordinary function
    // shape with the receiver included in the arity.
    if !super::flow::is_java(ctx)
        && !ctx.bwsm.is_function_expression(expr_id)
        && let Some((receiver, expected_params, _, _)) = &mut expected_fn
        && let Some(receiver_ty) = *receiver
        && params.len() == expected_params.len() + 1
    {
        expected_params.insert(0, receiver_ty);
        *receiver = None;
    }
    // A lambda is a suspending one where one is expected. An anonymous `fun`
    // never is, so `fun() = 1` mismatches a `suspend () -> Int`, as kotlinc
    // reports.
    let literal = !super::flow::is_java(ctx) && !ctx.bwsm.is_function_expression(expr_id);
    let sam_fn = match (expected_fn.as_ref(), ctx.current_expected()) {
        (None, Some(&InferTy::Resolved(target))) if literal => function_type(target, ctx),
        _ => None,
    };
    let expected_recv = expected_fn
        .as_ref()
        .and_then(|(recv, _, _, _)| *recv)
        .or_else(|| sam_fn.as_ref().and_then(|f| f.receiver));
    let expected_recv = written_recv.or(expected_recv);
    let suspend = literal
        && (expected_fn
            .as_ref()
            .is_some_and(|(_, _, _, suspend)| *suspend)
            || sam_fn.as_ref().is_some_and(|sam| sam.suspend));
    let sam_taken = sam_fn.as_ref().map(|f| f.params.as_slice());
    let taken = expected_fn
        .as_ref()
        .and_then(|(_, params, _, _)| params.get(context_count..))
        .or(sam_taken);

    // The expected return type this lambda argument was pushed with, if any
    // — read once, up front, for every case below to record a return-
    // position postponed binding against once the body finishes (see
    // `record_lambda_return_postponed_bindings`'s own doc comment). A plain
    // no-op whenever that expected return doesn't itself carry a
    // `TypeKind::InferVar` (`BuilderReceiver`) variable anywhere in its
    // structure — recorded regardless of which case ends up handling this
    // lambda.
    let expected_ret_for_postponed = expected_fn
        .as_ref()
        .and_then(|(_, _, ret, _)| *ret)
        .or_else(|| match ctx.current_expected() {
            Some(InferTy::Resolved(t)) => extract_sam_signature(*t, ctx).map(|(_, ret)| ret),
            _ => None,
        });

    // Case A: all param types explicit — bind params and schedule the body.
    // The types are written in the body, so they resolve in its scope (JLS
    // 6.5.5.1): jenkins' `(SearchResult r) -> ..` names a member type of the
    // enclosing class, which the file's imports alone don't see.
    if all_explicit {
        let implicit_param = bind_lambda_implicit_scope(ctx, expr_id, body, expected_recv, taken);
        let at = ctx.expr_position(expr_id);
        let mut param_tys: Vec<Type<'db>> = Vec::new();
        let hir = ctx.bwsm.clone();
        let signature = match &hir.body.exprs[expr_id] {
            Expr::Lambda { signature, .. } => signature.as_deref(),
            _ => None,
        };
        for (pat_id, type_ref_opt) in params.iter().zip(param_types.iter()) {
            let ty = type_ref_opt
                .as_ref()
                .map(|tr| super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at))
                .map(|written| parameter_type(ctx, signature, *pat_id, written))
                .unwrap_or_else(|| Type::new_error(ctx.db));
            param_tys.push(ty);
            infer_pat(ctx, *pat_id, InferTy::Resolved(ty));
        }
        if let Some(signature) = signature {
            for &(pat, default) in &signature.param_defaults {
                super::entry::infer_param_default(ctx, pat, default);
            }
        }
        param_tys.extend(implicit_param);
        let ret_expected = return_type.map(|tr| {
            InferTy::Resolved(super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at))
        });
        if let Some(target) = expected_ret_for_postponed {
            ctx.lambda_targets.insert(expr_id, target);
        }
        // A Kotlin lambda converted to a functional interface has that
        // interface's type, whether its parameters are written or it has none,
        // as Case B gives one whose parameters the interface types: `{ }`
        // passed for a Java `Runnable` is a `Runnable`.
        let frame = match kotlin_sam_target(ctx, expr_id, params.len()) {
            Some((target, ret)) => {
                if ctx.record_lowering_facts {
                    let fn_ty = Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: expected_recv,
                            params: param_tys.into_boxed_slice(),
                            ret,
                            suspend,
                        },
                        vlie_types::Nullability::NotNull,
                    );
                    ctx.sam_conversions.insert(expr_id, (fn_ty, target));
                }
                LambdaFrame::Sam { target, ret }
            }
            None => LambdaFrame::Explicit {
                receiver: expected_recv,
                params: param_tys,
                declared_ret: ret_expected.clone(),
                postponed_target: expected_ret_for_postponed,
                suspend,
            },
        };
        ctx.lambda_depth += 1;
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        let target = match ret_expected.or(expected_ret_for_postponed.map(InferTy::Resolved)) {
            Some(target) => Expected::Type(target),
            None if matches!(ctx.expected(), Expected::CallbackInputs(_))
                || super::implicit_it::gives_no_target(ctx) =>
            {
                Expected::Nothing
            }
            None => Expected::Unknown,
        };
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        // JLS 15.27.3: the body's target is the function type's result. A
        // Java lambda declares none, so it comes from the expected type; a
        // `() -> new NodeList<>()` takes this case and left its diamond with
        // no target.
        super::drive::sched_body(stack, body, target);
        return;
    }

    // Case B: param types from the expected context.
    if let Some((_, mut expected_params, expected_ret, suspend)) = expected_fn
        && expected_params.len() == context_count + params.len()
    {
        expected_params.drain(..context_count);
        let at = ctx.expr_position(expr_id);
        for (idx, pty) in expected_params.iter_mut().enumerate() {
            if let Some(Some(tr)) = param_types.get(idx)
                && !tr.is_var()
            {
                *pty = super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at);
            }
        }
        bind_lambda_implicit_scope(
            ctx,
            expr_id,
            body,
            expected_recv,
            Some(expected_params.as_slice()),
        );
        for (pat_id, pty) in params.iter().zip(expected_params.iter()) {
            infer_pat(ctx, *pat_id, InferTy::Resolved(*pty));
        }
        let (frame, target) = if let Some(ret) = expected_ret {
            ctx.lambda_targets.insert(expr_id, ret);
            (
                LambdaFrame::FunctionType {
                    receiver: expected_recv,
                    params: expected_params,
                    ret,
                    suspend,
                },
                Expected::Type(InferTy::Resolved(ret)),
            )
        } else {
            (
                LambdaFrame::Explicit {
                    receiver: expected_recv,
                    params: expected_params,
                    declared_ret: None,
                    postponed_target: None,
                    suspend,
                },
                Expected::Nothing,
            )
        };
        ctx.lambda_depth += 1;
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        super::drive::sched_body(stack, body, target);
        return;
    } else if let Some(&InferTy::Resolved(expected_ty)) = ctx.current_expected()
        && let Some(sam) = function_type(expected_ty, ctx)
        && context_count == 0
        && sam.params.len() == params.len()
    {
        let mut sam_params = sam.params;
        let sam_ret = sam.ret;
        let expected_recv = expected_recv.or(sam.receiver);
        let suspend = literal && sam.suspend;
        let at = ctx.expr_position(expr_id);
        for (idx, pty) in sam_params.iter_mut().enumerate() {
            if let Some(Some(tr)) = param_types.get(idx)
                && !tr.is_var()
            {
                *pty = super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at);
            }
        }
        bind_lambda_implicit_scope(
            ctx,
            expr_id,
            body,
            expected_recv,
            Some(sam_params.as_slice()),
        );
        for (pat_id, pty) in params.iter().zip(sam_params.iter()) {
            infer_pat(ctx, *pat_id, InferTy::Resolved(*pty));
        }
        ctx.lambda_targets.insert(expr_id, sam_ret);
        ctx.lambda_depth += 1;
        let frame = if is_function_n(ctx, expected_ty) {
            LambdaFrame::FunctionType {
                receiver: expected_recv,
                params: sam_params,
                ret: sam_ret,
                suspend,
            }
        } else {
            if ctx.record_lowering_facts && !super::flow::is_java(ctx) {
                let fn_ty = Type::new(
                    ctx.db,
                    TypeKind::Function {
                        receiver: expected_recv,
                        params: sam_params.into_boxed_slice(),
                        ret: sam_ret,
                        suspend,
                    },
                    vlie_types::Nullability::NotNull,
                );
                ctx.sam_conversions.insert(expr_id, (fn_ty, expected_ty));
            }
            LambdaFrame::Sam {
                target: expected_ty,
                ret: sam_ret,
            }
        };
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        let target = Expected::Type(InferTy::Resolved(sam_ret));
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        super::drive::sched_body(stack, body, target);
        return;
    }

    // Case C: defer — fresh Var params, push to the deferred list, record a
    // fresh Var. The body is not scheduled here; Phase 2 re-infers it.
    let entry = ctx.refinements.reserve_lambda_entry(expr_id);
    super::flow::clear_assigned_narrowings(ctx, body);
    let param_vars: Vec<InferTy<'_>> = params.iter().map(|_| ctx.table.fresh_var()).collect();
    for (pat_id, var) in params.iter().zip(param_vars.iter()) {
        infer_pat(ctx, *pat_id, var.clone());
    }
    ctx.deferred_lambdas.push(crate::context::DeferredLambda {
        expr_id,
        visit_count: 0,
        entry,
    });
    let var = ctx.table.fresh_var();
    ctx.in_progress.record_expr(expr_id, var);
}

/// The functional interface the Kotlin lambda `lambda`, with `arity` written
/// parameters, converts to, with its function type's result: the expected
/// type, when it is an interface Kotlin admits whose one abstract method
/// takes as many parameters, or one parameter for a lambda written without a
/// parameter list, which takes it as `it` (`{ it.isEmpty() }`, `{ true }`).
/// `None` in Java, whose lambda Case A types by its own rule, and for a
/// `FunctionN` ([`is_function_n`]).
fn kotlin_sam_target<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    arity: usize,
) -> Option<(Type<'db>, Type<'db>)> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let &InferTy::Resolved(expected) = ctx.current_expected()? else {
        return None;
    };
    if is_function_n(ctx, expected) {
        return None;
    }
    let (params, ret) = extract_sam_signature(expected, ctx)?;
    let implicit_it = params.len() == 1 && super::implicit_it::takes_implicit_param(ctx, lambda);
    (params.len() == arity || implicit_it).then_some((expected, ret))
}

/// Whether `ty` is, to a Kotlin lambda, a `FunctionN`, the class a function
/// type stands for. Against it a lambda stays a function, which `add { 1 }`
/// in a subclass of `ArrayList<() -> Int>` passes.
fn is_function_n<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    !super::flow::is_java(ctx)
        && matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if crate::subtype_checker::is_kotlin_function_class(ctx.db, *base))
}

/// A lambda's step once its body is typed: leave the lambda and record its
/// type from the frame [`schedule_lambda`] pushed for it.
pub(super) fn post_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    body: ExprId<'db>,
) {
    // Lambdas nest, and each one's body completes before its enclosing
    // lambda's, so the top frame is this lambda's: `schedule_lambda` pushed
    // it with the post step that runs here.
    let raw_body_ty = ctx.expr_ty(body);
    let effective_body_ty = finish_lambda_body(ctx, expr_id, raw_body_ty);
    let popped = ctx.lambda_frames.pop();
    debug_assert!(
        popped
            .as_ref()
            .is_some_and(|(lambda, _)| *lambda == expr_id),
        "post_lambda runs for the lambda whose frame is on top"
    );
    let Some((_, frame)) = popped else {
        return;
    };
    ctx.lambda_depth = ctx.lambda_depth.saturating_sub(1);
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(effective_body_ty);
    let ty = match frame {
        LambdaFrame::Explicit {
            params,
            receiver,
            declared_ret,
            postponed_target,
            suspend,
        } => {
            let body_ty = match body_ty {
                InferTy::Resolved(_) | InferTy::Var(_) => body_ty,
                literal if super::flow::is_java(ctx) => standalone_result(ctx, literal),
                literal => InferTy::Resolved(kotlin_literal_result(ctx, literal, postponed_target)),
            };
            if let Some(expected_ret) = postponed_target
                && let InferTy::Resolved(actual_ret) = body_ty
            {
                super::call::record_lambda_return_postponed_bindings(
                    ctx,
                    expr_id,
                    expected_ret,
                    actual_ret,
                );
            }
            let coerced = postponed_target.filter(|ret| {
                coerces_to_unit(ctx, expr_id, *ret)
                    || matches!(body_ty, InferTy::Resolved(actual)
                        if uses_contextual_function_result(ctx, expr_id, *ret, actual))
            });
            let ret_ty = declared_ret
                .or(coerced.map(InferTy::Resolved))
                .map(|t| match t {
                    InferTy::Resolved(ty) => ty,
                    _ => Type::new_error(ctx.db),
                })
                .unwrap_or_else(|| match body_ty {
                    InferTy::Resolved(t) => t,
                    _ => Type::new_error(ctx.db),
                });
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver,
                    params: value_function_params(ctx, expr_id, params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
        LambdaFrame::FunctionType {
            receiver,
            params,
            ret,
            suspend,
        } => {
            if let InferTy::Resolved(actual_ret) = body_ty {
                super::call::record_lambda_return_postponed_bindings(ctx, expr_id, ret, actual_ret);
            }
            let ret_ty = match body_ty {
                InferTy::Resolved(t)
                    if !coerces_to_unit(ctx, expr_id, ret)
                        && !uses_contextual_function_result(ctx, expr_id, ret, t) =>
                {
                    t
                }
                _ => ret,
            };
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver,
                    params: value_function_params(ctx, expr_id, params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
        LambdaFrame::Sam { target, ret } => {
            let body_ty = standalone_result(ctx, body_ty);
            if let InferTy::Resolved(actual_ret) = body_ty {
                super::call::record_lambda_return_postponed_bindings(ctx, expr_id, ret, actual_ret);
            }
            // Return the SAM interface type (not a function type), but
            // let the body's own concretely-inferred return type refine
            // whichever interface type argument the SAM method's return
            // position left unconstrained — mirroring the function-type
            // case, which already lets the body win over an unconstrained
            // expected return.
            refine_sam_return_type_arg(ctx, target, ret, &body_ty)
        }
    };
    ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
}

/// JLS 15.27.3: a lambda is compatible with its target function type only
/// when its body gives the result that type expects. Against a `void` result
/// an expression body must be a statement expression and no `return` may
/// carry a value; against a value result an expression body may not be
/// `void`, every `return` carries a value, and each value is in an
/// assignment context whose target is the result type. A target whose result
/// is still unsolved, or holds an error, is left alone.
pub(super) fn check_java_lambda_congruence<'db>(ctx: &mut InferenceContext<'db>) {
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

/// [`check_java_lambda_congruence`] over each lambda, at the lambda.
fn check_each_java_lambda<'db>(ctx: &mut InferenceContext<'db>) {
    use vlie_hir::{HirNode, each_child};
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
        let void_target = crate::kotlin_view::is_unit(ctx.db, ctx.view, target);
        let report = |ctx: &mut InferenceContext<'db>,
                      at: ExprId<'db>,
                      kind: vlie_common::DiagnosticKind| {
            let range = ctx.expr_diagnostic_range(at);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(kind, range));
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
            // An argument of an invocation with one candidate meets that
            // candidate's function type alone, and javac reports a body that
            // misses its result as the candidate's inapplicability, at the
            // lambda (`Resolve.InapplicableSymbolError` in the compact form
            // `MethodResolutionDiagHelper` rewrites it to).
            let lone =
                lambda_is_argument(ctx, lambda) && ctx.lone_candidate_lambdas.contains(&lambda);
            // An argument whose body returns a value on one path and none on
            // another is neither void- nor value-compatible (JLS 15.27.2).
            // javac reads that shape while it checks an implicitly typed
            // argument against a candidate whose function type returns a
            // value, and reports it there (J10007, the structural check of
            // `DeferredAttr`); an explicitly typed one is attributed in full,
            // and a `void` function type sees only the unexpected value.
            if returns.iter().any(|(_, v)| v.is_some())
                && returns.iter().any(|(_, v)| v.is_none())
                && lambda_is_argument(ctx, lambda)
            {
                if !void_target && lambda_is_implicitly_typed(ctx, lambda) {
                    let range = ctx.expr_diagnostic_range(body);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::new(
                            vlie_common::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                            range,
                        ));
                }
                if lone && !unsolved {
                    let kind = if void_target {
                        vlie_common::DiagnosticKind::LambdaReturnsValueForVoid
                    } else {
                        vlie_common::DiagnosticKind::LambdaMissingReturnValue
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
                                vlie_common::DiagnosticKind::LambdaReturnsValueForVoid,
                            );
                        }
                    }
                    (true, Some(v)) => {
                        // A value recovery left out has no text of its own.
                        let range = Some(ctx.expr_diagnostic_range(v))
                            .filter(|range| !range.is_empty())
                            .unwrap_or_else(|| ctx.expr_diagnostic_range(ret));
                        let diagnostic = vlie_common::Diagnostic::new(
                            vlie_common::DiagnosticKind::LambdaReturnsValueForVoid,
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
                                    vlie_common::DiagnosticKind::LambdaMissingReturnValue,
                                );
                            }
                        } else {
                            report(
                                ctx,
                                ret,
                                vlie_common::DiagnosticKind::LambdaMissingReturnValue,
                            );
                        }
                    }
                    (false, Some(v)) => {
                        let value_ty = ctx.expr_ty(v);
                        super::flow::check_java_conversion(
                            ctx,
                            v,
                            &value_ty,
                            &InferTy::Resolved(target),
                            super::flow::Conversion::LambdaReturn,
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
                    vlie_common::DiagnosticKind::LambdaMissingReturnValue,
                );
            }
            continue;
        }
        // A missing body has no form or type to judge; the parser reports it.
        if unsolved || matches!(ctx.bwsm.body.exprs[body], Expr::Missing) {
            continue;
        }
        let body_ty = ctx.expr_ty(body);
        let body_is_void = matches!(&body_ty, InferTy::Resolved(t) if crate::kotlin_view::is_unit(ctx.db, ctx.view, *t));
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
                    vlie_common::DiagnosticKind::LambdaConditionalBodyForVoid,
                );
                continue;
            }
            // A parenthesized statement expression is no statement
            // expression either (JLS 14.8).
            if !statement || ctx.java_sites().has_parenthesized_lambda_body(&lambda) {
                let range = ctx.expr_diagnostic_range(body);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::LambdaBodyNotStatementExpression,
                        range,
                    ));
            }
        } else if body_is_void {
            let want = ctx.type_printer().display_type(target);
            let range = ctx.expr_diagnostic_range(body);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::LambdaReturnNotConvertible,
                    range,
                    [smol_str::SmolStr::new("void"), smol_str::SmolStr::new(want)],
                ));
        } else {
            super::flow::check_java_conversion(
                ctx,
                body,
                &body_ty,
                &InferTy::Resolved(target),
                super::flow::Conversion::LambdaReturn,
            );
        }
    }
}

/// Whether control reaches the end of the lambda block `body` by javac's
/// liveness, which reads on past an unreachable statement. A block that holds
/// a node recovery left missing may have lost its `return`, so it never does.
fn lambda_block_ends_alive<'db>(ctx: &InferenceContext<'db>, body: ExprId<'db>) -> bool {
    use vlie_hir::{HirNode, each_child};
    let mut work = vec![HirNode::Expr(body)];
    while let Some(node) = work.pop() {
        if let HirNode::Expr(e) = node
            && matches!(ctx.bwsm.body.exprs[e], Expr::Missing)
        {
            return false;
        }
        each_child(&ctx.bwsm.body, node, |c| work.push(c));
    }
    let facts = ctx.resolution_facts();
    vlie_resolve::completion::block_ends_alive(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        body,
        &|switch| {
            vlie_resolve::ResolutionFacts::switch_is_enhanced(&facts, ctx.db, ctx.func, switch)
        },
    )
}

/// Whether the Java lambda `lambda`, with any parentheses around it, is an
/// argument of an invocation.
fn lambda_is_argument<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.java_sites().is_argument_lambda(&lambda)
}

/// Whether the lambda `lambda` declares no parameter types, or declares
/// them with `var` (JLS 15.27.1): an implicitly typed lambda, whose
/// parameters take their types from the target.
pub(super) fn lambda_is_implicitly_typed<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> bool {
    let Expr::Lambda { param_types, .. } = &ctx.bwsm.body.exprs[lambda] else {
        return false;
    };
    param_types
        .iter()
        .all(|t| t.as_ref().is_none_or(TypeRef::is_var))
}

/// Whether the body of the Java lambda `lambda` is written as a
/// conditional or a `switch` expression.
fn lambda_body_is_conditional<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.java_sites().has_conditional_lambda_body(&lambda)
}

pub(super) fn infer_lambda_deferred<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    // Phase 2: if the lambda's type was unified with a concrete target since
    // deferral, bind its implicit receiver/`it` and params once and re-analyze
    // the body so sub-expressions get correct types.
    let current = ctx.in_progress.expr_tys.get(expr_id).cloned();
    let resolved = current.map(|ty| ctx.table.shallow_resolve(ty));

    let expr = ctx.bwsm.body.exprs[expr_id].clone();
    let Expr::Lambda {
        params,
        param_types,
        body,
        ..
    } = expr
    else {
        return;
    };

    let is_java = super::flow::is_java(ctx);
    let context_count = anonymous_context_params(ctx, expr_id).len();
    let fn_target = resolved.and_then(|ty| match ty {
        InferTy::Resolved(t) => match t.kind(ctx.db) {
            TypeKind::Function {
                receiver,
                params: target_params,
                ret,
                suspend,
            } if target_params.len() == context_count + params.len() => Some((
                *receiver,
                target_params[context_count..].to_vec(),
                *ret,
                *suspend,
                None,
            )),
            // In Kotlin, branch/elvis unification does not perform SAM
            // conversion against an arbitrary interface (only a real
            // `FunctionN` class acts as a function type, with matching arity).
            // For Java, keep SAM conversion so deferred lambdas (including
            // wrong-arity ones, as javac does) still have their body checked
            // against the functional interface's return type.
            _ if is_java => {
                let (sam_params, sam_ret) = extract_sam_signature(t, ctx)?;
                Some((None, sam_params, sam_ret, false, Some(t)))
            }
            _ if is_function_n(ctx, t) => {
                let (sam_params, sam_ret) = extract_sam_signature(t, ctx)?;
                (sam_params.len() == context_count + params.len()).then_some((
                    None,
                    sam_params.into_iter().skip(context_count).collect(),
                    sam_ret,
                    false,
                    Some(t),
                ))
            }
            _ => None,
        },
        _ => None,
    });

    let Some((target_recv, mut fn_params, fn_ret, target_suspend, sam_target)) = fn_target else {
        return;
    };

    let at = ctx.expr_position(expr_id);
    for (idx, pty) in fn_params.iter_mut().enumerate() {
        if let Some(Some(tr)) = param_types.get(idx)
            && !tr.is_var()
        {
            *pty = super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at);
        }
    }

    let effective_recv = written_receiver(ctx, expr_id).or(target_recv);
    let literal = !is_java && !ctx.bwsm.is_function_expression(expr_id);
    let suspend = literal && target_suspend;
    bind_lambda_implicit_scope(
        ctx,
        expr_id,
        body,
        effective_recv,
        Some(fn_params.as_slice()),
    );

    // Bind params to their now-known types and re-infer the body.
    for (pat_id, pty) in params.iter().zip(fn_params.iter()) {
        infer_pat(ctx, *pat_id, InferTy::Resolved(*pty));
    }
    ctx.lambda_targets.insert(expr_id, fn_ret);
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_ret)));
    ctx.push_return_target(Some(InferTy::Resolved(fn_ret)));
    let raw_body_ty = infer_lambda_body(ctx, expr_id, body);
    ctx.pop_return_target();
    ctx.pop_expected();
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(raw_body_ty);
    let body_ty = match body_ty {
        InferTy::Resolved(_) | InferTy::Var(_) => body_ty,
        literal if is_java => standalone_result(ctx, literal),
        literal => InferTy::Resolved(kotlin_literal_result(ctx, literal, Some(fn_ret))),
    };

    // Case C's own return-position postponed recording (see
    // `record_lambda_return_postponed_bindings`'s doc comment) — Cases A/B
    // record this inline, right after their own body evaluation finishes;
    // this is the same recording for a lambda whose body had to be
    // deferred to Phase 2 instead. The call's own return type (recorded
    // during Phase 1, before Phase 2 runs) still reads any solved id as
    // unsolved at this point — the fixup phase re-substitutes it
    // afterward (see `InferenceContext::fixup`).
    if let InferTy::Resolved(actual_ret) = body_ty {
        super::call::record_lambda_return_postponed_bindings(ctx, expr_id, fn_ret, actual_ret);
    }

    // Update the lambda's recorded type with the resolved return, receiver,
    // and suspend flag.
    let new_ty = match sam_target {
        Some(target) if !is_function_n(ctx, target) => {
            refine_sam_return_type_arg(ctx, target, fn_ret, &body_ty)
        }
        _ => {
            let ret_ty = match body_ty {
                InferTy::Resolved(t)
                    if !coerces_to_unit(ctx, expr_id, fn_ret)
                        && !uses_contextual_function_result(ctx, expr_id, fn_ret, t) =>
                {
                    t
                }
                _ => fn_ret,
            };
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: effective_recv,
                    params: value_function_params(ctx, expr_id, fn_params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
    };
    ctx.in_progress
        .expr_tys
        .insert(expr_id, InferTy::Resolved(new_ty));
}

/// Attributes the implicitly typed Java lambda `lambda` against `target`,
/// the function type its parameter has in the invocation's check phase once
/// the lambda's input variables are resolved (JLS 18.5.2.2, 15.27.3), as
/// javac attributes a deferred lambda once against the instantiated formal.
/// `target`'s parameter types are proper; its result may still name the
/// callee's own type variables, which the lambda's results bound, and the
/// body then has no target of its own, which `open_result` says. A lambda
/// is attributed once per function type: against the parameter types it had
/// before it isn't attributed again, and against other ones what the first
/// attribution recorded inside it is forgotten first. Whether `target` is a
/// functional interface whose arity the lambda's matches.
pub(super) fn attribute_java_lambda_once<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    open_result: bool,
) -> bool {
    let Some((params, _)) = extract_sam_signature(target, ctx) else {
        return false;
    };
    if let Some(&before) = ctx.attributed_lambdas.get(&lambda) {
        if extract_sam_signature(before, ctx).is_some_and(|(was, _)| was == params) {
            return true;
        }
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            return false;
        };
        forget_lambda_body(ctx, lambda, body);
    }
    if !attribute_java_lambda(ctx, lambda, target, open_result) {
        return false;
    }
    ctx.deferred_lambdas.retain(|d| d.expr_id != lambda);
    ctx.attributed_lambdas.insert(lambda, target);
    true
}

/// Forgets what attributing the body `body` of the lambda `lambda` recorded,
/// its expressions' types, its lambdas' targets and the findings inside the
/// lambda, so that attributing it again against another target replaces the
/// first attribution whole, as javac attributes the lambda's tree afresh in
/// its check phase.
fn forget_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
) {
    use vlie_hir::{HirNode, Pat, PatId, Stmt, TypeRefSource, each_child};
    let range = ctx.expr_range(lambda);
    ctx.in_progress
        .diagnostics
        .retain(|d| !range.contains_range(d.range));
    let mut body_exprs: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut pat_work: Vec<PatId<'db>> = Vec::new();
    let mut work = vec![HirNode::Expr(body)];
    while let Some(node) = work.pop() {
        match node {
            HirNode::Stmt(stmt_id) => {
                if let Stmt::Let { pat, .. } = ctx.bwsm.body.stmts[stmt_id] {
                    pat_work.push(pat);
                }
            }
            HirNode::Expr(id) => {
                body_exprs.insert(id);
                ctx.in_progress.expr_tys.remove(id);
                ctx.in_progress.call_resolutions.remove(id);
                ctx.in_progress.path_resolutions.remove(id);
                ctx.in_progress.field_resolutions.remove(id);
                ctx.in_progress.method_ref_resolutions.remove(id);
                ctx.in_progress.constructor_resolutions.remove(&id);
                ctx.in_progress.method_type_args.remove(&id);
                ctx.in_progress.call_candidates.remove(&id);
                ctx.in_progress.invocations.remove(&id);
                ctx.in_progress.assignment_targets.remove(&id);
                ctx.in_progress.raw_method_ref_qualifiers.remove(&id);
                ctx.in_progress.type_names.remove(&id);
                ctx.in_progress.self_recursive_calls.remove(&id);
                ctx.lambda_targets.remove(&id);
                ctx.attributed_lambdas.remove(&id);
                ctx.nested_calls.remove(&id);
                ctx.reference_sites.remove(&id);
                ctx.nested_method_refs.remove(&id);
                ctx.inferred_invocations.remove(&id);
                ctx.unchecked_checked_args.remove(&id);
                ctx.unchecked_reduction_invocations.remove(&id);
                ctx.propagated_invocations.remove(&id);
                ctx.invocation_lambda_results.remove(&id);
                ctx.intrinsic_signatures.remove(&id);
                ctx.sam_conversions.remove(&id);
                ctx.lambda_inference_sites.remove(&id);
                ctx.lone_candidate_lambdas.remove(&id);
                ctx.functional_targets.remove(&id);
                ctx.serializable_functions.remove(&id);
                ctx.receiver_selections.remove(&id);
                ctx.diamond_selections.remove(&id);
                ctx.call_arg_targets.remove(&id);
                ctx.valid_conversions.remove(&id);
                ctx.operator_targets.remove(&id);
                match &ctx.bwsm.body.exprs[id] {
                    Expr::TypeCheck {
                        binding, pattern, ..
                    } => {
                        if let Some(binding) = binding {
                            ctx.binding_types.remove(binding);
                        }
                        if let Some(pat) = pattern {
                            pat_work.push(*pat);
                        }
                    }
                    Expr::Lambda {
                        params, signature, ..
                    } => {
                        pat_work.extend(params.iter().copied());
                        if let Some(signature) = signature {
                            pat_work.extend(signature.context_params.iter().map(|(pat, _)| *pat));
                        }
                    }
                    Expr::Match { arms, .. } => {
                        pat_work.extend(arms.iter().map(|arm| arm.pat));
                    }
                    Expr::Try { catches, .. } => {
                        for catch in catches {
                            ctx.binding_types.remove(&catch.binding);
                        }
                    }
                    _ => {}
                }
            }
        }
        each_child(&ctx.bwsm.body, node, |c| work.push(c));
    }
    let mut body_pats: FxHashSet<PatId<'db>> = FxHashSet::default();
    while let Some(pat_id) = pat_work.pop() {
        if !body_pats.insert(pat_id) {
            continue;
        }
        ctx.record_component_types.remove(&pat_id);
        match &ctx.bwsm.body.pats[pat_id] {
            Pat::Bind { binding, subpat } => {
                ctx.binding_types.remove(binding);
                if let Some(sub) = subpat {
                    pat_work.push(*sub);
                }
            }
            Pat::TypeTest {
                binding: Some(binding),
                ..
            } => {
                ctx.binding_types.remove(binding);
            }
            Pat::Destructure { fields, .. } => {
                pat_work.extend(fields.iter().copied());
            }
            Pat::Or(pats) => {
                pat_work.extend(pats.iter().copied());
            }
            Pat::Missing | Pat::Wild | Pat::Literal(_) | Pat::TypeTest { binding: None, .. } => {}
        }
    }
    if !ctx.in_progress.type_ref_resolutions.is_empty() {
        ctx.in_progress
            .type_ref_resolutions
            .retain(|src, _| match src {
                TypeRefSource::TypeCheck { expr }
                | TypeRefSource::SuperQualifier { expr }
                | TypeRefSource::ConstructorReference { expr } => !body_exprs.contains(expr),
                TypeRefSource::Pattern { pat } => !body_pats.contains(pat),
            });
    }
}

/// Binds the parameters of the Java lambda `lambda` to `target`'s function
/// type and infers its body against the function type's result, or with no
/// target when `open_result` says the result still names the callee's
/// variables. Returns whether `target` is a functional interface whose
/// arity the lambda's matches, and the lambda was attributed.
fn attribute_java_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    open_result: bool,
) -> bool {
    let Expr::Lambda { params, body, .. } = ctx.bwsm.body.exprs[lambda].clone() else {
        return false;
    };
    let Some((sam_params, sam_ret)) = extract_sam_signature(target, ctx) else {
        return false;
    };
    if sam_params.len() != params.len() {
        return false;
    }
    for (pat_id, pty) in params.iter().zip(sam_params.iter()) {
        let pty = super::resolve::project_invocation_captures(ctx.db, ctx.view, *pty);
        infer_pat(ctx, *pat_id, InferTy::Resolved(pty));
    }
    ctx.lambda_targets.insert(lambda, sam_ret);
    // A result still naming the callee's variables is no target: the
    // results bound those variables instead (JLS 18.2.1).
    let body_target = (!open_result).then_some(InferTy::Resolved(sam_ret));
    ctx.push_expected(body_target.clone().into());
    ctx.push_return_target(body_target);
    let raw_body_ty = infer_lambda_body(ctx, lambda, body);
    ctx.pop_return_target();
    ctx.pop_expected();
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(raw_body_ty);
    let body_ty = standalone_result(ctx, body_ty);
    if let InferTy::Resolved(actual_ret) = body_ty {
        super::call::record_lambda_return_postponed_bindings(ctx, lambda, sam_ret, actual_ret);
    }
    let refined = refine_sam_return_type_arg(ctx, target, sam_ret, &body_ty);
    ctx.in_progress
        .expr_tys
        .insert(lambda, InferTy::Resolved(refined));
    true
}

fn extract_function_type<'db>(
    ty: &InferTy<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<(Option<Type<'db>>, Vec<Type<'db>>, Type<'db>, bool)> {
    let &InferTy::Resolved(mut resolved) = ty else {
        return None;
    };
    let mut depth = 0u8;
    while let TypeKind::Alias { expansion, .. } = resolved.kind(ctx.db) {
        if depth >= 16 {
            break;
        }
        depth += 1;
        resolved = *expansion;
    }
    match resolved.kind(ctx.db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => Some((*receiver, params.to_vec(), *ret, *suspend)),
        _ => None,
    }
}

/// The mapped, arity-compatible candidates that a Kotlin call can invoke,
/// shared between [`resolve_call_signature`] and
/// [`positions_candidates_disagree_on`].
pub(super) enum CallCandidates<'db> {
    /// A single-argument Kotlin SAM constructor (`Check { ... }`), which has
    /// one synthetic function target and no competing overloads.
    SamConstructor(Type<'db>),
    /// Mapped extension candidates for a receiver call carrying a callback.
    Extensions(Vec<Candidate<'db>>),
    /// Mapped method, constructor, or scope-resolved function candidates.
    Functions(Vec<Candidate<'db>>),
    /// Mapped members the body can't access. The call takes none of them, so
    /// they say what its arguments are only where nothing else takes it.
    Inaccessible(Vec<Candidate<'db>>),
}

/// Whether `expr` is a lambda that writes no parameter type, so its receiver
/// and parameters come from the function type it is passed to.
pub(super) fn takes_inputs_from_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    matches!(&ctx.bwsm.body.exprs[expr], Expr::Lambda { param_types, .. }
        if param_types.iter().flatten().all(|written| written.is_var()))
}

/// The argument targets of the candidate the Kotlin call `expr_id` chooses
/// before its pending lambdas are attributed, as K2 resolves a call: from the
/// shapes of its lambdas and the types of its other arguments, then by
/// specificity. `None` when that leaves no unique candidate.
pub(super) fn chosen_expected_types<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Vec<Expected<'db>>> {
    let candidates =
        match call_candidates(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys) {
            // As K2, which chooses none of the members it can't access.
            CallCandidates::SamConstructor(_) | CallCandidates::Inaccessible(_) => return None,
            CallCandidates::Extensions(candidates) | CallCandidates::Functions(candidates) => {
                candidates
            }
        };
    let arg_tys = super::call::argument_types(ctx, args);
    let witnesses = super::overload::explicit_type_args_at(ctx, expr_id);
    let selection = super::kotlin_call::KotlinSelection::of_candidates(
        ctx, candidates, expr_id, &arg_tys, args, &witnesses,
    );
    selection
        .is_unique(ctx)
        .then(|| selection.applicable_candidate())
        .flatten()
        .map(|chosen| candidate_expected_types(ctx, expr_id, chosen, args, known_arg_tys))
}

/// Whether a function that the Kotlin call `expr_id` of `method_name` can
/// mean takes arguments of the types `known_arg_tys`, as far as they are
/// known.
pub(super) fn takes_known_args<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    let candidates = call_candidates(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys);
    match candidates {
        CallCandidates::SamConstructor(_) => true,
        CallCandidates::Extensions(candidates) | CallCandidates::Functions(candidates) => {
            candidates.iter().any(|candidate| {
                potentially_applicable(ctx, candidate, args)
                    && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
            })
        }
        CallCandidates::Inaccessible(_) => false,
    }
}

/// The mapped, arity-compatible candidates of the call `expr_id` to
/// `method_name`, in the receiver/scope order shared by expected-type
/// resolution and overload-disagreement detection.
pub(super) fn call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    if let Some(candidates) = super::call::delegated_constructor_candidates(ctx, expr_id) {
        return CallCandidates::Functions(
            candidates
                .into_iter()
                .filter_map(|candidate| map_kotlin_candidate(ctx, expr_id, args, candidate))
                .filter(|candidate| candidate.takes_arity(args.len()))
                .collect(),
        );
    }

    // A Kotlin literal is an object of its default type: `1.let { .. }`.
    // In Kotlin, type parameters, intersections (`T & Any`, smart casts),
    // arrays, captures, primitives, and `Nothing?` are also valid receivers
    // for bound members and extensions (`t?.apply { ... }`, `arr.map { ... }`).
    let receiver = receiver_ty
        .and_then(|ty| match ty {
            InferTy::Resolved(t) => Some(*t),
            _ if super::flow::is_java(ctx) => None,
            literal => Some(super::overload::arg_type(ctx, literal)),
        })
        // A type that isn't known yet names no candidates.
        .filter(|t| !matches!(t.kind(ctx.db), TypeKind::Error | TypeKind::InferVar { .. }));

    // An operator calls only what its resolver finds, which leaves out a
    // function without `operator` that a call by name would take.
    if !super::flow::is_java(ctx)
        && let Some(operand) = super::operator_call::operand(ctx, expr_id)
        && let Some(receiver) = receiver_ty
    {
        return super::operator_selection::callback_candidates(
            ctx,
            expr_id,
            method_name,
            args,
            operand,
            receiver,
        );
    }

    // A package-qualified call names functions and constructors at the same
    // level, just as selection does after the arguments have been typed.
    if !super::flow::is_java(ctx)
        && let Expr::Call {
            receiver: Some(outer),
            ..
        } = ctx.bwsm.body.exprs[expr_id]
    {
        let functions = super::call::package_qualified_functions(ctx, expr_id, outer, method_name);
        if !functions.is_empty() {
            let class = super::call::package_qualified_class(ctx, expr_id, outer, method_name);
            let functions = functions
                .iter()
                .flat_map(|name| {
                    let name = super::receivers::Reached::declared(name.clone());
                    super::bare_call::candidates_for_bare(ctx, expr_id, &name)
                })
                .collect();
            return classifier_call_candidates(ctx, expr_id, class, functions, args, known_arg_tys);
        }
    }
    if !super::flow::is_java(ctx)
        && let Some(outer) = receiver_ty
        && let Some(class) =
            super::call::qualified_constructed_class(ctx, expr_id, outer, method_name)
    {
        return classifier_call_candidates(
            ctx,
            expr_id,
            Some(class),
            Vec::new(),
            args,
            known_arg_tys,
        );
    }
    if let Some(mut recv) = receiver {
        // A class's name: its static functions, and then its companion object.
        if matches!(recv.kind(ctx.db), TypeKind::Applied { .. })
            && let Some(class) = super::receivers::call_class_qualifier(ctx, expr_id, recv)
        {
            let mut statics = receiver_member_candidates(ctx, expr_id, recv, method_name, args);
            statics.retain(|candidate| {
                !matches!(
                    candidate.name,
                    ResolvedName::Member { owner, member_index }
                        if super::resolve::is_instance_member(ctx, owner, member_index)
                            || (owner != class
                                && ctx.type_decl(owner).kind(ctx.db).is_interface_like())
                )
            });
            let applicable = statics
                .iter()
                .any(|candidate| potentially_applicable(ctx, candidate, args));
            match super::receivers::companion_value(ctx, class) {
                Some(companion) if !applicable => recv = companion,
                _ => return CallCandidates::Functions(statics),
            }
        }
        return receiver_call_candidates(ctx, expr_id, recv, method_name, args, known_arg_tys);
    }
    if let Some(InferTy::Resolved(recv)) = receiver_ty
        && !super::flow::is_java(ctx)
        && matches!(recv.kind(ctx.db), TypeKind::Function { .. })
    {
        return CallCandidates::Extensions(extension_callback_candidates(
            ctx,
            expr_id,
            *recv,
            method_name,
            args,
            known_arg_tys,
        ));
    }
    if receiver_ty.is_some() {
        return CallCandidates::Functions(Vec::new());
    }

    // A member of a function literal's receiver comes before what the call's
    // scope declares.
    let mut hidden = Vec::new();
    let mut low_priority = None;
    let mut deferred_invokes = None;
    let mut member_recovery = None;
    for literal in super::bare_call::literal_receivers_by_shape(ctx, expr_id, method_name, args) {
        let (members, inaccessible) =
            members_by_access(ctx, expr_id, literal.ty, method_name, args);
        match shape_priority(ctx, &members, args, known_arg_tys) {
            Some(Priority::Ordinary) => return CallCandidates::Functions(members),
            Some(Priority::Low) => {
                low_priority.get_or_insert(members);
            }
            None => {
                if shape_priority(ctx, &members, args, &[]).is_some() {
                    member_recovery.get_or_insert(members);
                }
            }
        }
        if hidden.is_empty() {
            hidden = inaccessible;
        }
        for class in super::receivers::member_classes(ctx, literal.ty) {
            let value = super::bare_call::property_candidates(
                ctx,
                expr_id,
                &literal,
                class,
                method_name,
                args,
                known_arg_tys,
            );
            if shape_priority(ctx, &value.own, args, known_arg_tys).is_some() {
                return CallCandidates::Functions(value.own);
            }
            if !value.deferred.is_empty() {
                deferred_invokes.get_or_insert(value.deferred);
            }
        }
    }
    let scoped =
        super::bare_call::candidates_by_shape(ctx, expr_id, method_name, args, known_arg_tys);
    if let Some(members) = low_priority {
        let ordinary = scoped.filter(|candidates| {
            shape_priority(ctx, candidates, args, known_arg_tys) == Some(Priority::Ordinary)
        });
        return CallCandidates::Functions(ordinary.unwrap_or(members));
    }
    if let Some(candidates) = scoped {
        if shape_priority(ctx, &candidates, args, known_arg_tys).is_none()
            && let Some(members) = member_recovery
        {
            return CallCandidates::Functions(members);
        }
        return CallCandidates::Functions(candidates);
    }
    if let Some(class) =
        super::resolve::resolve_qualifier_as_type_id(ctx, method_name, ctx.expr_position(expr_id))
    {
        return classifier_call_candidates(
            ctx,
            expr_id,
            Some(class),
            Vec::new(),
            args,
            known_arg_tys,
        );
    }
    if !super::flow::is_java(ctx)
        && let Some(java) = super::receivers::implicit_receivers(ctx, expr_id)
            .into_iter()
            .find_map(|own| super::mapped_members::java_receiver(ctx, own, method_name))
    {
        return CallCandidates::Functions(receiver_member_candidates(
            ctx,
            expr_id,
            java,
            method_name,
            args,
        ));
    }
    if let Some(candidates) = deferred_invokes {
        return CallCandidates::Extensions(candidates);
    }
    if let Some(members) = member_recovery {
        return CallCandidates::Functions(members);
    }
    CallCandidates::Inaccessible(hidden)
}

/// Mapped member and extension candidates for a call on a receiver of the type
/// `recv`: accessible members, then extensions, then inaccessible members.
/// Classifier and constructor lookup takes place before this receiver walk.
fn receiver_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    recv: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    let (members, inaccessible) = members_by_access(ctx, expr_id, recv, method_name, args);
    let applies = |candidate: &Candidate<'db>| potentially_applicable(ctx, candidate, args);
    let priority = shape_priority(ctx, &members, args, known_arg_tys);
    if priority == Some(Priority::Ordinary) {
        return CallCandidates::Functions(members);
    }
    let recovers = members.is_empty() && inaccessible.iter().any(applies);
    let has_callback = args.iter().any(|&arg| {
        super::call::is_callback_argument(ctx, arg)
            || ctx.kotlin_suspended.contains_key(&arg)
            || ctx.nested_calls.contains_key(&arg)
            || matches!(ctx.bwsm.body.exprs[arg], Expr::Call { .. })
    });
    if !super::flow::is_java(ctx) && (has_callback || recovers) {
        let extensions =
            extension_callback_candidates(ctx, expr_id, recv, method_name, args, known_arg_tys);
        let extension_priority = shape_priority(ctx, &extensions, args, known_arg_tys);
        let answers = match priority {
            Some(_) => extension_priority == Some(Priority::Ordinary),
            None => {
                extension_priority.is_some()
                    || shape_priority(ctx, &members, args, &[]).is_none() && !extensions.is_empty()
            }
        };
        if answers {
            return if has_callback {
                CallCandidates::Extensions(extensions)
            } else {
                // An extension says nothing about plain arguments before
                // its receiver's type is inferred together with theirs.
                CallCandidates::Functions(Vec::new())
            };
        }
        if shape_priority(ctx, &members, args, &[]).is_some() {
            return CallCandidates::Functions(members);
        }
        let mut java_applicable: Vec<Candidate<'db>> = Vec::new();
        let mut seen_members: FxHashSet<(TypeId<'db>, u32)> = FxHashSet::default();
        for class in super::receivers::member_classes(ctx, recv) {
            if let Some(java) = super::mapped_members::java_receiver(ctx, class, method_name) {
                for candidate in receiver_member_candidates(ctx, expr_id, java, method_name, args) {
                    if potentially_applicable(ctx, &candidate, args) {
                        let is_new = match candidate.name {
                            ResolvedName::Member {
                                owner,
                                member_index,
                            } => seen_members.insert((owner, member_index)),
                            _ => !java_applicable
                                .iter()
                                .any(|existing| existing.name == candidate.name),
                        };
                        if is_new {
                            java_applicable.push(candidate);
                        }
                    }
                }
            }
        }
        if !java_applicable.is_empty() {
            return CallCandidates::Functions(java_applicable);
        }
    }
    if recovers {
        CallCandidates::Inaccessible(inaccessible)
    } else {
        CallCandidates::Functions(members)
    }
}

/// How a scope level answers a call, by the priority of its declarations.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Priority {
    /// With an ordinary declaration.
    Ordinary,
    /// With declarations of low priority alone, which every other level is
    /// asked before.
    Low,
}

/// The priority of those `candidates` that take the shape of `args` and its
/// already-typed plain arguments, `None` when none does.
fn shape_priority<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[Candidate<'db>],
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Priority> {
    let mut low = None;
    let has_known = known_arg_tys.iter().any(Option::is_some);
    for candidate in candidates {
        if potentially_applicable(ctx, candidate, args)
            && (!has_known || candidate_fits_known_args(ctx, candidate, args, known_arg_tys))
        {
            if !super::kotlin_call::has_low_priority(ctx, &candidate.name) {
                return Some(Priority::Ordinary);
            }
            low = Some(Priority::Low);
        }
    }
    low
}

/// The expected type at each argument of the Kotlin call `expr_id` to
/// `method_name`, pushed into the arguments so a lambda gets its parameter
/// types and a builder lambda its receiver (PCLA, G2): the parameter types
/// of a method the call can invoke, read from its [`Candidate`] whatever
/// declares it, a generic one's own type parameters solved from what the
/// call already says. `None` when no method of the name fits.
pub(super) fn resolve_call_signature<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Vec<Expected<'db>>> {
    resolve_call_targets(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys)
        .map(|target| target.types)
}

/// Candidate targets and the remaining atoms for Kotlin call completion.
pub(super) fn resolve_call_targets<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<super::kotlin_call::Targets<'db>> {
    crate::counters::record_call_site();
    match call_candidates(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys) {
        CallCandidates::SamConstructor(function) => Some(super::kotlin_call::Targets::recovery(
            ctx,
            args,
            vec![Expected::Type(InferTy::Resolved(function))],
        )),
        CallCandidates::Extensions(candidates) => {
            let candidates = narrow_by_known_args(ctx, args, known_arg_tys, candidates);
            let candidates = narrow_by_selection(ctx, expr_id, args, known_arg_tys, candidates);
            extension_expected_from_overloads(ctx, expr_id, args, known_arg_tys, &candidates)
        }
        CallCandidates::Functions(candidates) | CallCandidates::Inaccessible(candidates) => {
            let candidates = filter_signature_candidates(ctx, args, known_arg_tys, candidates);
            let candidates = narrow_by_selection(ctx, expr_id, args, known_arg_tys, candidates);
            extension_expected_from_overloads(ctx, expr_id, args, known_arg_tys, &candidates)
        }
    }
}

/// The extension `name` as a candidate of the call `expr_id` on `receiver`,
/// its parameters in the order of `args`, when the shape of `args` can call
/// it.
pub(super) fn extension_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    args: &[ExprId<'db>],
    name: &super::receivers::Reached<'db>,
) -> Option<Candidate<'db>> {
    if super::call::is_lexical_function_value(ctx, name)
        && let Some(InferTy::Resolved(value)) = super::call::value_callee_type(ctx, expr_id, name)
        && (value.nullability(ctx.db) == Nullability::Nullable
            || super::invoke::receiver_function_params(ctx, value, receiver).is_none())
    {
        return None;
    }
    let candidate = Candidate {
        called_on: Some(receiver),
        ..super::extension::candidate(ctx, expr_id, name)?
    };
    candidate_by_shape(ctx, expr_id, args, candidate)
}

/// `candidate` with its parameters in the order of `args`, when the shape of
/// `args` can call it.
pub(super) fn candidate_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    map_kotlin_candidate(ctx, expr_id, args, candidate)
        .filter(|c| potentially_applicable(ctx, c, args))
}

/// The extension candidates used to schedule a receiver call's callbacks,
/// with the same argument mapping for expected types and disagreements.
/// Per the Kotlin Language Specification ("Overload resolution -> Call with
/// an explicit receiver" / "Scope tower"), walks scopes outward until a scope
/// has at least one extension whose mapped parameters are potentially
/// applicable to `args` (and accept already-typed plain arguments in
/// `known_arg_tys` when any scope does), so an inapplicable explicitly
/// imported extension does not hide a star- or default-imported one.
pub(super) fn extension_callback_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Candidate<'db>> {
    let map = |name: &super::receivers::Reached<'db>| {
        extension_by_shape(ctx, expr_id, receiver, args, name)
    };
    let has_known = known_arg_tys.iter().any(Option::is_some);
    let in_scope = |accepts: &dyn Fn(&super::receivers::Reached<'db>) -> bool| {
        super::call::extensions_in_scope_matching(ctx, expr_id, method_name, receiver, accepts)
    };
    let fits = |name: &super::receivers::Reached<'db>| {
        map(name).is_some_and(|candidate| {
            !has_known || candidate_fits_known_args(ctx, &candidate, args, known_arg_tys)
        })
    };
    let names = super::kotlin_call::by_priority(ctx, &fits, &in_scope);
    let candidates: Vec<Candidate<'db>> = names.iter().filter_map(map).collect();
    if !candidates.is_empty() || !has_known {
        return candidates;
    }
    super::kotlin_call::by_priority(ctx, &|name| map(name).is_some(), &in_scope)
        .iter()
        .filter_map(map)
        .collect()
}

/// The receiver, value parameters and suspension kind a callback obtains
/// from its target. The result is deliberately excluded from eager input
/// attribution across overloads.
pub(in crate::walk) fn callback_input_shape<'db>(
    ctx: &InferenceContext<'db>,
    target: &Expected<'db>,
) -> Option<(Option<Type<'db>>, Vec<Type<'db>>, bool)> {
    match target {
        Expected::CallbackInputs(inputs) => {
            Some((inputs.receiver, inputs.params.to_vec(), inputs.suspend))
        }
        Expected::Type(InferTy::Resolved(ty)) => {
            let (receiver, params, suspend) = match ty.kind(ctx.db) {
                TypeKind::Function {
                    receiver,
                    params,
                    suspend,
                    ..
                } => (*receiver, params.to_vec(), *suspend),
                _ => {
                    let sam = function_type(*ty, ctx)?;
                    (sam.receiver, sam.params, sam.suspend)
                }
            };
            (!receiver
                .into_iter()
                .chain(params.iter().copied())
                .any(|ty| ty.has_error(ctx.db)))
            .then_some((receiver, params, suspend))
        }
        _ => None,
    }
}

/// A disagreement between extension overloads can concern only the lambda's
/// result, as for the standard library's `sumOf` overloads. Bind their common
/// input types after receiver and plain-argument inference, then let the body
/// decide its own result for selection.
fn extension_expected_from_overloads<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<super::kotlin_call::Targets<'db>> {
    let mut expected = expected_from_overloads(ctx, expr_id, args, known_arg_tys, candidates)?;
    let disagreements = projected_disagreements(ctx, args, known_arg_tys, candidates);
    let positions: Vec<_> = args
        .iter()
        .enumerate()
        .filter_map(|(i, &arg)| {
            (disagreements[i] && matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. }))
                .then_some(i)
        })
        .collect();
    if positions.is_empty() {
        return Some(expected);
    }
    let targets: Vec<_> = candidates
        .iter()
        .map(|c| candidate_expected_types(ctx, expr_id, c, args, known_arg_tys))
        .collect();
    for i in positions {
        let inputs = |target: &[Expected<'db>]| callback_input_shape(ctx, target.get(i)?);
        if let Some((first, rest)) = targets.split_first()
            && let Some(common) = inputs(first)
            && rest
                .iter()
                .all(|target| inputs(target).as_ref() == Some(&common))
            && let Some(target) = expected.types.get_mut(i)
        {
            let (receiver, params, suspend) = common;
            *target = Expected::CallbackInputs(std::sync::Arc::new(CallbackInputs {
                receiver,
                params: params.into_boxed_slice(),
                suspend,
            }));
        }
    }
    Some(expected)
}

/// The expected type at each argument a Kotlin object expression gives the
/// constructor of its superclass `class`, as [`resolve_call_signature`] gives
/// a call's. `None` in Java, whose creation types its arguments itself.
pub(super) fn superclass_constructor_signature<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: &TypeRef,
    args: &[ExprId<'db>],
) -> Option<Vec<Expected<'db>>> {
    if super::flow::is_java(ctx) || args.is_empty() {
        return None;
    }
    let at = ctx.expr_position(expr_id);
    let class = super::resolve::resolve_type_ref_in_body_scope(ctx, class, at);
    let TypeKind::Applied {
        base,
        args: written,
        ..
    } = class.kind(ctx.db)
    else {
        return None;
    };
    let written: Vec<Type<'db>> = written
        .iter()
        .filter_map(super::call::type_arg_inner)
        .collect();
    if let [_] = args
        && let Some(function) = sam_constructor_parameter(ctx, *base, &written)
    {
        return Some(vec![Expected::Type(InferTy::Resolved(function))]);
    }
    let candidates = ctx
        .type_decl(*base)
        .members(ctx.db)
        .iter()
        .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }))
        .filter_map(|m| {
            let name = ResolvedName::Member {
                owner: *base,
                member_index: m.member_index,
            };
            let candidate = Candidate::of(ctx, &name, Site::ImplicitSelf)?;
            map_kotlin_candidate(ctx, expr_id, args, candidate)
        })
        .filter(|c| c.takes_arity(args.len()))
        .collect();
    let known = vec![None; args.len()];
    let candidates = filter_signature_candidates(ctx, args, &known, candidates);
    finish_constructor_signature(ctx, expr_id, *base, &written, args, &known, &candidates)
        .map(|target| target.types)
}

/// Candidates at a declaration level containing functions or a classifier.
/// Functions and accessible constructors compete first; the classifier's SAM
/// constructor or invoke can answer when none applies. Map the candidates into
/// call-site order before comparing their callback targets.
fn classifier_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: Option<TypeId<'db>>,
    mut functions: Vec<Candidate<'db>>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    let mapped = |candidates: Vec<Candidate<'db>>| {
        candidates
            .into_iter()
            .filter_map(|candidate| map_kotlin_candidate(ctx, expr_id, args, candidate))
            .filter(|candidate| candidate.takes_arity(args.len()))
            .collect::<Vec<_>>()
    };
    let fits = |candidate: &Candidate<'db>| {
        potentially_applicable(ctx, candidate, args)
            && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
    };
    let Some(class) = class else {
        return CallCandidates::Functions(mapped(functions));
    };
    let outer = super::call::kotlin_constructor_outer(ctx, expr_id, class);
    let constructors = super::call::kotlin_constructor_candidates(ctx, class, outer);
    functions.extend(constructors.available);
    let available = mapped(functions);
    if available.iter().any(fits) {
        return CallCandidates::Functions(available);
    }
    if let [_] = args {
        let written = super::overload::explicit_type_args_at(ctx, expr_id);
        if let Some(function) = sam_constructor_parameter(ctx, class, &written) {
            return CallCandidates::SamConstructor(function);
        }
    }
    if let Some(receiver) = super::call::classifier_invoke_receiver(ctx, class)
        && let TypeKind::Applied { base, .. } = receiver.kind(ctx.db)
    {
        let name = ConventionName::Invoke.as_str();
        let members: Vec<_> = receiver_member_candidates(ctx, expr_id, receiver, name, args)
            .into_iter()
            .filter(|candidate| {
                candidate.accessible
                    && !matches!(candidate.name, ResolvedName::Member { owner, member_index }
                        if super::resolve::kotlin_member_hidden(ctx, *base, owner, member_index))
            })
            .collect();
        if members.iter().any(fits) {
            return CallCandidates::Functions(members);
        }
        let extensions =
            extension_callback_candidates(ctx, expr_id, receiver, name, args, known_arg_tys);
        if extensions.iter().any(fits) {
            return CallCandidates::Extensions(extensions);
        }
    }
    let rejected = mapped(constructors.rejected);
    if rejected.iter().any(fits) || available.is_empty() {
        return CallCandidates::Functions(rejected);
    }
    CallCandidates::Functions(available)
}

/// Completes expected types for a superclass creation with the class type
/// arguments `written` in its base type reference. Unknown arguments leave
/// the corresponding parameter types open.
fn finish_constructor_signature<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: TypeId<'db>,
    written: &[Type<'db>],
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<super::kotlin_call::Targets<'db>> {
    let mut expected = expected_from_overloads(ctx, expr_id, args, known_arg_tys, candidates)?;
    let params: Vec<Option<Type<'db>>> = expected
        .types
        .iter()
        .map(|param| match param {
            Expected::Type(InferTy::Resolved(declared)) => Some(*declared),
            _ => None,
        })
        .collect();
    for (expected, declared) in expected.types.iter_mut().zip(&params) {
        let Some(declared) = *declared else {
            continue;
        };
        let ty = super::call::substitute_type_params(ctx, class, declared, written);
        let known = !ty.has_error(ctx.db)
            || declared.has_error(ctx.db)
            || matches!(ty.kind(ctx.db), TypeKind::Function { .. });
        *expected = match *declared.kind(ctx.db) {
            _ if known => Expected::Type(InferTy::Resolved(ty)),
            TypeKind::TypeParam { owner, index }
                if owner == class
                    && super::implicit_it::is_uninformed(
                        ctx,
                        class,
                        index,
                        params.iter().copied(),
                        args,
                    ) =>
            {
                Expected::Nothing
            }
            _ => Expected::Unknown,
        };
    }
    Some(expected)
}

/// The function type that the SAM constructor of the functional interface
/// `class` takes, `(Box) -> Int` for `Sizer { it.size() }`: its method's, at
/// the type arguments the call writes as `written`, else at those of the
/// interface type the call is expected to give. A type argument neither says
/// is unknown in the function type. `None` when no function converts to
/// `class`.
pub(super) fn sam_constructor_parameter<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    written: &[Type<'db>],
) -> Option<Type<'db>> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let declared = super::resolve::identity_class_type(ctx, class);
    let target = match ctx.current_expected() {
        Some(&InferTy::Resolved(expected))
            if written.is_empty()
                && matches!(expected.kind(ctx.db), TypeKind::Applied { base, args, .. }
                    if *base == class && !args.is_empty()) =>
        {
            expected
        }
        _ => super::call::substitute_type_params(ctx, class, declared, written),
    };
    let function = function_type(target, ctx)?;
    Some(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: function.receiver,
            params: function.params.into_boxed_slice(),
            ret: function.ret,
            suspend: function.suspend,
        },
        Nullability::NotNull,
    ))
}

/// The [`receiver_member_candidates`] that the body under inference can
/// access through `receiver`.
pub(super) fn reachable_members<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    members_by_access(ctx, expr_id, receiver, method_name, args).0
}

/// The [`receiver_member_candidates`] that the body under inference can
/// access through `receiver`, and those it can't. The latter give way to a
/// property, to an extension and to a declaration further out.
fn members_by_access<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> (Vec<Candidate<'db>>, Vec<Candidate<'db>>) {
    // A type parameter or an intersection has the members of several classes.
    let classes: Vec<TypeId<'db>> = super::receivers::member_classes(ctx, receiver)
        .into_iter()
        .filter_map(|class| match class.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .collect();
    receiver_member_candidates(ctx, expr_id, receiver, method_name, args)
        .into_iter()
        .partition(|member| {
            classes
                .iter()
                .any(|&class| super::resolve::reaches_candidate(ctx, class, member))
        })
}

/// All non-overridden own and inherited methods of `receiver` named
/// `method_name` whose parameters map to `args` (source and bytecode
/// metadata alike), in override-deduplicated declaration order.
pub(super) fn receiver_member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    let classes = super::receivers::member_classes(ctx, receiver);
    super::kotlin_call::members_of_classes(
        ctx,
        &classes,
        method_name,
        super::kotlin_call::is_super_call(ctx, expr_id),
    )
    .into_iter()
    .filter(|(class, member)| match member.candidate.name {
        ResolvedName::Member {
            owner,
            member_index,
        } if !matches!(class.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner) => ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|m| vlie_resolve::is_inherited(ctx.db, owner, &m)),
        _ => true,
    })
    .filter_map(|(_, member)| map_kotlin_candidate(ctx, expr_id, args, member.candidate))
    .filter(|c| c.takes_arity(args.len()))
    .collect()
}

/// Filters `candidates` to those potentially applicable to `args`, then
/// narrows by already-typed plain arguments when at least one candidate fits.
fn filter_signature_candidates<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    let potential: Vec<Candidate<'db>> = candidates
        .into_iter()
        .filter(|c| potentially_applicable(ctx, c, args))
        .collect();
    narrow_by_known_args(ctx, args, known_arg_tys, potential)
}

/// Keeps only candidates whose concrete non-generic parameters accept the
/// already-typed plain arguments in `known_arg_tys`, falling back to
/// `candidates` unchanged if none fit or no plain arguments are known yet.
fn narrow_by_known_args<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    if candidates.len() <= 1 || known_arg_tys.iter().all(Option::is_none) {
        return candidates;
    }
    let fitting: Vec<Candidate<'db>> = candidates
        .iter()
        .filter(|c| candidate_fits_known_args(ctx, c, args, known_arg_tys))
        .cloned()
        .collect();
    if fitting.is_empty() {
        candidates
    } else {
        fitting
    }
}

/// Whether `candidate`'s projected concrete parameter types accept every
/// already-typed plain argument in `known_arg_tys`.
pub(super) fn candidate_fits_known_args<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    let params = align_expected_to_args(
        ctx,
        args,
        expected_per_argument(ctx, candidate, args, known_arg_tys),
    );
    let mut checker = crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view);
    params
        .iter()
        .zip(known_arg_tys.iter())
        .zip(args.iter())
        .all(|((param, known), &arg)| {
            let (Some(param), Some(known)) = (*param, *known) else {
                return true;
            };
            if param.has_error(ctx.db) || known.has_error(ctx.db) {
                return true;
            }
            // Even before solving its type arguments, a generic parameter can
            // have a fixed class or function shape. A value of Sequence cannot
            // supply the function-valued seed of generateSequence, regardless
            // of T. Reject that ordinary overload before it outranks the
            // low-priority overload accepting a seed value.
            let param = if param.has_type_param(ctx.db) {
                if super::flow::is_java(ctx)
                    || !matches!(
                        param.kind(ctx.db),
                        TypeKind::Applied { .. } | TypeKind::Function { .. }
                    )
                    || !crate::supertypes::comparison_hierarchy_resolved(ctx.db, ctx.view, known)
                {
                    return true;
                }
                let erased = super::overload::erasure(ctx, param);
                if !matches!(erased.kind(ctx.db), TypeKind::Applied { .. }) {
                    return true;
                }
                erased
            } else {
                param
            };
            let actual = match super::integer_literal::given_type(ctx, arg) {
                InferTy::Resolved(constant)
                    if matches!(constant.kind(ctx.db), TypeKind::IntegerLiteral(_)) =>
                {
                    constant
                }
                _ => known,
            };
            let actual = if !super::flow::is_java(ctx)
                && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
                && crate::kotlin_view::array_element(ctx.db, ctx.view, param).is_none()
                && let Some(element) = crate::kotlin_view::array_element(ctx.db, ctx.view, actual)
            {
                element
            } else {
                actual
            };
            checker.is_assignable(actual, param)
        })
}

/// Projects `candidate`'s parameters into the order of `args` for a Kotlin
/// call, returning `None` when Kotlin argument mapping rejects `args`.
pub(super) fn map_kotlin_candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    mut candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    if !super::flow::is_java(ctx)
        && !super::kotlin_call::apply_expected_argument_mapping(ctx, &mut candidate, expr_id, args)
    {
        return None;
    }
    Some(candidate)
}

fn expected_from_overloads<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<super::kotlin_call::Targets<'db>> {
    let functional = |a: &ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[*a],
            Expr::Lambda { .. } | Expr::MethodRef { .. }
        )
    };
    // Only the function type's *parameter* types matter: they become the
    // lambda's. Its return position is the lambda body's to decide — a
    // callee type parameter there (`<T> walk(Function<Stream<F>, T>)`) is
    // expected to be unknown at this point. A Kotlin function type gives a
    // lambda its receiver and its parameters, a functional interface its
    // method's parameters.
    let lambda_params = |a: ExprId<'db>, p: Type<'db>| -> Option<Vec<Type<'db>>> {
        if matches!(ctx.bwsm.body.exprs[a], Expr::MethodRef { .. }) {
            let (receiver, params) = super::callable_ref::expected_callable_inputs(
                ctx,
                &Expected::Type(InferTy::Resolved(p)),
            )?;
            return Some(receiver.into_iter().chain(params).collect());
        }
        match extract_function_type(&InferTy::Resolved(p), ctx) {
            Some((receiver, params, _, _)) => Some(receiver.into_iter().chain(params).collect()),
            None => function_type(p, ctx)
                .map(|sam| sam.receiver.into_iter().chain(sam.params).collect()),
        }
    };
    let usable = |a: ExprId<'db>, param: Option<&Expected<'db>>| {
        let Some(Expected::Type(InferTy::Resolved(p))) = param else {
            return false;
        };
        if matches!(ctx.bwsm.body.exprs[a], Expr::MethodRef { .. }) {
            return lambda_params(a, *p)
                .is_some_and(|params| !params.iter().any(|lp| lp.has_error(ctx.db)));
        }
        let (recv, params) = match extract_function_type(&InferTy::Resolved(*p), ctx) {
            Some((receiver, params, _, _)) => (receiver, params),
            None => match function_type(*p, ctx) {
                Some(sam) => (sam.receiver, sam.params),
                None => return false,
            },
        };
        if recv.is_some_and(|r| r.has_error(ctx.db)) {
            return false;
        }
        let context_count = anonymous_context_params(ctx, a).len();
        match &ctx.bwsm.body.exprs[a] {
            Expr::Lambda {
                param_types,
                params: written,
                ..
            } if !written.is_empty() || context_count > 0 => {
                params.iter().enumerate().all(|(idx, lp)| {
                    idx < context_count
                        || param_types
                            .get(idx.saturating_sub(context_count))
                            .is_some_and(|w| w.as_ref().is_some_and(|t| !t.is_var()))
                        || !lp.has_error(ctx.db)
                })
            }
            _ => !params.iter().any(|lp| lp.has_error(ctx.db)),
        }
    };
    let usable_for_lambdas = |params: &[Expected<'db>]| {
        args.iter()
            .enumerate()
            .all(|(i, a)| !functional(a) || usable(*a, params.get(i)))
    };
    // A parameter that makes no function of a lambda, `Any` or an uninformed
    // `T`, says of the one function the call can mean that `{ it }` has no
    // parameter there.
    let gives_no_target = |a: ExprId<'db>, param: Option<&Expected<'db>>| {
        super::implicit_it::takes_implicit_param(ctx, a)
            && match param {
                Some(Expected::Nothing) => true,
                Some(Expected::Type(InferTy::Resolved(p))) => {
                    super::implicit_it::is_no_target(ctx, *p)
                }
                _ => false,
            }
    };
    let settled = |params: &[Expected<'db>]| {
        args.iter().enumerate().all(|(i, a)| {
            !functional(a) || usable(*a, params.get(i)) || gives_no_target(*a, params.get(i))
        })
    };
    type InputShape<'a> = (Option<Type<'a>>, Vec<Type<'a>>, bool);
    type InputViewSummary<'a> = (
        ExprId<'a>,
        Vec<(InferVarId, Type<'a>)>,
        Option<InputShape<'a>>,
    );
    struct TargetSummary<'a> {
        shapes: Vec<Option<InputShape<'a>>>,
        input_fixations: Vec<(ExprId<'a>, InferVarId, Type<'a>)>,
        input_views: Vec<InputViewSummary<'a>>,
    }
    let summarize = |targets: &super::kotlin_call::Targets<'db>| TargetSummary {
        shapes: targets
            .types
            .iter()
            .map(|ty| callback_input_shape(ctx, ty))
            .collect(),
        input_fixations: targets.input_fixations.clone(),
        input_views: targets
            .input_views
            .iter()
            .map(|view| {
                (
                    view.arg,
                    view.representatives.clone(),
                    callback_input_shape(ctx, &view.target),
                )
            })
            .collect(),
    };
    let mut cached_targets: Vec<Option<super::kotlin_call::Targets<'db>>> =
        (0..candidates.len()).map(|_| None).collect();
    let mut summaries: Vec<Option<TargetSummary<'db>>> =
        (0..candidates.len()).map(|_| None).collect();
    let mut eligible_cache: Vec<Option<bool>> = vec![None; candidates.len()];
    let mut fallback = None;
    let mut targetless = !candidates.is_empty();
    let all_generic = candidates.iter().all(|candidate| candidate.is_generic());
    for (candidate_idx, candidate) in candidates.iter().enumerate() {
        let mut targets = cached_targets[candidate_idx].take().unwrap_or_else(|| {
            super::kotlin_call::KotlinCandidate::completion_targets(
                ctx,
                candidate,
                expr_id,
                args,
                known_arg_tys,
            )
        });
        if candidates.len() > 1 && summaries[candidate_idx].is_none() {
            summaries[candidate_idx] = Some(summarize(&targets));
        }
        targets.can_suspend &= all_generic;
        if !targets.input_fixations.is_empty() || !targets.input_views.is_empty() {
            let is_eligible = *eligible_cache[candidate_idx].get_or_insert_with(|| {
                candidate.accessible
                    && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
            });
            if !is_eligible {
                targets.input_fixations.clear();
                targets.input_views.clear();
            } else {
                // Eager lambda resolution can commit an input fixation before
                // overload selection when every applicable candidate agrees
                // on the input shape and the same enclosing variable.
                for (other_idx, other) in candidates.iter().enumerate() {
                    if other_idx == candidate_idx {
                        continue;
                    }
                    let other_eligible = *eligible_cache[other_idx].get_or_insert_with(|| {
                        other.accessible
                            && candidate_fits_known_args(ctx, other, args, known_arg_tys)
                    });
                    if !other_eligible {
                        continue;
                    }
                    if summaries[other_idx].is_none() {
                        let other_targets = super::kotlin_call::KotlinCandidate::completion_targets(
                            ctx,
                            other,
                            expr_id,
                            args,
                            known_arg_tys,
                        );
                        summaries[other_idx] = Some(summarize(&other_targets));
                        if other_idx > candidate_idx {
                            cached_targets[other_idx] = Some(other_targets);
                        }
                    }
                    let Some(other_summary) = summaries[other_idx].as_ref() else {
                        continue;
                    };
                    let my_shapes = summaries[candidate_idx]
                        .as_ref()
                        .map(|summary| summary.shapes.as_slice());
                    let agrees = |arg| {
                        let index = args.iter().position(|&a| a == arg)?;
                        let shape = my_shapes?.get(index)?.as_ref()?;
                        (other_summary.shapes.get(index)?.as_ref()? == shape).then_some(())
                    };
                    targets.input_fixations.retain(|fixation| {
                        agrees(fixation.0).is_some()
                            && other_summary.input_fixations.contains(fixation)
                    });
                    targets.input_views.retain(|view| {
                        let view_shape = callback_input_shape(ctx, &view.target);
                        agrees(view.arg).is_some()
                            && other_summary.input_views.iter().any(|(arg, reps, shape)| {
                                *arg == view.arg
                                    && *reps == view.representatives
                                    && *shape == view_shape
                            })
                    });
                }
            }
        }
        let params = &targets.types;
        targetless &= (0..)
            .zip(args)
            .all(|(i, a)| !functional(a) || gives_no_target(*a, params.get(i)));
        if usable_for_lambdas(params) {
            return Some(targets);
        }
        // A declaration that names an unresolved type is where the error is,
        // so the one function the call can mean still types its lambdas.
        if candidates.len() == 1
            && (candidate.params.iter().any(|p| p.has_error(ctx.db)) || settled(params))
        {
            return Some(targets);
        }
        fallback.get_or_insert(targets);
    }
    if !args.iter().any(functional)
        || (candidates.len() == 1 && args.iter().filter(|a| functional(a)).count() > 1)
        || (ctx.call_arguments.contains(&expr_id)
            && fallback.as_ref().is_some_and(|target| target.can_suspend))
    {
        return fallback;
    }
    // Whichever function `listOf({ it })` calls, the lambda has no target.
    targetless.then(|| {
        super::kotlin_call::Targets::recovery(
            ctx,
            args,
            args.iter()
                .map(|a| match functional(a) {
                    true => Expected::Nothing,
                    false => Expected::Unknown,
                })
                .collect(),
        )
    })
}

/// The expected type at each argument of a call to `candidate`: its
/// parameter types (already mapped into call-site order for Kotlin calls),
/// with a generic method's own type parameters solved from what the call
/// already says (`generic_param_types`).
fn candidate_expected_types<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Expected<'db>> {
    candidate_target_instantiation(ctx, expr_id, candidate, args, known_arg_tys).types
}

/// The argument targets and the body variables that become fixed when the
/// corresponding callback's input types are committed.
pub(in crate::walk) struct TargetInstantiation<'db> {
    pub(in crate::walk) types: Vec<Expected<'db>>,
    pub(in crate::walk) input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    pub(in crate::walk) input_views: Vec<CallbackInputView<'db>>,
}

/// The selected callback's original input variable and the proper type
/// available for its member lookup before the enclosing variable is fixed.
pub(in crate::walk) struct CallbackInputView<'db> {
    pub(in crate::walk) arg: ExprId<'db>,
    pub(in crate::walk) target: Expected<'db>,
    pub(in crate::walk) representatives: Vec<(InferVarId, Type<'db>)>,
}

pub(in crate::walk) fn candidate_target_instantiation<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> TargetInstantiation<'db> {
    match &candidate.type_params {
        Some(own) => generic_param_types(ctx, expr_id, candidate, own, args, known_arg_tys),
        None => TargetInstantiation {
            types: expected_per_argument(ctx, candidate, args, known_arg_tys)
                .into_iter()
                .map(|p| Expected::of_argument(p.map(InferTy::Resolved)))
                .collect(),
            input_fixations: Vec::new(),
            input_views: Vec::new(),
        },
    }
}

/// The parameter type each argument of a call to `candidate` meets, a Java
/// variable-arity parameter expanded to the arguments
/// ([`expand_vararg_params`]) and a Kotlin `vararg`, typed by its element,
/// repeated for each argument it takes.
fn expected_per_argument<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Option<Type<'db>>> {
    if candidate.varargs
        && !super::flow::is_java(ctx)
        && let Some((&vararg, fixed)) = candidate.params.split_last()
    {
        // A library's parameter is the array of its elements, which only a
        // spread meets.
        let element = |arg: ExprId<'db>| match vararg.kind(ctx.db) {
            TypeKind::Array(element) if !matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_)) => {
                *element
            }
            _ => vararg,
        };
        let passed = args.iter().skip(fixed.len()).map(|&arg| element(arg));
        return fixed.iter().copied().chain(passed).map(Some).collect();
    }
    let array_tail = candidate
        .params
        .last()
        .is_some_and(|t| matches!(t.kind(ctx.db), TypeKind::Array(_)));
    let last_takes_element = args
        .last()
        .and_then(|a| vararg_slot_takes_element(ctx, *a, known_arg_tys.last().copied().flatten()));
    expand_vararg_params(
        ctx.db,
        candidate.params.clone(),
        candidate.varargs && array_tail,
        args.len(),
        last_takes_element,
    )
}

/// Whether `candidate` is potentially applicable to `args` as far as their
/// functional arguments say (JLS 15.12.2.1): no primitive parameter takes a
/// lambda or method reference, nor an array one before a variable-arity
/// position, where the argument may be the array's element, nor an interface
/// the body's language converts neither to, and each
/// lambda's arity is that of the function type its parameter gives it. Read
/// from the argument's syntactic shape alone, because a functional argument
/// isn't pertinent to applicability. A parameter whose function type can't
/// be read decides nothing. vavr's `run(executor, complete -> ..)` beside
/// `run(Executor, CheckedRunnable)` so leaves `run(Executor, Task)` the
/// lambda's one target.
pub(super) fn potentially_applicable<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
) -> bool {
    let params = &candidate.params;
    let last = params.len().checked_sub(1);
    args.iter().enumerate().all(|(i, a)| {
        let lambda = match &ctx.bwsm.body.exprs[*a] {
            Expr::Lambda { params, .. } => Some(params.len()),
            Expr::MethodRef { .. } => None,
            _ => return true,
        };
        // A last lambda is the last parameter's argument, whatever
        // parameters with default values the call leaves out before it.
        let slot = if lambda.is_some() && i + 1 == args.len() && i < params.len() {
            last
        } else {
            Some(i)
        };
        // A lambda is never the varargs array itself, so past the fixed
        // parameters its target is the array's element type.
        let param = match slot.and_then(|slot| params.get(slot)) {
            Some(p) if !(candidate.varargs && slot == last) => *p,
            _ if candidate.varargs => {
                match last.and_then(|l| params.get(l)).map(|p| p.kind(ctx.db)) {
                    Some(TypeKind::Array(element)) => *element,
                    _ => return true,
                }
            }
            _ => return true,
        };
        if crate::kotlin_view::primitive_of(ctx.db, param).is_some()
            || crate::kotlin_view::array_element(ctx.db, ctx.view, param).is_some()
            // `value(p: Handler)`, for an interface declared without `fun`,
            // leaves `value { v -> .. }` to a `value(p: (String) -> Int)`
            // beside it, whose parameter then types `v`. Reflective callable
            // interfaces (`KFunctionN`, `KPropertyN`, `KCallable`) still accept
            // callable references.
            || if lambda.is_some() {
                super::functional::takes_no_lambda(param, ctx)
            } else {
                super::functional::takes_no_callable_ref(param, ctx)
            }
            // A concrete class other than `Any`/`Object` (such as `String` in
            // `Thread(String)` beside `Thread(Runnable)`) never takes a lambda
            // or callable reference.
            || super::functional::is_non_object_class(param, ctx)
        {
            return false;
        }
        lambda
            .is_none_or(|count| literal_meets_function_type(ctx, *a, count, param).unwrap_or(true))
    })
}

/// Whether the Kotlin function literal `literal`, which declares `count`
/// parameters, can be a value of the function type or functional interface
/// `param`: a lambda without a parameter list takes one as `it`, which one
/// with an empty list, `{ -> 1 }`, doesn't, and a lambda that declares the
/// receiver of an extension function type first takes it so.
/// `None` when `param` isn't known to be either.
pub(super) fn literal_meets_function_type<'db>(
    ctx: &InferenceContext<'db>,
    literal: ExprId<'db>,
    count: usize,
    param: Type<'db>,
) -> Option<bool> {
    let count = count + anonymous_context_params(ctx, literal).len();
    let (receiver, taken) = match param.kind(ctx.db) {
        TypeKind::Function {
            receiver, params, ..
        } => (receiver.is_some(), params.len()),
        _ => {
            let sam = function_type(param, ctx)?;
            (sam.receiver.is_some(), sam.params.len())
        }
    };
    let implicit_param = taken == 1 && super::implicit_it::takes_implicit_param(ctx, literal);
    let is_anonymous_fun = matches!(
        ctx.bwsm.body.exprs[literal],
        Expr::Lambda {
            signature: Some(_),
            ..
        }
    );
    Some(count == taken || implicit_param || (receiver && is_anonymous_fun && count == taken + 1))
}

/// Inventory row 28 (§15.12.2.1–2): the argument positions at which the
/// candidates a Kotlin call could invoke — collected and argument-mapped by
/// [`call_candidates`] — expect different projected parameter types. A Java
/// call pushes no candidate's parameter to an argument at all (ADR-0707).
///
/// An argument there has no target until overload resolution has picked a
/// method, which needs the argument's own type first. Pushing the first
/// candidate's parameter type anyway typed a lambda, or a nested generic call,
/// against a method the call may not invoke, and that typing then decided the
/// overload.
///
/// Only potentially applicable candidates (narrowed by already-typed plain
/// arguments in `known_arg_tys` when at least one fits) take part
/// (JLS 15.12.2.1): one whose parameter at a lambda or method reference
/// argument is a primitive, an array before a variable-arity position, or a
/// non-`fun` Kotlin interface takes no such argument. When the filter would
/// leave none, which a classpath gap can cause, every mapped candidate takes
/// part using its projected parameter list.
pub(super) fn positions_candidates_disagree_on<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<bool> {
    let arg_count = args.len();
    let active = match call_candidates(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys)
    {
        CallCandidates::SamConstructor(_) => return vec![false; arg_count],
        CallCandidates::Extensions(candidates) => {
            narrow_by_known_args(ctx, args, known_arg_tys, candidates)
        }
        CallCandidates::Functions(candidates) | CallCandidates::Inaccessible(candidates) => {
            let potential: Vec<Candidate<'db>> = candidates
                .iter()
                .filter(|candidate| potentially_applicable(ctx, candidate, args))
                .cloned()
                .collect();
            if potential.is_empty() {
                candidates
            } else {
                narrow_by_known_args(ctx, args, known_arg_tys, potential)
            }
        }
    };
    let active = narrow_by_selection(ctx, expr_id, args, known_arg_tys, active);
    projected_disagreements(ctx, args, known_arg_tys, &active)
}

/// The one candidate Kotlin overload resolution picks, when the `candidates`
/// expect different types of a lambda and it can pick before the lambda is
/// typed; otherwise all of them. kotlinc selects first and analyzes the
/// lambda against the winner: in `take({ x -> .. })`, a function type
/// parameter wins over a `vararg` of a `fun interface`. Every other argument
/// has to be typed, since an untyped one fits each candidate.
fn narrow_by_selection<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    let is_lambda = |arg: ExprId<'db>| matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. });
    if super::flow::is_java(ctx)
        || candidates.len() <= 1
        || !args.iter().any(|&arg| is_lambda(arg))
        || args
            .iter()
            .zip(known_arg_tys)
            .any(|(&arg, known)| known.is_none() && !is_lambda(arg))
    {
        return candidates;
    }
    let disagreements = projected_disagreements(ctx, args, known_arg_tys, &candidates);
    if !args
        .iter()
        .zip(disagreements)
        .any(|(&arg, disagrees)| disagrees && is_lambda(arg))
    {
        return candidates;
    }
    let witnesses = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call { type_args, .. } => {
            super::overload::explicit_type_arg_types(ctx, type_args, ctx.expr_position(expr_id))
        }
        _ => Vec::new(),
    };
    let arg_tys: Vec<_> = known_arg_tys
        .iter()
        .map(|known| InferTy::Resolved(known.unwrap_or_else(|| Type::new_error(ctx.db))))
        .collect();
    let selection = super::kotlin_call::KotlinSelection::of_candidates(
        ctx,
        candidates.clone(),
        expr_id,
        &arg_tys,
        args,
        &witnesses,
    );
    match selection.applicable_candidate() {
        Some(winner) if selection.is_unique(ctx) => candidates
            .into_iter()
            .filter(|candidate| candidate.name == winner.name)
            .collect(),
        _ => candidates,
    }
}

/// Per-argument disagreement flags across `candidates`, comparing their
/// projected argument-order parameter types at each supplied argument.
/// Kotlin overload resolution compares functional parameter types after
/// SAM conversion (Kotlin Language Specification, "Choosing the most
/// specific candidate"). A non-functional parameter such as `Any` may accept
/// a function value but supplies no input types to a lambda. It does not
/// veto the functional target of another candidate. Unresolved parameter
/// types and differing functional targets still take part in comparison.
fn projected_disagreements<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Vec<bool> {
    if candidates.len() <= 1 {
        return vec![false; args.len()];
    }
    let projected: Vec<(Option<TypeId<'db>>, Vec<Option<Type<'db>>>)> = candidates
        .iter()
        .map(|candidate| {
            let own_owner = candidate.type_params.as_ref().map(|own| own.owner);
            let params = align_expected_to_args(
                ctx,
                args,
                expected_per_argument(ctx, candidate, args, known_arg_tys),
            );
            (own_owner, params)
        })
        .collect();
    args.iter()
        .enumerate()
        .map(|(i, &arg)| {
            let parameters = projected
                .iter()
                .map(|(owner, params)| (*owner, params.get(i).copied().flatten()));
            let has_functional_target = !super::flow::is_java(ctx)
                && matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. })
                && parameters.clone().any(|(_, param)| {
                    param.is_some_and(|ty| {
                        matches!(ty.kind(ctx.db), TypeKind::Function { .. })
                            || extract_sam_signature(ty, ctx).is_some()
                    })
                });
            let mut comparable = parameters.filter(|(_, param)| {
                !has_functional_target
                    || !param.is_some_and(|ty| known_non_functional_target(ctx, ty))
            });
            let Some((first_owner, first)) = comparable.next() else {
                return false;
            };
            comparable.any(|(owner, other)| {
                !same_candidate_param(ctx.db, first, first_owner, other, owner)
            })
        })
        .collect()
}

/// A resolved descriptor that supplies no function type. Unknown types,
/// including a candidate's own type parameters, remain possible targets.
fn known_non_functional_target<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(
        super::functional::target_descriptor(ty, ctx),
        super::functional::Descriptor::NotFunctional(_)
    )
}

/// Whether two projected candidate parameter types agree for overload
/// expected-type suppression. Each candidate's own method type parameters
/// are matched by index rather than by declaration owner, and two function
/// types whose receiver and parameter types agree do not disagree solely
/// because each leaves its return type as one of its own type parameters.
fn same_candidate_param<'db>(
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

fn is_own_type_param<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    owner: Option<TypeId<'db>>,
) -> bool {
    matches!(
        ty.kind(db),
        TypeKind::TypeParam { owner: ty_owner, .. } if Some(*ty_owner) == owner
    )
}

fn unwrap_alias<'db>(db: &'db dyn vlie_salsa::Db, mut ty: Type<'db>) -> Type<'db> {
    let mut depth = 0u8;
    while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
        if depth >= 16 {
            break;
        }
        depth += 1;
        ty = if ty.nullability(db) == Nullability::Nullable {
            crate::context::nullable_type(db, *expansion)
        } else {
            *expansion
        };
    }
    ty
}

pub(super) fn same_candidate_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: Type<'db>,
    a_owner: Option<TypeId<'db>>,
    b: Type<'db>,
    b_owner: Option<TypeId<'db>>,
) -> bool {
    same_candidate_type_within(db, a, a_owner, b, b_owner, 0)
}

fn same_candidate_type_within<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: Type<'db>,
    a_owner: Option<TypeId<'db>>,
    b: Type<'db>,
    b_owner: Option<TypeId<'db>>,
    depth: u8,
) -> bool {
    const MAX_DEPTH: u8 = 32;
    let a = unwrap_alias(db, a);
    let b = unwrap_alias(db, b);
    if a == b {
        return true;
    }
    if depth >= MAX_DEPTH || a.nullability(db) != b.nullability(db) {
        return false;
    }
    let next = depth + 1;
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::TypeParam {
                owner: oa,
                index: ia,
            },
            TypeKind::TypeParam {
                owner: ob,
                index: ib,
            },
        ) => {
            if Some(*oa) == a_owner && Some(*ob) == b_owner {
                ia == ib
            } else {
                oa == ob && ia == ib
            }
        }
        (
            TypeKind::Applied {
                base: ba,
                args: aa,
                outer: oa,
            },
            TypeKind::Applied {
                base: bb,
                args: ab,
                outer: ob,
            },
        ) => {
            ba == bb
                && aa.len() == ab.len()
                && match (oa, ob) {
                    (Some(oa), Some(ob)) => {
                        same_candidate_type_within(db, *oa, a_owner, *ob, b_owner, next)
                    }
                    (None, None) => true,
                    _ => false,
                }
                && aa
                    .iter()
                    .zip(ab.iter())
                    .all(|(xa, xb)| same_candidate_type_arg(db, xa, a_owner, xb, b_owner, next))
        }
        (TypeKind::Array(ea), TypeKind::Array(eb)) => {
            same_candidate_type_within(db, *ea, a_owner, *eb, b_owner, next)
        }
        (TypeKind::Intersection(pa), TypeKind::Intersection(pb)) => {
            pa.len() == pb.len()
                && pa.iter().zip(pb.iter()).all(|(xa, xb)| {
                    same_candidate_type_within(db, *xa, a_owner, *xb, b_owner, next)
                })
        }
        (
            TypeKind::Function {
                receiver: ra,
                params: pa,
                ret: reta,
                suspend: sa,
            },
            TypeKind::Function {
                receiver: rb,
                params: pb,
                ret: retb,
                suspend: sb,
            },
        ) => {
            let ret_agrees = (is_own_type_param(db, unwrap_alias(db, *reta), a_owner)
                && is_own_type_param(db, unwrap_alias(db, *retb), b_owner))
                || same_candidate_type_within(db, *reta, a_owner, *retb, b_owner, next);
            sa == sb
                && pa.len() == pb.len()
                && match (ra, rb) {
                    (Some(ra), Some(rb)) => {
                        same_candidate_type_within(db, *ra, a_owner, *rb, b_owner, next)
                    }
                    (None, None) => true,
                    _ => false,
                }
                && pa.iter().zip(pb.iter()).all(|(xa, xb)| {
                    same_candidate_type_within(db, *xa, a_owner, *xb, b_owner, next)
                })
                && ret_agrees
        }
        _ => a.kind(db) == b.kind(db),
    }
}

fn same_candidate_type_arg<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: &TypeArg<'db>,
    a_owner: Option<TypeId<'db>>,
    b: &TypeArg<'db>,
    b_owner: Option<TypeId<'db>>,
    depth: u8,
) -> bool {
    match (a, b) {
        (TypeArg::Invariant(ta), TypeArg::Invariant(tb))
        | (TypeArg::Covariant(ta), TypeArg::Covariant(tb))
        | (TypeArg::Contravariant(ta), TypeArg::Contravariant(tb)) => {
            same_candidate_type_within(db, *ta, a_owner, *tb, b_owner, depth)
        }
        (TypeArg::Star, TypeArg::Star) => true,
        _ => false,
    }
}

/// The explicit type arguments of the call `expr_id` as the exact solutions
/// of a method with `count` type parameters (JLS 15.12.2.1): they are not
/// inferred, so neither the arguments nor the call's target decide them, and
/// each argument's target is its parameter type with them in place, as the
/// call's own typing takes them (`Matchers.<Field>failSafe(..)` hands its
/// argument `ElementMatcher<? super Field>`, whatever `filter(..)` around it
/// expects). Empty for a call with none and for a count that doesn't match,
/// which is an arity error reported elsewhere.
fn explicit_witnesses<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    count: usize,
) -> Vec<(u16, Type<'db>)> {
    let type_args = super::overload::explicit_type_args_at(ctx, expr_id);
    if type_args.len() != count {
        return Vec::new();
    }
    let callee_is_java = super::kotlin_call::candidate_is_java(ctx, &candidate.name);
    crate::java_nullability::adapt_explicit_java_type_args(ctx, callee_is_java, &type_args)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| {
            super::flow::is_java(ctx)
                || !super::overload::written_type_args(ctx, expr_id)
                    .get(*i)
                    .is_some_and(super::overload::inferred_type_witness)
        })
        .filter_map(|(i, ty)| u16::try_from(i).ok().map(|idx| (idx, ty)))
        .collect()
}

/// `declared` re-aligned to one entry per *argument*, expanding a trailing
/// vararg parameter into its own element type once per argument that lands in
/// it.
///
/// A vararg method has exactly one declared parameter for its trailing slot
/// (`T... elements`) however many individual arguments a call passes into it,
/// while every consumer of an expected-type list is positionally aligned with
/// the *arguments*. Without the expansion, every position past the first
/// silently gets no expected type at all — harmless for an argument that
/// carries its own type, fatal for a lambda, which has none without a target
/// and infers `Error` (AssertJ's `extracting(x -> …, x -> …)`, J06005 on the
/// whole chain after it).
///
/// With more arguments than parameters, each argument past the fixed ones
/// meets the element type. With as many, the last argument meets the array
/// when the invocation applies by fixed arity and the element when only by
/// variable arity (JLS 15.12.2.4), which `last_takes_element` says, `None`
/// when the argument's type doesn't decide yet: that slot is `None`, because
/// either formal pushed there would be a guess.
pub(super) fn expand_vararg_params<'db>(
    db: &'db dyn vlie_salsa::Db,
    declared: Vec<Type<'db>>,
    is_vararg: bool,
    arg_count: usize,
    last_takes_element: Option<bool>,
) -> Vec<Option<Type<'db>>> {
    let elem_ty = declared.last().and_then(|t| match t.kind(db) {
        TypeKind::Array(elem) => Some(*elem),
        _ => None,
    });
    if !is_vararg || arg_count < declared.len() {
        return declared.into_iter().map(Some).collect();
    }
    let fixed_arity = declared.len().saturating_sub(1);
    if arg_count == declared.len() {
        let mut slots: Vec<Option<Type<'db>>> = declared.iter().copied().map(Some).collect();
        if let Some(last) = slots.last_mut() {
            *last = match last_takes_element {
                Some(true) => elem_ty,
                Some(false) => *last,
                None => None,
            };
        }
        return slots;
    }
    (0..arg_count)
        .map(|i| {
            if i < fixed_arity {
                Some(declared[i])
            } else {
                Some(elem_ty.unwrap_or_else(|| Type::new_error(db)))
            }
        })
        .collect()
}

/// Whether the argument `arg` in a variable-arity method's last position,
/// with as many arguments as parameters, meets the element type (JLS
/// 15.12.2.4): an argument that can't be an array applies only by variable
/// arity, and an array creation, an array initializer or `null` applies by
/// fixed arity first. `None` while the argument's type, `known` once typed,
/// doesn't decide.
fn vararg_slot_takes_element<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    known: Option<Type<'db>>,
) -> Option<bool> {
    if let Some(t) = known {
        return match t.kind(ctx.db) {
            TypeKind::Error => None,
            TypeKind::Array(_) => Some(false),
            TypeKind::Never if t.nullability(ctx.db) == Nullability::Nullable => Some(false),
            _ => Some(true),
        };
    }
    match &ctx.bwsm.body.exprs[arg] {
        Expr::ArrayNew { .. } | Expr::ArrayInit { .. } => Some(false),
        Expr::Literal(vlie_hir::Literal {
            kind: vlie_hir::LiteralKind::Null,
        }) => Some(false),
        Expr::New { .. }
        | Expr::NewAnonymous { .. }
        | Expr::Lambda { .. }
        | Expr::MethodRef { .. }
        | Expr::Literal(_)
        | Expr::StringConcat(_) => Some(true),
        _ => None,
    }
}

fn align_expected_to_args<'db, T: Clone>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    per_param: Vec<T>,
) -> Vec<T> {
    if super::flow::is_java(ctx) || args.is_empty() || per_param.len() <= args.len() {
        return per_param;
    }
    let last_arg_is_lambda = matches!(
        ctx.bwsm.body.exprs[args[args.len() - 1]],
        Expr::Lambda { .. }
    );
    if !last_arg_is_lambda {
        return per_param;
    }
    let mut aligned: Vec<T> = per_param[..args.len() - 1].to_vec();
    aligned.push(per_param[per_param.len() - 1].clone());
    aligned
}

/// Per-argument expected types for a generic function/method's parameter
/// list, minting a real `TypeKind::InferVar` (`BuilderReceiver`) PCLA variable
/// for a builder-shaped lambda parameter's occurrence of the callee's own type
/// parameter — so the lambda body, scheduled right after this, sees the
/// postponed receiver as its expected type instead of the blind `Error`
/// placeholder every other unresolved type parameter still gets at this stage
/// (see this function's caller's doc comment for why full substitution is
/// otherwise deferred, #274).
///
/// Mints the *same* variable `resolve_generic_method` (`walk::call`) reads
/// back from later: `Pcla::variable` is stable for the owning body, call
/// expression and type-parameter index. Calls in private nested body
/// attribution occupy a separate expression namespace.
fn generic_param_types<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &super::candidate::Candidate<'db>,
    own: &super::candidate::OwnTypeParams<'db>,
    args: &[ExprId<'db>],
    // The already-inferred concrete type of each argument position that has
    // been evaluated so far — `None` for a not-yet-evaluated (or genuinely
    // unresolvable) position. Empty, or all-`None`, on the first scheduling
    // pass (no argument has been evaluated yet); populated with the plain
    // (non-callback) arguments' own resolved types on the second pass, once
    // `schedule_call` has evaluated them, so a type parameter bindable from a
    // plain argument reaches a *later* callback argument's own pushed
    // expected type instead of collapsing to `Error`/`InferVar` for lack of
    // any earlier binding source (design: "a type parameter solvable only
    // from a callback argument", Phase 1).
    known_arg_tys: &[Option<Type<'db>>],
) -> TargetInstantiation<'db> {
    crate::counters::record_generic_call_site();
    let tp_owner = own.owner;
    // The candidate's parameter types keep its own type parameters as
    // `TypeKind::TypeParam` placeholders, so builder-shaped occurrences can
    // be picked out structurally; the declaring class's are the receiver's
    // already.
    let placeholder_types = align_expected_to_args(
        ctx,
        args,
        expected_per_argument(ctx, candidate, args, known_arg_tys),
    );

    // Partially solve the candidate before attributing its next postponed
    // atom (SPC-0580). Previously attributed atoms and nested calls contribute
    // alongside ordinary arguments. An unresolved expected table variable
    // contributes no constraint.
    let mut joined = Vec::new();
    let mut pairs = Vec::new();
    for ((param, known), &arg) in placeholder_types.iter().zip(known_arg_tys).zip(args) {
        let (Some(param), Some(mut actual)) = (*param, *known) else {
            continue;
        };
        if !super::flow::is_java(ctx)
            && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
            && crate::kotlin_view::array_element(ctx.db, ctx.view, param).is_none()
            && let Some(element) = crate::kotlin_view::array_element(ctx.db, ctx.view, actual)
        {
            actual = element;
        }
        if !super::flow::is_java(ctx) {
            actual = super::callable_ref::reflected_type_for_target(ctx, arg, param, actual);
            if let Some(kind) = super::kotlin_call::joint_argument(ctx, arg, param) {
                joined.push(super::solve::Joined {
                    pair: pairs.len(),
                    kind,
                });
            }
        }
        pairs.push((param, actual));
    }
    if !super::flow::is_java(ctx) {
        pairs.extend(super::call::extension_constraint(ctx, candidate, expr_id));
    }
    let declared_bounds: Vec<Vec<Type<'db>>> = own.bounds.clone();

    // §18.5.2.1: the call's return type against its target, so a nested
    // generic call (`Stream.of(Tuple.of(1, 1), …)` assigned to a
    // `Seq<Tuple2<Object, Object>>`) hands its arguments the target's
    // parameterization rather than only what its own literals say.
    let return_type = candidate.result.probe();
    let return_target = super::delegate::return_constraint(ctx, expr_id, return_type)
        .or_else(|| match ctx.current_expected() {
            Some(InferTy::Resolved(expected)) => Some((return_type, *expected)),
            _ => None,
        })
        .map(|(result, expected)| (result, ctx.pcla.substitute_fixed(ctx.db, expected)));
    let exact = explicit_witnesses(ctx, expr_id, candidate, own.names.len());
    let all_explicit = exact.len() == own.names.len();
    let (pairs, joined, return_target) = if !all_explicit {
        (pairs, joined, return_target)
    } else {
        (Vec::new(), Vec::new(), None)
    };
    // Keep a builder type parameter open as `BuilderReceiver` while another
    // unattributed builder lambda for that parameter still remains, so calls
    // with several builder lambdas (`twoBuilders({ add(1) }, { add("x") })`)
    // collect lower bounds from all of them jointly instead of fixing on the
    // first lambda alone.
    let pending_builder_for = |param_index: u16| -> bool {
        let mut count = 0usize;
        let mut has_pending = false;
        for (pt, &a) in placeholder_types.iter().zip(args.iter()) {
            let Some(pt) = pt else {
                continue;
            };
            if matches!(ctx.bwsm.body.exprs[a], Expr::Lambda { .. })
                && super::call::builder_input_occurs(ctx, *pt, tp_owner, param_index)
            {
                count += 1;
                if ctx.in_progress.expr_tys.get(a).is_none() {
                    has_pending = true;
                }
            }
        }
        count > 1 && has_pending
    };
    let problem = super::solve::Problem {
        call: (!super::flow::is_java(ctx)).then_some(expr_id),
        owner: tp_owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: (0..own.names.len())
            .filter_map(|i| u16::try_from(i).ok())
            .filter(|&i| !pending_builder_for(i))
            .flat_map(|i| {
                let id = ctx.pcla.variable(expr_id, i);
                ctx.pcla.bounds(id).map(move |bound| (id, bound))
            })
            .chain(ctx.pcla.body_bounds(ctx, expr_id))
            .collect(),
        exact: exact.clone(),
        mode: crate::infer::CompletionMode::Kotlin(
            crate::infer::KotlinCompletionMode::UntilFirstLambda,
        ),
        exceptions: Default::default(),
    };
    let callback = |a: ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[a],
            Expr::Lambda { .. } | Expr::MethodRef { .. }
        )
    };
    let callbacks: Vec<Callback<'db>> = placeholder_types
        .iter()
        .zip(args.iter())
        .filter_map(|(pt, a)| callback_at(ctx, *a, (*pt)?))
        .collect();
    // Written type arguments are the instantiation, so nothing is left to find.
    let PartialInstantiation {
        types: resolved,
        input_fixations,
        input_aliases,
    } = if !all_explicit {
        partial_instantiation(ctx, &problem, candidate.result.probe(), &callbacks, &joined)
    } else {
        PartialInstantiation {
            types: exact.iter().map(|(_, ty)| Some(*ty)).collect(),
            input_fixations: Vec::new(),
            input_aliases: Vec::new(),
        }
    };

    // A variable nothing has informed yet is not resolved from its declared
    // bound here: the callback arguments still to be typed may inform it. It
    // is a PCLA `TypeKind::InferVar` (`BuilderReceiver`) variable when a
    // lambda argument declares it in its input position with a builder shape,
    // solved from the calls the body makes against that input, or a
    // callback's return position (`<K2, V2> map(BiFunction<…, Tuple2<K2, V2>> f)`,
    // solved from the body's return type or the referenced method's) — purely
    // structural, since the callback is not typed yet — and unknown
    // otherwise.
    let solved: Vec<Type<'db>> = (0..own.names.len())
        .map(|i| {
            if let Some(ty) = resolved.get(i).copied().flatten() {
                return ty;
            }
            let Ok(i) = u16::try_from(i) else {
                return Type::new_error(ctx.db);
            };
            let is_postponed = placeholder_types.iter().zip(args.iter()).any(|(pt, &a)| {
                let Some(pt) = pt else {
                    return false;
                };
                if !callback(a) {
                    return false;
                }
                super::call::builder_input_occurs(ctx, *pt, tp_owner, i)
                    || super::call::callback_return_type(ctx, *pt)
                        .is_some_and(|ret| ret.mentions_type_param(ctx.db, tp_owner, i))
            });
            if is_postponed {
                let id = ctx.pcla.variable(expr_id, i);
                Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    Nullability::NotNull,
                )
            } else {
                Type::new_error(ctx.db)
            }
        })
        .collect();

    let uninformed = |t: Type<'db>| match *t.kind(ctx.db) {
        TypeKind::TypeParam { owner, index } if owner == tp_owner => {
            let index_in = usize::from(index);
            resolved.get(index_in).is_some_and(Option::is_none)
                && own.bounds.get(index_in).is_none_or(|bounds| {
                    let mut bounds = bounds.iter();
                    bounds.all(|&bound| super::implicit_it::is_no_target(ctx, bound))
                })
                && super::implicit_it::is_uninformed(
                    ctx,
                    tp_owner,
                    index,
                    placeholder_types.iter().copied(),
                    args,
                )
        }
        _ => false,
    };
    let types = placeholder_types
        .iter()
        .enumerate()
        .map(|(argument_index, t)| match *t {
            None => Expected::Unknown,
            Some(t) if uninformed(t) => Expected::Nothing,
            Some(t) => {
                let target = Expected::Type(InferTy::Resolved(substitute_type_params(
                    ctx, tp_owner, t, &solved,
                )));
                // A bare variable shared by callable arguments may already
                // have a proper lower bound from an earlier reference, but
                // the later reference can still widen its result. Its
                // inferred receiver/value parameter shape can resolve an
                // overload without requiring that first reference's result.
                // Explicit witnesses, nontrivial upper bounds and invariant
                // compound constraints still supply a complete target.
                if args
                    .get(argument_index)
                    .is_some_and(|&arg| matches!(ctx.bwsm.body.exprs[arg], Expr::MethodRef { .. }))
                    && let TypeKind::TypeParam { owner, index } = *t.kind(ctx.db)
                    && owner == tp_owner
                    && !all_explicit
                    && !problem.exact.iter().any(|&(i, _)| i == index)
                    && problem
                        .declared_bounds
                        .get(usize::from(index))
                        .is_some_and(|bounds| {
                            bounds.iter().all(|&bound| {
                                bound.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
                                    || bound
                                        .is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
                            })
                        })
                    && problem
                        .return_target
                        .is_none_or(|(result, _)| !result.mentions_type_param(ctx.db, owner, index))
                    && problem.pairs.iter().any(|(formal, _)| *formal == t)
                    && problem.pairs.iter().all(|(formal, _)| {
                        *formal == t || !formal.mentions_type_param(ctx.db, owner, index)
                    })
                    && !problem.recorded.iter().any(|(id, bound)| {
                        *id == ctx.pcla.variable(expr_id, index)
                            && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    })
                    && let Some((receiver, params, suspend)) =
                        super::callable_ref::expected_callable_input_shape(ctx, &target)
                    && !receiver
                        .into_iter()
                        .chain(params.iter().copied())
                        .any(|param| type_is_unsolved(ctx, param))
                {
                    return Expected::CallbackInputs(std::sync::Arc::new(
                        crate::context::CallbackInputs {
                            receiver,
                            params: params.into_boxed_slice(),
                            suspend,
                        },
                    ));
                }
                target
            }
        })
        .collect();
    let input_views = placeholder_types
        .iter()
        .zip(args)
        .filter_map(|(param, &arg)| {
            let param = (*param)?;
            let aliases: Vec<_> = input_aliases
                .iter()
                .filter(|alias| alias.arg == arg)
                .collect();
            if aliases.is_empty() {
                return None;
            }
            let mut aliased = solved.clone();
            let mut representatives = Vec::new();
            for alias in aliases {
                let Some(slot) = aliased.get_mut(usize::from(alias.index)) else {
                    continue;
                };
                *slot = Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id: alias.variable,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    Nullability::NotNull,
                );
                representatives.push((alias.variable, alias.representative));
            }
            let target = Expected::Type(InferTy::Resolved(substitute_type_params(
                ctx, tp_owner, param, &aliased,
            )));
            Some(CallbackInputView {
                arg,
                target,
                representatives,
            })
        })
        .collect();
    TargetInstantiation {
        types,
        input_fixations,
        input_views,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CallbackInputAlias<'db> {
    arg: ExprId<'db>,
    index: u16,
    variable: InferVarId,
    representative: Type<'db>,
}

/// Solved candidate types and the callback input fixations they establish.
struct PartialInstantiation<'db> {
    types: Vec<Option<Type<'db>>>,
    input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    input_aliases: Vec<CallbackInputAlias<'db>>,
}

/// Partial completion of a Kotlin candidate: instantiate its type parameters
/// from the bounds accumulated so far (ordinary arguments, joined nested
/// calls, attributed atoms, and target) in K2's `UntilFirstLambda` completion
/// mode:
/// each variable's type, or `None` for one left to the callbacks, whose
/// parameter types identify the needed inputs. A Java call types no argument
/// against a candidate before selection and has no such phase (ADR-0707).
///
/// Variables with no proper call-site bound stay open, and a variable that is
/// exclusively a callback output bounded only by a non-function upper bound
/// stays open so the callback body can still narrow it.
fn partial_instantiation<'db>(
    ctx: &InferenceContext<'db>,
    problem: &super::solve::Problem<'db>,
    return_type: Type<'db>,
    callbacks: &[Callback<'db>],
    joined: &[super::solve::Joined<'db>],
) -> PartialInstantiation<'db> {
    let owner = problem.owner;
    let count = problem.declared_bounds.len();
    // Each callback's input and output variables: those its function type
    // takes as parameters, and those its result mentions.
    let vars_of = |t: Type<'db>| -> Vec<usize> {
        (0..count)
            .filter(|&i| t.mentions_type_param(ctx.db, owner, u16::try_from(i).unwrap_or(u16::MAX)))
            .collect()
    };
    let shapes: Vec<(Vec<usize>, Vec<usize>)> = callbacks
        .iter()
        .map(|c| {
            let inputs = if c.has_inputs {
                c.input_types(ctx).into_iter().flat_map(&vars_of).collect()
            } else {
                Vec::new()
            };
            let outputs = super::call::callback_return_type(ctx, c.param)
                .map(vars_of)
                .unwrap_or_default();
            (inputs, outputs)
        })
        .collect();
    let postponed_outputs: Vec<u16> = (0..count)
        .filter(|i| {
            let input = shapes.iter().any(|(inputs, _)| inputs.contains(i));
            let output = shapes.iter().any(|(_, outputs)| outputs.contains(i));
            output && !input
        })
        .filter_map(|i| u16::try_from(i).ok())
        .collect();
    let sol = super::solve::solve_until_first_lambda(
        ctx,
        problem,
        joined,
        return_type,
        &postponed_outputs,
    );
    let mut types = sol.types;
    let mut input_fixations = Vec::new();
    let mut input_aliases = Vec::new();
    // Elvis contextualizes its nullable left branch with `Unit?`. The
    // nested callable result can use this proper upper bound even while
    // its input variables remain open, without performing Unit coercion
    // or fixing the enclosing result to the nullable bound.
    if !sol.inconsistent
        && let Some((result, target)) = problem.return_target
        && target.nullability(ctx.db) == Nullability::Nullable
        && target.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinUnit)
        && let TypeKind::TypeParam {
            owner: result_owner,
            index,
        } = *result.kind(ctx.db)
        && result_owner == owner
        && postponed_outputs.contains(&index)
        && let Some(slot) = types.get_mut(usize::from(index))
        && slot.is_none_or(|ty| type_is_unsolved(ctx, ty))
    {
        *slot = Some(target);
    }
    if let Some(call) = problem.call
        && !sol.inconsistent
        && !sol.unsettled
    {
        // A callback that returns another lambda needs the shape of that
        // lambda's expected function type even if its enclosing variables
        // are not proper yet. Preserve these variables in the function
        // upper bound rather than substituting an unconstrained result.
        for &index in &postponed_outputs {
            if types.get(usize::from(index)).is_none_or(Option::is_some) {
                continue;
            }
            let root = ctx.pcla.variable(call, index);
            // A non-null Unit upper bound requires the lambda's Unit
            // coercion, even when the result type variable is still open.
            // Publish that target before walking the callback so nested
            // calls in value position also receive it.
            let unit = |ty: Type<'db>| {
                ty.nullability(ctx.db) == Nullability::NotNull
                    && crate::kotlin_view::is_unit(ctx.db, ctx.view, ty)
            };
            let literal_output = callbacks
                .iter()
                .zip(&shapes)
                .any(|(callback, (_, outputs))| {
                    outputs.contains(&usize::from(index))
                        && matches!(ctx.bwsm.body.exprs[callback.arg], Expr::Lambda { .. })
                });
            if problem
                .declared_bounds
                .get(usize::from(index))
                .is_some_and(|bounds| bounds.iter().copied().any(unit))
                || literal_output
                    && (problem.return_target.is_some_and(|(result, target)| {
                        unit(target)
                            && matches!(result.kind(ctx.db), TypeKind::TypeParam {
                        owner: result_owner, index: result_index,
                    } if *result_owner == owner && *result_index == index)
                    }) || sol.pcla_bounds.iter().any(|(id, bound)| {
                        *id == root
                            && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                            && unit(bound.ty)
                    }))
            {
                if let Some(slot) = types.get_mut(usize::from(index)) {
                    *slot = Some(ctx.unit_type());
                }
                continue;
            }
            let mut functions = sol.pcla_bounds.iter().filter_map(|(id, bound)| {
                (*id == root
                    && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    && matches!(bound.ty.kind(ctx.db), TypeKind::Function { .. })
                    && only_enclosing_variables(ctx, call, bound.ty))
                .then_some(bound.ty)
            });
            if let Some(function) = functions.next()
                && functions.all(|other| other == function)
                && let Some(slot) = types.get_mut(usize::from(index))
            {
                *slot = Some(function);
            }
        }
        // A bare callback input can depend on an already constrained body
        // variable through a shallow lower/equality relation. A nominal
        // input does not require fixing its own type arguments for lookup.
        let mut shallow_adj: Option<FxHashMap<InferVarId, Vec<InferVarId>>> = None;
        for callback in callbacks.iter().filter(|c| c.has_inputs) {
            if ctx.in_progress.expr_tys.get(callback.arg).is_some() {
                continue;
            }
            for input in callback.input_types(ctx) {
                let TypeKind::TypeParam {
                    owner: input_owner,
                    index,
                } = *input.kind(ctx.db)
                else {
                    continue;
                };
                if input_owner != owner {
                    continue;
                }
                let root = ctx.pcla.variable(call, index);
                if let Some(compound) = open_compound_input(ctx, call, &sol.pcla_bounds, root) {
                    if let Some(slot) = types.get_mut(usize::from(index)) {
                        *slot = Some(compound);
                    }
                    continue;
                }
                let adj = shallow_adj
                    .get_or_insert_with(|| build_shallow_input_adjacency(ctx.db, &sol.pcla_bounds));
                let dependencies = shallow_input_dependencies(adj, root);
                let enclosing: Vec<_> = dependencies
                    .iter()
                    .copied()
                    .filter(|&id| {
                        ctx.pcla.local_call(id).map_or_else(
                            || ctx.pcla.ancestor_variable(id),
                            |outer| outer != call && ctx.encloses(outer, call),
                        )
                    })
                    .collect();
                let Some(target) = types.get_mut(usize::from(index)) else {
                    continue;
                };
                if let Some(ty) = *target {
                    for &id in &enclosing {
                        if ctx.pcla.callback_input_type(ctx.db, id) == Some((ty, true))
                            && !input_fixations.contains(&(callback.arg, id, ty))
                        {
                            input_fixations.push((callback.arg, id, ty));
                        }
                    }
                    // If the sole enclosing lower dependency has only an
                    // upper-grounded representative, the input retains that
                    // variable. Other ordinary lower bounds can establish
                    // an independent input type and prevent this alias.
                    if let [id] = enclosing.as_slice()
                        && ctx.pcla.callback_input_type(ctx.db, *id) == Some((ty, false))
                        && !sol.pcla_bounds.iter().any(|(id, bound)| {
                            dependencies.contains(id)
                                && ctx.pcla.local_call(*id) == Some(call)
                                && matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
                                && !matches!(
                                    bound.ty.kind(ctx.db),
                                    TypeKind::InferVar {
                                        flavour: InferVarFlavour::BuilderReceiver,
                                        ..
                                    }
                                )
                        })
                    {
                        let alias = CallbackInputAlias {
                            arg: callback.arg,
                            index,
                            variable: *id,
                            representative: ty,
                        };
                        if !input_aliases.contains(&alias) {
                            input_aliases.push(alias);
                        }
                    }
                } else if let [id] = enclosing.as_slice() {
                    // The single open body variable is already the input's
                    // informative bound. Keep that value visible to the
                    // callback so forwarding it contributes ordinary bounds
                    // to the enclosing candidate, even without member scope.
                    *target = Some(Type::new(
                        ctx.db,
                        TypeKind::InferVar {
                            id: *id,
                            flavour: InferVarFlavour::BuilderReceiver,
                        },
                        Nullability::NotNull,
                    ));
                }
            }
        }
    }
    PartialInstantiation {
        types,
        input_fixations,
        input_aliases,
    }
}

/// A sole nominal lower or equal bound supplies a callback's member shape
/// even when its arguments belong to the enclosing builder. Fixing those
/// arguments independently would discard the constraints the callback body
/// still has to contribute (for example `Controller<T>.apply { yield(x) }`).
fn open_compound_input<'db>(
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
        || !super::call::type_contains_any_postponed(ctx, ty)
    {
        return None;
    }
    only_enclosing_variables(ctx, call, ty).then_some(ty)
}

/// Whether all open variables in a type belong to enclosing calls.
fn only_enclosing_variables<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    ty: Type<'db>,
) -> bool {
    let db = ctx.db;
    if !ty.has_infer_var(db) {
        return true;
    }
    if let Some(ew) = ty.warning_enhancement(db)
        && !only_enclosing_variables(ctx, call, ew.ty)
    {
        return false;
    }
    let check = |t: Type<'db>| only_enclosing_variables(ctx, call, t);
    match ty.kind(db) {
        TypeKind::InferVar { id, flavour } => {
            *flavour == InferVarFlavour::BuilderReceiver
                && ctx.pcla.local_call(*id).map_or_else(
                    || ctx.pcla.ancestor_variable(*id),
                    |owner| owner != call && ctx.encloses(owner, call),
                )
        }
        TypeKind::Applied { args, outer, .. } => {
            outer.is_none_or(check) && args.iter().filter_map(type_arg_inner).all(check)
        }
        TypeKind::Array(elem) => check(*elem),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => receiver.is_none_or(check) && params.iter().copied().all(check) && check(*ret),
        TypeKind::Intersection(parts) => parts.iter().copied().all(check),
        TypeKind::Captured {
            upper,
            lower,
            siblings,
            ..
        } => {
            check(*upper)
                && lower.is_none_or(check)
                && siblings
                    .iter()
                    .all(|s| check(s.upper) && s.lower.is_none_or(check))
        }
        TypeKind::Flexible { lower, upper } => check(*lower) && check(*upper),
        TypeKind::Alias { expansion, .. } => check(*expansion),
        TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. } => true,
    }
}

/// Index directed bare-variable lower/equal dependencies (and reverse upper
/// bounds) once per partial instantiation so reachability queries run in
/// `O(V + E)` rather than scanning `bounds` per visited node.
fn build_shallow_input_adjacency<'db>(
    db: &'db dyn vlie_salsa::Db,
    bounds: &[(InferVarId, Bound<'db>)],
) -> FxHashMap<InferVarId, Vec<InferVarId>> {
    let mut adj: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
    for &(target, bound) in bounds {
        let TypeKind::InferVar {
            id: other,
            flavour: InferVarFlavour::BuilderReceiver,
        } = *bound.ty.kind(db)
        else {
            continue;
        };
        if matches!(bound.kind, BoundKind::Lower | BoundKind::Equal) {
            adj.entry(target).or_default().push(other);
        }
        if matches!(bound.kind, BoundKind::Upper | BoundKind::Equal) {
            adj.entry(other).or_default().push(target);
        }
    }
    adj
}

/// Follow only bare-variable dependencies from the input's lower and equal
/// bounds. The reverse orientation of an upper bound carries the same edge.
fn shallow_input_dependencies(
    adj: &FxHashMap<InferVarId, Vec<InferVarId>>,
    root: InferVarId,
) -> Vec<InferVarId> {
    let mut queue = vec![root];
    let mut seen = FxHashSet::default();
    let mut dependencies = Vec::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        dependencies.push(id);
        if let Some(neighbors) = adj.get(&id) {
            queue.extend(neighbors.iter().copied());
        }
    }
    dependencies
}

/// A lambda or method reference argument of a call, by its parameter type
/// in the callee's placeholders, and whether its function type's parameters
/// are its input: an implicitly typed lambda's and an inexact method
/// reference's are, an explicitly typed lambda's and an exact reference's
/// aren't (JLS 15.12.2.2, 18.5.2.2).
#[derive(Clone, Copy)]
struct Callback<'db> {
    arg: ExprId<'db>,
    param: Type<'db>,
    has_inputs: bool,
}

impl<'db> Callback<'db> {
    fn input_types(self, ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
        match self.param.kind(ctx.db) {
            TypeKind::Function {
                receiver, params, ..
            } => receiver.iter().chain(params.iter()).copied().collect(),
            _ => function_type(self.param, ctx)
                .map(|sam| sam.receiver.into_iter().chain(sam.params).collect())
                .unwrap_or_default(),
        }
    }
}

/// The [`Callback`] the argument `arg` at parameter `param` is, if it is a
/// lambda or a method reference.
fn callback_at<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    param: Type<'db>,
) -> Option<Callback<'db>> {
    let has_inputs = match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda {
            params,
            param_types,
            ..
        } => {
            (!params.is_empty() && param_types.iter().any(Option::is_none))
                || super::implicit_it::takes_implicit_param(ctx, arg)
                || matches!(
                    param.kind(ctx.db),
                    TypeKind::Function {
                        receiver: Some(_),
                        ..
                    }
                )
        }
        Expr::MethodRef { .. } => !super::flow::is_java(ctx) || !method_ref_is_exact(ctx, arg),
        _ => return None,
    };
    Some(Callback {
        arg,
        param,
        has_inputs,
    })
}

// ── SAM conversion ────────────────────────────────────────────────────────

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
pub(super) fn refine_sam_return_type_arg<'db>(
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
    if super::flow::is_java(ctx)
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
            !super::resolve::rigid_type_param_owners(ctx).contains(owner)
        }
        _ => super::call::type_contains_any_postponed(ctx, sam_ret),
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
        TypeKind::Primitive(p) if super::flow::is_java(ctx) => {
            crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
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

/// Try to extract a SAM (Single Abstract Method) signature from a type.
///
/// Returns `Some((params, ret))` if the type is a functional interface
/// with exactly one abstract method. Returns `None` otherwise.
pub(super) use super::functional::function_type;

/// [`super::functional::function_type`]'s parameter and return types.
pub(crate) fn extract_sam_signature<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<(Vec<Type<'db>>, Type<'db>)> {
    function_type(ty, ctx).map(|f| (f.params, f.ret))
}

#[cfg(test)]
mod bytecode_member_result_tests {
    use super::bytecode_member_result;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;
    use vlie_types::{Type, TypeKind};

    #[test]
    fn a_bytecode_member_with_no_return_type_has_an_unknown_result() {
        let (db, _) = TestDb::single_java("class A {}");
        let ty = bytecode_member_result(db.db(), None, |_| Type::new_unit(db.db()));
        assert!(matches!(ty.kind(db.db()), TypeKind::Error), "{ty:?}");
    }

    #[test]
    fn a_bytecode_member_with_a_return_type_has_it_resolved() {
        let (db, _) = TestDb::single_java("class A {}");
        let ret = vlie_def::TypeRef::named([], vlie_def::Name::new("Object"));
        let ty = bytecode_member_result(db.db(), Some(ret), |_| Type::new_unit(db.db()));
        assert_eq!(ty, Type::new_unit(db.db()));
    }

    #[test]
    fn bound_varargs_method_ref_does_not_misclassify_as_unbound() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (sf, _) = db.add_java(
            "interface BiFunction<T, U, R> { R apply(T t, U u); }
             class A {
                 String f(String... xs) { return null; }
                 void m(A a) {
                     BiFunction<String, String, String> g = a::f;
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(1),
            1,
        );
        let bwsm = vlie_hir::function_body(db.db(), func);
        let mref = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, vlie_hir::Expr::MethodRef { .. }).then_some(id))
            .expect("method reference expression");
        let inferred = crate::body_inference_with_facts(db.db(), func);
        assert!(
            inferred.result.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inferred.result.diagnostics
        );
        let sig = inferred
            .facts
            .intrinsic_signatures
            .get(mref)
            .copied()
            .expect("intrinsic signature for bound varargs method reference");
        let TypeKind::Function { params, .. } = sig.kind(db.db()) else {
            panic!("expected Function signature, got {:?}", sig.kind(db.db()));
        };
        assert_eq!(
            params.len(),
            2,
            "bound varargs a::f targeting BiFunction<String, String, String> must take 2 params, got {:?}",
            params
        );
    }

    #[test]
    fn nested_java_lambdas_report_inner_invocation_deterministically() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            "interface Fn<T, R> { R apply(T t); }
             class A {}
             class Test {
                 static <T> void outer(Fn<A, T> f) {}
                 static <U> A inner(U seed, Fn<U, A> f) { return null; }
                 void m(boolean flag) {
                     outer(a -> inner(a, x -> { if (flag) return a; }));
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(2),
            2,
        );
        let bwsm = vlie_hir::function_body(db.db(), func);
        let sites = vlie_hir::body_sites(db.db(), func);
        let inner_call = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir::Expr::Call { method_name, .. } if method_name == "inner" => Some(id),
                _ => None,
            })
            .expect("inner call");
        let outer_call = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir::Expr::Call { method_name, .. } if method_name == "outer" => Some(id),
                _ => None,
            })
            .expect("outer call");
        let expected_at = *sites
            .java()
            .invocation_position_in_body(&inner_call)
            .expect("inner invocation position");
        let outer_at = *sites
            .java()
            .invocation_position_in_body(&outer_call)
            .expect("outer invocation position");
        assert_ne!(expected_at, outer_at);
        let result = crate::inference_cyclic(db.db(), func);
        let diag = result
            .diagnostics
            .iter()
            .find(|d| d.kind == vlie_common::DiagnosticKind::LambdaMissingReturnValue)
            .unwrap_or_else(|| {
                panic!(
                    "expected LambdaMissingReturnValue, got {:?}",
                    result.diagnostics
                )
            });
        assert_eq!(diag.reported_at(), expected_at);
    }

    #[test]
    fn method_ref_with_error_type_arg_does_not_leak_error_in_mismatch() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.util; public class List<E> { public int size() { return 0; } }");
        let (sf, _) = db.add_java(
            "interface Runnable { void run(); }
             class Test {
                 void m() {
                     Runnable r = java.util.List<Unknown>::size;
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(1),
            0,
        );
        let result = crate::inference_cyclic(db.db(), func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::MethodReferenceNotApplicable),
            "unexpected J08010 for error-typed qualifier: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn kotlin_case_b_suspend_fun_interface_sam_records_suspend_true() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Box
             fun interface SuspendAction {
                 suspend fun run(x: Box): Box
             }
             fun use(a: SuspendAction) {}
             fun test() {
                 use { x -> x }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(3),
            0,
        );
        let inferred = crate::body_inference_with_facts(db.db(), func);
        let sam = inferred
            .facts
            .coercions
            .iter()
            .find(|(_, c)| c.kind == crate::CoercionKind::SamConversion)
            .unwrap_or_else(|| {
                panic!(
                    "expected SamConversion coercion, got {:?}",
                    inferred.facts.coercions
                )
            });
        assert!(
            matches!(
                sam.1.from.kind(db.db()),
                TypeKind::Function { suspend: true, .. }
            ),
            "expected suspend: true in SAM source function type, got {:?}",
            sam.1.from.kind(db.db())
        );
    }

    #[test]
    fn deeply_nested_if_else_chain_in_collect_normal_exit_exprs_does_not_overflow() {
        let mut body = vlie_hir::Body::default();
        let depth = 10_000usize;
        let final_else = body.exprs.alloc(vlie_hir::Expr::Missing);
        let mut expected_ifs = Vec::with_capacity(depth);
        let mut expected_thens = Vec::with_capacity(depth);
        let mut cur = final_else;
        for _ in 0..depth {
            let cond = body.exprs.alloc(vlie_hir::Expr::Missing);
            let then_branch = body.exprs.alloc(vlie_hir::Expr::Missing);
            let if_expr = body.exprs.alloc(vlie_hir::Expr::If {
                condition: cond,
                then_branch,
                else_branch: Some(cur),
            });
            expected_ifs.push(if_expr);
            expected_thens.push(then_branch);
            cur = if_expr;
        }
        let mut out = Vec::new();
        super::collect_normal_exit_exprs(&body, cur, &mut out);
        assert_eq!(out.len(), depth * 2 + 1);
        for (idx, (&if_expr, &then_branch)) in expected_ifs
            .iter()
            .rev()
            .zip(expected_thens.iter().rev())
            .enumerate()
        {
            assert_eq!(out[idx * 2], if_expr);
            assert_eq!(out[idx * 2 + 1], then_branch);
        }
        assert_eq!(out[depth * 2], final_else);
    }
}
