// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin delegated-property operator-convention resolution (`by <expr>`).
//!
//! Resolves `getValue`/`setValue`/`provideDelegate`, the delegate accessor
//! contract, over the delegate expression's inferred type: its own and
//! inherited members, then the extension functions in scope, whether source
//! or a class file declares them. The body walk
//! (`walk::flow`) passes the [`DelegateContractKinds`] a local or top-level
//! property or a class member reports under.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::kotlin_view::holds_null;
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, CandidateResult, OwnTypeParams};
use super::kotlin_call::{KotlinChoice, KotlinSelection};

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by [`super::convention`] for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
pub(super) enum OperatorLookup<'db> {
    /// No member and no extension in scope of this name takes the receiver.
    Missing,
    /// Candidates exist by name, but none has the convention's required arity
    /// or takes null, which the receiver can be.
    NoneApplicable,
    /// An applicable candidate was found: its resolved return type, and the
    /// class members an operator can call that it may be. Overloads that the
    /// arity can't tell apart are all of them, so that none is renamed away
    /// from the call. The flag says that only a function without the
    /// `operator` modifier answers.
    Found(
        InferTy<'db>,
        Vec<(TypeId<'db>, u32)>,
        bool,
        Vec<(Type<'db>, Type<'db>)>,
    ),
    /// Two or more members of the receiver, or extensions in one scope, have
    /// the convention's required arity, with no way to prefer one.
    Ambiguous,
}

/// Resolve the operator convention `name` over `receiver`, called with
/// arguments of the types `args`: the methods of the receiver's type first,
/// its own and inherited ones, then the extension functions in scope at the
/// expression `at` whose receiver type takes it.
///
/// A function without the `operator` modifier answers only where no operator
/// takes the arity, so it hides none. The argument types choose among
/// overloads. A lone candidate of the right arity whose parameter types don't
/// take the arguments still answers, so such a call goes unreported rather
/// than misreported. Two of the receiver's methods that apply are ambiguous
/// only when different types declare them.
pub(super) fn lookup_operator<'db>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let TypeKind::Applied {
        base,
        args: type_args,
        ..
    } = receiver.kind(ctx.db)
    else {
        return OperatorLookup::Missing;
    };
    let arity = args.len();
    let supers = crate::parameterized_supertypes(ctx.db, ctx.view, receiver);
    let members =
        super::kotlin_call::receiver_members(ctx, *base, type_args, Some(receiver), &supers, name);
    let applicable: Vec<&Candidate<'db>> = members
        .iter()
        .map(|member| &member.candidate)
        .filter(|candidate| candidate.takes_arity(arity))
        .collect();
    let operators: Vec<&Candidate<'db>> = applicable
        .iter()
        .copied()
        .filter(|candidate| super::operator_selection::is_operator(ctx, &candidate.name))
        .collect();
    if !operators.is_empty() {
        return member_outcome(ctx, &operators, args);
    }

    // Of several extensions of other types that source declares, kotlinc says
    // that none applies, and a lone one is no function of the delegate.
    let mut none_applicable = !members.is_empty() || extensions_named(ctx, at, name) > 1;
    let mut extensions: Vec<Extension<'db>> = Vec::new();
    for name in super::call::extensions_in_scope(ctx, at, name, receiver) {
        if let ResolvedName::Local(binding) = name.name {
            if let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding)
                && let TypeKind::Function {
                    receiver: Some(formal),
                    params,
                    ret,
                    ..
                } = ty.kind(ctx.db)
            {
                if params.len() == arity {
                    extensions.push(Extension {
                        formal: *formal,
                        result: *ret,
                        candidate: None,
                        operator: true,
                        local_params: params.to_vec(),
                    });
                } else {
                    none_applicable = true;
                }
            }
            continue;
        }
        // An extension's receiver is its first parameter here.
        let Some(extension) = Candidate::operator_extension(ctx, &name) else {
            continue;
        };
        let (Some(&formal), Some(result)) = (
            extension.params.first(),
            extension_result(ctx, &extension, receiver),
        ) else {
            // An extension of the value a nullable delegate holds is one of
            // its functions that doesn't apply, and any other is none.
            let held = Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull);
            none_applicable |= receiver.nullability(ctx.db) == Nullability::Nullable
                && extension_result(ctx, &extension, held).is_some();
            continue;
        };
        if extension.takes_arity(arity + 1) {
            let operator = super::operator_selection::is_operator(ctx, &name);
            extensions.push(Extension {
                formal,
                result,
                candidate: Some(extension),
                operator,
                local_params: Vec::new(),
            });
        } else {
            none_applicable = true;
        }
    }
    if extensions.iter().any(|extension| extension.operator) {
        extensions.retain(|extension| extension.operator);
    } else if !applicable.is_empty() {
        return member_outcome(ctx, &applicable, args);
    }
    if extensions.is_empty() {
        return if none_applicable {
            OperatorLookup::NoneApplicable
        } else {
            OperatorLookup::Missing
        };
    }
    extension_outcome(ctx, receiver, &extensions, args)
}

