// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Describes constraints and lookup results of Kotlin delegate operators.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{DelegateConstraint, InferenceContext};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::Candidate;

/// The three delegate-operator-contract codes of one delegated-property
/// scope: a local or top-level property reports under
/// [`DelegateContractKinds::LOCAL`] (`K16006`, `K16014`, `K16015`), a class-level
/// (member) one under [`DelegateContractKinds::MEMBER`] (`K16007`, `K16016`,
/// `K16017`).
#[derive(Clone, Copy)]
pub struct DelegateContractKinds {
    /// The delegate has no such convention function.
    pub missing: DiagnosticKind,
    /// The delegate has the convention function, but no call fits.
    pub none_applicable: DiagnosticKind,
    /// `getValue` returns something else than the property's type.
    pub return_type_mismatch: DiagnosticKind,
}

impl DelegateContractKinds {
    /// The codes of a local or top-level delegated property.
    pub const LOCAL: Self = Self {
        missing: DiagnosticKind::KDelegateOperatorMissing,
        none_applicable: DiagnosticKind::KDelegateOperatorNoneApplicable,
        return_type_mismatch: DiagnosticKind::KDelegateOperatorReturnTypeMismatch,
    };
    /// The codes of a class-level (member) delegated property.
    pub const MEMBER: Self = Self {
        missing: DiagnosticKind::KDelegatedPropertyMemberOperatorMissing,
        none_applicable: DiagnosticKind::KDelegatedPropertyMemberOperatorNoneApplicable,
        return_type_mismatch: DiagnosticKind::KDelegatedPropertyMemberOperatorReturnTypeMismatch,
    };
}

/// An extension that takes the arity of a convention call.
pub struct Extension<'db> {
    /// The receiver type it declares.
    pub formal: Type<'db>,
    /// Its result on the call's receiver.
    pub result: Type<'db>,
    /// The function, `None` for a local value of a function type.
    pub candidate: Option<Candidate<'db>>,
    /// Whether an operator can call it.
    pub operator: bool,
    /// Value parameters of a local extension, whose candidate is absent.
    pub local_params: Vec<Type<'db>>,
}

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by `super::convention_receiver_context` for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
pub enum OperatorLookup<'db> {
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

/// The type that declares `candidate`, a method.
pub fn declaring_type<'db>(candidate: &Candidate<'db>) -> Option<TypeId<'db>> {
    match candidate.name {
        vlie_name_resolution::ResolvedName::Member { owner, .. } => Some(owner),
        _ => None,
    }
}

/// How many extension functions of source files `name` means at the expression
/// `at`, whatever their receivers.
pub fn extensions_named<'db>(ctx: &InferenceContext<'db>, at: ExprId<'db>, name: &str) -> usize {
    let scopes = &ctx.bwsm.scopes;
    let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
    vlie_name_resolution::resolve_callee_in_body(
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
        vlie_inference_context::utils::source_function(ctx, found)
            .is_some_and(|(_, function)| function.receiver_type.is_some())
    })
    .count()
}

/// `kotlin.reflect.KProperty<*>` when resolvable in the current view.
pub fn kproperty_star_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let tid = vlie_declaration_index::resolve_type_id_in_view(
        ctx.db,
        ctx.view,
        "kotlin.reflect",
        "KProperty",
    )?;
    Some(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([vlie_type_model::TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Push an `K06015 ConventionCallAmbiguity` diagnostic for `operator_name`
/// resolving to two or more applicable candidates on a receiver-type closure.
/// Shared by the delegate-operator facet here (`getValue`/`setValue`) and the `super::convention_receiver_context` facets (`iterator`/
/// `hasNext`/`next`/`componentN`) — all report under the same umbrella code.
pub fn push_ambiguity_error<'db>(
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

/// Push a delegate-operator-contract diagnostic of `kind` with `args`.
pub fn push_contract_error<'db>(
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

/// Whether an extension of `one` is as specific as one of `other`: every
/// receiver of the first is one of the second. A receiver type that names a
/// type parameter isn't compared, and counts as specific enough.
pub fn receiver_is_as_specific<'db>(
    ctx: &InferenceContext<'db>,
    checker: &mut SubtypeChecker<'db>,
    one: Type<'db>,
    other: Type<'db>,
) -> bool {
    one == other
        || one.has_type_param(ctx.db)
        || other.has_type_param(ctx.db)
        || checker.is_subtype(one, other)
}

/// Record `functions` as ones the delegated property of `delegate` calls.
pub fn record_delegate_operators<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate: ExprId<'db>,
    functions: Vec<(TypeId<'db>, u32)>,
) {
    ctx.delegate_operators
        .entry(delegate)
        .or_default()
        .extend(functions);
}

/// The selected factory's return type supplies the class arguments of the
/// getter constraint. The generic solver reduces this actual relation in
/// the same system as the factory's value parameters.
pub fn return_constraint<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    factory_result: Type<'db>,
) -> Option<(Type<'db>, Type<'db>)> {
    let DelegateConstraint::Resolved {
        base: declared_base,
        getter_result,
        property_type,
    } = *ctx.delegate_constraints.get(&expr)?
    else {
        return None;
    };
    let TypeKind::Applied { base, args, .. } = factory_result.kind(ctx.db) else {
        return None;
    };
    if *base != declared_base {
        return None;
    }
    let arguments = vlie_inference_context::context::type_args_as_types(ctx.db, *base, args);
    let getter = vlie_inference_context::context::substitute_owner_type_params(
        ctx.db,
        *base,
        getter_result,
        &arguments,
        None,
    );
    Some((getter, property_type))
}

/// K2's delegate-resolution session shares the outer constraint system
/// for a resolvable call or access. A receiver value such as `this` has
/// no candidate of its own to complete in delegate mode.
pub fn shares_delegate_constraints<'db>(
    ctx: &InferenceContext<'db>,
    delegate: ExprId<'db>,
) -> bool {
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
        if vlie_inference_context::utils::type_contains_any_postponed(ctx, ty))
}
