// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Describes callback inputs and expected function signatures for candidate mapping.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::TypeRef;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_context::state::CandidateResult;

/// A lambda or method reference argument of a call, by its parameter type
/// in the callee's placeholders, and whether its function type's parameters
/// are its input: an implicitly typed lambda's and an inexact method
/// reference's are, an explicitly typed lambda's and an exact reference's
/// aren't (JLS 15.12.2.2, 18.5.2.2).
#[derive(Clone, Copy)]
pub struct Callback<'db> {
    pub arg: ExprId<'db>,
    pub param: Type<'db>,
    pub has_inputs: bool,
}

impl<'db> Callback<'db> {
    pub fn input_types(self, ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
        match self.param.kind(ctx.db) {
            TypeKind::Function {
                receiver, params, ..
            } => receiver.iter().chain(params.iter()).copied().collect(),
            _ => vlie_inference_context::walk_query_hooks::sam_function_shape(self.param, ctx)
                .map(|(receiver, params, _, _)| receiver.into_iter().chain(params).collect())
                .unwrap_or_default(),
        }
    }
}

/// Callbackinputalias.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CallbackInputAlias<'db> {
    pub arg: ExprId<'db>,
    pub index: u16,
    pub variable: InferVarId,
    pub representative: Type<'db>,
}

/// The selected callback's original input variable and the proper type
/// available for its member lookup before the enclosing variable is fixed.
pub struct CallbackInputView<'db> {
    pub arg: ExprId<'db>,
    pub target: Expected<'db>,
    pub representatives: Vec<(InferVarId, Type<'db>)>,
}

/// Precomputed override metadata for one method-reference candidate.
pub struct CandidateOverrideInfo<'db> {
    pub owner: TypeId<'db>,
    pub index: u32,
    pub is_static: bool,
    pub is_concrete_instance: bool,
    pub is_interface: bool,
    pub erasures: Option<Box<[String]>>,
}

pub use vlie_inference_context::state::ExactMethodRef;

/// The codes a lambda body that misses its target's result is reported under.
pub const LAMBDA_BODY_KINDS: [vlie_diagnostics::DiagnosticKind; 5] = [
    vlie_diagnostics::DiagnosticKind::LambdaReturnNotConvertible,
    vlie_diagnostics::DiagnosticKind::LambdaReturnLossyConversion,
    vlie_diagnostics::DiagnosticKind::LambdaReturnsValueForVoid,
    vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue,
    vlie_diagnostics::DiagnosticKind::LambdaConditionalBodyForVoid,
];

/// What a method reference's qualifier names, as far as its applicability
/// is concerned.
pub enum MethodRefOwner<'db> {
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

/// How a scope level answers a call, by the priority of its declarations.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Priority {
    /// With an ordinary declaration.
    Ordinary,
    /// With declarations of low priority alone, which every other level is
    /// asked before.
    Low,
}

/// The method or constructor a method reference names, as
/// `member_signature` reads it.
pub struct RefMember<'db> {
    pub owner: TypeId<'db>,
    pub params: Vec<Type<'db>>,
    pub result: CandidateResult<'db>,
    pub is_static: bool,
    /// `None` for an implicit constructor, which is no member.
    pub member_index: Option<u32>,
}

/// All methods visible through a qualifier, before applying a target type.
pub struct ReferenceMembers<'db> {
    pub tid: TypeId<'db>,
    pub qualifier: Type<'db>,
    pub candidates: Vec<ResolvedName<'db>>,
}

/// The one type every result expression of a lambda body has, compared
/// with nullability stripped throughout, or `None` when two differ.
pub fn agreed_return_type<'db>(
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

/// Align expected to args.
pub fn align_expected_to_args<'db, T: Clone>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    per_param: Vec<T>,
) -> Vec<T> {
    if vlie_inference_context::utils::is_java(ctx)
        || args.is_empty()
        || per_param.len() <= args.len()
    {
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

/// A context anonymous function is a function value. Its written context
/// parameters precede its ordinary parameters in the structural function
/// type, just as a written context function type does. Named local functions
/// keep their declaration's positional call signature.
pub fn anonymous_context_params<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> &'a [(vlie_hir_queries::PatId<'db>, TypeRef)] {
    if ctx
        .bwsm
        .source_map
        .expr_source(lambda)
        .and_then(|ptr| ptr.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_ANONYMOUS_FUN_EXPR)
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

/// Whether a method of `declared` parameters, the last a variable-arity one
/// when `variable_arity`, can take `actuals` arguments (JLS 15.12.2.1).
pub fn arity_admits(declared: usize, variable_arity: bool, actuals: usize) -> bool {
    actuals == declared || (variable_arity && actuals >= declared.saturating_sub(1))
}

/// Index directed bare-variable lower/equal dependencies (and reverse upper
/// bounds) once per partial instantiation so reachability queries run in
/// `O(V + E)` rather than scanning `bounds` per visited node.
pub fn build_shallow_input_adjacency<'db>(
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

/// The result a method reference reads off a bytecode member: its return
/// type, resolved by `resolve`. A class file's method always states one,
/// `void` included, so a member with none has an unknown result, `Error`,
/// never `Unit`.
pub fn bytecode_member_result<'db>(
    db: &'db dyn vlie_salsa::Db,
    return_type: Option<TypeRef>,
    resolve: impl FnOnce(TypeRef) -> Type<'db>,
) -> Type<'db> {
    return_type.map_or_else(|| Type::new_error(db), resolve)
}

