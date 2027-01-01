// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects operator candidates and selects the applicable overload.

use std::cell::RefCell;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
pub use vlie_inference_expression_disambiguation::operator_argument_types::argument_types;
pub use vlie_inference_receiver_lookup::operator_candidate_shapes::is_unknown;

use vlie_inference_call_selection::kotlin_call_diagnostics::KotlinChoice;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::Applicability;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_context::state::Candidate;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;

use vlie_inference_candidate_mapping::extension_operator_cache_key::extension_cache_key;
use vlie_inference_candidate_mapping::operator_extension_lookup::is_operator;
use vlie_inference_receiver_lookup::operator_candidate_shapes::Callable;
use vlie_inference_receiver_lookup::operator_candidate_shapes::ExtensionCacheKey;
use vlie_inference_receiver_lookup::operator_candidate_shapes::Inapplicable;
use vlie_inference_receiver_lookup::operator_candidate_shapes::Missed;
use vlie_inference_receiver_lookup::operator_candidate_shapes::is_kotlin_function;
use vlie_inference_type_attribution::operator_lookup_result::Miss;
use vlie_inference_type_attribution::operator_lookup_result::SiteMembers;

/// The search for the function that one operator call calls.
pub struct Search<'a, 'db> {
    pub ctx: &'a InferenceContext<'db>,
    pub call: &'a ReceiverCall<'a, 'db>,
    /// The operand that receives the call.
    pub operand: ExprId<'db>,
    pub arg_types: Vec<Type<'db>>,
    /// Whether a function without the `operator` modifier takes the call.
    pub any_function: bool,
    pub extension_cache: RefCell<FxHashMap<ExtensionCacheKey<'db>, Option<(Candidate<'db>, bool)>>>,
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
            .map(|ty| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty))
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
    fn select<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: &InferTy<'db>,
    ) -> Selection<'db> {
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
                        && !vlie_inference_call_selection::postponed_argument_facts::has_nested_branch_call::<Walk>(ctx, *expr)
                })
        {
            return Selection::Unknown;
        }
        let receiver = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, receiver);
        if matches!(receiver.kind(ctx.db), TypeKind::Never) {
            return Selection::Unknown;
        }
        vlie_inference_call_selection::unstable_smartcast::search(
            ctx,
            self.call.args,
            self.call.arg_tys,
            |arg_tys| {
                let call = ReceiverCall {
                    arg_tys,
                    ..*self.call
                };
                let found = Search {
                    any_function: self.any_function,
                    ..Search::new(ctx, &call, self.operand)
                }
                .on_value::<Walk>(receiver);
                matches!(found, Selection::Unique(_) | Selection::Ambiguous).then_some(found)
            },
        )
        .unwrap_or_else(|| self.on_value::<Walk>(receiver))
    }

    /// [`Search::select`] for arguments of the types the call gives them.
    fn on_value<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
    ) -> Selection<'db> {
        let ctx = self.ctx;
        if receiver.nullability(ctx.db) != Nullability::Nullable {
            return self.on::<Walk>(receiver);
        }
        // Only an extension takes null. Without one the call is unsafe and
        // calls what it would on a value.
        match self.extension::<Walk>(receiver) {
            Some(found) => found,
            None => self.on::<Walk>(vlie_type_hierarchy::kotlin_nullability::non_null(
                ctx.db, ctx.view, receiver,
            )),
        }
    }

    /// The selection on a value of type `receiver`, which isn't null.
    fn on<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
    ) -> Selection<'db> {
        let ctx = self.ctx;
        let mut missed = Missed::default();
        if let Some(found) = self.member_across_bounds::<Walk>(receiver, &mut missed) {
            return found;
        }
        if let Some(found) = self.extension::<Walk>(receiver) {
            return found;
        }
        // An extension can take the arguments and a value of the receiver's
        // class while the type arguments the two infer disagree, which
        // inference doesn't weigh as kotlinc does.
        if !missed.plain {
            let takes = |name: &Reached<'db>| {
                self.takes(name) && self.extension_takes_arguments::<Walk>(name)
            };
            let taking = self.extensions(receiver, &takes);
            if !taking.is_empty() {
                let applies = |name: &Reached<'db>| self.extension_applies::<Walk>(name, receiver);
                if self.extensions(receiver, &applies).is_empty() {
                    if let [single] = taking.as_slice()
                        && let Some((candidate, true)) = self.extension_candidate(single)
                        && candidate.type_params.as_ref().is_some_and(|tp| {
                            vlie_hir_queries::class_type_params(ctx.db, ctx.view, tp.owner)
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
        Selection::Absent(self.miss::<Walk>(receiver, missed))
    }

    /// The selection among the visible operator members across all
    /// [`vlie_inference_receiver_lookup::receiver_scope::member_classes`] of `receiver` in a single
    /// [`KotlinSelection`], `None` when none takes the call.
    fn member_across_bounds<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
        missed: &mut Missed<'db>,
    ) -> Option<Selection<'db>> {
        let SiteMembers {
            members,
            operators,
            plain: _,
        } = self.members_of::<Walk>(receiver, Some(missed));
        if operators.is_empty() {
            return None;
        }
        let selection = self.among::<Walk>(operators);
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

    /// The members across all [`vlie_inference_receiver_lookup::receiver_scope::member_classes`] of
    /// `receiver` of the call's name, those an operator can call apart from
    /// those that lack the modifier. When `missed` is `Some`, collects why
    /// members don't take the call.
    fn members_of<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
        mut missed: Option<&mut Missed<'db>>,
    ) -> SiteMembers<'db> {
        let ctx = self.ctx;
        let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver);
        let mut members =
            vlie_inference_candidate_mapping::kotlin_candidate_members::members_of_classes(
                ctx,
                &classes,
                self.call.method_name,
                false,
            );
        let mut operators = Vec::new();
        let mut plain = Vec::new();
        for (site, member) in &mut members {
            let TypeKind::Applied { base: site_id, .. } = site.kind(ctx.db) else {
                continue;
            };
            let mapped = self.map_arguments(&mut member.candidate);
            let candidate = &member.candidate;
            let hidden = matches!(candidate.name, ResolvedName::Member { owner, member_index }
                if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden(ctx, *site_id, owner, member_index));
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
                        && self.applies::<Walk>(candidate)
                    {
                        missed.invisible = Some(candidate.name.clone());
                    }
                }
                (false, false) if mapped => {
                    if let Some(missed) = missed.as_deref_mut()
                        && !missed.plain
                        && self.applies::<Walk>(candidate)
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
    fn callable<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
    ) -> Callable<'db> {
        let ctx = self.ctx;
        let mut found = Callable::default();
        let receiver = if receiver.nullability(ctx.db) == Nullability::Nullable {
            let extensions = self.applicable_extensions::<Walk>(receiver, true);
            if !extensions.is_empty() {
                found.operators = Some(CallCandidates::Extensions(extensions));
                return found;
            }
            vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, receiver)
        } else {
            receiver
        };
        let members = self.members_of::<Walk>(receiver, None);
        if members
            .operators
            .iter()
            .any(|c| self.takes_callbacks::<Walk>(c))
        {
            found.operators = Some(CallCandidates::Functions(members.operators));
            return found;
        }
        if members
            .plain
            .iter()
            .any(|c| self.takes_callbacks::<Walk>(c))
        {
            found.plain = Some(CallCandidates::Functions(members.plain));
        }
        let extensions = self.applicable_extensions::<Walk>(receiver, true);
        if !extensions.is_empty() {
            found.operators = Some(CallCandidates::Extensions(extensions));
        } else if found.plain.is_none() {
            let extensions = self.applicable_extensions::<Walk>(receiver, false);
            found.plain =
                (!extensions.is_empty()).then_some(CallCandidates::Extensions(extensions));
        }
        found
    }

    /// The extensions of the nearest scope with one that takes the call on a
    /// value of type `receiver`, operator functions or those without the
    /// modifier as `operator` says.
    fn applicable_extensions<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
        operator: bool,
    ) -> Vec<Candidate<'db>> {
        self.extensions(receiver, &|name| {
            is_operator(self.ctx, name) == operator
                && self.extension_applies::<Walk>(name, receiver)
                && self
                    .extension_candidate(name)
                    .is_none_or(|(candidate, _)| self.takes_callbacks::<Walk>(&candidate))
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
    fn extension<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
    ) -> Option<Selection<'db>> {
        let ctx = self.ctx;
        let names = self.extensions(receiver, &|name| {
            self.takes(name) && self.extension_applies::<Walk>(name, receiver)
        });
        if names.is_empty() {
            return None;
        }
        if let [name] = &names[..]
            && let ResolvedName::Local(binding) = name.name
        {
            return vlie_inference_call_completion::call_result_completion::local_extension::<Walk>(
                ctx,
                binding,
                self.call,
                Some(receiver),
            )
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
        let selection = self.among::<Walk>(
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
        vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope_matching(
            ctx,
            self.call.expr_id,
            self.call.method_name,
            receiver,
            &|name| {
                (match &name.name {
                    ResolvedName::Local(binding) => {
                        vlie_inference_receiver_lookup::call_site::local_function(&ctx.bwsm, *binding).is_some()
                    }
                    ResolvedName::Captured { .. } => true,
                    _ => {
                        vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name)
                            && vlie_inference_candidate_mapping::extension_overload_mapping::takes_value(ctx, name, receiver)
                    }
                }) && accepts(name)
            },
        )
    }

    /// Why no function takes the call on a value of type `receiver`, where
    /// `missed` says it of the members.
    fn miss<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        receiver: Type<'db>,
        missed: Missed<'db>,
    ) -> Miss<'db> {
        let ctx = self.ctx;
        if let Some(name) = missed.invisible {
            return Miss::Invisible(name);
        }
        let plain = |name: &Reached<'db>| {
            !self.takes(name) && self.extension_applies::<Walk>(name, receiver)
        };
        if missed.plain || !self.extensions(receiver, &plain).is_empty() {
            return Miss::NotOperator;
        }
        if missed.members.is_empty() {
            let hidden = vlie_inference_candidate_preparation::candidate_preparation::hidden_extensions_in_scope(
                ctx,
                self.call.expr_id,
                self.call.method_name,
                receiver,
            );
            if let Some(name) = hidden.into_iter().find(|name| {
                let name = Reached::on_value(ctx, self.call.expr_id, name, receiver);
                self.takes(&name) && self.extension_applies::<Walk>(&name, receiver)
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

    fn among<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        candidates: Vec<Candidate<'db>>,
    ) -> KotlinSelection<'db> {
        KotlinSelection::among::<Walk>(self.ctx, candidates, &self.arg_types, self.call.args)
    }

    /// Whether `candidate` takes the call's arguments.
    fn applies<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        candidate: &Candidate<'db>,
    ) -> bool {
        self.among::<Walk>(vec![candidate.clone()])
            .applicable_candidate()
            .is_some()
    }

    /// Whether `candidate` takes the call before its callback arguments are
    /// typed. An untyped lambda fits any type, so its shape rules out the
    /// parameters that take no such function, as for a call by name.
    fn takes_callbacks<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        candidate: &Candidate<'db>,
    ) -> bool {
        vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable(
            self.ctx,
            candidate,
            self.call.args,
        ) && self.applies::<Walk>(candidate)
    }

    /// Whether the extension `name` takes the call's arguments on a value of
    /// type `receiver`, which its type parameters are inferred from too.
    fn extension_applies<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        name: &Reached<'db>,
        receiver: Type<'db>,
    ) -> bool {
        if !self.extension_takes_arguments::<Walk>(name) {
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
                KotlinSelection::among::<Walk>(self.ctx, vec![whole], &types, &args)
                    .applicable_candidate()
                    .is_some()
            })
    }

    /// Whether the extension `name` takes the call's arguments, whatever the
    /// value it is called on.
    fn extension_takes_arguments<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        name: &Reached<'db>,
    ) -> bool {
        match &name.name {
            ResolvedName::Local(binding) => {
                vlie_inference_call_completion::call_result_completion::local_extension::<Walk>(
                    self.ctx, *binding, self.call, None,
                )
                .is_some()
            }
            ResolvedName::Captured { .. } => true,
            _ => self
                .extension_candidate(name)
                .is_some_and(|(candidate, mapped)| mapped && self.applies::<Walk>(&candidate)),
        }
    }

    fn extension_candidate(&self, name: &Reached<'db>) -> Option<(Candidate<'db>, bool)> {
        let key = extension_cache_key(name);
        if let Some(key) = key
            && let Some(cached) = self.extension_cache.borrow().get(&key)
        {
            return cached.clone();
        }
        let result = vlie_inference_candidate_preparation::extension_candidate::candidate(
            self.ctx,
            self.call.expr_id,
            name,
        )
        .map(|mut candidate| {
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
            vlie_item_tree::LastArgument::ToLastParameter
        } else {
            vlie_inference_receiver_lookup::call_site::last_argument_of(self.ctx, self.call.expr_id)
        };
        vlie_inference_candidate_preparation::kotlin_call_mapping::map_arguments(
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
        let choice = vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_choice(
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

/// The function an operator calls, as its receiver reaches it.
pub enum Selected<'db> {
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

impl<'db> Selected<'db> {
    /// An update receiver does not need its narrowing when the same
    /// operator can be called on the declared type. Keep a demand when
    /// the operator is available only through the narrowing. Return the
    /// selection on the declared type if the receiver was unstable.
    pub fn settle_update_receiver<Walk: vlie_inference_context::ExprWalk<'db>>(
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
        let Selection::Unique(base) =
            select::<Walk>(ctx, call, operand, &InferTy::Resolved(declared))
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
        vlie_inference_call_selection::unstable_smartcast::settle_for_target(
            ctx, operand, declared,
        );
        (ctx.expr_ty(operand) == InferTy::Resolved(declared)).then_some(base)
    }

    /// The resolved declaration identity of the selected operator function,
    /// `None` for a local variable.
    pub fn resolved_name(&self) -> Option<&ResolvedName<'db>> {
        match self {
            Selected::Member { candidate, .. } | Selected::Extension { candidate, .. } => {
                Some(&candidate.name)
            }
            Selected::Local(_) => None,
        }
    }

    /// The probed result type of the selected operator function without
    /// recording an implicit-return edge.
    pub fn probed_result(&self) -> Type<'db> {
        match self {
            Selected::Member { candidate, .. }
            | Selected::Extension { candidate, .. }
            | Selected::Local(candidate) => candidate.result.probe(),
        }
    }

    /// The result type of calling this operator function on `call`, probed
    /// read-only without mutating inference state or recording an
    /// implicit-return edge.
    pub fn probe_result_type(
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
                pairs.push((
                    param,
                    vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, arg),
                ));
            }
            let return_target = return_target
                .filter(|t| !t.has_error(ctx.db) && !t.has_solver_state(ctx.db))
                .map(|expected| (ty, expected));
            let problem = vlie_inference_overload_applicability::call_constraints::Problem {
                call: None,
                owner: own.owner,
                declared_bounds: own.bounds.clone(),
                pairs,
                return_target,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: vlie_inference_constraints::CompletionMode::Full,
                exceptions: vlie_inference_overload_applicability::call_constraints::Exceptions {
                    throws: Vec::new(),
                    callbacks: Vec::new(),
                },
            };
            let solution =
                vlie_inference_overload_applicability::call_constraints::solve(ctx, &problem);
            if !solution.inconsistent {
                let solved = solution.types_or_error(ctx.db);
                ty = vlie_inference_context::utils::substitute_type_params(
                    ctx, own.owner, ty, &solved,
                );
            }
        }
        if let Some(outer) = outer {
            ty = vlie_inference_context::context::substitute_enclosing(ctx.db, Some(outer), ty);
        }
        InferTy::Resolved(ty)
    }

    /// The class member that is the function, `None` for a local one.
    pub fn member(&self, ctx: &InferenceContext<'db>) -> Option<(TypeId<'db>, u32)> {
        match self {
            Selected::Member { candidate, .. } | Selected::Extension { candidate, .. } => {
                vlie_inference_context::utils::called_member(ctx, &candidate.name)
            }
            Selected::Local(_) => None,
        }
    }

    /// Drop the report of each argument of `call` under an unstable smart
    /// cast that the function takes without it, and give the types the
    /// arguments then have.
    pub fn settle_arguments<Walk: vlie_inference_context::ExprWalk<'db>>(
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
        vlie_inference_call_selection::unstable_smartcast::settle_arguments::<Walk>(
            ctx,
            call.expr_id,
            &candidate,
            call.args,
            call.arg_tys,
        )
    }

    /// The type of `call` as a call of the function on a value of type
    /// `receiver`, recorded as what the call resolves to.
    pub fn type_call<Walk: vlie_inference_context::ExprWalk<'db>>(
        self,
        ctx: &mut InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
        receiver: &InferTy<'db>,
    ) -> InferTy<'db> {
        vlie_inference_context::utils::begin_call(ctx, call.expr_id);
        match self {
            Selected::Local(function) => {
                vlie_inference_call_completion::call_result_completion::type_value_call::<Walk>(
                    ctx, call, &function,
                )
            }
            Selected::Member {
                candidate,
                site,
                outer,
            } => {
                vlie_inference_type_attribution::application_diagnostics::maybe_emit_platform_coercion(
                    ctx,
                    call.expr_id,
                    receiver,
                );
                vlie_inference_receiver_constraints::receiver_call_constraints::check_self_recursion(
                    ctx,
                    call.expr_id,
                    &candidate.name,
                );
                let result =
                    vlie_inference_call_completion::call_result_completion::type_selected_member::<
                        Walk,
                    >(
                        ctx,
                        call.expr_id,
                        &candidate,
                        call.arg_tys,
                        call.args,
                        call.type_args,
                        Some(site),
                    );
                match result {
                    Some(InferTy::Resolved(ty)) => InferTy::Resolved(
                        vlie_inference_context::context::substitute_enclosing(ctx.db, outer, ty),
                    ),
                    Some(ty) => ty,
                    None => ctx.error_ty(),
                }
            }
            Selected::Extension {
                candidate,
                receiver,
            } => {
                vlie_inference_type_attribution::invocation_types::record_call_resolution(
                    ctx,
                    call.expr_id,
                    &candidate.name,
                );
                vlie_inference_receiver_constraints::receiver_call_constraints::check_self_recursion(
                    ctx,
                    call.expr_id,
                    &candidate.name,
                );
                let name = candidate.name.clone();
                vlie_inference_call_completion::call_result_completion::infer_call_result::<Walk>(
                    ctx,
                    call,
                    &vlie_inference_call_completion::call_result_completion::ResultReceiver {
                        expr: None,
                        inferred: &Some(InferTy::Resolved(receiver)),
                        resolved: Some(receiver),
                    },
                    &name,
                    Some(candidate),
                    Applicability::Applies,
                )
            }
        }
    }
}

