// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructs and instantiates expected functional argument and lambda result types.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{Expr, ExprId};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::{
    Expected, InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_owner,
    resolve_type_ref_with_type_params,
};

use vlie_inference_context::state::{Candidate, CandidateResult};
use vlie_inference_receiver_lookup::call_site::type_arg_inner;
use vlie_inference_receiver_lookup::candidate_signatures::expression_body_result;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_receiver_lookup::callback_signatures::CallbackInputAlias;
use vlie_inference_receiver_lookup::callback_signatures::CallbackInputView;
use vlie_inference_receiver_lookup::callback_signatures::CandidateOverrideInfo;
use vlie_inference_receiver_lookup::callback_signatures::anonymous_context_params;
use vlie_inference_receiver_lookup::callback_signatures::bytecode_member_result;
use vlie_inference_receiver_lookup::callback_signatures::collect_reachable_return_values;
use vlie_inference_receiver_lookup::callback_signatures::constructor_ref_result;
use vlie_inference_receiver_lookup::callback_signatures::expand_vararg_params;
use vlie_inference_receiver_lookup::callback_signatures::is_function_n;
use vlie_inference_receiver_lookup::callback_signatures::is_own_type_param;
use vlie_inference_receiver_lookup::callback_signatures::return_frame;
use vlie_inference_receiver_lookup::callback_signatures::uses_contextual_function_result;
use vlie_inference_receiver_lookup::callback_signatures::vararg_slot_takes_element;

pub use vlie_inference_context::state::ExactMethod;

/// Solved candidate types and the callback input fixations they establish.
pub struct PartialInstantiation<'db> {
    pub types: Vec<Option<Type<'db>>>,
    pub input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    pub input_aliases: Vec<CallbackInputAlias<'db>>,
}

/// The argument targets and the body variables that become fixed when the
/// corresponding callback's input types are committed.
pub struct TargetInstantiation<'db> {
    pub types: Vec<Expected<'db>>,
    pub input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    pub input_views: Vec<CallbackInputView<'db>>,
}

/// The parameter type each argument of a call to `candidate` meets, a Java
/// variable-arity parameter expanded to the arguments
/// ([`expand_vararg_params`]) and a Kotlin `vararg`, typed by its element,
/// repeated for each argument it takes.
pub fn expected_per_argument<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Option<Type<'db>>> {
    if candidate.varargs
        && !vlie_inference_context::utils::is_java(ctx)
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

/// A callback whose body cannot return has the result of its completed
/// contextual function type. Its body continues to record `Nothing`, and
/// completion uses that bottom bound before publishing this descriptor.
pub fn finish_bottom_lambda_target<'db>(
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

/// What a Kotlin `return` expects of its value: the declared result of the
/// function under inference, or the one of the function literal it returns
/// from.
pub fn kotlin_return_target<'db>(
    ctx: &InferenceContext<'db>,
    ret_expr: ExprId<'db>,
) -> Expected<'db> {
    match return_frame(ctx, ret_expr) {
        Some(frame) => ctx.lambda_return_frames[frame].target.clone(),
        None => Expected::of_argument(ctx.return_targets.first().cloned().flatten()),
    }
}

/// The functional interface the Kotlin lambda `lambda`, with `arity` written
/// parameters, converts to, with its function type's result: the expected
/// type, when it is an interface Kotlin admits whose one abstract method
/// takes as many parameters, or one parameter for a lambda written without a
/// parameter list, which takes it as `it` (`{ it.isEmpty() }`, `{ true }`).
/// A Kotlin anonymous function retains its written function type when
/// converted at the argument or assignment boundary. `None` in Java,
/// whose lambda Case A types by its own rule, and for `FunctionN`
/// ([`is_function_n`]).
pub fn kotlin_sam_target<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    arity: usize,
) -> Option<(Type<'db>, Type<'db>)> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let &InferTy::Resolved(expected) = ctx.current_expected()? else {
        return None;
    };
    if is_function_n(ctx, expected) {
        return None;
    }
    let (receiver, params, ret, _) =
        vlie_inference_context::walk_query_hooks::sam_function_shape(expected, ctx)?;
    literal_meets_inputs(ctx, lambda, arity, receiver, &params).then_some((expected, ret))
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
/// non-null `Never` — the signal `vlie_inference_context::utils::is_never` reads to decide an `if`/`else`
/// arm diverges. A block with a tail expression has a value already and never
/// reaches here.
pub fn lambda_block_divergent_type<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<InferTy<'db>> {
    vlie_inference_receiver_lookup::overload_inputs::block_cannot_complete_normally(ctx, body)
        .then(|| InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)))
}