/// What the methods `candidates`, which take the arity, answer a convention
/// call with arguments of the types `args`.
fn member_outcome<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[&Candidate<'db>],
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let selected = select_overloads(ctx, candidates, args);
    // kotlinc takes none of them; one still gives the call its type.
    let pool = if selected.is_empty() {
        candidates
    } else {
        &selected
    };
    let Some(first) = pool.first() else {
        return OperatorLookup::Missing;
    };
    let declaring = declaring_type(first);
    if pool.iter().any(|other| declaring_type(other) != declaring) {
        return OperatorLookup::Ambiguous;
    }
    let functions = selected
        .iter()
        .filter_map(|candidate| operator_member(ctx, &candidate.name))
        .collect();
    let unmarked = !super::operator_selection::is_operator(ctx, &first.name);
    let pairs = if let [candidate] = selected.as_slice()
        && !unmarked
        && candidate.accessible
        && candidate.type_params.is_none()
        && applies(ctx, candidate, args)
    {
        args.iter()
            .copied()
            .zip(candidate.params.iter().copied())
            .collect()
    } else {
        Vec::new()
    };
    OperatorLookup::Found(
        InferTy::Resolved(first.result.read(ctx)),
        functions,
        unmarked,
        pairs,
    )
}

/// What the extensions `extensions`, which take the arity, answer a
/// convention call on `receiver` with arguments of the types `args`.
fn extension_outcome<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    extensions: &[Extension<'db>],
    args: &[Type<'db>],
) -> OperatorLookup<'db> {
    let full_args: Vec<Type<'db>> = std::iter::once(receiver)
        .chain(args.iter().copied())
        .collect();
    // A lone extension answers whatever its parameters, as a lone method does.
    let mut pool: Vec<&Extension<'db>> = extensions.iter().collect();
    let mut none_takes = false;
    if pool.len() > 1 {
        let applicable: Vec<&Extension<'db>> = extensions
            .iter()
            .filter(|extension| {
                extension
                    .candidate
                    .as_ref()
                    .is_none_or(|candidate| applies(ctx, candidate, &full_args))
            })
            .collect();
        none_takes = applicable.is_empty();
        if !none_takes {
            pool = applicable;
        }
    }
    let best: Vec<&Extension<'db>> = pool
        .iter()
        .copied()
        .filter(|one| {
            pool.iter()
                .all(|other| receiver_is_as_specific(ctx, one.formal, other.formal))
        })
        .collect();
    let candidates: Vec<&Candidate<'db>> = best
        .iter()
        .filter_map(|extension| extension.candidate.as_ref())
        .collect();
    let selected = if none_takes {
        Vec::new()
    } else {
        select_overloads(ctx, &candidates, &full_args)
    };
    let chosen = best.iter().find(|extension| {
        extension.candidate.as_ref().is_some_and(|candidate| {
            selected
                .first()
                .is_some_and(|first| first.name == candidate.name)
        })
    });
    let Some(first) = chosen.or_else(|| best.first()) else {
        return OperatorLookup::Ambiguous;
    };
    let functions = selected
        .iter()
        .filter_map(|candidate| operator_member(ctx, &candidate.name))
        .collect();
    // Only the chosen operator contributes constraints. Recovery through an
    // arity-compatible declaration or an ambiguous set has no such effect.
    let pairs = if first.operator && !none_takes {
        match first.candidate.as_ref() {
            Some(candidate)
                if selected.len() == 1
                    && candidate.accessible
                    && applies(ctx, candidate, &full_args) =>
            {
                let solved = receiver_solution(ctx, candidate, receiver);
                full_args
                    .iter()
                    .copied()
                    .zip(candidate.params.iter().copied())
                    .map(|(actual, formal)| {
                        let formal = match (&candidate.type_params, &solved) {
                            (Some(own), Some(solved)) => {
                                super::call::substitute_type_params(ctx, own.owner, formal, solved)
                            }
                            _ => formal,
                        };
                        (actual, formal)
                    })
                    .collect()
            }
            None if best.len() == 1 => full_args
                .iter()
                .copied()
                .zip(std::iter::once(first.formal).chain(first.local_params.iter().copied()))
                .collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    OperatorLookup::Found(
        InferTy::Resolved(first.result),
        functions,
        !first.operator,
        pairs,
    )
}

/// Whether `candidate` takes arguments of the types `args`.
fn applies<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[Type<'db>],
) -> bool {
    KotlinSelection::among(ctx, vec![candidate.clone()], args, &[])
        .applicable_candidate()
        .is_some()
}

/// The candidates of `candidates` that a call with arguments of the types
/// `args` may call: the most specific one that takes them, each that does
/// where inference can't prefer one, or none. A lone candidate is that of
/// the call whatever it takes.
fn select_overloads<'a, 'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[&'a Candidate<'db>],
    args: &[Type<'db>],
) -> Vec<&'a Candidate<'db>> {
    if candidates.len() < 2 {
        return candidates.to_vec();
    }
    let applicable: Vec<&Candidate<'db>> = candidates
        .iter()
        .copied()
        .filter(|candidate| applies(ctx, candidate, args))
        .collect();
    let lists = applicable
        .iter()
        .map(|&candidate| candidate.clone())
        .collect();
    let selection = KotlinSelection::among(ctx, lists, args, &[]);
    let arg_tys: Vec<InferTy<'db>> = args.iter().copied().map(InferTy::Resolved).collect();
    match super::kotlin_call::kotlin_choice(ctx, &selection, &arg_tys, None) {
        KotlinChoice::One(one) => applicable
            .iter()
            .copied()
            .filter(|candidate| candidate.name == one.name)
            .collect(),
        KotlinChoice::None | KotlinChoice::Several | KotlinChoice::Undecided => applicable,
    }
}

/// An extension that takes the arity of a convention call.
struct Extension<'db> {
    /// The receiver type it declares.
    formal: Type<'db>,
    /// Its result on the call's receiver.
    result: Type<'db>,
    /// The function, `None` for a local value of a function type.
    candidate: Option<Candidate<'db>>,
    /// Whether an operator can call it.
    operator: bool,
    /// Value parameters of a local extension, whose candidate is absent.
    local_params: Vec<Type<'db>>,
}

/// The class member `name` is, when an operator can call it.
fn operator_member<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    super::operator_selection::is_operator(ctx, name)
        .then(|| super::call::called_member(ctx, name))
        .flatten()
}

