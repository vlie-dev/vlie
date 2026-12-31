// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The function a Kotlin operator calls by convention.
//!
//! An operator calls a function declared `operator` (Kotlin specification,
//! "Operator overloading"): a member of its receiver's type, or else an
//! extension of the nearest scope with one that takes the call. A function
//! without the modifier is no candidate, so it hides none, and a tier whose
//! candidates take the call without one being the most specific makes it
//! ambiguous rather than leave it to the next tier. An operator that selects
//! no one function resolves to nothing, and is reported at the operator
//! ([`super::operator_report`]).

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;

use super::call::ReceiverCall;
use super::candidate::{Candidate, Receiver, Site};
use super::func::CallCandidates;
use super::kotlin_call::{KotlinChoice, KotlinSelection};
use super::overload::Applicability;
use super::receivers::Reached;

/// What an operator's call selects.
pub(super) enum Selection<'db> {
    /// The one function that takes it.
    Unique(Box<Selected<'db>>),
    /// Several functions, none of them the most specific.
    Ambiguous,
    /// No function.
    Absent(Miss<'db>),
    /// What inference can't tell, as an operand's type isn't known.
    Unknown,
}

/// The function an operator calls, as its receiver reaches it.
pub(super) enum Selected<'db> {
    /// A member of the class type `site`, declared in the enclosing type
    /// `outer`.
    Member {
        candidate: Candidate<'db>,
        site: Type<'db>,
        outer: Option<Type<'db>>,
    },
    /// An extension on a value of type `receiver`.
    Extension {
        candidate: Candidate<'db>,
        receiver: Type<'db>,
    },
    /// A function a body declares, which no declaration index names.
    Local(Candidate<'db>),
}

/// Why no function takes an operator's call.
pub(super) enum Miss<'db> {
    /// The only functions that take it lack the `operator` modifier.
    NotOperator,
    /// The function that takes it isn't visible here.
    Invisible(ResolvedName<'db>),
    /// Operator functions of the receiver don't take the arguments.
    Arguments(Inapplicable),
    /// The receiver has no operator function of the name.
    Receiver,
}

/// The operator functions of a receiver that don't take a call's arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Inapplicable {
    /// One member.
    OneMember,
    /// One extension.
    OneExtension,
    /// Several functions.
    Several,
}

/// Select the function that the operator call `call` on `operand`, a value of
/// type `receiver`, calls.
pub(super) fn select<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    operand: ExprId<'db>,
    receiver: &InferTy<'db>,
) -> Selection<'db> {
    Search::new(ctx, call, operand).select(receiver)
}

/// Select the function that `call`, which a compiler plugin writes, calls on
/// `operand`, a value of type `receiver`: as [`select`], but of the functions
/// of the name whether or not they are declared `operator`.
pub(super) fn select_function<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    operand: ExprId<'db>,
    receiver: &InferTy<'db>,
) -> Selection<'db> {
    let search = Search {
        any_function: true,
        ..Search::new(ctx, call, operand)
    };
    search.select(receiver)
}

/// The functions among which the operator call `expr_id` of `method_name` on
/// `operand`, a value of type `receiver`, selects, before its callback
/// arguments are typed: the operator members of the first class of the
/// receiver with one that takes the call, else the operator extensions that
/// take it. Where no operator function does, the functions that lack only the
/// modifier stand in, as kotlinc reports the modifier on the one it resolves.
pub(super) fn callback_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    operand: ExprId<'db>,
    receiver: &InferTy<'db>,
) -> CallCandidates<'db> {
    let arg_tys = argument_types(ctx, args);
    let call = ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    if is_unknown(ctx.db, receiver) {
        return CallCandidates::Functions(Vec::new());
    }
    let receiver = super::overload::arg_type(ctx, receiver);
    let search = Search::new(ctx, &call, operand);
    let found = search.callable(receiver);
    if let Some(operators) = found.operators {
        return operators;
    }
    // `a += b` calls an operator `plus` before a `plusAssign` that lacks the
    // modifier.
    if let Expr::CompoundAssign { op, .. } = ctx.bwsm.body.exprs[expr_id]
        && let Some((assign, plain)) = super::assign_operator::operator_names(op)
        && assign.as_str() == method_name
    {
        let call = ReceiverCall {
            method_name: plain.as_str(),
            ..call
        };
        if Search::new(ctx, &call, operand)
            .callable(receiver)
            .operators
            .is_some()
        {
            return CallCandidates::Functions(Vec::new());
        }
    }
    found
        .plain
        .unwrap_or_else(|| CallCandidates::Functions(Vec::new()))
}

/// Whether nothing is known of the type `ty`.
pub(super) fn is_unknown<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    match ty {
        InferTy::Resolved(ty) => matches!(ty.kind(db), TypeKind::Error),
        InferTy::Var(_) => true,
        _ => false,
    }
}

