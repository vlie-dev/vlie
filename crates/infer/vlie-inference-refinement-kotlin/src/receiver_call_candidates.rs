// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver call candidates.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_mapping_kotlin::narrow_places::CalledOn;

use vlie_inference_candidate_mapping_kotlin::candidate_preparation::ReceiverRecovery;
use vlie_inference_candidate_mapping_kotlin::candidate_preparation::value_callee_type;
/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_functional::receiver_call_constraints::ReceiverCall;

/// How kotlinc reports a Kotlin access through a receiver that no member and
/// no extension in scope takes.
pub enum ReceiverMiss<'db> {
    /// `UNRESOLVED_REFERENCE`: no scope the file writes or declares has an
    /// extension of the name. A default import whose receiver class doesn't
    /// fit is skipped as if it weren't there.
    Unresolved,
    /// `UNRESOLVED_REFERENCE_WRONG_RECEIVER`: one extension of the name is
    /// in those scopes, and it takes another receiver.
    WrongReceiver(Option<ReceiverRecovery<'db>>),
    /// `NONE_APPLICABLE`: several are, across every scope, and each takes
    /// another receiver.
    NoneApplicable,
}

impl<'db> ReceiverMiss<'db> {
    /// The diagnostic of the miss.
    pub fn diagnostic(&self) -> vlie_diagnostics::DiagnosticKind {
        match self {
            ReceiverMiss::Unresolved => vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
            ReceiverMiss::WrongReceiver(_) => {
                vlie_diagnostics::DiagnosticKind::KUnresolvedReferenceWrongReceiver
            }
            ReceiverMiss::NoneApplicable => {
                vlie_diagnostics::DiagnosticKind::KInapplicableCandidate
            }
        }
    }

    /// K2 completes the result of a candidate even when its reference is
    /// erroneous. Its declared result is read through the selected dispatch;
    /// explicit witnesses can settle its own variables, while an uninferred
    /// variable of a failed call stays unknown.
    pub fn recovered_result(
        &self,
        ctx: &InferenceContext<'db>,
        call: &ReceiverCall<'_, 'db>,
    ) -> Option<InferTy<'db>> {
        let result = match self {
            Self::WrongReceiver(Some(ReceiverRecovery::Extension(reached))) => {
                let candidate =
                    vlie_inference_candidate_mapping_kotlin::extension_candidate::candidate(
                        ctx,
                        call.expr_id,
                        reached,
                    )?;
                let result = candidate.result.read(ctx);
                if let Some((owner, count)) = candidate.own_type_params() {
                    let witnesses = if call.type_args.len() == count {
                        call.type_args
                            .iter()
                            .map(|reference| {
                                vlie_inference_invocation_java::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                                    ctx,
                                    reference,
                                    ctx.expr_position(call.expr_id),
                                )
                            })
                            .collect::<Vec<_>>()
                    } else {
                        vec![Type::new_error(ctx.db); count]
                    };
                    substitute_type_params(ctx, owner, result, &witnesses)
                } else {
                    result
                }
            }
            Self::WrongReceiver(Some(ReceiverRecovery::FunctionValue(value))) => {
                let TypeKind::Function { ret, .. } = value.kind(ctx.db) else {
                    return None;
                };
                *ret
            }
            _ => return None,
        };
        Some(InferTy::Resolved(result))
    }
}