/// Record `functions` as ones the delegated property of `delegate` calls.
fn record_delegate_operators<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate: ExprId<'db>,
    functions: Vec<(TypeId<'db>, u32)>,
) {
    ctx.delegate_operators
        .entry(delegate)
        .or_default()
        .extend(functions);
}

/// K2's delegate-resolution session shares the outer constraint system
/// for a resolvable call or access. A receiver value such as `this` has
/// no candidate of its own to complete in delegate mode.
fn shares_delegate_constraints<'db>(ctx: &InferenceContext<'db>, delegate: ExprId<'db>) -> bool {
    let Some(access) = ctx.bwsm.body.unannotated(delegate) else {
        return false;
    };
    matches!(
        ctx.bwsm.body.exprs[access],
        Expr::Call { .. }
            | Expr::FieldAccess { .. }
            | Expr::Path(_)
            | Expr::LocalRef(_)
            | Expr::SafeCall { .. }
    ) && matches!(ctx.expr_ty(delegate), InferTy::Resolved(ty)
        if super::call::type_contains_any_postponed(ctx, ty))
}

/// Feed selected convention bounds into the delegate's shared system.
fn record_delegate_constraints<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate: ExprId<'db>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
) {
    if shares_delegate_constraints(ctx, delegate) {
        for (actual, expected) in pairs {
            super::call::record_postponed_from_expected(ctx, delegate, actual, expected, None);
        }
    }
}

/// How many extension functions of source files `name` means at the expression
/// `at`, whatever their receivers.
fn extensions_named<'db>(ctx: &InferenceContext<'db>, at: ExprId<'db>, name: &str) -> usize {
    let scopes = &ctx.bwsm.scopes;
    let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
    vlie_resolve::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        &ctx.resolution_facts(),
    )
    .iter()
    .filter(|found| {
        super::extension::source_function(ctx, found)
            .is_some_and(|(_, function)| function.receiver_type.is_some())
    })
    .count()
}

/// Whether an extension of `one` is as specific as one of `other`: every
/// receiver of the first is one of the second. A receiver type that names a
/// type parameter isn't compared, and counts as specific enough.
fn receiver_is_as_specific<'db>(
    ctx: &InferenceContext<'db>,
    one: Type<'db>,
    other: Type<'db>,
) -> bool {
    one == other
        || one.has_type_param(ctx.db)
        || other.has_type_param(ctx.db)
        || SubtypeChecker::new(ctx.db, ctx.view).is_subtype(one, other)
}

/// The type that declares `candidate`, a method.
fn declaring_type<'db>(candidate: &Candidate<'db>) -> Option<TypeId<'db>> {
    match candidate.name {
        vlie_resolve::ResolvedName::Member { owner, .. } => Some(owner),
        _ => None,
    }
}

