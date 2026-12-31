// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overload resolution (SPC-0550). Receiver members form one level;
//! lexical declarations, implicit receivers, and imports supply further
//! levels through the scope resolver. Selection compares applicable candidates
//! within a level, and the next level is queried only after an applicability miss.
//! The levels are searched twice when an argument is under an unstable smart
//! cast ([`super::unstable_smartcast`]): first without it and then with it.

mod applicability;
mod callee;
mod candidate;
mod diagnostics;
mod mapping;
mod postponed;
mod priority;
mod selection;

pub(super) use postponed::{
    Targets, branch_results, complete_kotlin_call, has_incomplete_result, has_nested_branch_call,
    is_incomplete_result, joint_argument, lambda_tail, post_call_receiver, record_nested,
    refresh_branch_expr, schedule_call,
};

pub(super) use candidate::{
    KotlinCandidate, extension_receiver, signature_types_at_least_as_specific,
};
pub(super) use diagnostics::{
    KotlinChoice, diagnose_kt_call_application, diagnose_kt_mapping_errors,
    diagnose_kt_nullability_arg_errors, diagnose_refused_java_named_arguments, kotlin_choice,
    kotlin_overload_ambiguity, kt_arguments_are_judged, mentions_function_type,
    report_kotlin_overload,
};
pub(super) use mapping::{
    apply_expected_argument_mapping, candidate_is_java, effective_kotlin_parameters,
    kt_candidate_params, map_arguments,
};
pub(super) use priority::{by_priority, has_lambda_return_resolution, has_low_priority};
pub(super) use selection::KotlinSelection;

use rustc_hash::{FxHashMap, FxHashSet};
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

/// Whether the call selects a member through a supertype scope.
pub(super) fn is_super_call<'db>(ctx: &InferenceContext<'db>, expr: vlie_hir::ExprId<'db>) -> bool {
    matches!(&ctx.bwsm.body.exprs[expr], vlie_hir::Expr::Call { receiver: Some(receiver), .. }
        if matches!(ctx.bwsm.body.exprs[*receiver], vlie_hir::Expr::Super { .. }))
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
pub(super) fn receiver_members<'db>(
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

/// [`receiver_members`] of a receiver whose members come from several
/// classes, a type parameter's bounds or an intersection's parts, with
/// inheritance applied across all of them: a method two of them inherit is
/// met once, and one that a class of either overrides is no member. Each
/// method comes with the class in `classes` that reaches it first.
pub(super) fn members_of_classes<'db>(
    ctx: &InferenceContext<'db>,
    classes: &[Type<'db>],
    method_name: &str,
    super_access: bool,
) -> Vec<(Type<'db>, ReceiverMember<'db>)> {
    let roots: Vec<MemberRoot<'_, 'db>> = classes
        .iter()
        .filter_map(|&class| match class.kind(ctx.db) {
            TypeKind::Applied { base, args, .. } => Some(MemberRoot {
                tid: *base,
                args,
                written: Some(class),
                supers: crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                    .iter()
                    .copied()
                    .collect(),
            }),
            _ => None,
        })
        .collect();
    inherited_members(ctx, &roots, method_name, super_access)
        .into_iter()
        .filter_map(|(root, member)| Some((roots[root].written?, member)))
        .collect()
}

/// One class a receiver has members of.
struct MemberRoot<'a, 'db> {
    tid: TypeId<'db>,
    args: &'a [TypeArg<'db>],
    /// The receiver as the call reads it.
    written: Option<Type<'db>>,
    /// The class's supertypes, breadth first.
    supers: smallvec::SmallVec<[Type<'db>; 8]>,
}

