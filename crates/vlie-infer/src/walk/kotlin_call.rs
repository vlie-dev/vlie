// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overload resolution (SPC-0550). Receiver members form one level;
//! lexical declarations, implicit receivers, and imports supply further
//! levels through the scope resolver. Selection compares applicable candidates
//! within a level, and the next level is queried only after an applicability miss.

mod applicability;
mod diagnostics;
mod mapping;
mod postponed;
mod priority;
mod selection;

pub(super) use postponed::{
    PostponedAtoms, Targets, complete_kotlin_call, has_incomplete_result, joint_argument,
    lambda_tail, post_call_receiver, record_nested, schedule_call,
};

pub(super) use diagnostics::{
    KotlinChoice, diagnose_kt_call_application, diagnose_kt_mapping_errors,
    diagnose_refused_java_named_arguments, fixed_value_param_refs, kotlin_choice,
    kotlin_overload_ambiguity, kt_arguments_are_judged, mentions_function_type,
    report_kotlin_overload,
};
pub(super) use mapping::{
    apply_expected_argument_mapping, candidate_is_java, effective_kotlin_parameters,
    kt_candidate_params, map_arguments,
};
pub(super) use priority::{by_priority, has_low_priority};
pub(super) use selection::{KotlinCandidate, KotlinSelection, select_reference};

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

use super::candidate::{Candidate, Receiver, Site, TypeArgFit};

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
pub(super) struct ReceiverMember<'db> {
    pub(super) candidate: Candidate<'db>,
    pub(super) outer: Option<Type<'db>>,
}

/// The methods named `method_name` a Kotlin call through the class `tid`
/// with the arguments `receiver_args` chooses among: the ones `tid`
/// declares, then those of each supertype in `supers`, the receiver's
/// supertypes with each declaring one ordered before those it overrides,
/// each read as a member of the receiver through that supertype's
/// arguments. A Kotlin class's members are its own and the ones it inherits
/// and doesn't override, so a supertype's method whose parameter types, read
/// through the receiver and erased, are those of a method already met in
/// another class is overridden there and is no member of the receiver.
/// Member extensions are excluded because they require an extension
/// receiver of their own. Each class's methods include those of every part
/// of a multi-file facade.
pub(super) fn receiver_members<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    receiver_args: &[TypeArg<'db>],
    written: Option<Type<'db>>,
    supers: &[Type<'db>],
    method_name: &str,
) -> Vec<ReceiverMember<'db>> {
    let applied = |base: TypeId<'db>, args: &[TypeArg<'db>]| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base,
                args: args.into(),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let whole = applied(tid, receiver_args);
    let any_fallback = (!tid.is(ctx.db, WellKnownType::KotlinAny)
        && !supers.iter().any(|s| {
            matches!(
                s.kind(ctx.db),
                TypeKind::Applied { base, .. }
                    if base.is(ctx.db, WellKnownType::KotlinAny)
                        || base.is(ctx.db, WellKnownType::JavaLangObject)
            )
        }))
    .then(|| crate::kotlin_view::top_class(ctx.db, ctx.view))
    .and_then(|any| match any.kind(ctx.db) {
        TypeKind::Applied { base, args, outer } => Some((*base, args.to_vec(), *outer)),
        _ => None,
    });
    let classes = std::iter::once((tid, receiver_args.to_vec(), None))
        .chain(
            super::call::overriders_first(ctx, supers, &|class| {
                super::call::declares_method_named(ctx, class, method_name)
            })
            .into_iter()
            .filter_map(|s| match s.kind(ctx.db) {
                TypeKind::Applied { base, args, outer } => Some((*base, args.to_vec(), *outer)),
                _ => None,
            }),
        )
        .chain(any_fallback);
    let mut met: Vec<(TypeId<'db>, Vec<Type<'db>>, ReceiverMember<'db>)> = Vec::new();
    for (class, args, outer) in classes {
        for part in vlie_def::source_facade_parts(ctx.db, class) {
            let receiver = Receiver {
                ty: applied(part, &args),
                whole,
                written,
            };
            for member_index in super::call::declared_methods_named(ctx, part, method_name) {
                let name = ResolvedName::Member {
                    owner: part,
                    member_index,
                };
                if super::call::is_extension_function(ctx, &name)
                    || met.iter().any(|(_, _, m)| m.candidate.name == name)
                    || super::call::replaced_by_delegation(ctx, tid, supers, (part, member_index))
                {
                    continue;
                }
                let Some(candidate) = Candidate::declaration(ctx, &name, Site::Receiver(receiver))
                else {
                    continue;
                };
                let erased: Vec<Type<'db>> = candidate
                    .params
                    .iter()
                    .map(|p| super::overload::erasure(ctx, *p))
                    .collect();
                let overridden = met.iter().any(|(declaring, params, m)| {
                    *declaring != class
                        && same_override_parameters(
                            ctx,
                            (&m.candidate, params),
                            (&candidate, &erased),
                        )
                });
                if !overridden {
                    met.push((class, erased, ReceiverMember { candidate, outer }));
                }
            }
        }
    }
    met.into_iter()
        .map(|(_, _, member)| member)
        .filter(|member| {
            vlie_resolve::resolve::kotlin_candidate_available(
                ctx.db,
                ctx.file,
                &member.candidate.name,
            )
        })
        .collect()
}