/// The result type of the extension function `extension`, whose first
/// parameter is its receiver, on a receiver of type `receiver`: its own type
/// parameters take what the receiver gives them, so `getValue` on a
/// `Lazy<String>` gives a `String`. `None` when it takes no such receiver.
pub(super) fn extension_result<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    extension_probe(ctx, extension, receiver).map(|result| result.read(ctx))
}

/// [`extension_result`] before `extension` is chosen: asking records no use
/// of an inferred result.
pub(super) fn extension_probe<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<CandidateResult<'db>> {
    let solved = receiver_solution(ctx, extension, receiver)?;
    Some(extension.result.map(|result| match &extension.type_params {
        Some(own) => super::call::substitute_type_params(ctx, own.owner, result, &solved),
        None => result,
    }))
}

/// [`extension_result`] with the captured types that the solution holds,
/// which the property's published type approximates.
pub(super) fn captured_extension_result<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    let own = extension.type_params.as_ref()?;
    let solution = receiver_constraint(ctx, *extension.params.first()?, own, receiver);
    let arguments: Vec<_> = solution
        .types_or_error(ctx.db)
        .into_iter()
        .zip(&solution.inputs)
        .map(|(ty, captured)| captured.unwrap_or(ty))
        .collect();
    let result = extension.result.read(ctx);
    Some(super::call::substitute_type_params(
        ctx, own.owner, result, &arguments,
    ))
}

/// The type parameters `own` of an extension on `formal` as a receiver of
/// type `receiver` alone solves them.
fn receiver_constraint<'db>(
    ctx: &InferenceContext<'db>,
    formal: Type<'db>,
    own: &OwnTypeParams<'db>,
    receiver: Type<'db>,
) -> super::solve::Solution<'db> {
    super::solve::solve(
        ctx,
        &super::solve::Problem {
            call: None,
            owner: own.owner,
            declared_bounds: own.bounds.clone(),
            pairs: vec![(formal, receiver)],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer::CompletionMode::Kotlin(crate::infer::KotlinCompletionMode::Full),
            exceptions: Default::default(),
        },
    )
}

/// What a receiver of type `receiver` gives the type parameters of the
/// extension function `extension`, whose first parameter is its receiver.
/// `None` when it takes no such receiver.
pub(super) fn receiver_solution<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let formal = *extension.params.first()?;
    let solved = solve_receiver(ctx, formal, extension.type_params.as_ref(), receiver)?;
    Some(solved.into_iter().map(|(ty, _)| ty).collect())
}

/// What a receiver of type `receiver` gives each of the type parameters
/// `own` of an extension on `formal`, and whether the receiver says anything
/// about it. `None` when the extension takes no such receiver. A receiver of
/// a Java platform type `T!` is flexible, so it is taken where `T` is.
pub(super) fn solve_receiver<'db>(
    ctx: &InferenceContext<'db>,
    formal: Type<'db>,
    own: Option<&OwnTypeParams<'db>>,
    receiver: Type<'db>,
) -> Option<Vec<(Type<'db>, bool)>> {
    // A type parameter's own bounds say whether it holds null, below.
    if receiver.nullability(ctx.db) == Nullability::Nullable
        && formal.nullability(ctx.db) == Nullability::NotNull
        && !matches!(formal.kind(ctx.db), TypeKind::TypeParam { .. })
    {
        return None;
    }
    let conforms = || {
        SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            super::resolve::rigid_type_param_owners(ctx).clone(),
        )
        .with_flexible_platform()
        .is_subtype(receiver, formal)
    };
    let Some(own @ OwnTypeParams { owner, bounds, .. }) = own else {
        return conforms().then(Vec::new);
    };
    // Kotlin specification, "Overload resolution -> Call with an explicit
    // receiver": an extension applies only where the receiver's type is a
    // subtype of its receiver type. The solver bounds type variables only,
    // so a receiver type that names none of them, as `Box<Boolean>` in
    // `fun <R> Box<Boolean>.map()`, is checked here.
    if !formal.mentions_type_param_of(ctx.db, *owner) && !conforms() {
        return None;
    }
    let solution = receiver_constraint(ctx, formal, own, receiver);
    if solution.inconsistent {
        return None;
    }
    let solved = solution.types_or_error(ctx.db);
    let null = |ty: Type<'db>| {
        ty.nullability(ctx.db) == Nullability::Nullable || holds_null(ctx.db, ctx.view, ty)
    };
    // The solver leaves out null: `<T : Any>` can't be a `String?`.
    // Substitute the extension's solved type arguments into each declared bound
    // so sibling bounds like `<V, V1 : V>` on `Map<String, Any?>.getValue`
    // evaluate against `V`'s solved type (`Any?`) rather than an opaque
    // synthetic method type parameter.
    let fits = solved.iter().zip(bounds).all(|(&solved_ty, bounds)| {
        !null(solved_ty)
            || bounds.iter().all(|&b| {
                let b = super::call::substitute_type_params(ctx, *owner, b, &solved);
                b.has_error(ctx.db) || null(b)
            })
    });
    fits.then(|| solved.into_iter().zip(solution.informed).collect())
}

