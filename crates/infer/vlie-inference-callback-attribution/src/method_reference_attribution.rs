// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Method reference attribution.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_inference_overload_applicability::callable_reference_signatures::ReferencedMethodOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_hierarchy::type_resolve::{
    resolve_classfile_type_ref, resolve_type_ref_with_type_params_for_reader,
};

use vlie_inference_context::state::Candidate;
use vlie_inference_context::utils::substitute_type_params;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_context::state::Declaration;
use vlie_inference_context::state::ReferenceSite;
use vlie_inference_context::state::ReferencedMethod;
use vlie_inference_functional::reference_targets::member_signature;
use vlie_inference_functional::reference_targets::method_ref_declared_result;
use vlie_inference_functional::reference_targets::same_candidate_param;
use vlie_inference_functional::reference_targets::type_is_unsolved;
use vlie_inference_invocation_checks::functional_argument_checks::member_class_args;
use vlie_inference_invocation_checks::functional_argument_checks::method_ref_type_args;
use vlie_inference_invocation_checks::functional_argument_checks::sam_return_is_unsolved;
use vlie_inference_overload_applicability::callable_reference_signatures::method_ref_is_exact;
use vlie_inference_overload_applicability::callable_reference_signatures::method_ref_owner;
use vlie_inference_receiver_lookup::callback_signatures::Callback;
use vlie_inference_receiver_lookup::callback_signatures::MethodRefOwner;
use vlie_inference_receiver_lookup::callback_signatures::RefMember;
use vlie_inference_receiver_lookup::callback_signatures::align_expected_to_args;
use vlie_inference_receiver_lookup::callback_signatures::arity_admits;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_inference_receiver_lookup::callback_signatures::invoked_params;
use vlie_inference_receiver_lookup::callback_signatures::member_receiver;
use vlie_inference_receiver_lookup::callback_signatures::referenced_params;
use vlie_inference_type_attribution::functional_targets::expected_per_argument;
use vlie_inference_type_attribution::functional_targets::literal_meets_function_type;

/// Bind a Kotlin lambda's implicit `it` parameter and implicit receiver once,
/// in one place, before its body is walked. Both inline evaluation
/// (`schedule_lambda`) and Phase 2 deferred evaluation
/// (`infer_lambda_deferred`) enter through here so `Expr::This`,
/// `this@label`, bare property paths (`infer_path`), bare calls and deferred
/// lambdas read the same binding.
pub fn bind_lambda_implicit_scope<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
    receiver: Option<Type<'db>>,
    taken: Option<&[Type<'db>]>,
) -> Option<Type<'db>> {
    let implicit_param = crate::implicit_parameter_entry::enter(ctx, lambda, taken);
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
        let receiver = vlie_inference_context::context::LambdaReceiver { lambda, ty: recv };
        vlie_inference_context::pcla::bind_receiver(ctx, scope, receiver);
    }
    implicit_param
}

/// The [`Callback`] the argument `arg` at parameter `param` is, if it is a
/// lambda or a method reference.
pub fn callback_at<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    param: Type<'db>,
) -> Option<Callback<'db>> {
    let has_inputs =
        match &ctx.bwsm.body.exprs[arg] {
            Expr::Lambda {
                params,
                param_types,
                ..
            } => (!params.is_empty() && param_types.iter().any(Option::is_none))
                || vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param(
                    ctx, arg,
                )
                || matches!(
                    param.kind(ctx.db),
                    TypeKind::Function {
                        receiver: Some(_),
                        ..
                    }
                ),
            Expr::MethodRef { .. } => {
                !vlie_inference_context::utils::is_java(ctx) || !method_ref_is_exact(ctx, arg)
            }
            _ => return None,
        };
    Some(Callback {
        arg,
        param,
        has_inputs,
    })
}

