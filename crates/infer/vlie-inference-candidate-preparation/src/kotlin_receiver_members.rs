// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects receiver member candidates and converts their parameter signatures.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, Receiver, Site};

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
use vlie_inference_functional::kotlin_override_signatures::erased_array_component;
use vlie_inference_functional::kotlin_override_signatures::erased_override_array;
use vlie_inference_functional::kotlin_override_signatures::same_signature;
use vlie_inference_receiver_lookup::kotlin_member_signatures::MemberRoot;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ReceiverMember;
use vlie_inference_receiver_lookup::kotlin_member_signatures::supertype_of;
use vlie_inference_type_attribution::kotlin_parameter_comparison::is_same_parameter;

/// Argument-mapped functional parameter types for specificity. Keep the
/// declared types for applicability, invocation inference and the final
/// comparison between otherwise equally specific SAM overloads.
pub struct ConvertedParameters<'db> {
    pub types: Vec<Type<'db>>,
    pub sam: bool,
    pub java_sam: bool,
}

impl<'db> ConvertedParameters<'db> {
    /// Read callback conversions at the applicable candidate's mapped
    /// arguments, including the function types of JVM function classes.
    pub fn for_call(
        ctx: &InferenceContext<'db>,
        params: &[Type<'db>],
        types: &[Type<'db>],
        args: &[vlie_hir_queries::ExprId<'db>],
    ) -> Option<Self> {
        let mut sam = false;
        let mut java_sam = false;
        let converted = params
            .iter()
            .enumerate()
            .map(|(i, &param)| {
                let Some(&arg) = types.get(i) else {
                    return param;
                };
                let callback = matches!(arg.kind(ctx.db), TypeKind::Function { .. })
                    || vlie_type_relations::subtype_checker::function_value_signature(
                        ctx.db, arg, true,
                    )
                    .is_some()
                    || args.get(i).is_some_and(|&expr| {
                        vlie_inference_receiver_lookup::call_site::is_callback_argument(ctx, expr)
                    });
                if callback
                    && let TypeKind::Applied { base, .. } = param.kind(ctx.db)
                    && let Some(sam_fn) =
                        vlie_inference_overload_applicability::functional_descriptors::function_type(param, ctx)
                {
                    if !vlie_type_views::function_class::is_kotlin_function_class(ctx.db, *base) {
                        sam = true;
                        java_sam |= vlie_inference_context::utils::owner_is_java(ctx, *base);
                    }
                    Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: sam_fn.receiver,
                            params: sam_fn.params.into_boxed_slice(),
                            ret: sam_fn.ret,
                            suspend: sam_fn.suspend,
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

/// The methods named `method_name` of the classes `roots` and their
/// supertypes, each with the index of the root that reaches it first.
pub fn inherited_members<'db>(
    ctx: &InferenceContext<'db>,
    roots: &[MemberRoot<'_, 'db>],
    method_name: &str,
    super_access: bool,
) -> Vec<(usize, ReceiverMember<'db>)> {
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
    // Every root and supertype once, with the root that reaches it.
    let mut types: Vec<Type<'db>> = Vec::new();
    let mut reached: FxHashMap<Type<'db>, usize> = FxHashMap::default();
    for (index, root) in roots.iter().enumerate() {
        let own = applied(root.tid, root.args);
        for ty in std::iter::once(own).chain(root.supers.iter().copied()) {
            let prev = reached.len();
            reached.entry(ty).or_insert(index);
            if reached.len() > prev {
                types.push(ty);
            }
        }
    }
    let is_top = |base: TypeId<'db>| {
        base.is(ctx.db, WellKnownType::KotlinAny) || base.is(ctx.db, WellKnownType::JavaLangObject)
    };
    let is = |ty: Type<'db>, class| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if base.is(ctx.db, class));
    let mut classes: Vec<_> =
        vlie_inference_receiver_lookup::call_site::overriders_first(ctx, &types, &|class| {
            vlie_inference_receiver_lookup::call_site::declares_method_named(
                ctx,
                class,
                method_name,
            ) || (super_access
                && vlie_type_views::kotlin_view::mapped_java_member_class(ctx.db, ctx.view, class)
                    .is_some_and(|java| {
                        vlie_inference_receiver_lookup::call_site::declares_method_named(
                            ctx,
                            java,
                            method_name,
                        )
                    }))
        })
        .into_iter()
        .map(|ty| (reached.get(&ty).copied().unwrap_or(0), ty))
        .collect();
    // Kotlin reads `java.lang.Object` as `kotlin.Any`, so the members that
    // `Any` declares come before the ones of the class file: `toString()` is
    // a `String` on a Java class, not a `String!`.
    if !types.is_empty() && !types.iter().any(|&ty| is(ty, WellKnownType::KotlinAny)) {
        let object = classes.iter().position(|&(root, ty)| {
            is(ty, WellKnownType::JavaLangObject)
                && !roots[root].tid.is(ctx.db, WellKnownType::JavaLangObject)
        });
        let root = object.map_or(0, |at| classes[at].0);
        classes.insert(
            object.unwrap_or(classes.len()),
            (
                root,
                vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view),
            ),
        );
    }
    // Each method met, with the class type declaring it and its erased
    // parameters.
    let mut met: Vec<(Type<'db>, Vec<Type<'db>>, usize, ReceiverMember<'db>)> = Vec::new();
    let mut seen_names: FxHashSet<ResolvedName<'db>> = FxHashSet::default();
    for (root, ty) in classes {
        let TypeKind::Applied {
            base: class,
            args,
            outer,
        } = ty.kind(ctx.db)
        else {
            continue;
        };
        let (class, outer) = (*class, *outer);
        let written = roots[root].written;
        let whole = applied(roots[root].tid, roots[root].args);
        let mapped = super_access
            .then(|| {
                vlie_type_views::kotlin_view::mapped_java_member_class(ctx.db, ctx.view, class)
            })
            .flatten();
        for part in vlie_declaration_index::source_facade_parts(ctx.db, class)
            .into_iter()
            .chain(mapped)
        {
            let receiver = Receiver {
                ty: applied(part, args),
                whole,
                written,
            };
            for member_index in
                crate::candidate_preparation::declared_methods_named(ctx, part, method_name)
            {
                let name = ResolvedName::Member {
                    owner: part,
                    member_index,
                };
                if Some(part) == mapped
                    && !vlie_type_overrides::mapped_super::mapped_java_super_member(
                        ctx.db,
                        ctx.view,
                        class,
                        part,
                        member_index,
                    )
                    || vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, &name)
                    || (roots[root].tid != part
                        && vlie_inference_type_attribution::member_type_projection::jvm_only_object_member(
                            ctx,
                            part,
                            member_index,
                        ))
                    || seen_names.contains(&name)
                    || vlie_inference_type_attribution::invocation_types::replaced_by_delegation(
                        ctx,
                        roots[root].tid,
                        &roots[root].supers,
                        (part, member_index),
                    )
                {
                    continue;
                }
                let Some(candidate) = Candidate::of(ctx, &name, Site::Receiver(receiver)) else {
                    continue;
                };
                let erased: Vec<Type<'db>> = candidate
                    .params
                    .iter()
                    .map(|p| {
                        vlie_inference_type_attribution::application_diagnostics::erasure(ctx, *p)
                    })
                    .collect();
                // A method overrides one of equal erasure among the members
                // of one class or across subtype/supertype bounds. Between
                // unrelated classes, those of two bounds, equal erasures leave
                // two overloads: `f(List<Int>)` beside `f(List<String>)`.
                let mut overridden_by_existing = false;
                let mut overrides_indices: smallvec::SmallVec<[usize; 2]> =
                    smallvec::SmallVec::new();
                let mut unrelated_index: Option<usize> = None;
                for (index, (declaring, params, from, m)) in met.iter().enumerate() {
                    let TypeKind::Applied { base, .. } = declaring.kind(ctx.db) else {
                        continue;
                    };
                    if *base == class {
                        continue;
                    }
                    let current_super = supertype_of(ctx, ty, *base);
                    let existing_super = supertype_of(ctx, *declaring, class);
                    let current_overrides = (is_top(*base) || current_super.is_some())
                        && !(is_top(class) || existing_super.is_some());
                    let existing_overrides = !current_overrides
                        && (*from == root || is_top(class) || existing_super.is_some());
                    if existing_overrides {
                        if overrides_member(
                            ctx,
                            (&m.candidate, params, *declaring),
                            (&candidate, &erased, ty),
                            existing_super,
                        ) {
                            overridden_by_existing = true;
                            break;
                        }
                    } else if current_overrides {
                        if overrides_member(
                            ctx,
                            (&candidate, &erased, ty),
                            (&m.candidate, params, *declaring),
                            current_super,
                        ) {
                            overrides_indices.push(index);
                        }
                    } else if unrelated_index.is_none()
                        && same_signature(ctx, &m.candidate, &candidate)
                    {
                        unrelated_index = Some(index);
                    }
                }
                let selected = (ty, erased, root, ReceiverMember { candidate, outer });
                if overridden_by_existing {
                    // Hidden by an overriding subtype already collected.
                } else if let Some(&first) = overrides_indices.first() {
                    // A subtype bound listed after its supertype bound
                    // replaces the supertype's overridden declaration.
                    seen_names.insert(name);
                    met[first] = selected;
                    for &extra in overrides_indices[1..].iter().rev() {
                        met.remove(extra);
                    }
                } else if let Some(index) = unrelated_index {
                    // Across unrelated bounds the common signature exposes
                    // the visible declaration even when the other bound's
                    // declaration of that signature is inaccessible. Actual
                    // overrides continue to hide their inherited method.
                    let reachable = |root: usize, member: &ReceiverMember<'db>| {
                        member.candidate.accessible
                            && !matches!(&member.candidate.name,
                                ResolvedName::Member { owner, member_index }
                                if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden(
                                    ctx, roots[root].tid, *owner, *member_index))
                    };
                    if !reachable(met[index].2, &met[index].3) && reachable(root, &selected.3) {
                        seen_names.insert(name);
                        met[index] = selected;
                    }
                } else {
                    seen_names.insert(name);
                    met.push(selected);
                }
            }
        }
    }
    met.into_iter()
        .map(|(_, _, root, member)| (root, member))
        .filter(|(_, member)| {
            vlie_name_resolution::is_kotlin_callable_available(
                ctx.db,
                &member.candidate.name,
                ctx.file,
            )
        })
        .collect()
}

/// The JVM signature of a variable-arity declaration has an array parameter
/// regardless of its vararg flag. A Kotlin source candidate carries its
/// element type, while Java and class-file candidates carry the array.
fn override_parameter_erasures<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    erased: &[Type<'db>],
) -> Vec<Type<'db>> {
    let source = (!matches!(
        candidate.name,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ))
    .then(|| crate::kotlin_call_mapping::kt_candidate_params(ctx, &candidate.name))
    .flatten();
    let source_vararg = |index: usize| {
        source
            .as_ref()
            .and_then(|params| params.get(index))
            .is_some_and(|p| p.is_vararg)
    };
    let written = vlie_inference_context::utils::called_member(ctx, &candidate.name).and_then(
        |(owner, index)| {
            vlie_type_relations::member_parameters::declared_signature(
                ctx.db, ctx.view, owner, index,
            )
        },
    );
    let declared = source
        .as_ref()
        .filter(|params| params.iter().any(|p| p.is_vararg))
        .and_then(|_| Candidate::of(ctx, &candidate.name, Site::Declared));
    erased
        .iter()
        .enumerate()
        .map(|(index, &erased)| {
            let Some(&param) = candidate.params.get(index) else {
                return erased;
            };
            let raw = written
                .as_ref()
                .and_then(|signature| signature.params.get(index));
            if source_vararg(index) {
                let primitive = declared
                    .as_ref()
                    .and_then(|candidate| candidate.params.get(index))
                    .and_then(|&element| {
                        vlie_type_views::kotlin_view::primitive_of(ctx.db, element)
                    });
                let element = erased_array_component(ctx, param, raw, primitive);
                Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull)
            } else {
                erased_override_array(ctx, param, raw).unwrap_or(erased)
            }
        })
        .collect()
}

/// Whether `sub` overrides `sup`, checking both `sup`'s own instantiation and
/// (when an intersection bound has a more generic supertype like `Slot<T>`
/// beside `IntSlot : Slot<Int>`) `sup` instantiated at `sub`'s supertype `sup_via`.
fn overrides_member<'db>(
    ctx: &InferenceContext<'db>,
    (sub, sub_erased, sub_ty): (&Candidate<'db>, &[Type<'db>], Type<'db>),
    (sup, sup_erased, sup_ty): (&Candidate<'db>, &[Type<'db>], Type<'db>),
    sup_via: Option<Type<'db>>,
) -> bool {
    if same_override_parameters(ctx, (sub, sub_erased), (sup, sup_erased)) {
        return true;
    }
    let Some(via) = sup_via.filter(|&via| via != sup_ty) else {
        return false;
    };
    let site = Site::Receiver(Receiver {
        ty: via,
        whole: sub_ty,
        written: None,
    });
    let Some(via_candidate) = Candidate::of(ctx, &sup.name, site) else {
        return false;
    };
    let via_erased: Vec<Type<'db>> = via_candidate
        .params
        .iter()
        .map(|p| vlie_inference_type_attribution::application_diagnostics::erasure(ctx, *p))
        .collect();
    same_override_parameters(ctx, (sub, sub_erased), (&via_candidate, &via_erased))
}

/// The methods named `method_name` a Kotlin call through the class `tid`
/// with the arguments `receiver_args` chooses among: the ones `tid`
/// declares, then those of each supertype in `supers`, the receiver's
/// supertypes with each declaring one ordered before those it overrides,
/// each read as a member of the receiver through that supertype's
/// arguments. A Kotlin class's members are its own and the ones it inherits
/// and doesn't override, so a supertype's method whose parameter types, read
/// through the receiver and erased, are those of a method already met in a
/// class that extends it is overridden there and is no member of the
/// receiver.
/// Member extensions are excluded because they require an extension
/// receiver of their own. Each class's methods include those of every part
/// of a multi-file facade.
pub fn receiver_members<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    receiver_args: &[TypeArg<'db>],
    written: Option<Type<'db>>,
    supers: &[Type<'db>],
    method_name: &str,
) -> Vec<ReceiverMember<'db>> {
    let root = MemberRoot {
        tid,
        args: receiver_args,
        written,
        supers: supers.into(),
    };
    inherited_members(ctx, &[root], method_name, false)
        .into_iter()
        .map(|(_, member)| member)
        .collect()
}

/// Compare erased parameters using the Kotlin view of JVM signatures, shared
/// by inherited-member lookup and Java-override recognition.
pub fn same_override_parameters<'db>(
    ctx: &InferenceContext<'db>,
    (a, a_params): (&Candidate<'db>, &[Type<'db>]),
    (b, b_params): (&Candidate<'db>, &[Type<'db>]),
) -> bool {
    if a_params.len() != b_params.len() {
        return false;
    }
    let same = |a_params: &[Type<'db>], b_params: &[Type<'db>]| {
        a_params
            .iter()
            .zip(b_params)
            .enumerate()
            .all(|(index, (&ap, &bp))| is_same_parameter(ctx, index, (&a.name, ap), (&b.name, bp)))
    };
    if !a.varargs && !b.varargs {
        return same(a_params, b_params);
    }
    let a_params = override_parameter_erasures(ctx, a, a_params);
    let b_params = override_parameter_erasures(ctx, b, b_params);
    same(&a_params, &b_params)
}