/// Argument-mapped functional parameter types for specificity. Keep the
/// declared types for applicability, invocation inference and the final
/// comparison between otherwise equally specific SAM overloads.
struct ConvertedParameters<'db> {
    types: Vec<Type<'db>>,
    sam: bool,
    java_sam: bool,
}

impl<'db> ConvertedParameters<'db> {
    /// Read callback conversions at the applicable candidate's mapped
    /// arguments, including the function types of JVM function classes.
    fn for_call(
        ctx: &InferenceContext<'db>,
        params: &[Type<'db>],
        types: &[Type<'db>],
        args: &[vlie_hir::ExprId<'db>],
    ) -> Option<Self> {
        let mut sam = false;
        let mut java_sam = false;
        let converted = params
            .iter()
            .zip(types)
            .enumerate()
            .map(|(i, (&param, &arg))| {
                let callback = matches!(arg.kind(ctx.db), TypeKind::Function { .. })
                    || args
                        .get(i)
                        .is_some_and(|&expr| super::call::is_callback_argument(ctx, expr));
                if callback
                    && let TypeKind::Applied { base, .. } = param.kind(ctx.db)
                    && let Some((params, ret)) =
                        crate::walk::func::extract_sam_signature(param, ctx)
                {
                    if !crate::subtype_checker::is_kotlin_function_class(ctx.db, *base) {
                        sam = true;
                        java_sam |= crate::walk::call::owner_is_java(ctx, *base);
                    }
                    Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: None,
                            params: params.into_boxed_slice(),
                            ret,
                            suspend: false,
                        },
                        Nullability::NotNull,
                    )
                } else {
                    param
                }
            })
            .collect::<Vec<_>>();
        (converted != params).then_some(Self {
            types: converted,
            sam,
            java_sam,
        })
    }
}

/// Compare erased parameters using the Kotlin view of JVM signatures, shared
/// by inherited-member lookup and Java-override recognition.
fn same_override_parameters<'db>(
    ctx: &InferenceContext<'db>,
    (a, a_params): (&Candidate<'db>, &[Type<'db>]),
    (b, b_params): (&Candidate<'db>, &[Type<'db>]),
) -> bool {
    a.varargs == b.varargs
        && a_params.len() == b_params.len()
        && a_params
            .iter()
            .zip(b_params)
            .enumerate()
            .all(|(index, (&ap, &bp))| is_same_parameter(ctx, index, (&a.name, ap), (&b.name, bp)))
}

/// Whether a Kotlin member overrides an inherited Java method. Re-read the
/// declaration before call-site argument mapping and compare each inherited
/// signature through the declaring class's own type arguments.
fn overrides_java_method<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    let Some(own) = Candidate::of(ctx, name, Site::Declared) else {
        return false;
    };
    let erased = |candidate: &Candidate<'db>| {
        candidate
            .params
            .iter()
            .map(|&ty| super::overload::erasure(ctx, ty))
            .collect::<Vec<_>>()
    };
    let own_params = erased(&own);
    if own_params.iter().any(|ty| ty.has_error(ctx.db)) {
        return false;
    }
    let root = super::resolve::identity_class_type(ctx, owner);
    let inherited = crate::inherited_method_closure(ctx.db, ctx.view, owner);
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, root)
        .iter()
        .copied()
        .any(|ty| {
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return false;
            };
            if !super::call::owner_is_java(ctx, *base) {
                return false;
            }
            let site = Site::Receiver(Receiver {
                ty,
                whole: root,
                written: None,
            });
            inherited
                .methods
                .iter()
                .filter(|method| {
                    method.owner == *base
                        && !method.is_static
                        && method.name.as_str() == own.method_name.as_str()
                })
                .any(|method| {
                    let name = ResolvedName::Member {
                        owner: *base,
                        member_index: method.index,
                    };
                    Candidate::of(ctx, &name, site).is_some_and(|parent| {
                        let params = erased(&parent);
                        !params.iter().any(|ty| ty.has_error(ctx.db))
                            && same_override_parameters(
                                ctx,
                                (&own, &own_params),
                                (&parent, &params),
                            )
                    })
                })
        })
}