/// Whether a Kotlin operator can call the function `name`: a Kotlin one
/// declared `operator`, an override of such a function, which inherits the
/// modifier, or a Java method, which has no modifier to state it.
pub(super) fn is_operator<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    let Some((owner, member_index)) = super::call::called_member(ctx, name) else {
        // A script's function belongs to no facade class.
        if let Some((_, function)) = super::extension::source_function(ctx, name) {
            return function.modifiers.contains(Modifiers::OPERATOR);
        }
        // A local function's declaration keeps no modifiers.
        return matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. });
    };
    let Some(modifiers) = ctx.method_modifiers(owner, member_index) else {
        return false;
    };
    modifiers.contains(Modifiers::OPERATOR)
        || !is_kotlin_function(ctx, owner, member_index)
        || (modifiers.contains(Modifiers::OVERRIDE) && overrides_operator(ctx, owner, member_index))
}

/// Whether `function` is a Java method. A Java method whose signature a
/// convention rejects is no operator to kotlinc, which reports the missing
/// modifier beside the result type's error.
pub(super) fn is_java_method<'db>(ctx: &InferenceContext<'db>, function: &Selected<'db>) -> bool {
    function
        .member(ctx)
        .is_some_and(|(owner, member_index)| !is_kotlin_function(ctx, owner, member_index))
}

/// Whether Kotlin code declares the method `member_index` of `owner`. A
/// Kotlin class file tells it by its metadata.
fn is_kotlin_function<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .is_some_and(|file| file.language(ctx.db).is_kotlin()),
        DeclOrigin::Bytecode => ctx.type_decl(owner).kotlin_member(member_index).is_some(),
        // A body's own class, and the body is Kotlin.
        _ => true,
    }
}

/// Whether the method `member_index` of `owner` overrides one an operator can
/// call. A supertype that didn't resolve may declare it.
///
/// `parameterized_supertypes` already returns the transitive supertype closure
/// with cycle protection, so checking each ancestor's direct `operator`
/// modifier (or Java origin) without recursing avoids stack overflow on cyclic
/// hierarchies and exponential blowup on diamond hierarchies.
fn overrides_operator<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let Some((name, arity)) = method_shape(ctx, owner, member_index) else {
        return false;
    };
    let site = super::resolve::identity_class_type(ctx, owner);
    if !super::resolve::supertypes_fully_resolved(ctx, site) {
        return true;
    }
    let sub_name = ResolvedName::Member {
        owner,
        member_index,
    };
    let sub_candidate = Candidate::of(ctx, &sub_name, Site::Receiver(Receiver::written(site)));
    let sub_erased: Option<Vec<Type<'db>>> = sub_candidate.as_ref().map(|candidate| {
        candidate
            .params
            .iter()
            .map(|&param| super::overload::erasure(ctx, param))
            .collect()
    });
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, site)
        .iter()
        .filter_map(|&sup_ty| match sup_ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } if *base != owner => Some((sup_ty, *base)),
            _ => None,
        })
        .any(|(sup_ty, base)| {
            super::call::declared_methods_named(ctx, base, &name)
                .into_iter()
                .any(|index| {
                    let is_direct_operator = ctx.method_modifiers(base, index).is_some_and(|m| {
                        m.contains(Modifiers::OPERATOR) || !is_kotlin_function(ctx, base, index)
                    });
                    if !is_direct_operator {
                        return false;
                    }
                    if !method_shape(ctx, base, index).is_some_and(|(_, other)| other == arity) {
                        return false;
                    }
                    let (Some(sub), Some(sub_params)) = (&sub_candidate, &sub_erased) else {
                        return true;
                    };
                    let sup_name = ResolvedName::Member {
                        owner: base,
                        member_index: index,
                    };
                    let sup_site = Site::Receiver(Receiver {
                        ty: sup_ty,
                        whole: site,
                        written: Some(site),
                    });
                    let Some(sup) = Candidate::of(ctx, &sup_name, sup_site) else {
                        return true;
                    };
                    let sup_params: Vec<Type<'db>> = sup
                        .params
                        .iter()
                        .map(|&param| super::overload::erasure(ctx, param))
                        .collect();
                    super::kotlin_call::same_override_parameters(
                        ctx,
                        (sub, sub_params),
                        (&sup, &sup_params),
                    )
                })
        })
}

/// The name of the method `member_index` of `owner` and the number of its
/// parameters.
fn method_shape<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<(smol_str::SmolStr, usize)> {
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(method) => {
                Some((method.name.as_str().into(), method.params.len()))
            }
            _ => None,
        };
    }
    let member = ctx.type_decl(owner).member(ctx.db, member_index)?;
    match &member.kind {
        MemberDeclKind::Method { params, .. } => Some((member.name.as_str().into(), params.len())),
        _ => None,
    }
}