/// The methods named `method_name` of the classes `roots` and their
/// supertypes, each with the index of the root that reaches it first.
fn inherited_members<'db>(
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
    let mut classes: Vec<_> = super::call::overriders_first(ctx, &types, &|class| {
        super::call::declares_method_named(ctx, class, method_name)
            || (super_access
                && crate::kotlin_view::mapped_java_member_class(ctx.db, ctx.view, class)
                    .is_some_and(|java| super::call::declares_method_named(ctx, java, method_name)))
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
            (root, crate::kotlin_view::top_class(ctx.db, ctx.view)),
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
            .then(|| crate::kotlin_view::mapped_java_member_class(ctx.db, ctx.view, class))
            .flatten();
        for part in vlie_def::source_facade_parts(ctx.db, class)
            .into_iter()
            .chain(mapped)
        {
            let receiver = Receiver {
                ty: applied(part, args),
                whole,
                written,
            };
            for member_index in super::call::declared_methods_named(ctx, part, method_name) {
                let name = ResolvedName::Member {
                    owner: part,
                    member_index,
                };
                if Some(part) == mapped
                    && !crate::kotlin_view::mapped_java_super_member(
                        ctx.db,
                        ctx.view,
                        class,
                        part,
                        member_index,
                    )
                    || super::call::is_extension_function(ctx, &name)
                    || (roots[root].tid != part
                        && super::resolve::jvm_only_object_member(ctx, part, member_index))
                    || seen_names.contains(&name)
                    || super::call::replaced_by_delegation(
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
                    .map(|p| super::overload::erasure(ctx, *p))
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
                                if super::resolve::kotlin_member_hidden(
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
            vlie_resolve::is_kotlin_callable_available(ctx.db, &member.candidate.name, ctx.file)
        })
        .collect()
}

/// The parameterized supertype of `sub` whose base is `class`, if any.
fn supertype_of<'db>(
    ctx: &InferenceContext<'db>,
    sub: Type<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, sub)
        .iter()
        .copied()
        .find(|ty| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class))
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
        .map(|p| super::overload::erasure(ctx, *p))
        .collect();
    same_override_parameters(ctx, (sub, sub_erased), (&via_candidate, &via_erased))
}

/// Whether two methods declare one signature: the same type parameter
/// bounds and parameter types, type arguments included and nullness aside,
/// each one's own type parameters matched by position.
fn same_signature<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
) -> bool {
    let own = |candidate: &Candidate<'db>| candidate.type_params.as_ref().map(|own| own.owner);
    let same = |x: &Type<'db>, y: &Type<'db>| {
        super::func::same_candidate_type(
            ctx.db,
            x.with_nullability_stripped(ctx.db),
            own(a),
            y.with_nullability_stripped(ctx.db),
            own(b),
        )
    };
    fn bounds<'a, 'db>(candidate: &'a Candidate<'db>) -> &'a [Vec<Type<'db>>] {
        candidate
            .type_params
            .as_ref()
            .map_or(&[], |own| own.bounds.as_slice())
    }
    let (a_bounds, b_bounds) = (bounds(a), bounds(b));
    a.varargs == b.varargs
        && a.params.len() == b.params.len()
        && a_bounds.len() == b_bounds.len()
        && a_bounds
            .iter()
            .zip(b_bounds)
            .all(|(x, y)| x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)))
        && a.params.iter().zip(&b.params).all(|(x, y)| same(x, y))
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
                    || crate::subtype_checker::function_value_signature(ctx.db, arg, true)
                        .is_some()
                    || args
                        .get(i)
                        .is_some_and(|&expr| super::call::is_callback_argument(ctx, expr));
                if callback
                    && let TypeKind::Applied { base, .. } = param.kind(ctx.db)
                    && let Some(sam_fn) = crate::walk::func::function_type(param, ctx)
                {
                    if !crate::subtype_checker::is_kotlin_function_class(ctx.db, *base) {
                        sam = true;
                        java_sam |= crate::walk::call::owner_is_java(ctx, *base);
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

/// Compare erased parameters using the Kotlin view of JVM signatures, shared
/// by inherited-member lookup and Java-override recognition.
pub(super) fn same_override_parameters<'db>(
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
    .then(|| mapping::kt_candidate_params(ctx, &candidate.name))
    .flatten();
    let source_vararg = |index: usize| {
        source
            .as_ref()
            .and_then(|params| params.get(index))
            .is_some_and(|p| p.is_vararg)
    };
    let written = super::call::called_member(ctx, &candidate.name).and_then(|(owner, index)| {
        crate::member_parameters::declared_signature(ctx.db, ctx.view, owner, index)
    });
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
                    .and_then(|&element| crate::kotlin_view::primitive_of(ctx.db, element));
                let element = erased_array_component(ctx, param, raw, primitive);
                Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull)
            } else {
                erased_override_array(ctx, param, raw).unwrap_or(erased)
            }
        })
        .collect()
}