/// The three delegate-operator-contract codes of one delegated-property
/// scope: a local or top-level property reports under
/// [`DelegateContractKinds::LOCAL`] (`K16006`, `K16014`, `K16015`), a class-level
/// (member) one under [`DelegateContractKinds::MEMBER`] (`K16007`, `K16016`,
/// `K16017`).
#[derive(Clone, Copy)]
pub(super) struct DelegateContractKinds {
    /// The delegate has no such convention function.
    missing: DiagnosticKind,
    /// The delegate has the convention function, but no call fits.
    none_applicable: DiagnosticKind,
    /// `getValue` returns something else than the property's type.
    return_type_mismatch: DiagnosticKind,
}

impl DelegateContractKinds {
    /// The codes of a local or top-level delegated property.
    pub(super) const LOCAL: Self = Self {
        missing: DiagnosticKind::KDelegateOperatorMissing,
        none_applicable: DiagnosticKind::KDelegateOperatorNoneApplicable,
        return_type_mismatch: DiagnosticKind::KDelegateOperatorReturnTypeMismatch,
    };
    /// The codes of a class-level (member) delegated property.
    pub(super) const MEMBER: Self = Self {
        missing: DiagnosticKind::KDelegatedPropertyMemberOperatorMissing,
        none_applicable: DiagnosticKind::KDelegatedPropertyMemberOperatorNoneApplicable,
        return_type_mismatch: DiagnosticKind::KDelegatedPropertyMemberOperatorReturnTypeMismatch,
    };
}

/// Push a delegate-operator-contract diagnostic of `kind` with `args`.
fn push_contract_error<'db>(
    ctx: &mut InferenceContext<'db>,
    kind: DiagnosticKind,
    range: rowan::TextRange,
    args: &[&str],
) {
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        kind,
        range,
        args.iter().map(SmolStr::new),
    ));
}

/// Push an `K06015 ConventionCallAmbiguity` diagnostic for `operator_name`
/// resolving to two or more applicable candidates on a receiver-type closure.
/// Shared by the delegate-operator facet here (`getValue`/`setValue`) and the [`super::convention`] facets (`iterator`/
/// `hasNext`/`next`/`componentN`) — all report under the same umbrella code.
pub(super) fn push_ambiguity_error<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    operator_name: &str,
) {
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KConventionCallAmbiguity,
        range,
        [SmolStr::new(operator_name)],
    ));
}

/// The type of the instance the property under inference is read through:
/// the receiver of an extension property, or the class of a member one.
fn this_ref_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    super::receivers::extension_type(ctx, None).or_else(|| {
        vlie_hir::inner_class_type_id(ctx.db, ctx.func)
            .or_else(|| super::resolve::enclosing_owner_type_id(ctx))
            .map(|owner| super::resolve::identity_class_type(ctx, owner))
    })
}