/// Whether the parameter at `index` of the method `a` and that of `b`, given
/// with their erased types, are one parameter of an override. The nullness
/// either writes makes no other method, and `IntRange.contains(Int)`
/// overrides the `contains(java.lang.Integer)` its type argument gives
/// `ClosedRange`. The JVM tells a primitive from its box, which Kotlin reads
/// as one class: so do two Java methods, and Kotlin's `Int` and `Int?`.
pub(super) fn is_same_parameter<'db>(
    ctx: &InferenceContext<'db>,
    index: usize,
    (a_method, a): (&ResolvedName<'db>, Type<'db>),
    (b_method, b): (&ResolvedName<'db>, Type<'db>),
) -> bool {
    let db = ctx.db;
    match (number_or_box(db, a), number_or_box(db, b)) {
        (Some(a_number), Some(b_number)) => {
            let boxes = |method| java_parameter_is_boxed(ctx, method, index);
            a_number == b_number
                && match (boxes(a_method), boxes(b_method)) {
                    (Some(a_boxed), Some(b_boxed)) => a_boxed == b_boxed,
                    _ => !matches!(
                        (a.nullability(db), b.nullability(db)),
                        (Nullability::NotNull, Nullability::Nullable)
                            | (Nullability::Nullable, Nullability::NotNull)
                    ),
                }
        }
        (None, None) => match (a.kind(db), b.kind(db)) {
            (TypeKind::Applied { base: a, .. }, TypeKind::Applied { base: b, .. }) => {
                vlie_def::same_mapped_type(db, ctx.view.target_platform(db), *a, *b)
            }
            _ => a.with_nullability_stripped(db) == b.with_nullability_stripped(db),
        },
        _ => false,
    }
}

/// The primitive whose values `ty` holds, boxed or not.
fn number_or_box<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
) -> Option<vlie_types::PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => Some(*primitive),
        TypeKind::Applied { base, .. } => crate::kotlin_view::kotlin_primitive_class(db, *base)
            .or_else(|| crate::castability::boxed_primitive_of(db, *base)),
        _ => None,
    }
}

/// Whether the Java method `method` declares its parameter at `index` with a
/// class or a type variable, and not with a primitive. `None` for a method
/// that isn't Java's.
fn java_parameter_is_boxed<'db>(
    ctx: &InferenceContext<'db>,
    method: &ResolvedName<'db>,
    index: usize,
) -> Option<bool> {
    let ResolvedName::Member {
        owner,
        member_index,
    } = *method
    else {
        return None;
    };
    if !super::call::owner_is_java(ctx, owner) {
        return None;
    }
    let signature =
        crate::member_parameters::declared_signature(ctx.db, ctx.view, owner, member_index)?;
    let declared = signature.params.get(index)?;
    Some(!matches!(declared, vlie_def::TypeRef::Primitive(_)))
}

/// Whether a Kotlin call through a receiver may recover through a declaration
/// that does not take its arguments after the applicable candidates run out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ArityFallback {
    /// Use the nearest declaration for recovery.
    Allowed,
    /// Continue the applicable-candidate search without recovery.
    Refused,
    /// As [`Self::Refused`], and pass over declarations of low priority, for
    /// which a farther level is asked first.
    OrdinaryOnly,
}

