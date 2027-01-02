// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds callable reference signatures from source and binary member declarations.

use crate::candidate_constraints::CandidateOps as _;
use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_functional::new_overload_ops::ReferencedAfterOps as _;
use vlie_item_tree::TypeRef;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::ReferencedAfter;
use vlie_inference_context::utils::substitute_type_params;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_context::state::Declaration;
use vlie_inference_context::state::ReferenceSite;
use vlie_inference_functional::reference_targets::concrete;
use vlie_inference_functional::reference_targets::method_ref_declared_result;
use vlie_inference_functional::reference_targets::proper_may_be_subclass_of;
use vlie_inference_functional::reference_targets::reference_members;
use vlie_inference_invocation_checks::functional_argument_checks::array_constructor_ref_type;
use vlie_inference_invocation_checks::functional_argument_checks::method_ref_qualifier;
use vlie_inference_invocation_checks::functional_argument_checks::method_ref_type_args;
use vlie_inference_receiver_lookup::callback_signatures::ExactMethodRef;
use vlie_inference_receiver_lookup::callback_signatures::MethodRefOwner;
use vlie_inference_receiver_lookup::callback_signatures::ReferenceMembers;
use vlie_inference_receiver_lookup::callback_signatures::arity_admits;
use vlie_inference_receiver_lookup::callback_signatures::member_is_static_ref;
use vlie_inference_receiver_lookup::callback_signatures::referenced_params;
use vlie_inference_type_attribution::functional_targets::ExactMethod;

pub use vlie_inference_context::state::MemberArity;

fn member_arity_of<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &vlie_name_resolution::ResolvedName<'db>,
    name: &str,
) -> Option<MemberArity<'db>> {
    let vlie_name_resolution::ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return None;
    };
    let declared = vlie_inference_context::state::Candidate::of(
        ctx,
        candidate,
        vlie_inference_context::state::Site::Declared,
    )?;
    Some(MemberArity {
        member: (*owner, *member_index),
        arity: declared.params.len(),
        varargs: declared.varargs,
        is_static: (name != "new").then(|| member_is_static_ref(ctx, *owner, *member_index)),
        accessible: declared.accessible,
    })
}

/// Operations on [`vlie_inference_context::state::ReferenceSite`].
pub trait ReferenceSiteOps<'db>: Sized {
    /// Build the same target-independent site for attribution and overload checks.
    fn compute(
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        resolved_receiver: Option<Type<'db>>,
    ) -> Option<Self>;
    /// Whether the arity rules consider the member `m`: when any candidate
    /// is accessible, an inaccessible one is excluded (JLS 15.13.1,
    /// 15.12.2.1); when none is, every one stays, so the access check can
    /// still report J04001.
    fn considers(&self, m: &MemberArity<'db>) -> bool;
    /// The first member the reference may denote that declares `arity`
    /// parameters, static or not as `require_static` asks when it asks,
    /// among those it [considers](Self::considers).
    fn member_of_arity(
        &self,
        arity: usize,
        require_static: Option<bool>,
    ) -> Option<(TypeId<'db>, u32)>;
    /// Whether a member the reference may denote admits `arity` arguments,
    /// including variable arity, static or not as `require_static` asks; a
    /// class that declares no constructor has the implicit one, which takes
    /// none (JLS 8.8.9).
    fn has_arity(&self, arity: usize, require_static: Option<bool>) -> bool;
    /// Whether a member the reference [considers](Self::considers) is
    /// variable arity, and so takes any number of arguments from its fixed
    /// arity up.
    fn any_variable_arity(&self) -> bool;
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
    ) -> bool;
    /// The type searched: the receiver expression's type, or the type the
    /// qualifier names, its type arguments included.
    fn qualifier(&self) -> Type<'db>;
    /// Whether the reference is exact (JLS 15.13.1): one accessible
    /// non-varargs method or constructor (with explicit type arguments if
    /// generic, and no raw qualifier).
    fn is_exact(&self) -> bool;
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
    fn declaration(&self, ctx: &InferenceContext<'db>, params: &[Type<'db>]) -> Declaration<'db>;
    /// Whether the second search of an unbound reference runs for a function
    /// type whose first parameter is `first` (JLS 15.13.1): `first` may be a
    /// subtype of the qualifier's class ([`proper_may_be_subclass_of`]).
    fn second_search_runs(&self, ctx: &InferenceContext<'db>, first: Type<'db>) -> bool;
    /// The type an unbound reference's second search looks in for a function
    /// type whose first parameter is `first` (JLS 15.13.1): for a raw
    /// qualifier, `first` when it reaches the qualifier's class, whose
    /// parameterization of that class then gives the members their types,
    /// as javac's `asSuper` of the first parameter does; the qualifier
    /// otherwise.
    fn second_search_type(&self, ctx: &InferenceContext<'db>, first: Type<'db>) -> Type<'db>;
}