/// Validate a delegated property's `by <expr>` against the delegate operator
/// contract and return the type to bind the property to. `kinds` selects which
/// cards the contract violations are reported under — the local or
/// top-level codes, or the class-level (member) ones.
///
/// `delegate_expr` must already be typed (`ctx.expr_ty` resolvable). Returns
/// `None` when the delegate's own type does not resolve (soundness bottom — the
/// contract cannot be checked without a concrete receiver type, so this stays
/// silent rather than guessing) or when `provideDelegate`/`getValue` resolution
/// could not determine a return type; the caller falls back to the property's
/// declared type (if any) or an error type.
///
/// A `getValue` whose result isn't of the `declared` type is reported where
/// no type argument is left to infer: kotlinc infers a generic delegate
/// together with the property's type.
pub(super) fn check_delegate_contract<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    is_mutable: bool,
    declared: Option<&InferTy<'db>>,
    kinds: DelegateContractKinds,
    is_property: bool,
) -> Option<InferTy<'db>> {
    // A literal is a delegate too, of its default type.
    let delegate_ty = ctx.expr_ty(delegate_expr);
    let delegate_type = super::overload::arg_type(ctx, &delegate_ty);
    if !matches!(delegate_type.kind(ctx.db), TypeKind::Applied { .. }) {
        return None;
    }
    let range = ctx.expr_diagnostic_range(delegate_expr);
    // A body typed again keeps only its last selection.
    ctx.delegate_operators.remove(&delegate_expr);
    // `thisRef` and `property`: the instance a property is read through, or
    // `null` for one with none, and the property itself. `Nothing` stands for
    // the latter, so that it rules out no overload.
    let this_ref = is_property
        .then(|| this_ref_type(ctx))
        .flatten()
        .unwrap_or_else(|| Type::new_never(ctx.db, Nullability::Nullable));
    let property = Type::new_never(ctx.db, Nullability::NotNull);
    // `provideDelegate(thisRef, property): OperatorDelegate`, if present and
    // applicable, redirects `getValue`/`setValue` resolution to its return
    // type instead of the delegate expression's own type.
    let provide_args = [this_ref, property];
    let provided = lookup_operator(
        ctx,
        delegate_expr,
        delegate_type,
        "provideDelegate",
        &provide_args,
    );
    let accessors = match provided {
        OperatorLookup::Found(InferTy::Resolved(provided), functions, _, pairs) => {
            record_delegate_operators(ctx, delegate_expr, functions);
            record_delegate_constraints(ctx, delegate_expr, pairs);
            match provided.kind(ctx.db) {
                TypeKind::Applied { .. } => provided,
                TypeKind::Error => return None,
                _ => delegate_type,
            }
        }
        // kotlinc takes the delegate itself where `provideDelegate` doesn't
        // resolve, an ambiguous one included.
        _ => delegate_type,
    };

    let get_ty = match lookup_operator(
        ctx,
        delegate_expr,
        accessors,
        "getValue",
        &[this_ref, property],
    ) {
        OperatorLookup::Missing => {
            push_contract_error(ctx, kinds.missing, range, &["getValue"]);
            None
        }
        OperatorLookup::NoneApplicable => {
            push_contract_error(ctx, kinds.none_applicable, range, &["getValue"]);
            None
        }
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, "getValue");
            None
        }
        OperatorLookup::Found(ty, functions, _, pairs) => {
            record_delegate_operators(ctx, delegate_expr, functions);
            let applicable = !pairs.is_empty();
            record_delegate_constraints(ctx, delegate_expr, pairs);
            if applicable
                && shares_delegate_constraints(ctx, delegate_expr)
                && let (InferTy::Resolved(actual), Some(InferTy::Resolved(expected))) =
                    (&ty, declared)
            {
                super::call::record_postponed_from_expected(
                    ctx,
                    delegate_expr,
                    *actual,
                    *expected,
                    None,
                );
            }
            Some(ty)
        }
    };

    let monomorphic = |ty: &Type<'db>| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty())
    };
    if let (Some(result), Some(InferTy::Resolved(declared))) = (&get_ty, declared)
        && let result = super::overload::arg_type(ctx, result)
        && let comparison = if [delegate_type, accessors, result, *declared]
            .iter()
            .all(monomorphic)
        {
            Some(result)
        } else if !shares_delegate_constraints(ctx, delegate_expr)
            && super::call::type_contains_any_postponed(ctx, result)
            && !declared.has_solver_state(ctx.db)
        {
            // A non-resolvable delegate expression has no delegate candidate
            // to join. Its getter must fit the declared type through the open
            // variables' declared bounds, before body constraints fix them.
            Some(super::call::replace_infer_vars(ctx.db, result, &|id, _| {
                let bounds: Vec<_> = ctx
                    .pcla
                    .bounds(id)
                    .filter(|bound| {
                        bound.source.is_from_declared_bound() && !bound.ty.has_solver_state(ctx.db)
                    })
                    .map(|bound| bound.ty)
                    .collect();
                match bounds.as_slice() {
                    [] => crate::kotlin_view::top_class(ctx.db, ctx.view)
                        .with_top_nullability(ctx.db, Nullability::Nullable),
                    [bound] => *bound,
                    _ => Type::new(
                        ctx.db,
                        TypeKind::Intersection(bounds.into_boxed_slice()),
                        Nullability::NotNull,
                    ),
                }
            }))
        } else {
            None
        }
        && let Some(comparison) = comparison
        && !SubtypeChecker::new(ctx.db, ctx.view).is_assignable(comparison, *declared)
    {
        let printer = ctx.type_printer();
        let (found, wanted) = (
            printer.display_type(comparison),
            printer.display_type(*declared),
        );
        push_contract_error(ctx, kinds.return_type_mismatch, range, &[&found, &wanted]);
    }

    if is_mutable {
        let value = declared.or(get_ty.as_ref()).map_or_else(
            || Type::new_error(ctx.db),
            |ty| super::overload::arg_type(ctx, ty),
        );
        let set_args = [this_ref, property, value];
        match lookup_operator(ctx, delegate_expr, accessors, "setValue", &set_args) {
            OperatorLookup::Missing => {
                push_contract_error(ctx, kinds.missing, range, &["setValue"]);
            }
            OperatorLookup::NoneApplicable => {
                push_contract_error(ctx, kinds.none_applicable, range, &["setValue"]);
            }
            OperatorLookup::Ambiguous => {
                push_ambiguity_error(ctx, range, "setValue");
            }
            OperatorLookup::Found(_, functions, _, pairs) => {
                record_delegate_operators(ctx, delegate_expr, functions);
                record_delegate_constraints(ctx, delegate_expr, pairs);
            }
        }
    }

    get_ty
}