/// [`receiver_call_candidates`] for `owner`, a local or anonymous class,
/// whose own methods live in the body declaring it, which the member
/// closure doesn't read: its own methods of the name, then those of each
/// supertype, nearest first, a local or anonymous one's read from its body
/// in turn and any other's from its member closure ([`closure_methods`]).
/// No supertype's private method is a member of `owner` (JLS 8.2), so
/// `new L2().m()` finds no method when `L2 extends L1` and `m` is private
/// to `L1`. A supertype's method a subtype already met overrides, one whose
/// parameter types, read as members of `owner` and erased, are a method's
/// declared by a subclass or subinterface of its class, is no member of
/// `owner` (JLS 8.4.2, 8.4.8.1, 9.4.1.1): `add(String)` of
/// `class L extends ArrayList<String>` overrides `ArrayList.add(E)`.
pub fn body_class_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    let db = ctx.db;
    let own_type = vlie_type_hierarchy::supertypes::erased_class_type(
        db,
        ctx.view,
        owner,
        Nullability::NotNull,
    );
    let as_member = vlie_inference_context::state::Site::Receiver(
        vlie_inference_context::state::Receiver::written(own_type),
    );
    let classes: Vec<TypeId<'db>> = std::iter::once(owner)
        .chain(
            vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, own_type)
                .iter()
                .filter_map(|s| match s.kind(db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                }),
        )
        .collect();
    let erased_params = |name: &ResolvedName<'db>| {
        vlie_inference_context::state::Candidate::of(ctx, name, as_member).map(|c| {
            c.params
                .into_iter()
                .map(|p| vlie_inference_type_attribution::application_diagnostics::erasure(ctx, p))
                .collect::<Vec<_>>()
        })
    };
    let declaring = |name: &ResolvedName<'db>| match name {
        ResolvedName::Member { owner, .. } => Some(*owner),
        _ => None,
    };
    let mut super_bases: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    let mut seen = FxHashSet::default();
    let mut met: Vec<(ResolvedName<'db>, Option<Vec<Type<'db>>>)> = Vec::new();
    for (position, class) in classes.into_iter().enumerate() {
        let found: Vec<ResolvedName<'db>> = if vlie_hir_queries::is_local_or_anonymous(db, class) {
            vlie_hir_queries::local_or_anon_methods(db, class)
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, m)| {
                    m.name.as_str() == method_name
                        && (position == 0 || m.visibility != vlie_item_tree::Visibility::Private)
                })
                .map(|(member_index, _)| ResolvedName::Member {
                    owner: class,
                    member_index,
                })
                .collect()
        } else {
            closure_methods(ctx, class, method_name)
        };
        for name in found {
            if !seen.insert(name.clone()) {
                continue;
            }
            let params = erased_params(&name);
            let overridden = position > 0 && params.is_some() && met.iter().any(|(m, p)| {
                *p == params
                    && declaring(m)
                        .zip(declaring(&name))
                        .is_some_and(|(sub, sup)| {
                            sub != sup
                                && super_bases
                                    .entry(sub)
                                    .or_insert_with(|| {
                                        vlie_type_hierarchy::supertypes::parameterized_supertypes(
                                            db,
                                            ctx.view,
                                            vlie_type_hierarchy::supertypes::erased_class_type(
                                                db,
                                                ctx.view,
                                                sub,
                                                Nullability::NotNull,
                                            ),
                                        )
                                        .iter()
                                        .filter_map(|s| match s.kind(db) {
                                            TypeKind::Applied { base, .. } => Some(*base),
                                            _ => None,
                                        })
                                        .collect()
                                    })
                                    .contains(&sup)
                        })
            });
            if !overridden {
                met.push((name, params));
            }
        }
    }
    met.into_iter().map(|(name, _)| name).collect()
}

/// The type at which `call` calls the value `best`, under the smart casts of
/// the call site. [`value_callee_type`] leaves a property at its declared type,
/// for the selection that checks whether its smart cast is stable.
pub fn called_value_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    let ty = value_callee_type(ctx, call, best)?;
    Some(match (CalledOn::found_in_scope(ctx, best), ty) {
        (Some(on), InferTy::Resolved(declared)) if !vlie_inference_context::utils::is_java(ctx) => {
            InferTy::Resolved(crate::smart_cast_application::member_callee_type::<Walk>(
                ctx, call, on, declared,
            ))
        }
        (_, ty) => ty,
    })
}

/// The methods named `method_name` the member closure of `owner`, a class
/// the item tree or a class file declares, gives a call from the body:
/// its own and inherited ones the call can access.
pub fn closure_methods<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    vlie_name_resolution::members_over_type_closure(
        ctx.db,
        owner,
        method_name,
        ctx.func.file(ctx.db),
    )
    .into_iter()
    .filter(|c| match c {
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            !ctx.is_hidden(*owner, *member_index)
                && ctx.method_modifiers(*owner, *member_index).is_some()
        }
        _ => false,
    })
    .collect()
}

/// Whether the property `name` of the class type `class` is static, as an
/// enum's entry is, so that the class's name reads it.
pub fn has_static_property<'db>(ctx: &InferenceContext<'db>, class: Type<'db>, name: &str) -> bool {
    crate::extension_member_lookup::member_property(
        ctx,
        class,
        name,
        vlie_declaration_types::FieldScope::StaticOnly,
    )
    .is_some()
}