/// What an operator's call selects.
pub enum Selection<'db> {
    /// The one function that takes it.
    Unique(Box<Selected<'db>>),
    /// Several functions, none of them the most specific.
    Ambiguous,
    /// No function.
    Absent(Miss<'db>),
    /// What inference can't tell, as an operand's type isn't known.
    Unknown,
}

/// The functions among which the operator call `expr_id` of `method_name` on
/// `operand`, a value of type `receiver`, selects, before its callback
/// arguments are typed: the operator members of the first class of the
/// receiver with one that takes the call, else the operator extensions that
/// take it. Where no operator function does, the functions that lack only the
/// modifier stand in, as kotlinc reports the modifier on the one it resolves.
pub fn callback_candidates<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
    };
    if is_unknown(ctx.db, receiver) {
        return CallCandidates::Functions(Vec::new());
    }
    let receiver = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, receiver);
    let search = Search::new(ctx, &call, operand);
    let found = search.callable::<Walk>(receiver);
    if let Some(operators) = found.operators {
        return operators;
    }
    // `a += b` calls an operator `plus` before a `plusAssign` that lacks the
    // modifier.
    if let Expr::CompoundAssign { op, .. } = ctx.bwsm.body.exprs[expr_id]
        && let Some((assign, plain)) = crate::assign_operator::operator_names(op)
        && assign.as_str() == method_name
    {
        let call = ReceiverCall {
            method_name: plain.as_str(),
            ..call
        };
        if Search::new(ctx, &call, operand)
            .callable::<Walk>(receiver)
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

/// Whether `function` is a Java method. A Java method whose signature a
/// convention rejects is no operator to kotlinc, which reports the missing
/// modifier beside the result type's error.
pub fn is_java_method<'db>(ctx: &InferenceContext<'db>, function: &Selected<'db>) -> bool {
    function
        .member(ctx)
        .is_some_and(|(owner, member_index)| !is_kotlin_function(ctx, owner, member_index))
}

/// Select the function that the operator call `call` on `operand`, a value of
/// type `receiver`, calls.
pub fn select<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    operand: ExprId<'db>,
    receiver: &InferTy<'db>,
) -> Selection<'db> {
    Search::new(ctx, call, operand).select::<Walk>(receiver)
}

/// Select the function that `call`, which a compiler plugin writes, calls on
/// `operand`, a value of type `receiver`: as [`select`], but of the functions
/// of the name whether or not they are declared `operator`.
pub fn select_function<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    operand: ExprId<'db>,
    receiver: &InferTy<'db>,
) -> Selection<'db> {
    let search = Search {
        any_function: true,
        ..Search::new(ctx, call, operand)
    };
    search.select::<Walk>(receiver)
}