/// The constructor's substituted declaration and its adaptation to the SAM.
struct ConstructorReferenceSignature<'db> {
    declared_params: Vec<Type<'db>>,
    adapted_params: Vec<Type<'db>>,
    result: Type<'db>,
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
    qualifier: Option<Type<'db>>,
) -> Option<ConstructorReferenceSignature<'db>> {
    let db = ctx.db;
    let class_params = vlie_hir_queries::class_type_params(db, ctx.view, tid);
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
        vlie_hir_queries::method_type_param_owner_in_view(db, ctx.view, tid, member_idx)
            .unwrap_or(tid);
    let no_names: &[(&str, u16)] = &[];
    let in_class = Some((no_names, tid));
    let (fim, refs, bounds, vararg) = match tid.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            let tree = ctx.declarations(sf);
            let cls = vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(db))?;
            let vlie_item_tree::MemberItem::Constructor(c) =
                cls.members.get(member_idx as usize)?
            else {
                return None;
            };
            if !c.type_params.is_empty() {
                return None;
            }
            (
                vlie_name_resolution::import_map::file_import_map(db, sf),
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
                    .is_some_and(|p| p.modifiers.contains(vlie_item_tree::Modifiers::VARARG)),
            )
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(tid);
            let member = decl.members(db).get(member_idx as usize)?.clone();
            if !matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Constructor { .. }
            ) || decl.member_declares_type_params(db, member_idx)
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
                member.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
            )
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let sf = db.lookup_file(file)?;
            let members = vlie_hir_queries::local_or_anon_members(db, tid)?;
            let vlie_item_tree::MemberItem::Constructor(c) = members.get(member_idx as usize)?
            else {
                return None;
            };
            if !c.type_params.is_empty() {
                return None;
            }
            (
                vlie_name_resolution::import_map::file_import_map(db, sf),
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
                    .is_some_and(|p| p.modifiers.contains(vlie_item_tree::Modifiers::VARARG)),
            )
        }
        _ => return None,
    };
    let outer = qualifier.and_then(|qualifier| match qualifier.kind(db) {
        TypeKind::Applied { base, outer, .. } if *base == tid => *outer,
        _ => None,
    });
    let resolve = |r: &TypeRef| {
        let ty = if vlie_hir_queries::is_local_or_anonymous(db, tid) {
            vlie_type_hierarchy::supertypes::resolve_body_class_member_type_with_params(
                db,
                ctx.view,
                &fim,
                tid,
                r,
                Some((&names, cls_owner)),
            )
        } else if matches!(tid.origin(db), DeclOrigin::Bytecode) {
            resolve_classfile_type_ref(db, ctx.view, r, &names, cls_owner, in_class)
        } else {
            resolve_type_ref_with_type_params_for_reader(
                db, &fim, r, &names, cls_owner, in_class, ctx.file,
            )
        };
        let ty = vlie_inference_context::context::canonicalize_type_in_view(db, ctx.view, ty);
        vlie_inference_context::context::substitute_enclosing(db, outer, ty)
    };
    let declared: Vec<Type<'db>> = refs.iter().map(resolve).collect();
    if declared.len() != sam_params.len() && !vararg {
        return None;
    }
    let pairs = vlie_inference_overload_applicability::call_constraints::argument_pairs(
        ctx, &declared, sam_params, vararg,
    );
    // A type argument the parameters don't inform is the enclosing call's to
    // infer from the class's target (JLS 15.13.1 infers it as for a diamond,
    // whose target this reference's result is), so it stays unknown here
    // rather than taking its declared bound.
    let qualifier_args = qualifier.and_then(|qualifier| match qualifier.kind(db) {
        TypeKind::Applied { base, args, .. } if *base == tid && args.len() == names.len() => Some(
            vlie_inference_context::context::type_args_as_types(db, tid, args),
        ),
        _ => None,
    });
    let solved: Vec<Type<'db>> = if let Some(args) = qualifier_args {
        args
    } else if names.is_empty() {
        Vec::new()
    } else {
        let sol = vlie_inference_overload_applicability::call_constraints::solve(
            ctx,
            &vlie_inference_overload_applicability::call_constraints::Problem {
                call: None,
                owner: cls_owner,
                declared_bounds: bounds
                    .iter()
                    .map(|bs| bs.iter().map(|b| {
                        if vlie_hir_queries::is_local_or_anonymous(db, tid) {
                            let ty = vlie_type_hierarchy::supertypes::resolve_body_class_type_with_params(
                                db, ctx.view, &fim, tid, b, Some((&names, cls_owner)),
                                vlie_type_hierarchy::supertypes::SignatureScope::Header,
                            );
                            vlie_inference_context::context::canonicalize_type_in_view(db, ctx.view, ty)
                        } else {
                            resolve(b)
                        }
                    }).collect())
                    .collect(),
                pairs,
                return_target: None,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: vlie_inference_constraints::CompletionMode::Full,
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
            outer,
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
                let mut checker = vlie_type_relations::SubtypeChecker::new(db, ctx.view);
                !checker.is_assignable(arg, subst(last))
            });
    let declared_params = declared.iter().map(|&ty| subst(ty)).collect();
    let adapted_params = if vararg && (declared.len() != sam_params.len() || vararg_takes_element) {
        sam_params.to_vec()
    } else {
        referenced_params(declared, sam_params, &solved, subst)
    };
    Some(ConstructorReferenceSignature {
        declared_params,
        adapted_params,
        result: ret,
    })
}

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
pub fn infer_method_ref_combine<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    type_ref: Option<&TypeRef>,
    method_name: &str,
) -> InferTy<'db> {
    if method_name == vlie_hir_queries::MISSING_NAME {
        return ctx.error_ty();
    }
    if !vlie_inference_context::utils::is_java(ctx) {
        return Walk::infer_kotlin_callable_ref(ctx, expr_id, receiver, type_ref, method_name);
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
        let ret = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
            ctx,
            array,
            ctx.expr_position(expr_id),
        );
        let int = ctx.value_type(vlie_type_model::PrimitiveType::Int);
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
        // An unresolved written constructor qualifier still has a type
        // attribution. Retain it when there is no reference site to select.
        if method_name == "new"
            && receiver.is_none()
            && let Some((qualifier, _)) =
                vlie_inference_invocation_checks::functional_argument_checks::method_ref_qualifier(
                    ctx, expr_id, resolved,
                )
        {
            ctx.in_progress.type_ref_resolutions.insert(
                vlie_hir_queries::TypeRefSource::ConstructorReference { expr: expr_id },
                qualifier,
            );
        }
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
            vlie_hir_queries::TypeRefSource::ConstructorReference { expr: expr_id },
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
                    constructor_ref_signature(ctx, owner_tid, member_idx, &sam_params, qualifier_ty)
                        .map(|signature| (signature.declared_params, ctx.unit_type()))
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
                                    && !vlie_type_hierarchy::supertypes::is_raw_class_type(
                                        ctx.db, ctx.view, *q,
                                    )) =>
                        {
                            true
                        }
                        TypeKind::Applied { .. } => {
                            !vlie_type_hierarchy::supertypes::is_raw_class_type(
                                ctx.db, ctx.view, *q,
                            ) && sam_params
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
                    constructor_ref_signature(ctx, owner_tid, member_idx, &sam_params, qualifier_ty)
                        .map(|signature| (signature.adapted_params, signature.result))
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
            vlie_inference_context::utils::record_java_default_constructor_signature(ctx, expr_id);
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
            && vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved(
                ctx, qualifier,
            )
            && site.any_accessible
            && !site.any_variable_arity()
        {
            let owner = ctx.type_printer().display_type(qualifier);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable,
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
            let class_count =
                vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner_tid).len();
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

/// A resolved descriptor that supplies no function type. Unknown types,
/// including a candidate's own type parameters, remain possible targets.
pub fn known_non_functional_target<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(
        vlie_inference_overload_applicability::functional_descriptors::target_descriptor(ty, ctx),
        vlie_inference_overload_applicability::functional_descriptors::Descriptor::NotFunctional(_)
    )
}