/// The receiver, value parameters and suspension kind a callback obtains
/// from its target. The result is deliberately excluded from eager input
/// attribution across overloads.
pub fn callback_input_shape<'db>(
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
                    let (receiver, params, _, suspend) =
                        vlie_inference_context::walk_query_hooks::sam_function_shape(*ty, ctx)?;
                    (receiver, params, suspend)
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

/// Whether the Kotlin lambda literal `lambda` gives `Unit` whatever its last
/// statement is, because the function type expected of it has the result
/// `ret`, which is `Unit`. An anonymous function has the result it declares.
pub fn coerces_to_unit<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    ret: Type<'db>,
) -> bool {
    !vlie_inference_context::utils::is_java(ctx)
        && !ctx.bwsm.is_function_expression(lambda)
        && (vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret)
            || (ret.nullability(ctx.db) != vlie_type_model::Nullability::Nullable
                && ret.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinUnit))
            || (ret.nullability(ctx.db) != vlie_type_model::Nullability::Nullable
                && matches!(ret.kind(ctx.db), TypeKind::InferVar {
                    id, flavour: vlie_type_model::InferVarFlavour::BuilderReceiver,
                } if ctx.pcla.has_unit_upper_bound(ctx.db, *id))))
}

/// Collect the normal value-producing tail expressions of `expr` within a
/// single callable body, descending through control-flow wrappers (`Block`,
/// `If`, `Match`, `Try` body and catches, `Annotated`) without entering
/// nested callables or diverging jumps (`Return`, `Throw`, loops). A
/// branching expression comes before its branches, because a smart cast
/// that decides its type waits on the whole expression.
pub fn collect_normal_exit_exprs<'db>(
    body: &vlie_hir_queries::Body<'db>,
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

/// Every `return`'s *value* expression reachable from `root` without
/// crossing into a nested lambda's own body — see
/// `lambda_block_return_value_type`'s doc comment for why this walk exists,
/// and `collect_reachable_returns` (`walk/overload.rs`) for the identical
/// traversal shape it mirrors.
/// Sets `saw_valueless_return` when it passes a bare `return;`, which decides
/// nothing about the value type but does decide, per JLS §15.27.2, that the
/// body is void-compatible rather than value-compatible.
pub fn collect_reachable_return_values<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
    saw_valueless_return: &mut bool,
) {
    use vlie_hir_queries::{HirNode, each_child};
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

/// What a constructor reference `C::new` to the class `tid` creates: a
/// generic class's type arguments are inferred as a diamond's are (JLS
/// 15.13.1), never left raw, so the ones not inferred here are unknown.
pub fn constructor_ref_result<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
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
pub fn expand_vararg_params<'db>(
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

/// Extract function type.
pub fn extract_function_type<'db>(
    ty: &InferTy<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<(Option<Type<'db>>, Vec<Type<'db>>, Type<'db>, bool)> {
    let &InferTy::Resolved(resolved) = ty else {
        return None;
    };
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

/// `vlie_inference_overload_applicability::functional_descriptors::function_type`'s parameter and return types.
pub fn extract_sam_signature<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<(Vec<Type<'db>>, Type<'db>)> {
    vlie_inference_context::walk_query_hooks::sam_function_shape(ty, ctx)
        .map(|(_, params, ret, _)| (params, ret))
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
pub fn invoked_params<'db>(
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
                    if vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view).is_assignable(*arg, *param)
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

/// Whether a Kotlin `fun` expression or local `fun` is written with a block
/// body (`fun f() { ... }`) rather than an expression body (`fun f() = e`).
/// The source node decides, because an expression body such as
/// `when (val x = e) { ... }` also lowers to a synthetic `Expr::Block`.
pub fn is_block_body<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return false;
    };
    ctx.bwsm
        .source_map
        .expr_source(body)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BLOCK)
}

/// Whether `ty` is, to a Kotlin lambda, a `FunctionN`, the class a function
/// type stands for. Against it a lambda stays a function, which `add { 1 }`
/// in a subclass of `ArrayList<() -> Int>` passes.
pub fn is_function_n<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    !vlie_inference_context::utils::is_java(ctx)
        && matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if vlie_type_views::function_class::is_kotlin_function_class(ctx.db, *base))
}