/// Preserve array component erasure and primitive storage. Kotlin maps both
/// a JVM primitive and its wrapper to the same classifier, but their array
/// descriptors differ (for example `int[]` and `Integer[]`).
fn erased_override_array<'db>(
    ctx: &InferenceContext<'db>,
    array: Type<'db>,
    raw: Option<&vlie_def::TypeRef>,
) -> Option<Type<'db>> {
    let element = crate::kotlin_view::array_element(ctx.db, ctx.view, array)?;
    let raw_element = match raw.map(vlie_def::TypeRef::unannotated) {
        Some(vlie_def::TypeRef::Array { element, .. }) => Some(element.as_ref()),
        _ => None,
    };
    let primitive = match raw_element.map(vlie_def::TypeRef::unannotated) {
        Some(vlie_def::TypeRef::Primitive(p)) => {
            crate::kotlin_view::primitive_of(ctx.db, crate::context::primitive_type(ctx.db, *p))
        }
        Some(_) => None,
        None => match array.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                let fqn = base.fqn_ref(ctx.db);
                if fqn.package.as_str() == "kotlin"
                    && let [class] = fqn.class_path.as_ref()
                {
                    vlie_types::PrimitiveType::ALL
                        .into_iter()
                        .find(|primitive| {
                            primitive.kotlin_array_class_name().strip_prefix("kotlin.")
                                == Some(class.as_str())
                        })
                } else {
                    None
                }
            }
            _ => match element.kind(ctx.db) {
                TypeKind::Primitive(p) => Some(*p),
                _ => None,
            },
        },
    };
    let element = erased_array_component(ctx, element, raw_element, primitive);
    Some(Type::new(
        ctx.db,
        TypeKind::Array(element),
        Nullability::NotNull,
    ))
}