/// The name of the class or interface a Java method reference's qualifier
/// names or has as its type; `None` for an array type or an unknown one.
pub fn method_ref_owner_name<'db>(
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
pub fn potentially_applicable<'db>(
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
        if vlie_type_views::kotlin_view::primitive_of(ctx.db, param).is_some()
            || vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, param).is_some()
            // `value(p: Handler)`, for an interface declared without `fun`,
            // leaves `value { v -> .. }` to a `value(p: (String) -> Int)`
            // beside it, whose parameter then types `v`. Reflective callable
            // interfaces (`KFunctionN`, `KPropertyN`, `KCallable`) still accept
            // callable references.
            || if lambda.is_some() {
                vlie_inference_overload_applicability::functional_descriptors::takes_no_lambda(param, ctx)
            } else {
                vlie_inference_overload_applicability::functional_descriptors::takes_no_callable_ref(param, ctx)
            }
            // A concrete class other than `Any`/`Object` (such as `String` in
            // `Thread(String)` beside `Thread(Runnable)`) never takes a lambda
            // or callable reference.
            || vlie_inference_overload_applicability::functional_descriptors::is_non_object_class(param, ctx)
        {
            return false;
        }
        lambda
            .is_none_or(|count| literal_meets_function_type(ctx, *a, count, param).unwrap_or(true))
    })
}

/// Per-argument disagreement flags across `candidates`, comparing their
/// projected argument-order parameter types at each supplied argument.
/// Kotlin overload resolution compares functional parameter types after
/// SAM conversion (Kotlin Language Specification, "Choosing the most
/// specific candidate"). A non-functional parameter such as `Any` may accept
/// a function value but supplies no input types to a lambda. It does not
/// veto the functional target of another candidate. Unresolved parameter
/// types and differing functional targets still take part in comparison.
pub fn projected_disagreements<'db>(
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
            let has_functional_target = !vlie_inference_context::utils::is_java(ctx)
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
/// [`Candidate`]: vlie_inference_context::state::Candidate
pub fn referenced_method<'db>(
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
    let declared = vlie_inference_context::state::Candidate::of(
        ctx,
        &name,
        vlie_inference_context::state::Site::Declared,
    )?;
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
            vlie_inference_type_attribution::member_type_projection::top_level_fn_return_type(
                ctx, file_id, member_idx,
            )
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
    let signature = vlie_type_relations::member_parameters::declared_signature(
        ctx.db, ctx.view, owner_tid, member_idx,
    )?;
    if signature.constructor || signature.ret.is_none() && !signature.expression_body {
        return None;
    }
    let is_static = ctx
        .type_decl(owner_tid)
        .member(ctx.db, member_idx)
        .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC));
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
    if receiver.is_some_and(|recv| {
        vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type(ctx, owner_tid, recv)
    }) {
        let erase = |ty| vlie_inference_type_attribution::application_diagnostics::erasure(ctx, ty);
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
    let class_count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner_tid).len();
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