/// The type of the Kotlin call `lookup` through its receiver, selected once
/// among the members of the name the receiver's type has
/// ([`receiver_members`]) and typed as a member of the supertype that
/// declares it. A call no member applies to takes, when `fallback` allows
/// it, the member recovery takes among those of the call's arity, else the
/// declared result of the first member of the name, a best-effort type for
/// a call nothing fits; `None` when it refuses.
/// When a Kotlin call has no applicable candidate with the arguments' declared
/// types and at least one argument carries a pending `UnstableTypeTest`,
/// retry selection with those arguments narrowed. If a candidate becomes
/// applicable, demand the stability check for every argument whose narrowing
/// was actually required and return the narrowed selection and argument types.
pub(super) fn retry_with_unstable_type_test_args<'db>(
    ctx: &mut InferenceContext<'db>,
    candidates: &[Candidate<'db>],
    call: ExprId<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    witnesses: &[Type<'db>],
) -> Option<(KotlinSelection<'db>, Vec<InferTy<'db>>)> {
    if !args
        .iter()
        .any(|arg| ctx.in_progress.unstable_type_tests.contains_key(arg))
    {
        return None;
    }
    let narrowed_tys: Vec<InferTy<'db>> = args
        .iter()
        .enumerate()
        .map(
            |(i, arg)| match ctx.in_progress.unstable_type_tests.get(arg) {
                Some(test) => InferTy::Resolved(test.narrowed),
                None => arg_tys[i].clone(),
            },
        )
        .collect();
    let selection = KotlinSelection::of_candidates(
        ctx,
        candidates.to_vec(),
        call,
        &narrowed_tys,
        args,
        witnesses,
    );
    selection.applicable_candidate()?;
    let mut needed = Vec::new();
    for (i, &arg) in args.iter().enumerate() {
        if !ctx.in_progress.unstable_type_tests.contains_key(&arg) {
            continue;
        }
        let mut without = narrowed_tys.clone();
        without[i] = arg_tys[i].clone();
        let test_sel = KotlinSelection::of_candidates(
            ctx,
            candidates.to_vec(),
            call,
            &without,
            args,
            witnesses,
        );
        if test_sel.applicable_candidate().is_none() {
            needed.push(arg);
        }
    }
    for arg in needed {
        if let Some(test) = ctx.in_progress.unstable_type_tests.remove(&arg) {
            ctx.in_progress.require_type_test(arg, test);
        }
    }
    Some((selection, narrowed_tys))
}

pub(super) fn type_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &super::call::SelectionLookup<'_, 'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let call = lookup.call;
    let mut members = receiver_members(
        ctx,
        lookup.tid,
        &lookup.receiver_args,
        lookup.written,
        &lookup.supers,
        call.method_name,
    );
    if lookup.through_class_name {
        members.retain(|member| {
            !matches!(
                member.candidate.name,
                ResolvedName::Member { owner, member_index }
                    if super::resolve::is_instance_member(ctx, owner, member_index)
            )
        });
    }
    if members.is_empty() {
        return None;
    }
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let candidate_list: Vec<Candidate<'db>> = members
        .iter()
        .filter(|member| {
            fallback == ArityFallback::Allowed
                || (member.candidate.accessible
                    && !matches!(
                        &member.candidate.name,
                        ResolvedName::Member {
                            owner,
                            member_index
                        } if super::resolve::kotlin_member_hidden(
                            ctx,
                            lookup.tid,
                            *owner,
                            *member_index
                        )
                    ))
        })
        .map(|m| m.candidate.clone())
        .collect();
    let mut selection = KotlinSelection::of_candidates(
        ctx,
        candidate_list.clone(),
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    );
    let mut narrowed_arg_tys: Option<Vec<InferTy<'db>>> = None;
    if fallback != ArityFallback::Allowed
        && selection.applicable_candidate().is_none()
        && let Some((retried, tys)) = retry_with_unstable_type_test_args(
            ctx,
            &candidate_list,
            call.expr_id,
            call.arg_tys,
            call.args,
            &witnesses,
        )
    {
        selection = retried;
        narrowed_arg_tys = Some(tys);
    }
    let effective_arg_tys = narrowed_arg_tys.as_deref().unwrap_or(call.arg_tys);
    let chosen = match fallback {
        ArityFallback::Refused | ArityFallback::OrdinaryOnly => selection.applicable_candidate(),
        ArityFallback::Allowed => selection.typed_candidate(effective_arg_tys.len()),
    };
    if fallback == ArityFallback::Allowed
        && selection.applicable_candidate().is_none()
        && super::call::is_written_receiver_call(ctx, call.expr_id)
        && super::resolve::supertypes_fully_resolved(ctx, lookup.site)
        && super::mapped_members::java_receiver(ctx, lookup.site, call.method_name).is_none()
    {
        diagnose_kt_mapping_errors(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.args,
            call.arg_tys,
        );
    }
    // A low-priority member leaves the call to an ordinary extension.
    if fallback != ArityFallback::Allowed
        && chosen.is_some_and(|candidate| has_low_priority(ctx, &candidate.name))
        && (fallback == ArityFallback::OrdinaryOnly
            || lookup.written.is_some_and(|receiver| {
                super::extension::has_ordinary_extension(ctx, call, receiver)
            }))
    {
        return None;
    }
    let Some(candidate) = chosen.cloned() else {
        return match fallback {
            ArityFallback::Refused | ArityFallback::OrdinaryOnly => {
                ctx.in_progress
                    .refused_call_candidates
                    .entry(call.expr_id)
                    .or_default()
                    .extend(members.iter().map(|member| member.candidate.name.clone()));
                None
            }
            ArityFallback::Allowed => {
                selection.record_navigation_candidates(
                    ctx,
                    call.expr_id,
                    members.iter().map(|member| member.candidate.name.clone()),
                );
                Some(InferTy::Resolved(members[0].candidate.result.read(ctx)))
            }
        };
    };
    if super::call::is_written_receiver_call(ctx, call.expr_id) {
        kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            effective_arg_tys,
            lookup.written,
        );
    }
    super::call::check_ambiguous_context_argument(
        ctx,
        call.expr_id,
        selection.context_parameters(&candidate.name),
    );
    // An inner supertype carries the enclosing type the clause naming it
    // gives (`extends Out<Long>.A`), which a return type naming an
    // enclosing class's parameter reads.
    let outer = members
        .iter()
        .find(|m| m.candidate.name == candidate.name)
        .and_then(|m| m.outer);
    let result = super::call::type_selected_member(
        ctx,
        call.expr_id,
        &candidate,
        effective_arg_tys,
        call.args,
        call.type_args,
        lookup.written,
    )?;
    selection.record_navigation_candidates(
        ctx,
        call.expr_id,
        members.iter().map(|member| member.candidate.name.clone()),
    );
    Some(match result {
        InferTy::Resolved(t) => {
            InferTy::Resolved(crate::context::substitute_enclosing(ctx.db, outer, t))
        }
        result => result,
    })
}