/// The methods named `method_name` the class `owner` inherits from its
/// supertypes (JLS 8.4.8, 9.4.1) that the member closure leaves out because
/// the call can't access them: a package-private method of a class in the
/// package of `owner` called from another package, or a protected one
/// called from outside the package through no subclass. A private method
/// and a package-private one of another package are no member of `owner`,
/// so a call naming only those finds no method, as javac's
/// `Symbol.isInheritedIn` decides. Each part of a Kotlin multi-file facade
/// owns the methods it declares.
pub fn inaccessible_inherited_methods<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    let db = ctx.db;
    let own_package = owner.fqn(db).package;
    let own_type = vlie_type_hierarchy::supertypes::erased_class_type(
        db,
        ctx.view,
        owner,
        Nullability::NotNull,
    );
    let name_key = vlie_item_tree::Name::new(method_name);
    let mut found = Vec::new();
    let mut seen = FxHashSet::default();
    for class in vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, own_type)
        .iter()
        .filter_map(|s| match s.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
    {
        for part in vlie_declaration_index::source_facade_parts(db, class) {
            let decl = ctx.type_decl(part);
            for m in decl
                .members_named_in(db, ctx.file_import_map.language, &name_key)
                .iter()
            {
                if !vlie_name_resolution::is_kotlin_member_available(
                    db,
                    part,
                    m.member_index,
                    ctx.file,
                    vlie_declaration_index::KotlinApiUseSite::Read,
                ) {
                    continue;
                }
                let inherited = match m.visibility {
                    vlie_item_tree::Visibility::Private => false,
                    vlie_item_tree::Visibility::PackagePrivate => {
                        part.fqn(db).package == own_package
                    }
                    _ => true,
                };
                let name = ResolvedName::Member {
                    owner: part,
                    member_index: m.member_index,
                };
                if matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                ) && inherited
                    && !ctx.is_hidden(part, m.member_index)
                    && vlie_name_resolution::is_inherited_by(db, owner, part, m)
                    && seen.insert(name.clone())
                {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// The methods named `method_name` a Java call through the class `owner`
/// chooses among (JLS 15.12.2.1): the ones `owner` declares or inherits,
/// with every method `owner` itself declares, inaccessible ones too, since
/// javac's `Resolve.findMethod` weighs those and folds an inaccessible one
/// into the inapplicable candidates it reports (JDK-8255968). When that
/// leaves none, the candidates are the methods of the name `owner` inherits
/// and the call can't access ([`inaccessible_inherited_methods`]), which
/// the call is reported against as javac reports them.
pub fn receiver_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        return body_class_call_candidates(ctx, owner, method_name);
    }
    let mut candidates = closure_methods(ctx, owner, method_name);
    let mut seen: FxHashSet<_> = candidates.iter().cloned().collect();
    for member_index in
        vlie_inference_receiver_lookup::callback_signatures::member_indices(ctx, owner, method_name)
    {
        let own = ResolvedName::Member {
            owner,
            member_index,
        };
        if seen.insert(own.clone()) && !ctx.is_hidden(owner, member_index) {
            candidates.push(own);
        }
    }
    if candidates.is_empty() {
        return inaccessible_inherited_methods(ctx, owner, method_name);
    }
    candidates
}

/// Receiver function value type.
pub fn receiver_function_value_type<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    match value_callee_type(ctx, expr, candidate)? {
        InferTy::Resolved(ty)
            if vlie_inference_type_attribution::function_value_shapes::is_receiver_function(
                ctx, ty,
            ) =>
        {
            Some(ty)
        }
        _ => None,
    }
}

/// Record the local whose value the call `expr_id` calls, and whether a
/// smart cast narrows it there. A call typed again keeps what its last typing
/// chose.
pub fn record_value_callee<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee: &ResolvedName<'db>,
) {
    ctx.value_callees.remove(&expr_id);
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let (owner, binding, declared) = match *callee {
        ResolvedName::Local(binding) => {
            let declared = match ctx.binding_types.get(&binding) {
                Some(InferTy::Resolved(ty)) => Some(*ty),
                _ => None,
            };
            (ctx.func, binding, declared)
        }
        ResolvedName::Captured { owner, binding } => (
            owner,
            binding,
            vlie_inference_type_attribution::class_facts::captured_declared_type(
                ctx, owner, binding,
            ),
        ),
        _ => return,
    };
    ctx.value_callees.insert(expr_id, (owner, binding));
    if let Some(declared) = declared
        && let Some(InferTy::Resolved(narrowed)) = value_callee_type(ctx, expr_id, callee)
    {
        // A captured `var` that a closure reassigns can't be narrowed (K17006);
        // `fixup` drops `smart_casts` when `check_unsafe_implicit_invoke` finds
        // the callee unstable against the full `in_place_closures` set.
        vlie_inference_type_attribution::member_type_projection::note_smart_cast(
            ctx, expr_id, declared, narrowed,
        );
    }
}

/// Register lambda arguments for loop analysis and inline contracts before
/// the Kotlin candidate attributes any of their bodies.
pub fn register_kotlin_lambda_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    receiver_ty: Option<&InferTy<'db>>,
) {
    crate::loop_control_facts::register_lambda_args(ctx, args);
    vlie_inference_candidate_mapping_kotlin::contracts::record_in_place_lambda_args(
        ctx,
        expr_id,
        receiver_ty,
    );
    vlie_inference_candidate_mapping_kotlin::contracts::complete_lambda_classification(ctx, args);
}
