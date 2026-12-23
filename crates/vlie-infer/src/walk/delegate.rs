// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin delegated-property operator-convention resolution (`by <expr>`).
//!
//! Resolves `getValue`/`setValue`/`provideDelegate` — the delegate accessor
//! contract — over the delegate expression's inferred type, including
//! extension functions in scope. Shared by both the local (function-body)
//! case (`K16006`, `K16014`, `K16015`, driven by the ordinary body walk in `walk::flow`) and the
//! class-level (member) case (`K16007`, `K16016`, `K16017`, `super::member_delegate`, which types
//! just the delegate subexpression out of the class's constructor-init body
//! instead of running the full body walk over every member initializer).
//! The caller passes a `DelegateContractKinds` so the two cases report under
//! their own cards.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::ExprId;
use vlie_resolve::{Namespace, ResolvedName, resolve_name_in_body};
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, Receiver, Site};
use super::overload::resolve_call_return_type;

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by [`super::convention`] for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
pub(super) enum OperatorLookup<'db> {
    /// No member or in-scope extension of this name exists on the receiver.
    Missing,
    /// Candidates exist by name, but none has the convention's required arity.
    NoneApplicable,
    /// An applicable candidate was found; carries its resolved return type.
    Found(InferTy<'db>),
    /// Two or more candidates in the receiver's own member/supertype closure
    /// have the convention's required arity, with no way to prefer one.
    Ambiguous,
}

/// The `(value-parameter count, is_vararg)` of a `Member`/`Extension`
/// candidate's underlying function, read directly from the item tree or the
/// class file, since the arity-only check here does not need resolved
/// parameter *types*. A library function with a default value counts as
/// flexible too.
fn member_arity<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<(usize, bool)> {
    use vlie_def::{MemberItem, class_item_for_fqn};
    let DeclOrigin::Source(file_id) = owner.origin(ctx.db) else {
        let decl = ctx.type_decl(owner);
        if decl.is_kotlin_class(ctx.db) {
            let params = &decl
                .kotlin_member(member_index)?
                .function()?
                .value_parameters;
            let flexible = params
                .iter()
                .any(|p| p.declares_default || p.vararg_element_type.is_some());
            return Some((params.len(), flexible));
        }
        return Some((decl.member_param_count(ctx.db, member_index)?, false));
    };
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let cls = class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
    let member = cls.members.get(member_index as usize)?;
    let MemberItem::Method(m) = member else {
        return None;
    };
    let is_vararg = m
        .params
        .last()
        .map(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG))
        .unwrap_or(false);
    Some((m.params.len(), is_vararg))
}

/// The `(value-parameter count, is_vararg)` of a `TopLevelFn` candidate.
fn toplevel_fn_arity<'db>(
    ctx: &InferenceContext<'db>,
    file: vlie_common::FileId,
    item_index: u32,
) -> Option<(usize, bool)> {
    use vlie_def::Item;
    let sf = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(sf);
    let Item::Function(f) = tree.items.get(item_index as usize)? else {
        return None;
    };
    let is_vararg = f
        .params
        .last()
        .map(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG))
        .unwrap_or(false);
    Some((f.params.len(), is_vararg))
}