/// The value parameters of a Kotlin library function, excluding its receiver.
pub(super) fn classpath_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<vlie_def::KotlinValueParam>> {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    ctx.type_decl(owner)
        .member_kotlin_value_params(ctx.db, member_index)
}

/// Explicit type arguments restrict Kotlin function candidates before
/// argument attribution as well as during overload selection.
pub(super) fn explicit_type_arg_count_fits(candidate: &Candidate<'_>, count: usize) -> bool {
    count == 0
        || candidate
            .type_params
            .as_ref()
            .is_some_and(|own| own.names.len() == count)
}

/// The candidates of a Kotlin call with explicit type arguments `witnesses`.
/// Kotlin's `MapTypeArguments` resolution stage requires the count to match,
/// including non-generic declarations. Substitute the witnesses before
/// testing applicability and specificity; if no count matches, retain the
/// declarations for recovery but mark them inapplicable.
pub(super) fn with_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    lists: Vec<Candidate<'db>>,
    witnesses: &[Type<'db>],
) -> Vec<Candidate<'db>> {
    if witnesses.is_empty() {
        return lists;
    }
    let applied: Vec<Candidate<'db>> = lists
        .iter()
        .filter_map(|sig| {
            if !explicit_type_arg_count_fits(sig, witnesses.len()) {
                return None;
            }
            let own = sig.type_params.as_ref()?;
            let callee_is_java = candidate_is_java(ctx, &sig.name);
            let adapted = crate::java_nullability::adapt_explicit_java_type_args(
                ctx,
                callee_is_java,
                witnesses,
            );
            Some(super::overload::with_type_args_applied(
                ctx, sig, own, &adapted,
            ))
        })
        .collect();
    if applied.is_empty() {
        lists
            .into_iter()
            .map(|mut candidate| {
                candidate.type_arg_fit = TypeArgFit::WrongCount;
                candidate
            })
            .collect()
    } else {
        applied
    }
}