/// The result expressions of a Java lambda whose body is `body` (JLS
/// 15.27.2): an expression body itself, or the value of each `return` of a
/// value-compatible block body. `None` for a normally completing block, one
/// with a bare return, or a block with no return values.
pub fn lambda_result_expressions<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<Vec<ExprId<'db>>> {
    if !matches!(ctx.bwsm.body.exprs[body], Expr::Block { .. }) {
        return Some(vec![body]);
    }
    if !crate::application_diagnostics::lambda_body_compatibility(ctx, body).0 {
        return None;
    }
    let mut values = Vec::new();
    let mut saw_valueless_return = false;
    collect_reachable_return_values(ctx, body, &mut values, &mut saw_valueless_return);
    (!values.is_empty()).then_some(values)
}

/// Whether the Kotlin function literal `literal`, which declares `count`
/// parameters, can be a value of the function type or functional interface
/// `param`: a lambda without a parameter list takes one as `it`, which one
/// with an empty list, `{ -> 1 }`, doesn't. Anonymous functions count
/// their written receiver among their inputs; lambdas take the receiver
/// from the target. `None` when `param` isn't known to be either.
pub fn literal_meets_function_type<'db>(
    ctx: &InferenceContext<'db>,
    literal: ExprId<'db>,
    count: usize,
    param: Type<'db>,
) -> Option<bool> {
    Some(match param.kind(ctx.db) {
        TypeKind::Function {
            receiver, params, ..
        } => literal_meets_inputs(ctx, literal, count, *receiver, params),
        _ => {
            let (receiver, params, _, _) =
                vlie_inference_context::walk_query_hooks::sam_function_shape(param, ctx)?;
            literal_meets_inputs(ctx, literal, count, receiver, &params)
        }
    })
}

/// Whether every written function literal has the input count of its known
/// functional formal. An unresolved or non-functional formal provides no
/// contextual input count; ordinary Kotlin value applicability judges it.
pub fn literal_input_counts_fit<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    params: &[Type<'db>],
) -> bool {
    args.iter().zip(params).all(|(&literal, &param)| {
        let Expr::Lambda { params, .. } = &ctx.bwsm.body.exprs[literal] else {
            return true;
        };
        literal_meets_function_type(ctx, literal, params.len(), param).unwrap_or(true)
    })
}

fn literal_meets_inputs<'db>(
    ctx: &InferenceContext<'db>,
    literal: ExprId<'db>,
    count: usize,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
) -> bool {
    let count = count + anonymous_context_params(ctx, literal).len();
    if ctx.bwsm.is_function_expression(literal) {
        let written_receiver = matches!(
            &ctx.bwsm.body.exprs[literal],
            Expr::Lambda { signature: Some(signature), .. } if signature.receiver_type.is_some()
        );
        return count + usize::from(written_receiver)
            == params.len() + usize::from(receiver.is_some());
    }
    count == params.len()
        || (params.len() == 1
            && vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param(
                ctx, literal,
            ))
}

/// `member_signature`'s single-owner search, with no supertype walk — see
/// `member_signature` for the inherited-member fallback built on top of
/// this.
pub fn member_signature_direct<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Option<(Vec<Type<'db>>, CandidateResult<'db>, bool, Option<u32>)> {
    // Keep `tid`'s type parameters as variables so the caller can substitute
    // the declaring class's type arguments.
    let cls_param_names_owned: Vec<(String, u16)> =
        vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid)
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
            .collect();
    let cls_param_names: Vec<(&str, u16)> = cls_param_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let declaring = match tid.origin(ctx.db) {
        DeclOrigin::Source(file) => Some(vlie_name_resolution::file_import_map(
            ctx.db,
            ctx.db.lookup_file(file)?,
        )),
        _ => None,
    };
    let fim = declaring.as_deref().unwrap_or_else(|| ctx.fim());
    let resolve_ref = |r: &vlie_item_tree::TypeRef| -> Type<'db> {
        let ty = if matches!(tid.origin(ctx.db), DeclOrigin::Source(_)) {
            resolve_type_ref_with_owner(ctx.db, fim, r, Some(tid))
        } else if cls_param_names.is_empty() {
            resolve_type_ref_impl(ctx.db, fim, r)
        } else {
            resolve_type_ref_with_type_params(ctx.db, fim, r, &cls_param_names, tid, None)
        };
        vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
    };

    if let DeclOrigin::Source(file_id) = tid.origin(ctx.db) {
        use vlie_declaration_index::class_item_for_fqn;
        use vlie_item_tree::{MemberItem, Modifiers};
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
                        vlie_inference_receiver_lookup::property_declarations::omitted_member_type(
                            ctx,
                            tid,
                            idx as u32,
                            &p.type_ref,
                        )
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
                vlie_item_tree::ClassKind::Class => Vec::new(),
                vlie_item_tree::ClassKind::Record => cls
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

    use vlie_declaration_types::MemberDeclKind;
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
            &vlie_item_tree::Name::new(method_name),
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
    let is_static = m.modifiers.contains(vlie_item_tree::Modifiers::STATIC);
    let result = CandidateResult::declared(ret);
    Some((params, result, is_static, Some(m.member_index)))
}