/// Is own type param.
pub fn is_own_type_param<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    owner: Option<TypeId<'db>>,
) -> bool {
    matches!(
        ty.kind(db),
        TypeKind::TypeParam { owner: ty_owner, .. } if Some(*ty_owner) == owner
    )
}

/// The type a Kotlin lambda's numeric literal result `literal` has against
/// the function type's expected result `expected`: that type when the
/// literal fits it, `Long` for `{ 1 }` passed as a `() -> Long`, as Case B
/// gives it, and else the Kotlin class of the literal's own type, `Int` for
/// `{ other: Int -> 0 }`, the class a written `Int` names. (A Java literal
/// result has its own type, `standalone_result`.)
pub fn kotlin_literal_result<'db>(
    ctx: &mut InferenceContext<'db>,
    literal: InferTy<'db>,
    expected: Option<Type<'db>>,
) -> Type<'db> {
    let db = ctx.db;
    let expected = expected.map(|t| {
        let primitive = vlie_type_views::kotlin_view::primitive_of_kotlin_class(db, t)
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
            TypeKind::Primitive(p) => vlie_type_views::kotlin_view::value_type(db, ctx.view, *p),
            _ => own,
        },
    }
}

/// Whether control reaches the end of the lambda block `body` by javac's
/// liveness, which reads on past an unreachable statement. A block that holds
/// a node recovery left missing may have lost its `return`, so it never does.
pub fn lambda_block_ends_alive<'db>(ctx: &InferenceContext<'db>, body: ExprId<'db>) -> bool {
    use vlie_hir_queries::{HirNode, each_child};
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
    vlie_name_resolution::completion::block_ends_alive(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        body,
        &|switch| {
            vlie_name_resolution::ResolutionFacts::switch_is_enhanced(
                &facts, ctx.db, ctx.func, switch,
            )
        },
    )
}

/// Whether the body of the Java lambda `lambda` is written as a
/// conditional or a `switch` expression.
pub fn lambda_body_is_conditional<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.java_sites().has_conditional_lambda_body(&lambda)
}

/// Whether the Java lambda `lambda`, with any parentheses around it, is an
/// argument of an invocation or a poly result of such an argument.
pub fn lambda_is_argument<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.java_sites().is_argument_lambda(&lambda) || ctx.call_arguments.contains(&lambda)
}

/// Whether the Java lambda `lambda` has implicitly typed parameters
/// (JLS 15.27.1). Each parameter takes its type from the target; a
/// zero-parameter lambda is explicitly typed.
pub fn lambda_is_implicitly_typed<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    let Expr::Lambda {
        params,
        param_types,
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return false;
    };
    !params.is_empty()
        && param_types
            .iter()
            .all(|t| t.as_ref().is_none_or(TypeRef::is_var))
}

/// The `label@` a function literal is written under.
pub(crate) fn lambda_label<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> Option<vlie_hir_queries::LabelId> {
    match &ctx.bwsm.body.exprs[lambda] {
        Expr::Lambda { label, .. } => *label,
        _ => None,
    }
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
pub fn may_be_subclass_of<'db>(
    ctx: &InferenceContext<'db>,
    first: Type<'db>,
    class: TypeId<'db>,
) -> bool {
    let class = || {
        vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            class,
            Nullability::Unknown,
        )
    };
    match first.kind(ctx.db) {
        TypeKind::Primitive(_) => false,
        TypeKind::Applied { base, .. } if base.origin(ctx.db) == DeclOrigin::Error => true,
        TypeKind::Array(_) if first.has_error(ctx.db) => true,
        TypeKind::Applied { base, .. } => {
            let first_erased = vlie_type_hierarchy::supertypes::erased_class_type(
                ctx.db,
                ctx.view,
                *base,
                Nullability::Unknown,
            );
            vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                .is_subtype(first_erased, class())
        }
        TypeKind::Array(_) => vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
            .is_subtype(first.with_nullability_stripped(ctx.db), class()),
        _ => true,
    }
}