/// Resolve `name` (a delegate-operator convention) over `receiver`: direct and
/// inherited members of the receiver's class first, falling back to scope-based
/// resolution at `scope` (the same fallback order `infer_call_combine` uses for
/// an ordinary `receiver.name(...)` call) so in-scope extension functions are
/// found too. `required_arity` is the convention's fixed value-parameter count
/// (2 for `getValue`/`provideDelegate`, 3 for `setValue`) — a `vararg`/defaulted
/// candidate is treated as flexible-arity and always counts as applicable,
/// mirroring K18002's arity-check soundness rule.
///
/// Ambiguity ([`OperatorLookup::Ambiguous`]) is decided only over the
/// receiver-scoped member closure (`members_over_type_closure`) — every
/// candidate there is a verified member of `receiver`'s own type or its
/// transitive supertypes, so two arity-applicable candidates (e.g. inherited
/// from two unrelated supertypes, per that function's own doc comment) are a
/// genuine convention-call ambiguity. The scope-based fallback below is a bare
/// name lookup (locals, the enclosing function's own extension receiver,
/// enclosing-class members, same-file top-level functions, the import map) —
/// it does not verify a candidate's receiver is compatible with `receiver` at
/// all, so two same-name candidates found there are not necessarily both
/// applicable to `receiver`; counting them towards ambiguity would risk a false
/// report (e.g. two unrelated same-name top-level extension functions in one
/// file, only one of which the actual receiver satisfies). That fallback keeps
/// its original first-applicable-wins behavior.
pub(super) fn lookup_operator<'db>(
    ctx: &InferenceContext<'db>,
    scope: vlie_hir::ScopeIdx<'db>,
    receiver: Type<'db>,
    name: &str,
    required_arity: usize,
) -> OperatorLookup<'db> {
    let TypeKind::Applied {
        base: receiver_class,
        ..
    } = receiver.kind(ctx.db)
    else {
        return OperatorLookup::Missing;
    };
    let from_file = ctx.func.file(ctx.db);
    let receiver_members: Vec<ResolvedName<'db>> =
        vlie_resolve::members_over_type_closure(ctx.db, *receiver_class, name, from_file)
            .into_iter()
            .filter(|member| !is_library_accessor(ctx, member))
            .collect();

    let check_ambiguity = !receiver_members.is_empty();
    let candidates: Vec<ResolvedName<'db>> = if check_ambiguity {
        receiver_members
    } else {
        resolve_name_in_body(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            Namespace::Value,
            &crate::InferredSupertypes,
        )
        .into_iter()
        .filter(|cand| {
            matches!(
                cand,
                ResolvedName::Member { .. }
                    | ResolvedName::Extension { .. }
                    | ResolvedName::TopLevelFn { .. }
            ) && !extends_another_type(ctx, cand, receiver)
        })
        .collect()
    };

    if candidates.is_empty() {
        return OperatorLookup::Missing;
    }

    let mut applicable: Vec<&ResolvedName<'db>> = Vec::new();
    for cand in &candidates {
        let arity = match cand {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => member_arity(ctx, *owner, *member_index),
            ResolvedName::TopLevelFn { file, item_index } => {
                toplevel_fn_arity(ctx, *file, *item_index)
            }
            _ => None,
        };
        let Some((params, is_vararg)) = arity else {
            continue;
        };
        if !(is_vararg || params == required_arity) {
            continue;
        }
        if !check_ambiguity {
            let result = resolve_call_return_type(ctx, cand, &[], None);
            return OperatorLookup::Found(without_type_variables(ctx, result));
        }
        applicable.push(cand);
    }

    let not_overridden: Vec<&ResolvedName<'db>> = applicable
        .iter()
        .copied()
        .filter(|member| !declared_again_below(ctx, member, &applicable, receiver))
        .collect();
    match not_overridden[..] {
        [] => OperatorLookup::NoneApplicable,
        [member] => OperatorLookup::Found(member_result(ctx, member, receiver)),
        // Methods of one signature from two library types are one inherited
        // member, and the arity alone doesn't tell them from overloads.
        _ if not_overridden
            .iter()
            .any(|member| is_library_member(ctx, member)) =>
        {
            OperatorLookup::Found(ctx.error_ty())
        }
        _ => OperatorLookup::Ambiguous,
    }
}

/// Whether a class of the hierarchy of `receiver` that inherits from the
/// owner of `member` declares one of the `applicable` members too, which
/// overrides it: the operators compared take the same number of parameters.
fn declared_again_below<'db>(
    ctx: &InferenceContext<'db>,
    member: &ResolvedName<'db>,
    applicable: &[&ResolvedName<'db>],
    receiver: Type<'db>,
) -> bool {
    let owner_of = |member: &ResolvedName<'db>| match *member {
        ResolvedName::Member { owner, .. } => Some(owner),
        _ => None,
    };
    let class_of = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    let supertypes =
        |ty: Type<'db>| crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty);
    let Some(owner) = owner_of(member) else {
        return false;
    };
    applicable
        .iter()
        .filter_map(|other| owner_of(other))
        .filter(|&other| other != owner)
        .any(|other| {
            std::iter::once(receiver)
                .chain(supertypes(receiver).iter().copied())
                .find(|&ty| class_of(ty) == Some(other))
                .is_some_and(|ty| supertypes(ty).iter().any(|&s| class_of(s) == Some(owner)))
        })
}