/// Hashable key for caching [`Search::extension_candidate`] per [`Reached`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ExtensionCacheKey<'db> {
    Local(vlie_hir::BindingId<'db>),
    Captured(vlie_hir::FunctionLoc<'db>, vlie_hir::BindingId<'db>),
    Member(TypeId<'db>, u32, Option<Type<'db>>),
    Extension(TypeId<'db>, u32, Option<Type<'db>>),
    TopLevelFn(vlie_common::FileId, u32),
}

fn extension_cache_key<'db>(name: &Reached<'db>) -> Option<ExtensionCacheKey<'db>> {
    let dispatch = name.dispatch_type();
    Some(match name.name {
        ResolvedName::Local(binding) => ExtensionCacheKey::Local(binding),
        ResolvedName::Captured { owner, binding } => ExtensionCacheKey::Captured(owner, binding),
        ResolvedName::Member {
            owner,
            member_index,
        } => ExtensionCacheKey::Member(owner, member_index, dispatch),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => ExtensionCacheKey::Extension(receiver, member_index, dispatch),
        ResolvedName::TopLevelFn { file, item_index } => {
            ExtensionCacheKey::TopLevelFn(file, item_index)
        }
        _ => return None,
    })
}

/// The search for the function that one operator call calls.
struct Search<'a, 'db> {
    ctx: &'a InferenceContext<'db>,
    call: &'a ReceiverCall<'a, 'db>,
    /// The operand that receives the call.
    operand: ExprId<'db>,
    arg_types: Vec<Type<'db>>,
    /// Whether a function without the `operator` modifier takes the call.
    any_function: bool,
    extension_cache: RefCell<FxHashMap<ExtensionCacheKey<'db>, Option<(Candidate<'db>, bool)>>>,
}

impl<'a, 'db> Search<'a, 'db> {
    fn new(
        ctx: &'a InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        operand: ExprId<'db>,
    ) -> Self {
        let arg_types = call
            .arg_tys
            .iter()
            .map(|ty| super::overload::arg_type(ctx, ty))
            .collect();
        Self {
            ctx,
            call,
            operand,
            arg_types,
            any_function: false,
            extension_cache: RefCell::new(FxHashMap::default()),
        }
    }

    /// Whether the call can call the function `name`.
    fn takes(&self, name: &ResolvedName<'db>) -> bool {
        self.any_function || is_operator(self.ctx, name)
    }