/// Whether all open variables in a type belong to enclosing calls.
pub fn only_enclosing_variables<'db>(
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
        TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. } => true,
    }
}

/// Whether the instance method `candidate` is overridden by another of `found`,
/// declared by a subtype of its owner, whose parameters have the same
/// erasures as members of `tid`: an overridden method is no member of `tid`
/// (JLS 8.4.8, 9.4.1), so `ClassType::getSymbol` denotes `ClassType`'s
/// abstract redeclaration and not the superinterface's default it overrides,
/// as javac's `Resolve.findMethod` skips an overridden method.
pub fn overridden_in<'db>(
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

/// Record a `return` expression against the innermost matching active lambda
/// or anonymous-function frame, if any. Returns `Some(lambda)` with the
/// owning callable when the return targets an active callable frame, or `None`
/// when it targets the root function.
pub fn record_local_lambda_return<'db>(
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
        frame
            .return_exits
            .push(vlie_inference_context::context::LambdaReturnExit {
                try_depth,
                node: snapshot,
                through_finally: false,
            });
    }
    frame.returns.push((value, ret_ty));
    Some(owner)
}

/// The function type that the SAM constructor of the functional interface
/// `class` takes, `(Box) -> Int` for `Sizer { it.size() }`: its method's, at
/// the type arguments the call writes as `written`, else at those of the
/// interface type the call is expected to give. A type argument neither says
/// is unknown in the function type. `None` when no function converts to
/// `class`.
pub fn sam_constructor_parameter<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    written: &[Type<'db>],
) -> Option<Type<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let declared = crate::member_type_projection::identity_class_type(ctx, class);
    let target = match ctx.current_expected() {
        Some(&InferTy::Resolved(expected))
            if written.is_empty()
                && matches!(expected.kind(ctx.db), TypeKind::Applied { base, args, .. }
                    if *base == class && !args.is_empty()) =>
        {
            expected
        }
        _ => vlie_inference_context::utils::substitute_type_params(ctx, class, declared, written),
    };
    let (receiver, params, ret, suspend) =
        vlie_inference_context::walk_query_hooks::sam_function_shape(target, ctx)?;
    Some(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver,
            params: params.into_boxed_slice(),
            ret,
            suspend,
        },
        Nullability::NotNull,
    ))
}

/// Same candidate type arg.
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

/// Same candidate type within.
pub fn same_candidate_type_within<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: Type<'db>,
    a_owner: Option<TypeId<'db>>,
    b: Type<'db>,
    b_owner: Option<TypeId<'db>>,
    depth: u8,
) -> bool {
    const MAX_DEPTH: u8 = 32;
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
            let ret_agrees = (is_own_type_param(db, *reta, a_owner)
                && is_own_type_param(db, *retb, b_owner))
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

/// The type a lambda's result has where it informs a variable of the
/// function type's result: a numeric literal's standalone type, `int` for
/// Java's `p -> 1` (JLS 15.28) and `Int` for Kotlin's `{ p: Int -> 1 }`,
/// which the inference boxes, so `ss.map(p -> 1)`
/// is a `Stream<Integer>` and not a stream of nothing known. Only the slot
/// a postponed or unknown variable holds is refined from it; a proper
/// result still checks the literal against itself, constant narrowing
/// included.
pub fn standalone_result<'db>(ctx: &InferenceContext<'db>, ty: InferTy<'db>) -> InferTy<'db> {
    match ty {
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => InferTy::Resolved(
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ty),
        ),
        other => other,
    }
}