/// Whether `candidate` is an extension of a library's file facade that
/// doesn't extend the type of `receiver`, as `kotlin.getValue` extends only
/// `Lazy`.
fn extends_another_type<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> bool {
    let mut candidates = smallvec::smallvec![candidate.clone()];
    super::call::filter_library_receivers(ctx, &mut candidates, Some(receiver));
    candidates.is_empty()
}

/// Whether `member` is declared in a class file.
fn is_library_member<'db>(ctx: &InferenceContext<'db>, member: &ResolvedName<'db>) -> bool {
    matches!(member, ResolvedName::Member { owner, .. }
        if matches!(owner.origin(ctx.db), DeclOrigin::Bytecode))
}

/// Whether `member` is a library's Kotlin property accessor, which no
/// operator call names: the getter of `Lazy.value` compiles to `getValue`.
fn is_library_accessor<'db>(ctx: &InferenceContext<'db>, member: &ResolvedName<'db>) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = member
    else {
        return false;
    };
    is_library_member(ctx, member)
        && ctx
            .type_decl(*owner)
            .kotlin_member(*member_index)
            .is_some_and(|member| member.function().is_none())
}

/// The result of the operator function `member` called on `receiver`, whose
/// type arguments the class's type variables take. It is read only to check
/// or type the convention, which kotlinc does without asking an omitted
/// return type for the function's body, so no implicit-return edge is
/// recorded.
fn member_result<'db>(
    ctx: &InferenceContext<'db>,
    member: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> InferTy<'db> {
    let site = Site::Receiver(Receiver::written(receiver));
    let result = match Candidate::of(ctx, member, site) {
        Some(function) => InferTy::Resolved(function.result.probe()),
        None => resolve_call_return_type(ctx, member, &[], None),
    };
    // A receiver written without its type arguments leaves the class's type
    // variables unsolved.
    let raw = matches!(receiver.kind(ctx.db), TypeKind::Applied { args, .. } if args.is_empty())
        && super::flow::base_is_generic(ctx, receiver);
    if raw {
        without_type_variables(ctx, result)
    } else {
        result
    }
}

/// `result`, or the error type when it names a type variable of the function
/// or class that declares it, which means nothing where the operator is used.
fn without_type_variables<'db>(ctx: &InferenceContext<'db>, result: InferTy<'db>) -> InferTy<'db> {
    match result {
        InferTy::Resolved(ty) if ty.has_type_param(ctx.db) => ctx.error_ty(),
        result => result,
    }
}

/// The three delegate-operator-contract codes of one delegated-property
/// scope: a local (function-body) property reports under
/// [`DelegateContractKinds::LOCAL`] (`K16006`, `K16014`, `K16015`), a class-level
/// (member) one under [`DelegateContractKinds::MEMBER`] (`K16007`, `K16016`,
/// `K16017`).
#[derive(Clone, Copy)]
pub(super) struct DelegateContractKinds {
    /// The delegate has no such convention function.
    missing: DiagnosticKind,
    /// The delegate has the convention function, but no call fits.
    none_applicable: DiagnosticKind,
    /// `getValue` returns no value of the declared type, or `setValue`
    /// something other than `Unit`.
    return_type_mismatch: DiagnosticKind,
}

impl DelegateContractKinds {
    /// The codes of a function-body (local) delegated property.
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

/// Push a delegate-operator-contract diagnostic of `kind` for `operator_name`.
fn push_contract_error<'db>(
    ctx: &mut InferenceContext<'db>,
    kind: DiagnosticKind,
    range: rowan::TextRange,
    operator_name: &str,
) {
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        kind,
        range,
        [SmolStr::new(operator_name)],
    ));
}

/// Push the report of `kinds` that `operator_name` returns `actual` where the
/// contract asks for `expected`.
fn push_return_type_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    kinds: DelegateContractKinds,
    range: rowan::TextRange,
    operator_name: &str,
    actual: &str,
    expected: &str,
) {
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        kinds.return_type_mismatch,
        range,
        [operator_name, actual, expected].map(SmolStr::new),
    ));
}