impl<'db> ReferenceSiteOps<'db> for vlie_inference_context::state::ReferenceSite<'db> {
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
            .filter_map(|candidate| member_arity_of(ctx, candidate, name))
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
                .is_some_and(|m| !m.contains(vlie_item_tree::Modifiers::STATIC))
        });
        instance
            && !self.bound
            && vlie_type_hierarchy::supertypes::is_raw_class_type(db, ctx.view, self.qualifier)
            && sam_params.first().is_some_and(|&receiver| {
                vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type(
                    ctx, self.tid, receiver,
                )
            })
    }

    /// The type searched: the receiver expression's type, or the type the
    /// qualifier names, its type arguments included.
    fn qualifier(&self) -> Type<'db> {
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
    fn declaration(&self, ctx: &InferenceContext<'db>, params: &[Type<'db>]) -> Declaration<'db> {
        let is_static =
            |(owner, index): (TypeId<'db>, u32)| member_is_static_ref(ctx, owner, index);
        let is_accessible = |owner: TypeId<'db>, index: u32| {
            self.arities
                .iter()
                .find(|m| m.member == (owner, index))
                .is_none_or(|m| self.considers(m))
        };
        let candidates_of =
            |require_static: Option<bool>| -> Vec<vlie_name_resolution::ResolvedName<'db>> {
                self.candidates
                    .iter()
                    .filter(|c| match c {
                        vlie_name_resolution::ResolvedName::Member {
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
            crate::overload_selection::search_is_ambiguous(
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
            let selected = crate::overload_selection::select_best_candidate(
                ctx,
                &candidates,
                &arg_tys,
                &[],
                false,
                receiver,
                &[],
            );
            match selected? {
                vlie_name_resolution::ResolvedName::Member {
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
            return found(search(params, None, receiver).filter(|&m| is_static(m)));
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
        let valid_first = first_match.filter(|&m| is_static(m));
        let valid_second = second_match.filter(|&m| !is_static(m));
        match (valid_first, valid_second) {
            (Some(first), None) if second(Some(false)).is_none() => {
                Declaration::Found(first.0, first.1)
            }
            (None, Some(second)) if search(params, Some(true), receiver).is_none() => {
                Declaration::Found(second.0, second.1)
            }
            (Some(_), _) | (_, Some(_)) => Declaration::Ambiguous,
            (None, None) => Declaration::Missing,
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
        if !vlie_type_hierarchy::supertypes::is_raw_class_type(db, ctx.view, self.qualifier) {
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
                    if let Some(&sup) = vlie_type_hierarchy::supertypes::parameterized_supertypes(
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
                    if vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx).contains(owner) =>
                {
                    if let Some(bounds) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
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

/// Operations on [`vlie_inference_context::state::ReferencedMethod`].
pub trait ReferencedMethodOps<'db>: Sized {
    /// The function type's parameters this method's own parameters meet.
    fn actuals<'a>(&self, sam_params: &'a [Type<'db>]) -> &'a [Type<'db>];
    /// The signature the reference has for the function type's parameters
    /// `sam_params`: the method's own type parameters are `explicit`, the
    /// type arguments written after the `::` (JLS 15.13.1), or else solved
    /// from `sam_params` alone, as an invocation with those argument types.
    fn instantiate(
        &self,
        ctx: &InferenceContext<'db>,
        sam_params: &[Type<'db>],
        explicit: &[Type<'db>],
    ) -> (Vec<Type<'db>>, Type<'db>);
    /// Whether the method is generic and its return type names one of its
    /// own type parameters, so an inexact reference to it joins the
    /// enclosing inference (JLS 18.2.1).
    fn joins(&self, ctx: &InferenceContext<'db>) -> bool;
}

impl<'db> ReferencedMethodOps<'db> for vlie_inference_context::state::ReferencedMethod<'db> {
    /// The function type's parameters this method's own parameters meet.
    fn actuals<'a>(&self, sam_params: &'a [Type<'db>]) -> &'a [Type<'db>] {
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
            crate::call_constraints::solve(
                ctx,
                &crate::call_constraints::Problem {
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
                    mode: vlie_inference_constraints::CompletionMode::Full,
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
        .map(|arity| vlie_hir_queries::MemberId::new(arity.member.0, arity.member.1))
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
                .filter_map(|candidate| member_arity_of(ctx, candidate, name)),
        );
    }
    arities.retain(|arity| {
        let (owner, index) = arity.member;
        !changes
            .followed
            .contains(&vlie_hir_queries::MemberId::new(owner, index))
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
            accessible: vlie_inference_context::state::Candidate::new_overload(
                ctx,
                overload,
                vlie_inference_context::state::Site::Declared,
            )
            .is_none_or(|candidate| candidate.accessible),
        }
    }));
    arities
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
    candidates: &[vlie_name_resolution::ResolvedName<'db>],
    arities: &[MemberArity<'db>],
) -> Option<ExactMethod<'db>> {
    let db = ctx.db;
    if bound || vlie_hir_queries::is_local_or_anonymous(db, tid) {
        return None;
    }
    let decl = ctx.type_decl(tid);
    if !decl.kind(db).is_class_like()
        || decl
            .modifiers(db)
            .contains(vlie_item_tree::Modifiers::ABSTRACT)
    {
        return None;
    }
    if vlie_inference_context::utils::is_java(ctx)
        && vlie_type_hierarchy::supertypes::is_raw_class_type(db, ctx.view, qualifier)
    {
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
                .is_some_and(|m| {
                    matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Constructor { .. }
                    )
                })
        });
    let (owner, member_index) = ctors.next()?;
    if ctors.next().is_some() {
        return None;
    }
    let member = ctx.type_decl(owner).member(db, member_index)?;
    let read = vlie_type_relations::member_parameters::member_parameters(
        db,
        ctx.fim(),
        tid,
        owner,
        member_index,
    );
    if vlie_inference_context::utils::is_java(ctx) {
        let variable_arity = read.as_ref().map_or_else(
            || member.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
            |r| r.varargs,
        );
        let generic = read.as_ref().is_some_and(|r| r.is_generic());
        if variable_arity || (generic && method_ref_type_args(ctx, expr_id).is_empty()) {
            return None;
        }
    }
    let class_args =
        vlie_inference_member_attribution::member_access_and_type_resolution::java_captured_type_args(
            ctx, tid, qualifier,
        );
    let enclosing =
        vlie_inference_type_lookup::body_scope_type_lookup::EnclosingTypes::of(ctx, tid, qualifier);
    let params = read
        .filter(|r| !r.varargs && !r.is_generic())
        .map(|r| -> Box<[Type<'db>]> {
            r.types
                .iter()
                .map(|&t| {
                    let t = match &class_args {
                        Some(args) => substitute_type_params(ctx, tid, t, args),
                        None => t,
                    };
                    enclosing.substitute(db, t)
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
    let read = vlie_type_relations::member_parameters::member_parameters(
        db,
        ctx.fim(),
        tid,
        owner,
        member_index,
    );
    if vlie_inference_context::utils::is_java(ctx) {
        let variable_arity = read.as_ref().map_or_else(
            || {
                ctx.type_decl(owner)
                    .member(db, member_index)
                    .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::VARARG))
            },
            |r| r.varargs,
        );
        let generic = read.as_ref().is_some_and(|r| r.is_generic());
        let raw =
            !bound && vlie_type_hierarchy::supertypes::is_raw_class_type(db, ctx.view, qualifier);
        if variable_arity || (generic && method_ref_type_args(ctx, expr_id).is_empty()) || raw {
            return None;
        }
    }
    // The receiver's type arguments, captured (JLS 15.13.1, 5.1.10), for the
    // class's type variables; a static method names none of them.
    let receiver_args = |class: TypeId<'db>| {
        (!is_static)
            .then(|| vlie_inference_member_attribution::member_access_and_type_resolution::java_captured_type_args(ctx, class, qualifier))
            .flatten()
    };
    let as_member = |class: TypeId<'db>, args: &Option<Vec<Type<'db>>>, t: Type<'db>| {
        let t = match args {
            Some(args) => substitute_type_params(ctx, class, t, args),
            None => t,
        };
        if is_static {
            t
        } else {
            vlie_inference_type_lookup::body_scope_type_lookup::EnclosingTypes::of(
                ctx, class, qualifier,
            )
            .substitute(db, t)
        }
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
            } else if vlie_hir_queries::class_type_params(db, ctx.view, tid).is_empty() {
                Some(vlie_type_hierarchy::supertypes::erased_class_type(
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
    let result = match crate::member_type_lookup::member_type_from_index(ctx, owner, member_index) {
        InferTy::Resolved(ty) => {
            let ty = as_member(owner, &receiver_args(owner), ty);
            let ty = method_ref_declared_result(ctx, tid, owner, name, ty);
            // `void` is a result no function type changes either.
            (concrete(ctx, ty) || vlie_type_views::kotlin_view::is_unit(db, ctx.view, ty))
                .then_some(ty)
        }
        _ => None,
    };
    Some(ExactMethod { params, result })
}

/// The function type the exact method reference `expr_id` has whatever its
/// target (JLS 15.13.1, 18.2.1): its method's parameters, an unbound
/// reference's receiver first, and its result, `Error` where that names a
/// type variable a target substitutes. `None` for an inexact reference or
/// one whose parameters a target changes.
pub fn exact_method_ref_function_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<Type<'db>> {
    if let Some(ret) = array_constructor_ref_type(ctx, expr_id) {
        let int = ctx.value_type(vlie_type_model::PrimitiveType::Int);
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
pub(crate) fn exact_method_ref_params<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ExactMethodRef<'db>> {
    if array_constructor_ref_type(ctx, expr_id).is_some() {
        let int = ctx.value_type(vlie_type_model::PrimitiveType::Int);
        return Some(ExactMethodRef {
            params: Box::new([int]),
            receiver: None,
        });
    }
    reference_site(ctx, expr_id)?.exact.as_ref()?.params.clone()
}

/// The declared result of the exact method reference `expr_id`, when it is
/// `void`, a primitive or a class or array type with no type variable in it:
/// what the reference returns whatever function type it meets (JLS 15.13.2),
/// so `counter::incrementAndGet` gives `int` and fits no `ListenableFuture`.
pub(crate) fn exact_method_ref_result<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<Type<'db>> {
    if let Some(ret) = array_constructor_ref_type(ctx, expr_id) {
        return concrete(ctx, ret).then_some(ret);
    }
    reference_site(ctx, expr_id)?.exact.as_ref()?.result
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
pub fn method_ref_admits_arity<'db>(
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

/// Whether the method reference `expr_id` is exact (JLS 15.13.1).
pub fn method_ref_is_exact<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    array_constructor_ref_type(ctx, expr_id).is_some()
        || reference_site(ctx, expr_id).is_some_and(|site| site.is_exact())
}

/// The qualifier of the method reference `expr_id`, or `None` when its type
/// isn't known yet.
pub fn method_ref_owner<'db>(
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
    if method_name == vlie_hir_queries::MISSING_NAME {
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

/// The site of the method reference `expr_id`: the one its attribution
/// stored, or for a reference not attributed yet, the one its qualifier as
/// typed so far gives, which is stored nowhere. `None` for an array
/// constructor reference or an unknown qualifier.
pub fn reference_site<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<std::borrow::Cow<'a, ReferenceSite<'db>>> {
    if let Some(site) = ctx.reference_sites.get(&expr_id) {
        return Some(std::borrow::Cow::Borrowed(site));
    }
    ReferenceSite::compute(ctx, expr_id, None).map(std::borrow::Cow::Owned)
}