    /// The selection on a value of type `receiver`.
    fn select(&self, receiver: &InferTy<'db>) -> Selection<'db> {
        let ctx = self.ctx;
        if is_unknown(ctx.db, receiver)
            || self
                .call
                .args
                .iter()
                .zip(self.call.arg_tys)
                .any(|(expr, arg)| {
                    is_unknown(ctx.db, arg)
                        && !ctx.nested_calls.contains_key(expr)
                        && !super::kotlin_call::has_nested_branch_call(ctx, *expr)
                })
        {
            return Selection::Unknown;
        }
        let receiver = super::overload::arg_type(ctx, receiver);
        if matches!(receiver.kind(ctx.db), TypeKind::Never) {
            return Selection::Unknown;
        }
        super::unstable_smartcast::search(ctx, self.call.args, self.call.arg_tys, |arg_tys| {
            let call = ReceiverCall {
                arg_tys,
                ..*self.call
            };
            let found = Search {
                any_function: self.any_function,
                ..Search::new(ctx, &call, self.operand)
            }
            .on_value(receiver);
            matches!(found, Selection::Unique(_) | Selection::Ambiguous).then_some(found)
        })
        .unwrap_or_else(|| self.on_value(receiver))
    }

    /// [`Search::select`] for arguments of the types the call gives them.
    fn on_value(&self, receiver: Type<'db>) -> Selection<'db> {
        let ctx = self.ctx;
        if receiver.nullability(ctx.db) != Nullability::Nullable {
            return self.on(receiver);
        }
        // Only an extension takes null. Without one the call is unsafe and
        // calls what it would on a value.
        match self.extension(receiver) {
            Some(found) => found,
            None => self.on(crate::kotlin_view::non_null(ctx.db, ctx.view, receiver)),
        }
    }

    /// The selection on a value of type `receiver`, which isn't null.
    fn on(&self, receiver: Type<'db>) -> Selection<'db> {
        let ctx = self.ctx;
        let mut missed = Missed::default();
        if let Some(found) = self.member_across_bounds(receiver, &mut missed) {
            return found;
        }
        if let Some(found) = self.extension(receiver) {
            return found;
        }
        // An extension can take the arguments and a value of the receiver's
        // class while the type arguments the two infer disagree, which
        // inference doesn't weigh as kotlinc does.
        if !missed.plain {
            let takes =
                |name: &Reached<'db>| self.takes(name) && self.extension_takes_arguments(name);
            let taking = self.extensions(receiver, &takes);
            if !taking.is_empty() {
                let applies = |name: &Reached<'db>| self.extension_applies(name, receiver);
                if self.extensions(receiver, &applies).is_empty() {
                    if let [single] = taking.as_slice()
                        && let Some((candidate, true)) = self.extension_candidate(single)
                        && candidate.type_params.as_ref().is_some_and(|tp| {
                            vlie_hir::class_type_params(ctx.db, ctx.view, tp.owner)
                                .iter()
                                .any(|p| p.is_only_input_types)
                        })
                    {
                        return Selection::Unique(Box::new(Selected::Extension {
                            candidate,
                            receiver,
                        }));
                    }
                    return Selection::Unknown;
                }
            }
        }
        Selection::Absent(self.miss(receiver, missed))
    }

    /// The selection among the visible operator members across all
    /// [`super::receivers::member_classes`] of `receiver` in a single
    /// [`KotlinSelection`], `None` when none takes the call.
    fn member_across_bounds(
        &self,
        receiver: Type<'db>,
        missed: &mut Missed<'db>,
    ) -> Option<Selection<'db>> {
        let SiteMembers {
            members,
            operators,
            plain: _,
        } = self.members_of(receiver, Some(missed));
        if operators.is_empty() {
            return None;
        }
        let selection = self.among(operators);
        self.outcome(&selection, receiver, |candidate| {
            let (site, outer) = members
                .iter()
                .find(|(_, member)| member.candidate.name == candidate.name)
                .map_or((receiver, None), |(site, member)| (*site, member.outer));
            Selected::Member {
                candidate,
                site,
                outer,
            }
        })
    }

    /// The members across all [`super::receivers::member_classes`] of
    /// `receiver` of the call's name, those an operator can call apart from
    /// those that lack the modifier. When `missed` is `Some`, collects why
    /// members don't take the call.
    fn members_of(
        &self,
        receiver: Type<'db>,
        mut missed: Option<&mut Missed<'db>>,
    ) -> SiteMembers<'db> {
        let ctx = self.ctx;
        let classes = super::receivers::member_classes(ctx, receiver);
        let mut members =
            super::kotlin_call::members_of_classes(ctx, &classes, self.call.method_name, false);
        let mut operators = Vec::new();
        let mut plain = Vec::new();
        for (site, member) in &mut members {
            let TypeKind::Applied { base: site_id, .. } = site.kind(ctx.db) else {
                continue;
            };
            let mapped = self.map_arguments(&mut member.candidate);
            let candidate = &member.candidate;
            let hidden = matches!(candidate.name, ResolvedName::Member { owner, member_index }
                if super::resolve::kotlin_member_hidden(ctx, *site_id, owner, member_index));
            let operator = self.takes(&candidate.name);
            match (operator, hidden) {
                (true, false) => {
                    if let Some(missed) = missed.as_deref_mut() {
                        missed.members.push((candidate.clone(), mapped));
                    }
                    if mapped {
                        operators.push(candidate.clone());
                    }
                }
                (true, true) if mapped => {
                    if let Some(missed) = missed.as_deref_mut()
                        && missed.invisible.is_none()
                        && self.applies(candidate)
                    {
                        missed.invisible = Some(candidate.name.clone());
                    }
                }
                (false, false) if mapped => {
                    if let Some(missed) = missed.as_deref_mut()
                        && !missed.plain
                        && self.applies(candidate)
                    {
                        missed.plain = true;
                    }
                    plain.push(candidate.clone());
                }
                _ => {}
            }
        }
        SiteMembers {
            members,
            operators,
            plain,
        }
    }

    /// The functions of the call's name that take it on a value of type
    /// `receiver`. Only an extension takes null, so a nullable receiver
    /// without one calls what a value would.
    fn callable(&self, receiver: Type<'db>) -> Callable<'db> {
        let ctx = self.ctx;
        let mut found = Callable::default();
        let receiver = if receiver.nullability(ctx.db) == Nullability::Nullable {
            let extensions = self.applicable_extensions(receiver, true);
            if !extensions.is_empty() {
                found.operators = Some(CallCandidates::Extensions(extensions));
                return found;
            }
            crate::kotlin_view::non_null(ctx.db, ctx.view, receiver)
        } else {
            receiver
        };
        let members = self.members_of(receiver, None);
        if members.operators.iter().any(|c| self.takes_callbacks(c)) {
            found.operators = Some(CallCandidates::Functions(members.operators));
            return found;
        }
        if members.plain.iter().any(|c| self.takes_callbacks(c)) {
            found.plain = Some(CallCandidates::Functions(members.plain));
        }
        let extensions = self.applicable_extensions(receiver, true);
        if !extensions.is_empty() {
            found.operators = Some(CallCandidates::Extensions(extensions));
        } else if found.plain.is_none() {
            let extensions = self.applicable_extensions(receiver, false);
            found.plain =
                (!extensions.is_empty()).then_some(CallCandidates::Extensions(extensions));
        }
        found
    }

    /// The extensions of the nearest scope with one that takes the call on a
    /// value of type `receiver`, operator functions or those without the
    /// modifier as `operator` says.
    fn applicable_extensions(&self, receiver: Type<'db>, operator: bool) -> Vec<Candidate<'db>> {
        self.extensions(receiver, &|name| {
            is_operator(self.ctx, name) == operator
                && self.extension_applies(name, receiver)
                && self
                    .extension_candidate(name)
                    .is_none_or(|(candidate, _)| self.takes_callbacks(&candidate))
        })
        .iter()
        .filter_map(|name| {
            let (candidate, mapped) = self.extension_candidate(name)?;
            // The receiver solves the type parameters its callbacks take.
            mapped.then_some(Candidate {
                called_on: Some(receiver),
                ..candidate
            })
        })
        .collect()
    }

    /// The selection among the extensions of the nearest scope with one that
    /// takes the call on a value of type `receiver`, `None` when none does.
    fn extension(&self, receiver: Type<'db>) -> Option<Selection<'db>> {
        let ctx = self.ctx;
        let names = self.extensions(receiver, &|name| {
            self.takes(name) && self.extension_applies(name, receiver)
        });
        if names.is_empty() {
            return None;
        }
        if let [name] = &names[..]
            && let ResolvedName::Local(binding) = name.name
        {
            return super::call::local_extension(ctx, binding, self.call, Some(receiver))
                .map(|function| Selection::Unique(Box::new(Selected::Local(function))));
        }
        // Neither the overloads of a body's own functions nor those of the
        // body around a class are read as candidates.
        if names.iter().any(|name| {
            matches!(
                name.name,
                ResolvedName::Local(_) | ResolvedName::Captured { .. }
            )
        }) {
            return Some(Selection::Unknown);
        }
        let selection = self.among(
            names
                .iter()
                .filter_map(|name| {
                    let (candidate, mapped) = self.extension_candidate(name)?;
                    mapped.then_some(candidate)
                })
                .collect(),
        );
        let found = self.outcome(&selection, receiver, |candidate| Selected::Extension {
            candidate,
            receiver,
        });
        match found {
            // Only a class type says which extensions take it.
            Some(Selection::Ambiguous)
                if !matches!(receiver.kind(ctx.db), TypeKind::Applied { .. }) =>
            {
                Some(Selection::Unknown)
            }
            found => found,
        }
    }

    /// The extension functions of the call's name that take a value of type
    /// `receiver` and that `accepts` takes, of the nearest scope with one.
    fn extensions(
        &self,
        receiver: Type<'db>,
        accepts: &dyn Fn(&Reached<'db>) -> bool,
    ) -> smallvec::SmallVec<[Reached<'db>; 1]> {
        let ctx = self.ctx;
        super::call::extensions_in_scope_matching(
            ctx,
            self.call.expr_id,
            self.call.method_name,
            receiver,
            &|name| {
                (match &name.name {
                    ResolvedName::Local(binding) => {
                        super::call::local_function(&ctx.bwsm, *binding).is_some()
                    }
                    ResolvedName::Captured { .. } => true,
                    _ => {
                        super::call::is_extension_function(ctx, name)
                            && super::extension::takes_value(ctx, name, receiver)
                    }
                }) && accepts(name)
            },
        )
    }

    /// Why no function takes the call on a value of type `receiver`, where
    /// `missed` says it of the members.
    fn miss(&self, receiver: Type<'db>, missed: Missed<'db>) -> Miss<'db> {
        let ctx = self.ctx;
        if let Some(name) = missed.invisible {
            return Miss::Invisible(name);
        }
        let plain =
            |name: &Reached<'db>| !self.takes(name) && self.extension_applies(name, receiver);
        if missed.plain || !self.extensions(receiver, &plain).is_empty() {
            return Miss::NotOperator;
        }
        if missed.members.is_empty() {
            let hidden = super::call::hidden_extensions_in_scope(
                ctx,
                self.call.expr_id,
                self.call.method_name,
                receiver,
            );
            if let Some(name) = hidden.into_iter().find(|name| {
                let name = Reached::on_value(ctx, self.call.expr_id, name, receiver);
                self.takes(&name) && self.extension_applies(&name, receiver)
            }) {
                return Miss::Invisible(name);
            }
        }
        let extensions: Vec<_> = self
            .extensions(receiver, &|name| self.takes(name))
            .iter()
            .filter_map(|name| self.extension_candidate(name))
            .collect();
        // kotlinc reports the functions that fail last: one that argument
        // mapping rules out doesn't count beside one that it doesn't.
        let of_shape = |functions: &[(Candidate<'db>, bool)]| {
            functions.iter().filter(|(_, mapped)| *mapped).count()
        };
        let reached = (of_shape(&missed.members), of_shape(&extensions));
        let failed = match reached {
            (0, 0) => (missed.members.len(), extensions.len()),
            reached => reached,
        };
        match failed {
            (0, 0) => Miss::Receiver,
            (1, 0) => Miss::Arguments(Inapplicable::OneMember),
            (0, 1) => Miss::Arguments(Inapplicable::OneExtension),
            _ => Miss::Arguments(Inapplicable::Several),
        }
    }

    fn among(&self, candidates: Vec<Candidate<'db>>) -> KotlinSelection<'db> {
        KotlinSelection::among(self.ctx, candidates, &self.arg_types, self.call.args)
    }

    /// Whether `candidate` takes the call's arguments.
    fn applies(&self, candidate: &Candidate<'db>) -> bool {
        self.among(vec![candidate.clone()])
            .applicable_candidate()
            .is_some()
    }

    /// Whether `candidate` takes the call before its callback arguments are
    /// typed. An untyped lambda fits any type, so its shape rules out the
    /// parameters that take no such function, as for a call by name.
    fn takes_callbacks(&self, candidate: &Candidate<'db>) -> bool {
        super::func::potentially_applicable(self.ctx, candidate, self.call.args)
            && self.applies(candidate)
    }

    /// Whether the extension `name` takes the call's arguments on a value of
    /// type `receiver`, which its type parameters are inferred from too.
    fn extension_applies(&self, name: &Reached<'db>, receiver: Type<'db>) -> bool {
        if !self.extension_takes_arguments(name) {
            return false;
        }
        let Some(formal) = Candidate::extension_function(self.ctx, name, name.site(self.ctx))
            .filter(Candidate::is_generic)
            .and_then(|function| function.params.first().copied())
        else {
            return true;
        };
        self.extension_candidate(name)
            .is_some_and(|(mut whole, mapped)| {
                if !mapped {
                    return false;
                }
                whole.params.insert(0, formal);
                let types: Vec<_> = std::iter::once(receiver)
                    .chain(self.arg_types.iter().copied())
                    .collect();
                let args: Vec<_> = std::iter::once(self.operand)
                    .chain(self.call.args.iter().copied())
                    .collect();
                KotlinSelection::among(self.ctx, vec![whole], &types, &args)
                    .applicable_candidate()
                    .is_some()
            })
    }

    /// Whether the extension `name` takes the call's arguments, whatever the
    /// value it is called on.
    fn extension_takes_arguments(&self, name: &Reached<'db>) -> bool {
        match &name.name {
            ResolvedName::Local(binding) => {
                super::call::local_extension(self.ctx, *binding, self.call, None).is_some()
            }
            ResolvedName::Captured { .. } => true,
            _ => self
                .extension_candidate(name)
                .is_some_and(|(candidate, mapped)| mapped && self.applies(&candidate)),
        }
    }

    fn extension_candidate(&self, name: &Reached<'db>) -> Option<(Candidate<'db>, bool)> {
        let key = extension_cache_key(name);
        if let Some(key) = key
            && let Some(cached) = self.extension_cache.borrow().get(&key)
        {
            return cached.clone();
        }
        let result =
            super::extension::candidate(self.ctx, self.call.expr_id, name).map(|mut candidate| {
                let mapped = self.map_arguments(&mut candidate);
                (candidate, mapped)
            });
        if let Some(key) = key {
            self.extension_cache
                .borrow_mut()
                .insert(key, result.clone());
        }
        result
    }

    fn map_arguments(&self, candidate: &mut Candidate<'db>) -> bool {
        // The value an indexed assignment stores goes to `set`'s last
        // parameter.
        let last_argument = if self.call.method_name == ConventionName::Set.as_str() {
            vlie_def::LastArgument::ToLastParameter
        } else {
            super::call::last_argument_of(self.ctx, self.call.expr_id)
        };
        super::kotlin_call::map_arguments(
            self.ctx,
            candidate,
            self.call.expr_id,
            self.call.args,
            last_argument,
        )
    }

    /// What `selection` on a value of type `receiver` says, `None` when no
    /// candidate applies.
    fn outcome(
        &self,
        selection: &KotlinSelection<'db>,
        receiver: Type<'db>,
        selected: impl FnOnce(Candidate<'db>) -> Selected<'db>,
    ) -> Option<Selection<'db>> {
        let choice = super::kotlin_call::kotlin_choice(
            self.ctx,
            selection,
            self.call.arg_tys,
            Some(receiver),
        );
        Some(match choice {
            KotlinChoice::None => return None,
            KotlinChoice::One(candidate) => {
                Selection::Unique(Box::new(selected(candidate.clone())))
            }
            KotlinChoice::Several => Selection::Ambiguous,
            KotlinChoice::Undecided => Selection::Unknown,
        })
    }
}

/// What can take an operator call before its callback is typed.
#[derive(Default)]
struct Callable<'db> {
    /// The operator functions of the first level with one that takes it.
    operators: Option<CallCandidates<'db>>,
    /// The functions that lack only the modifier.
    plain: Option<CallCandidates<'db>>,
}

/// The members across all class bounds of an operator call's name.
struct SiteMembers<'db> {
    /// Every member of the name paired with the receiver bound that reaches it.
    members: Vec<(Type<'db>, super::kotlin_call::ReceiverMember<'db>)>,
    /// The visible operator functions that argument mapping accepts.
    operators: Vec<Candidate<'db>>,
    /// The visible functions without the modifier that it accepts.
    plain: Vec<Candidate<'db>>,
}

/// What the members of a receiver's type say of a call none of them takes.
#[derive(Default)]
struct Missed<'db> {
    /// Whether one without the `operator` modifier takes it.
    plain: bool,
    /// One that would take it and that the body can't access.
    invisible: Option<ResolvedName<'db>>,
    /// The visible operator functions paired with whether argument mapping succeeded.
    members: Vec<(Candidate<'db>, bool)>,
}

impl<'db> Selected<'db> {
    /// An update receiver does not need its narrowing when the same
    /// operator can be called on the declared type. Keep a demand when
    /// the operator is available only through the narrowing. Return the
    /// selection on the declared type if the receiver was unstable.
    pub(super) fn settle_update_receiver(
        &self,
        ctx: &mut InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
        operand: ExprId<'db>,
    ) -> Option<Box<Self>> {
        let declared = ctx
            .in_progress
            .pending_local_smartcasts
            .get(&operand)?
            .declared;
        let name = self.resolved_name()?;
        let Selection::Unique(base) = select(ctx, call, operand, &InferTy::Resolved(declared))
        else {
            return None;
        };
        // Selection can recover a member on the non-null form of a
        // nullable receiver. That recovery does not prove applicability.
        if base.resolved_name() != Some(name)
            || (declared.nullability(ctx.db) == Nullability::Nullable
                && !matches!(&*base, Self::Extension { receiver, .. }
                    if receiver.nullability(ctx.db) == Nullability::Nullable))
        {
            return None;
        }
        super::unstable_smartcast::settle_for_target(ctx, operand, declared);
        (ctx.expr_ty(operand) == InferTy::Resolved(declared)).then_some(base)
    }

    /// The resolved declaration identity of the selected operator function,
    /// `None` for a local variable.
    pub(super) fn resolved_name(&self) -> Option<&ResolvedName<'db>> {
        match self {
            Selected::Member { candidate, .. } | Selected::Extension { candidate, .. } => {
                Some(&candidate.name)
            }
            Selected::Local(_) => None,
        }
    }

    /// The probed result type of the selected operator function without
    /// recording an implicit-return edge.
    pub(super) fn probed_result(&self) -> Type<'db> {
        match self {
            Selected::Member { candidate, .. }
            | Selected::Extension { candidate, .. }
            | Selected::Local(candidate) => candidate.result.probe(),
        }
    }

    /// The result type of calling this operator function on `call`, probed
    /// read-only without mutating inference state or recording an
    /// implicit-return edge.
    pub(super) fn probe_result_type(
        &self,
        ctx: &InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
        return_target: Option<Type<'db>>,
    ) -> InferTy<'db> {
        let (candidate, receiver, outer) = match self {
            Selected::Member {
                candidate, outer, ..
            } => (candidate, None, *outer),
            Selected::Extension {
                candidate,
                receiver,
            } => (candidate, Some(*receiver), None),
            Selected::Local(candidate) => return InferTy::Resolved(candidate.result.probe()),
        };
        let mut ty = candidate.result.probe();
        if let Some(own) = &candidate.type_params {
            let mut pairs: Vec<(Type<'db>, Type<'db>)> = Vec::new();
            if let Some(recv) = receiver
                && let Some(formal) = candidate.extended
            {
                pairs.push((formal, recv));
            }
            for (&param, arg) in candidate.params.iter().zip(call.arg_tys) {
                pairs.push((param, super::overload::arg_type(ctx, arg)));
            }
            let return_target = return_target
                .filter(|t| !t.has_error(ctx.db) && !t.has_solver_state(ctx.db))
                .map(|expected| (ty, expected));
            let problem = super::solve::Problem {
                call: None,
                owner: own.owner,
                declared_bounds: own.bounds.clone(),
                pairs,
                return_target,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: crate::infer::CompletionMode::Full,
                exceptions: super::solve::Exceptions {
                    throws: Vec::new(),
                    callbacks: Vec::new(),
                },
            };
            let solution = super::solve::solve(ctx, &problem);
            if !solution.inconsistent {
                let solved = solution.types_or_error(ctx.db);
                ty = super::call::substitute_type_params(ctx, own.owner, ty, &solved);
            }
        }
        if let Some(outer) = outer {
            ty = crate::context::substitute_enclosing(ctx.db, Some(outer), ty);
        }
        InferTy::Resolved(ty)
    }

    /// The class member that is the function, `None` for a local one.
    pub(super) fn member(&self, ctx: &InferenceContext<'db>) -> Option<(TypeId<'db>, u32)> {
        match self {
            Selected::Member { candidate, .. } | Selected::Extension { candidate, .. } => {
                super::call::called_member(ctx, &candidate.name)
            }
            Selected::Local(_) => None,
        }
    }

    /// Drop the report of each argument of `call` under an unstable smart
    /// cast that the function takes without it, and give the types the
    /// arguments then have.
    pub(super) fn settle_arguments(
        &self,
        ctx: &mut InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
    ) -> Vec<InferTy<'db>> {
        let candidate = match self {
            Selected::Member { candidate, .. } => candidate.clone(),
            Selected::Extension {
                candidate,
                receiver,
            } => Candidate {
                called_on: Some(*receiver),
                ..candidate.clone()
            },
            Selected::Local(candidate) => candidate.clone(),
        };
        super::unstable_smartcast::settle_arguments(
            ctx,
            call.expr_id,
            &candidate,
            call.args,
            call.arg_tys,
        )
    }

