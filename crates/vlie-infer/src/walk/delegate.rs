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
use vlie_hir::ExprId;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::kotlin_view::holds_null;
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, OwnTypeParams};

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
    /// An applicable candidate was found; carries its resolved return type.
    Found(InferTy<'db>),
    /// Two or more members of the receiver, or extensions in one scope, have
    /// the convention's required arity, with no way to prefer one.
    Ambiguous,
}

/// Resolve the operator convention `name` over `receiver`, called with
/// `arity` arguments: the methods of the receiver's type first, its own and
/// inherited ones, then the extension functions in scope at the expression
/// `at` whose receiver type takes it.
///
/// A candidate applies by its arity alone. One of the right arity whose
/// parameter types don't take the arguments still answers, so such a call
/// goes unreported rather than misreported. Two of the receiver's methods
/// that apply are ambiguous only when different types declare them, as
/// overloads one class declares are told apart by their parameter types.
pub(super) fn lookup_operator<'db>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    arity: usize,
) -> OperatorLookup<'db> {
    let TypeKind::Applied { base, args, .. } = receiver.kind(ctx.db) else {
        return OperatorLookup::Missing;
    };
    let supers = crate::parameterized_supertypes(ctx.db, ctx.view, receiver);
    let members =
        super::kotlin_call::receiver_members(ctx, *base, args, Some(receiver), &supers, name);
    let mut applicable = members
        .iter()
        .map(|member| &member.candidate)
        .filter(|candidate| candidate.takes_arity(arity));
    if let Some(first) = applicable.next() {
        let declaring = declaring_type(first);
        if applicable.any(|other| declaring_type(other) != declaring) {
            return OperatorLookup::Ambiguous;
        }
        return OperatorLookup::Found(InferTy::Resolved(first.result.read(ctx)));
    }

    // Of several extensions of other types that source declares, kotlinc says
    // that none applies, and a lone one is no function of the delegate.
    let mut none_applicable = !members.is_empty() || extensions_named(ctx, at, name) > 1;
    // Each extension that applies: the receiver type it declares, its result.
    let mut extensions: Vec<(Type<'db>, Type<'db>)> = Vec::new();
    for name in super::call::extensions_in_scope(ctx, at, name, receiver) {
        if let vlie_resolve::ResolvedName::Local(binding) = name {
            if let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding)
                && let TypeKind::Function {
                    receiver: Some(formal),
                    params,
                    ret,
                    ..
                } = ty.kind(ctx.db)
            {
                if params.len() == arity {
                    extensions.push((*formal, *ret));
                } else {
                    none_applicable = true;
                }
            }
            continue;
        }
        // An extension's receiver is its first parameter here.
        let Some(extension) = Candidate::operator_function(ctx, &name, None) else {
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
            extensions.push((formal, result));
        } else {
            none_applicable = true;
        }
    }
    let most_specific = |&&(formal, _): &&(Type<'db>, Type<'db>)| {
        extensions
            .iter()
            .all(|&(other, _)| receiver_is_as_specific(ctx, formal, other))
    };
    match (extensions.as_slice(), none_applicable) {
        ([], true) => OperatorLookup::NoneApplicable,
        ([], false) => OperatorLookup::Missing,
        _ => match extensions.iter().find(most_specific) {
            Some(&(_, result)) => OperatorLookup::Found(InferTy::Resolved(result)),
            None => OperatorLookup::Ambiguous,
        },
    }
}

/// How many extension functions of source files `name` means at the expression
/// `at`, whatever their receivers.
fn extensions_named<'db>(ctx: &InferenceContext<'db>, at: ExprId<'db>, name: &str) -> usize {
    let scopes = ctx.scopes();
    let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
    vlie_resolve::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        &crate::InferredSupertypes,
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
    let solved = receiver_solution(ctx, extension, receiver)?;
    let result = extension.result.read(ctx);
    Some(match &extension.type_params {
        Some(own) => super::call::substitute_type_params(ctx, own.owner, result, &solved),
        None => result,
    })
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
/// about it. `None` when the extension takes no such receiver.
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
    let Some(OwnTypeParams { owner, bounds, .. }) = own else {
        return SubtypeChecker::new(ctx.db, ctx.view)
            .is_subtype(receiver, formal)
            .then(Vec::new);
    };
    let solution = super::solve::solve(
        ctx,
        &super::solve::Problem {
            owner: *owner,
            declared_bounds: bounds.clone(),
            pairs: vec![(formal, receiver)],
            return_target: None,
            lower: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    if solution.inconsistent {
        return None;
    }
    let solved = solution.types_or_error(ctx.db);
    let null = |ty: Type<'db>| {
        ty.nullability(ctx.db) == Nullability::Nullable || holds_null(ctx.db, ctx.view, ty)
    };
    // The solver leaves out null: `<T : Any>` can't be a `String?`.
    let fits = solved.iter().zip(bounds).all(|(&solved, bounds)| {
        !null(solved) || bounds.iter().all(|&b| b.has_error(ctx.db) || null(b))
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
) -> Option<InferTy<'db>> {
    let delegate_ty = ctx.expr_ty(delegate_expr);
    let InferTy::Resolved(delegate_type) = delegate_ty else {
        return None;
    };
    if !matches!(delegate_type.kind(ctx.db), TypeKind::Applied { .. }) {
        return None;
    }
    let range = ctx.expr_diagnostic_range(delegate_expr);
    // `provideDelegate(thisRef, property): OperatorDelegate`, if present and
    // applicable, redirects `getValue`/`setValue` resolution to its return
    // type instead of the delegate expression's own type.
    let accessors = match lookup_operator(ctx, delegate_expr, delegate_type, "provideDelegate", 2) {
        OperatorLookup::Found(InferTy::Resolved(provided)) => match provided.kind(ctx.db) {
            TypeKind::Applied { .. } => provided,
            TypeKind::Error => return None,
            _ => delegate_type,
        },
        // kotlinc takes the delegate itself where `provideDelegate` doesn't
        // resolve, an ambiguous one included.
        _ => delegate_type,
    };

    let get_ty = match lookup_operator(ctx, delegate_expr, accessors, "getValue", 2) {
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
        OperatorLookup::Found(ty) => Some(ty),
    };

    let monomorphic = |ty: &Type<'db>| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty())
    };
    if let (Some(InferTy::Resolved(result)), Some(InferTy::Resolved(declared))) =
        (&get_ty, declared)
        && [delegate_type, accessors, *result, *declared]
            .iter()
            .all(monomorphic)
        && !SubtypeChecker::new(ctx.db, ctx.view).is_assignable(*result, *declared)
    {
        let printer = ctx.type_printer();
        let (found, wanted) = (
            printer.display_type(*result),
            printer.display_type(*declared),
        );
        push_contract_error(ctx, kinds.return_type_mismatch, range, &[&found, &wanted]);
    }

    if is_mutable {
        match lookup_operator(ctx, delegate_expr, accessors, "setValue", 3) {
            OperatorLookup::Missing => {
                push_contract_error(ctx, kinds.missing, range, &["setValue"]);
            }
            OperatorLookup::NoneApplicable => {
                push_contract_error(ctx, kinds.none_applicable, range, &["setValue"]);
            }
            OperatorLookup::Ambiguous => {
                push_ambiguity_error(ctx, range, "setValue");
            }
            OperatorLookup::Found(_) => {}
        }
    }

    get_ty
}