/// Infer an expected delegate type for `val x: Declared by <expr>` when
/// `<expr>` calls a delegate factory returning a generic class whose
/// `getValue` operator returns one of its type parameters (e.g. `lazy { ... }`
/// returning `Lazy<T>` where `Lazy<T>.getValue` returns `T`), so lambdas and
/// labeled returns inside the delegate expression receive `Declared` as their
/// expected return type.
pub(super) fn expected_delegate_type<'db>(
    ctx: &InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    declared: Option<&InferTy<'db>>,
    is_property: bool,
) -> Option<crate::context::Expected<'db>> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let Some(InferTy::Resolved(decl)) = declared else {
        return None;
    };
    if decl.has_error(ctx.db) {
        return None;
    }
    let vlie_hir::Expr::Call {
        receiver,
        method_name,
        args,
        ..
    } = &ctx.bwsm.body.exprs[delegate_expr]
    else {
        return None;
    };
    let receiver_ty = match *receiver {
        None => None,
        Some(recv_expr) => Some(probe_delegate_receiver_ty(ctx, recv_expr)?),
    };
    let candidates = match super::func::call_candidates(
        ctx,
        delegate_expr,
        receiver_ty.as_ref(),
        method_name.as_str(),
        args,
        &[],
    ) {
        super::func::CallCandidates::Functions(list)
        | super::func::CallCandidates::Extensions(list) => list,
        super::func::CallCandidates::SamConstructor(_)
        | super::func::CallCandidates::Inaccessible(_) => return None,
    };
    if candidates.is_empty() {
        return None;
    }
    let matching: Vec<_> = candidates
        .iter()
        .filter(|c| c.takes_arity(args.len()))
        .collect();
    let pool: Vec<_> = if matching.is_empty() {
        candidates.iter().collect()
    } else {
        matching
    };
    let mut return_base: Option<TypeId<'db>> = None;
    for c in pool {
        let ret = c.result.probe();
        let TypeKind::Applied { base, args, .. } = ret.kind(ctx.db) else {
            return None;
        };
        if args.is_empty() {
            return None;
        }
        match return_base {
            None => return_base = Some(*base),
            Some(prev) if prev == *base => {}
            Some(_) => return None,
        }
    }
    let base = return_base?;
    let param_count = vlie_hir::class_type_params(ctx.db, ctx.view, base).len();
    if param_count == 0 {
        return None;
    }
    let identity = super::resolve::identity_class_type(ctx, base);
    let this_ref = is_property
        .then(|| this_ref_type(ctx))
        .flatten()
        .unwrap_or_else(|| Type::new_never(ctx.db, Nullability::Nullable));
    let property =
        kproperty_star_type(ctx).unwrap_or_else(|| Type::new_never(ctx.db, Nullability::NotNull));
    let effective_delegate = match lookup_operator(
        ctx,
        delegate_expr,
        identity,
        "provideDelegate",
        &[this_ref, property],
    ) {
        OperatorLookup::Found(InferTy::Resolved(provided), ..) if !provided.has_error(ctx.db) => {
            provided
        }
        _ => identity,
    };
    let OperatorLookup::Found(InferTy::Resolved(get_ret), ..) = lookup_operator(
        ctx,
        delegate_expr,
        effective_delegate,
        "getValue",
        &[this_ref, property],
    ) else {
        return None;
    };
    let mut solved: Vec<Option<Type<'db>>> = vec![None; param_count];
    extract_delegate_return_args(ctx, base, get_ret, *decl, &mut solved);
    if solved.iter().all(Option::is_none) {
        return None;
    }
    let type_args: Box<[vlie_types::TypeArg<'db>]> = solved
        .into_iter()
        .map(|ty| vlie_types::TypeArg::Invariant(ty.unwrap_or_else(|| Type::new_error(ctx.db))))
        .collect();
    let expected = Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: type_args,
            outer: None,
        },
        Nullability::NotNull,
    );
    Some(crate::context::Expected::Type(InferTy::Resolved(expected)))
}