    /// The type of `call` as a call of the function on a value of type
    /// `receiver`, recorded as what the call resolves to.
    pub(super) fn type_call(
        self,
        ctx: &mut InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
        receiver: &InferTy<'db>,
    ) -> InferTy<'db> {
        super::call::begin_call(ctx, call.expr_id);
        match self {
            Selected::Local(function) => super::call::type_value_call(ctx, call, &function),
            Selected::Member {
                candidate,
                site,
                outer,
            } => {
                super::overload::maybe_emit_platform_coercion(ctx, call.expr_id, receiver);
                super::call::check_self_recursion(ctx, call.expr_id, &candidate.name);
                let result = super::call::type_selected_member(
                    ctx,
                    call.expr_id,
                    &candidate,
                    call.arg_tys,
                    call.args,
                    call.type_args,
                    Some(site),
                );
                match result {
                    Some(InferTy::Resolved(ty)) => {
                        InferTy::Resolved(crate::context::substitute_enclosing(ctx.db, outer, ty))
                    }
                    Some(ty) => ty,
                    None => ctx.error_ty(),
                }
            }
            Selected::Extension {
                candidate,
                receiver,
            } => {
                super::call::record_call_resolution(ctx, call.expr_id, &candidate.name);
                super::call::check_self_recursion(ctx, call.expr_id, &candidate.name);
                let name = candidate.name.clone();
                super::call::infer_call_result(
                    ctx,
                    call.expr_id,
                    None,
                    &Some(InferTy::Resolved(receiver)),
                    Some(receiver),
                    &name,
                    Some(candidate),
                    call.arg_tys,
                    call.args,
                    call.type_args,
                    Applicability::Applies,
                )
            }
        }
    }
}