/// The indices of `tid`'s own members named `method_name` (constructors for
/// `new`).
pub fn member_indices<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    let available = |index: u32| {
        vlie_name_resolution::is_kotlin_member_available(
            ctx.db,
            tid,
            index,
            ctx.file,
            vlie_declaration_index::KotlinApiUseSite::Read,
        )
    };
    if matches!(
        tid.origin(ctx.db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir_queries::local_or_anon_members(ctx.db, tid)
            .map(|members| {
                members
                    .iter()
                    .enumerate()
                    .filter(|(i, member)| {
                        available(*i as u32)
                            && match member {
                                vlie_item_tree::MemberItem::Constructor(_) => method_name == "new",
                                vlie_item_tree::MemberItem::Method(m) => {
                                    m.name.as_str() == method_name
                                }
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
        use vlie_declaration_index::class_item_for_fqn;
        use vlie_item_tree::MemberItem;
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
    use vlie_declaration_types::MemberDeclKind;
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
        &vlie_item_tree::Name::new(method_name),
    )
    .iter()
    .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }) && available(m.member_index))
    .map(|m| m.member_index)
    .collect()
}

/// Whether the member at `member_index` of `owner` is a static method.
pub fn member_is_static_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    ctx.method_modifiers(owner, member_index)
        .is_some_and(|m| m.contains(vlie_item_tree::Modifiers::STATIC))
}

/// The type an instance method of a reference is a member of: `member_of`
/// when the caller knows it, and for an unbound reference otherwise the SAM's
/// first parameter, its receiver. A static method has none.
pub fn member_receiver<'db>(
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
pub fn owner_chain<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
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
    let mut chain = vlie_declaration_index::source_facade_parts(ctx.db, tid);
    let mut seen: FxHashSet<TypeId<'db>> = chain.iter().copied().collect();
    // A class reached along two paths, as `Object` is through a superclass
    // and through an interface, is one owner, so each of its methods is one
    // member of `tid` and a reference to it stays exact (JLS 15.13.1).
    for super_ty in
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_ty)
            .iter()
    {
        if let TypeKind::Applied { base, .. } = super_ty.kind(ctx.db)
            && seen.insert(*base)
        {
            chain.push(*base);
        }
    }
    chain
}

/// The type of the parameter `param` of a function literal with `signature`,
/// written as `written`: a `vararg` parameter is the array of its arguments.
pub fn parameter_type<'db>(
    ctx: &InferenceContext<'db>,
    signature: Option<&vlie_hir_queries::FunctionSignature<'db>>,
    param: vlie_hir_queries::PatId<'db>,
    written: Type<'db>,
) -> Type<'db> {
    if signature.is_some_and(|signature| signature.vararg == Some(param)) {
        vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, written)
    } else {
        written
    }
}

/// The parameter types a method reference to a method with `declared`
/// parameters takes, given the function type's `actuals`. A generic method's
/// own type parameters were solved from `actuals` (JLS 15.13.1), and a
/// capture of a wildcard among them closes to its bound in `solved`, so its
/// declared parameter substituted (`Class<Object>` for `Argument::of`'s
/// `Class<T>` from a `Class<?>`) is no longer the type it was applicable to.
/// The reference takes the function type's own parameters there, which its
/// method accepts by that solve (JLS 15.13.2).
pub fn referenced_params<'db>(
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

/// The index of the active function literal frame the `return` expression
/// `ret_expr` returns from, `None` when that is the function under inference.
pub fn return_frame<'db>(ctx: &InferenceContext<'db>, ret_expr: ExprId<'db>) -> Option<usize> {
    ctx.bwsm.returned_scope(
        ret_expr,
        ctx.lambda_return_frames.iter().map(|frame| &frame.scope),
    )
}

/// Follow only bare-variable dependencies from the input's lower and equal
/// bounds. The reverse orientation of an upper bound carries the same edge.
pub fn shallow_input_dependencies(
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

/// Whether `expr` is a lambda that writes no parameter type, so its receiver
/// and parameters come from the function type it is passed to.
pub fn takes_inputs_from_target<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    matches!(&ctx.bwsm.body.exprs[expr], Expr::Lambda { param_types, .. }
        if param_types.iter().flatten().all(|written| written.is_var()))
}

/// A proper target supplies a bottom-bodied lambda's result, and a revised
/// function-shaped result of a postponed callback supplies the descriptor of
/// its returned lambda. The attributed body contributes its own return
/// constraint independently.
pub fn uses_contextual_function_result<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    actual: Type<'db>,
) -> bool {
    !vlie_inference_context::utils::is_java(ctx)
        && !ctx.bwsm.is_function_expression(lambda)
        && (actual.is_nothing(ctx.db) && !target.has_infer_var(ctx.db) && !target.has_error(ctx.db)
            || target.has_infer_var(ctx.db)
                && matches!(target.kind(ctx.db), TypeKind::Function { .. })
                && matches!(actual.kind(ctx.db), TypeKind::Function { .. })
                && !actual.has_error(ctx.db)
                && vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                    .is_assignable(actual, target))
}

/// Whether the argument `arg` in a variable-arity method's last position,
/// with as many arguments as parameters, meets the element type (JLS
/// 15.12.2.4): an argument that can't be an array applies only by variable
/// arity, and an array creation, an array initializer or `null` applies by
/// fixed arity first. `None` while the argument's type, `known` once typed,
/// doesn't decide.
pub fn vararg_slot_takes_element<'db>(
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
        Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Null,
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