/// Probe a simple receiver expression (`this`, local variable, or type/object
/// name) before a qualified delegate factory call is scheduled.
fn probe_delegate_receiver_ty<'db>(
    ctx: &InferenceContext<'db>,
    recv_expr: ExprId<'db>,
) -> Option<InferTy<'db>> {
    if let Some(ty) = ctx.in_progress.expr_tys.get(recv_expr) {
        return Some(ty.clone());
    }
    match &ctx.bwsm.body.exprs[recv_expr] {
        vlie_hir::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir::Expr::This { qualifier } => {
            super::receivers::kotlin_this(ctx, recv_expr, qualifier.as_deref())
                .map(|(_, ty)| InferTy::Resolved(ty))
        }
        vlie_hir::Expr::Path(path) => {
            let name = path.segments.last()?.as_str();
            let tid =
                super::resolve::resolve_name_as_type_id(ctx, name, ctx.expr_position(recv_expr))?;
            Some(InferTy::Resolved(super::resolve::identity_class_type(
                ctx, tid,
            )))
        }
        _ => None,
    }
}

/// `kotlin.reflect.KProperty<*>` when resolvable in the current view.
fn kproperty_star_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let tid = vlie_def::resolve_type_id_in_view(ctx.db, ctx.view, "kotlin.reflect", "KProperty")?;
    Some(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([vlie_types::TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Structurally match `get_ret` (in `base`'s own type parameters) against the
/// property's declared type `decl` to populate `solved` for direct (`T`, `T?`)
/// and composite (`List<T>`, `Box<T>`, `Map<K, V>`) delegate return types.
fn extract_delegate_return_args<'db>(
    ctx: &InferenceContext<'db>,
    base: TypeId<'db>,
    get_ret: Type<'db>,
    decl: Type<'db>,
    solved: &mut [Option<Type<'db>>],
) {
    if decl.has_error(ctx.db) || get_ret.has_error(ctx.db) {
        return;
    }
    match get_ret.kind(ctx.db) {
        TypeKind::TypeParam { owner, index } if *owner == base => {
            let i = usize::from(*index);
            if i < solved.len() && solved[i].is_none() {
                let bound = if get_ret.nullability(ctx.db) == Nullability::Nullable {
                    crate::kotlin_view::non_null(ctx.db, ctx.view, decl)
                } else {
                    decl
                };
                solved[i] = Some(bound);
            }
        }
        TypeKind::Applied {
            base: ret_base,
            args: ret_args,
            ..
        } => {
            let TypeKind::Applied {
                base: decl_base,
                args: decl_args,
                ..
            } = decl.kind(ctx.db)
            else {
                return;
            };
            let platform = ctx.view.target_platform(ctx.db);
            let matches_decl = |b: TypeId<'db>| {
                b == *decl_base || vlie_def::same_mapped_type(ctx.db, platform, b, *decl_base)
            };
            let projected_ret = if matches_decl(*ret_base) {
                Some(get_ret)
            } else {
                crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, get_ret)
                    .iter()
                    .copied()
                    .find(|s| {
                        matches!(s.kind(ctx.db), TypeKind::Applied { base: b, .. } if matches_decl(*b))
                    })
            };
            if let Some(TypeKind::Applied { args: p_args, .. }) =
                projected_ret.map(|t| t.kind(ctx.db))
            {
                for (ra, da) in p_args.iter().zip(decl_args.iter()) {
                    if let (Some(rt), Some(dt)) = (ra.inner(), da.inner()) {
                        extract_delegate_return_args(ctx, base, rt, dt, solved);
                    }
                }
            } else if *ret_base == *decl_base {
                for (ra, da) in ret_args.iter().zip(decl_args.iter()) {
                    if let (Some(rt), Some(dt)) = (ra.inner(), da.inner()) {
                        extract_delegate_return_args(ctx, base, rt, dt, solved);
                    }
                }
            }
        }
        TypeKind::Array(ret_elem) => {
            if let TypeKind::Array(decl_elem) = decl.kind(ctx.db) {
                extract_delegate_return_args(ctx, base, *ret_elem, *decl_elem, solved);
            }
        }
        TypeKind::Function {
            receiver: r_recv,
            params: r_params,
            ret: r_ret,
            ..
        } => {
            if let TypeKind::Function {
                receiver: d_recv,
                params: d_params,
                ret: d_ret,
                ..
            } = decl.kind(ctx.db)
            {
                if let (Some(rr), Some(dr)) = (*r_recv, *d_recv) {
                    extract_delegate_return_args(ctx, base, rr, dr, solved);
                }
                for (rp, dp) in r_params.iter().zip(d_params.iter()) {
                    extract_delegate_return_args(ctx, base, *rp, *dp, solved);
                }
                extract_delegate_return_args(ctx, base, *r_ret, *d_ret, solved);
            }
        }
        _ => {}
    }
}