/// The arguments' types of an operator's call as selection reads them.
pub(super) fn argument_types<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<InferTy<'db>> {
    args.iter()
        .map(|&arg| super::integer_literal::given_type(ctx, arg))
        .collect()
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::ResolvedName;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use crate::context::InferenceContext;

    #[test]
    fn cyclic_inheritance_overrides_operator_does_not_stack_overflow() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "open class A : B() {
                override fun plus(x: Int): Int = x
            }
            open class B : A() {
                override fun plus(x: Int): Int = x
            }
            fun use(a: A) { a + 1 }",
        );
        db.seal_workspace();
        let db = db.db();
        let sf = db.lookup_file(file_id).expect("source file");
        let imports = vlie_resolve::file_import_map(db, sf);
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let body = vlie_hir::function_body(db, func);
        let ctx = InferenceContext::new(db, func, body, imports);
        let class_a = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::new(
                smol_str::SmolStr::new_static(""),
                vec![smol_str::SmolStr::new_static("A")].into_boxed_slice(),
            ),
        );
        assert!(
            !super::is_operator(
                &ctx,
                &ResolvedName::Member {
                    owner: class_a,
                    member_index: 0,
                },
            ),
            "cyclic non-operator overrides must terminate as false without overflowing"
        );
    }

    #[test]
    fn override_inherits_operator_only_from_matching_parameter_signature() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "open class Base {
                operator fun plus(s: String): Int = 0
                open fun plus(n: Int): Int = n
            }
            class Sub : Base() {
                override fun plus(n: Int): Int = n
            }
            fun use(sub: Sub) {
                sub + 1
            }",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KOperatorModifierRequired),
            "override fun plus(Int) must not inherit operator from plus(String): {diags:?}"
        );
    }
}