/// Push an `K06015 ConventionCallAmbiguity` diagnostic for `operator_name`
/// resolving to two or more applicable candidates on a receiver-type closure.
/// Shared by the delegate-operator facet here (`getValue`/`setValue`/
/// `provideDelegate`) and the [`super::convention`] facets (`iterator`/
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
/// cards the contract violations are reported under — the local
/// (function-body) or the class-level (member) delegate codes.
///
/// `delegate_expr` must already be typed (`ctx.expr_ty` resolvable). Returns
/// `None` when the delegate's own type does not resolve (soundness bottom — the
/// contract cannot be checked without a concrete receiver type, so this stays
/// silent rather than guessing) or when `provideDelegate`/`getValue` resolution
/// could not determine a return type; the caller falls back to the property's
/// declared type (if any) or an error type.
pub(super) fn check_delegate_contract<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    is_mutable: bool,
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
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&delegate_expr)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);

    // `provideDelegate(thisRef, property): OperatorDelegate`, if present and
    // applicable, redirects `getValue`/`setValue` resolution to its return
    // type instead of the delegate expression's own type.
    let effective_type = match lookup_operator(ctx, scope, delegate_type, "provideDelegate", 2) {
        OperatorLookup::Found(InferTy::Resolved(provided))
            if matches!(provided.kind(ctx.db), TypeKind::Applied { .. }) =>
        {
            provided
        }
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, "provideDelegate");
            delegate_type
        }
        _ => delegate_type,
    };

    let get_ty = match lookup_operator(ctx, scope, effective_type, "getValue", 2) {
        OperatorLookup::Missing => {
            push_contract_error(ctx, kinds.missing, range, "getValue");
            None
        }
        OperatorLookup::NoneApplicable => {
            push_contract_error(ctx, kinds.none_applicable, range, "getValue");
            None
        }
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, "getValue");
            None
        }
        OperatorLookup::Found(ty) => Some(ty),
    };

    if is_mutable {
        match lookup_operator(ctx, scope, effective_type, "setValue", 3) {
            OperatorLookup::Missing => {
                push_contract_error(ctx, kinds.missing, range, "setValue");
            }
            OperatorLookup::NoneApplicable => {
                push_contract_error(ctx, kinds.none_applicable, range, "setValue");
            }
            OperatorLookup::Ambiguous => {
                push_ambiguity_error(ctx, range, "setValue");
            }
            OperatorLookup::Found(InferTy::Resolved(ret)) => {
                let is_unit = match ret.kind(ctx.db) {
                    TypeKind::Unit | TypeKind::Error => true,
                    TypeKind::Applied { base, .. } => base.is(ctx.db, WellKnownType::KotlinUnit),
                    _ => false,
                };
                if !is_unit {
                    let shown = ctx.type_printer().display_type(ret);
                    push_return_type_mismatch(ctx, kinds, range, "setValue", &shown, "Unit");
                }
            }
            OperatorLookup::Found(_) => {}
        }
    }

    get_ty
}

/// Reports under `kinds` a delegate whose `getValue` returns `actual`, which
/// a property declared as `declared` can't hold. A type with an unknown part
/// or a type variable the lookup left unsolved, and a generic class, whose
/// type arguments kotlinc infers from the property, say nothing.
pub(super) fn check_get_value_result<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    kinds: DelegateContractKinds,
    declared: &InferTy<'db>,
    actual: &InferTy<'db>,
) {
    let (&InferTy::Resolved(declared), &InferTy::Resolved(actual)) = (declared, actual) else {
        return;
    };
    let undecided = |ty: Type<'db>| {
        ty.has_error(ctx.db) || ty.has_type_param(ctx.db) || super::flow::base_is_generic(ctx, ty)
    };
    if undecided(declared)
        || undecided(actual)
        || SubtypeChecker::new(ctx.db, ctx.view).is_assignable(actual, declared)
    {
        return;
    }
    let printer = ctx.type_printer();
    let (want, got) = (printer.display_type(declared), printer.display_type(actual));
    let range = ctx.expr_diagnostic_range(delegate_expr);
    push_return_type_mismatch(ctx, kinds, range, "getValue", &got, &want);
}