fn erased_array_component<'db>(
    ctx: &InferenceContext<'db>,
    element: Type<'db>,
    raw: Option<&vlie_def::TypeRef>,
    primitive: Option<vlie_types::PrimitiveType>,
) -> Type<'db> {
    if let Some(primitive) = primitive {
        return Type::new(ctx.db, TypeKind::Primitive(primitive), Nullability::NotNull);
    }
    let element = match element.kind(ctx.db) {
        TypeKind::Primitive(p) => ctx.value_type(*p),
        _ => element,
    };
    erased_override_array(ctx, element, raw)
        .unwrap_or_else(|| super::overload::erasure(ctx, element))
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
    let mut java_methods_by_owner: FxHashMap<TypeId<'db>, smallvec::SmallVec<[u32; 2]>> =
        FxHashMap::default();
    for method in &inherited.methods {
        if !method.is_static && method.name.as_str() == own.method_name.as_str() {
            java_methods_by_owner
                .entry(method.owner)
                .or_default()
                .push(method.index);
        }
    }
    if java_methods_by_owner.is_empty() {
        return false;
    }
    let mut non_java_owners: FxHashSet<TypeId<'db>> = FxHashSet::default();
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, root)
        .iter()
        .copied()
        .any(|ty| {
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return false;
            };
            let Some(indices) = java_methods_by_owner.get(base) else {
                return false;
            };
            if non_java_owners.contains(base) {
                return false;
            }
            if !super::call::owner_is_java(ctx, *base) {
                non_java_owners.insert(*base);
                return false;
            }
            let site = Site::Receiver(Receiver {
                ty,
                whole: root,
                written: None,
            });
            indices.iter().any(|&member_index| {
                let name = ResolvedName::Member {
                    owner: *base,
                    member_index,
                };
                Candidate::of(ctx, &name, site).is_some_and(|parent| {
                    let params = erased(&parent);
                    !params.iter().any(|ty| ty.has_error(ctx.db))
                        && same_override_parameters(ctx, (&own, &own_params), (&parent, &params))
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
fn is_same_parameter<'db>(
    ctx: &InferenceContext<'db>,
    index: usize,
    (a_method, a): (&ResolvedName<'db>, Type<'db>),
    (b_method, b): (&ResolvedName<'db>, Type<'db>),
) -> bool {
    let db = ctx.db;
    let unwrap_flexible = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Flexible { lower, .. } => *lower,
        _ => ty,
    };
    let a = unwrap_flexible(a);
    let b = unwrap_flexible(b);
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
pub(super) fn type_receiver_call<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &super::call::SelectionLookup<'_, 'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    type_receiver_call_among(ctx, std::slice::from_ref(lookup), fallback).map(|(_, result)| result)
}

/// [`type_receiver_call`] through every class in `lookups`, one call's
/// lookups through a type parameter's bounds or an intersection's parts:
/// selected once among the members of all of them ([`members_of_classes`]).
/// The result comes with the index of the lookup that reaches the selected
/// member.
pub(super) fn type_receiver_call_among<'db>(
    ctx: &mut InferenceContext<'db>,
    lookups: &[super::call::SelectionLookup<'_, 'db>],
    fallback: ArityFallback,
) -> Option<(usize, InferTy<'db>)> {
    let call = lookups.first()?.call;
    let roots: Vec<MemberRoot<'_, 'db>> = lookups
        .iter()
        .map(|lookup| MemberRoot {
            tid: lookup.tid,
            args: &lookup.receiver_args,
            written: lookup.written,
            supers: lookup.supers.iter().copied().collect(),
        })
        .collect();
    let mut members = inherited_members(
        ctx,
        &roots,
        call.method_name,
        is_super_call(ctx, call.expr_id),
    );
    members.retain(|(root, member)| {
        !lookups[*root].through_class_name
            || !matches!(
                member.candidate.name,
                ResolvedName::Member { owner, member_index }
                    if super::resolve::is_instance_member(ctx, owner, member_index)
                        || (owner != lookups[*root].tid
                            && ctx.type_decl(owner).kind(ctx.db).is_interface_like())
            )
    });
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
        .filter(|(root, member)| {
            fallback == ArityFallback::Allowed
                || (member.candidate.accessible
                    && !matches!(
                        &member.candidate.name,
                        ResolvedName::Member {
                            owner,
                            member_index
                        } if super::resolve::kotlin_member_hidden(
                            ctx,
                            lookups[*root].tid,
                            *owner,
                            *member_index
                        )
                    ))
        })
        .map(|(_, m)| m.candidate.clone())
        .collect();
    let selection = KotlinSelection::of_candidates(
        ctx,
        candidate_list,
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    );
    let chosen = match fallback {
        ArityFallback::Refused | ArityFallback::OrdinaryOnly => selection.applicable_candidate(),
        ArityFallback::Allowed => selection.typed_candidate(call.arg_tys.len()),
    };
    let any_incomplete_members = lookups
        .iter()
        .any(|l| super::receiver_bounds::has_incomplete_members(ctx, l.site));
    if fallback == ArityFallback::Allowed
        && selection.applicable_candidate().is_none()
        && super::call::is_written_receiver_call(ctx, call.expr_id)
        && !any_incomplete_members
        && !lookups
            .iter()
            .any(|l| super::mapped_members::java_receiver(ctx, l.site, call.method_name).is_some())
        && !diagnose_kt_nullability_arg_errors(ctx, &selection, call.args, call.arg_tys)
    {
        diagnose_kt_call_application(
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
            || lookups.iter().any(|l| {
                l.written.is_some_and(|receiver| {
                    super::extension::has_ordinary_extension(ctx, call, receiver)
                })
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
                    .extend(
                        members
                            .iter()
                            .map(|(_, member)| member.candidate.name.clone()),
                    );
                None
            }
            ArityFallback::Allowed => {
                selection.record_navigation_candidates(
                    ctx,
                    call.expr_id,
                    members
                        .iter()
                        .map(|(_, member)| member.candidate.name.clone()),
                );
                let (root, member) = &members[0];
                Some((*root, InferTy::Resolved(member.candidate.result.read(ctx))))
            }
        };
    };
    let selected = members
        .iter()
        .find(|(_, m)| m.candidate.name == candidate.name);
    let root = selected.map_or(0, |(root, _)| *root);
    // An inner supertype carries the enclosing type the clause naming it
    // gives (`extends Out<Long>.A`), which a return type naming an
    // enclosing class's parameter reads.
    let outer = selected.and_then(|(_, m)| m.outer);
    let lookup = &lookups[root];
    if super::call::is_written_receiver_call(ctx, call.expr_id) && !any_incomplete_members {
        kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.arg_tys,
            lookup.written,
        );
    }
    super::call::check_ambiguous_context_argument(
        ctx,
        call.expr_id,
        selection.context_parameters(&candidate.name),
    );
    let result = super::call::type_selected_member(
        ctx,
        call.expr_id,
        &candidate,
        call.arg_tys,
        call.args,
        call.type_args,
        lookup.written,
    )?;
    selection.record_navigation_candidates(
        ctx,
        call.expr_id,
        members
            .iter()
            .map(|(_, member)| member.candidate.name.clone()),
    );
    let result = match result {
        InferTy::Resolved(t) => {
            InferTy::Resolved(crate::context::substitute_enclosing(ctx.db, outer, t))
        }
        result => result,
    };
    Some((root, result))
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
fn explicit_type_arg_count_fits(candidate: &Candidate<'_>, count: usize) -> bool {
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
    call: vlie_hir::ExprId<'db>,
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
            let adapted = super::overload::kotlin_witness_substitution(ctx, call, own, &adapted);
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
