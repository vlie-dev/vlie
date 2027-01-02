// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The function type of a functional interface (JLS 9.8, 9.9), and the checks
//! of a Java lambda or method reference against the target it converts to
//! (JLS 15.13.2, 15.27.3).
//!
//! Java descriptor extraction and Kotlin SAM conversion share signature
//! extraction after applying the target language's eligibility rule.

use crate::callable_reference_signatures::ReferenceSiteOps as _;
use crate::candidate_constraints::CandidateOps as _;
use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::TypeRef;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::functional::{FunctionalShape, SamRule, functional_shape};
use vlie_type_relations::subtype_checker::{
    SamDescriptorAdaptation, SubtypeChecker, unbounded_wildcard_parameter,
};

use vlie_inference_context::state::{Candidate, Site};

/// Incompatible-method-reference diagnostic codes that may already have been
/// emitted during body inference before [`check_java_functional_exprs`] runs;
/// a method reference with one of these diagnostics is neither re-diagnosed
/// nor recorded as a SAM conversion.
const INVALID_METHOD_REFERENCE_KINDS: [vlie_diagnostics::DiagnosticKind; 4] = [
    vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable,
    vlie_diagnostics::DiagnosticKind::MethodReferenceAmbiguous,
    vlie_diagnostics::DiagnosticKind::BoundMethodReferenceToStatic,
    vlie_diagnostics::DiagnosticKind::MethodReferenceInaccessible,
];

/// Depth bound for recursive/worklist type inspections in this module.
const MAX_TYPE_DEPTH: u8 = 64;

/// The function type of a functional interface (JLS 9.9): its one abstract
/// method's parameter, return and thrown types, with the interface's type
/// arguments substituted. A Kotlin extension method supplies its declared
/// receiver and suspend shape; when Kotlin's `sam-with-receiver` plugin
/// applies to a Java interface, the first parameter becomes [`Self::receiver`].
pub struct FunctionType<'db> {
    pub receiver: Option<Type<'db>>,
    pub params: Vec<Type<'db>>,
    pub ret: Type<'db>,
    /// Whether Kotlin's abstract method is suspending.
    pub suspend: bool,
    /// The method's `throws` clause, which a lambda or method reference must
    /// fit (JLS 11.2.3, 15.13.2) and which bounds a `throws` inference
    /// variable it mentions (JLS 18.2.5).
    pub thrown: Vec<Type<'db>>,
    /// Whether the method declares type parameters of its own, which a
    /// method reference can implement and a lambda can't (JLS 15.27.3).
    pub generic: bool,
}

/// Why a type is no functional interface (JLS 9.8), each a reason javac names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotFunctional<'db> {
    /// A class, an enum, a record or an annotation interface.
    NotInterface,
    /// An interface the language of the converted code admits no lambda of:
    /// to Kotlin, a Kotlin interface declared without `fun`.
    NotFunInterface,
    /// An interface with no abstract method.
    NoAbstracts,
    /// An interface with abstract methods of more than one signature.
    SeveralAbstracts,
    /// One abstract signature, but no one of its methods has a return type
    /// substitutable for every other's (JLS 9.9).
    IncompatibleDescriptors,
    /// An intersection with this component, which is no interface.
    IntersectionComponent(Type<'db>),
}

/// Internal descriptor result preserving the specific [`NotFunctional`] reason
/// for Java diagnostics.
enum InternalDescriptor<'db> {
    Function(FunctionType<'db>),
    NotFunctional(NotFunctional<'db>),
    Unknown,
}

/// What a type is as the target of a lambda or a method reference.
pub enum Descriptor<'db> {
    /// A functional interface, with its function type.
    Function(FunctionType<'db>),
    /// No functional interface.
    NotFunctional(()),
    /// A type whose declaration or members can't be read, so nothing may be
    /// concluded from it.
    Unknown,
}

/// Whether `ty` is an interface that no lambda of the
/// body's language implements: a Kotlin interface declared without `fun`
/// (`SamRule::Kotlin`), or an interface whose complete hierarchy is known to
/// declare zero or more than one abstract method (`NoAbstracts` /
/// `SeveralAbstracts`). Unlike an interface whose members can't be read,
/// this is known.
pub fn takes_no_lambda<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> bool {
    matches!(
        ty.kind(ctx.db),
        TypeKind::Applied { base, .. }
            if matches!(
                functional_shape(ctx.db, ctx.view, *base, ctx.sam_rule()),
                Some(
                    FunctionalShape::NotFunInterface
                        | FunctionalShape::NoAbstracts
                        | FunctionalShape::SeveralAbstracts
                )
            )
    )
}

/// Whether `ty` is an interface that no callable reference of the body's
/// language implements: the same rule as [`takes_no_lambda`], except Kotlin
/// reflective callable interfaces (`KFunctionN`, `KPropertyN`, `KCallable`,
/// `kotlin.Function`) accept callable references even though lambdas cannot
/// target them.
pub fn takes_no_callable_ref<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> bool {
    if matches!(
        ty.kind(ctx.db),
        TypeKind::Applied { base, .. }
            if vlie_type_views::function_class::is_kotlin_reflection_callable_class(ctx.db, *base)
    ) {
        return false;
    }
    takes_no_lambda(ty, ctx)
}

/// Whether `ty` is a class, value class, enum, record, or annotation other
/// than `java.lang.Object` or `kotlin.Any`, so no lambda or callable
/// reference can convert to it.
pub fn is_non_object_class<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    !ty.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
        && !ty.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
        && functional_shape(ctx.db, ctx.view, *base, ctx.sam_rule())
            == Some(FunctionalShape::NotInterface)
}

/// The function type of `ty` when it is a functional interface (JLS 9.8,
/// 9.9), `None` otherwise.
pub fn function_type<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> Option<FunctionType<'db>> {
    match target_descriptor(ty, ctx) {
        Descriptor::Function(f) => Some(f),
        Descriptor::NotFunctional(_) | Descriptor::Unknown => None,
    }
}

/// What `ty` is as the target of a lambda or method reference (JLS 9.8, 9.9).
///
/// A class or interface type is a functional interface when the abstract
/// methods it declares and inherits, less those `Object` declares publicly
/// and those a default overrides, have one signature, and one of them has a
/// return type substitutable for every other's. An intersection is one when
/// every component is an interface and together they induce one such method.
fn descriptor<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> InternalDescriptor<'db> {
    descriptor_for_rule(ty, ctx, SamRule::Java)
}

/// Selects the descriptor rule of the body being inferred. Kotlin SAM
/// conversion uses the target declaration's language to choose between a
/// Kotlin fun interface and a Java SAM interface.
pub fn target_descriptor<'db>(ty: Type<'db>, ctx: &InferenceContext<'db>) -> Descriptor<'db> {
    match descriptor_for_rule(ty, ctx, ctx.sam_rule()) {
        InternalDescriptor::Function(f) => Descriptor::Function(f),
        InternalDescriptor::NotFunctional(_) => Descriptor::NotFunctional(()),
        InternalDescriptor::Unknown => Descriptor::Unknown,
    }
}

fn descriptor_for_rule<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
    rule: SamRule,
) -> InternalDescriptor<'db> {
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            let shape = functional_shape(ctx.db, ctx.view, *base, rule);
            descriptor_from_shape(ctx, ty, *base, shape.as_ref(), rule)
        }
        TypeKind::Intersection(parts) => intersection_descriptor(ctx, parts, rule),
        _ => InternalDescriptor::Unknown,
    }
}

fn descriptor_from_shape<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    base: TypeId<'db>,
    shape: Option<&FunctionalShape<'db>>,
    rule: SamRule,
) -> InternalDescriptor<'db> {
    match shape {
        None => InternalDescriptor::Unknown,
        Some(FunctionalShape::NotInterface) => {
            InternalDescriptor::NotFunctional(NotFunctional::NotInterface)
        }
        Some(FunctionalShape::NotFunInterface) => {
            InternalDescriptor::NotFunctional(NotFunctional::NotFunInterface)
        }
        Some(FunctionalShape::NoAbstracts) => {
            InternalDescriptor::NotFunctional(NotFunctional::NoAbstracts)
        }
        Some(FunctionalShape::SeveralAbstracts) => {
            InternalDescriptor::NotFunctional(NotFunctional::SeveralAbstracts)
        }
        Some(FunctionalShape::Functional { method, merged }) => {
            let descriptor = if merged.is_empty() {
                match member_function_type(ctx, ty, base, *method, rule) {
                    Some(first) => InternalDescriptor::Function(first),
                    None => InternalDescriptor::Unknown,
                }
            } else {
                let methods_at = |target| {
                    std::iter::once(*method)
                        .chain(merged.iter().copied())
                        .map(|m| member_function_type(ctx, target, base, m, rule))
                        .collect::<Option<Vec<_>>>()
                };
                if rule.is_kotlin() {
                    // Choose the inherited descriptor while the return types
                    // still refer to declared class parameters. In a SAM
                    // constructor, unresolved call arguments cannot decide
                    // whether two inherited `T get()` methods agree. Once
                    // chosen, read each signature at the actual target only
                    // once, so a symbolic Java `T!` does not add flexibility
                    // to the contextual argument before its substitution.
                    let identity = vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, base);
                    let Some(declared) = methods_at(identity) else {
                        return InternalDescriptor::Unknown;
                    };
                    let chosen = match descriptor_method(ctx, &declared) {
                        Ok(chosen) => chosen,
                        Err(reason) => return reason,
                    };
                    let methods = if identity == ty {
                        declared
                    } else if let Some(methods) = methods_at(ty) {
                        methods
                    } else {
                        return InternalDescriptor::Unknown;
                    };
                    merge_descriptor_at(ctx, methods, chosen)
                } else {
                    let Some(methods) = methods_at(ty) else {
                        return InternalDescriptor::Unknown;
                    };
                    merge_descriptors(ctx, methods)
                }
            };
            match descriptor {
                InternalDescriptor::Function(mut f)
                    if rule.is_kotlin()
                        && f.receiver.is_none()
                        && !f.params.is_empty()
                        && sam_with_receiver_applies(ctx, base) =>
                {
                    f.receiver = Some(f.params.remove(0));
                    InternalDescriptor::Function(f)
                }
                other => other,
            }
        }
    }
}

/// The substituted erased parameter signature of a functional interface
/// method, used to group override-equivalent descriptors across intersection
/// components.
fn erased_signature<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    function: &FunctionType<'db>,
) -> Option<(smol_str::SmolStr, Vec<Type<'db>>)> {
    let mut params =
        Vec::with_capacity(function.params.len() + usize::from(function.receiver.is_some()));
    for &ty in function.receiver.iter().chain(&function.params) {
        if ty.has_error(ctx.db) {
            return None;
        }
        let erased = vlie_inference_type_attribution::application_diagnostics::erasure(ctx, ty)
            .with_nullability_stripped(ctx.db);
        if erased.has_error(ctx.db) {
            return None;
        }
        params.push(erased);
    }
    Some((smol_str::SmolStr::new(name), params))
}

/// The function type of an intersection (JLS 9.9): each component must be an
/// interface, and the abstract methods of the components must be one method
/// of the notional interface that extends them all, the same name with
/// override-equivalent signatures, as `D & E` with a `void test()` in each
/// is. Those methods merge as an interface's inherited ones do.
fn intersection_descriptor<'db>(
    ctx: &InferenceContext<'db>,
    parts: &[Type<'db>],
    rule: SamRule,
) -> InternalDescriptor<'db> {
    type Signature<'db> = (smol_str::SmolStr, Vec<Type<'db>>);
    let mut groups: Vec<(Signature<'db>, Vec<FunctionType<'db>>)> = Vec::new();
    let mut several = false;
    let mut incompatible = false;
    for &part in parts {
        let TypeKind::Applied { base, .. } = part.kind(ctx.db) else {
            return InternalDescriptor::Unknown;
        };
        if part.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject) {
            continue;
        }
        let shape = functional_shape(ctx.db, ctx.view, *base, rule);
        if shape == Some(FunctionalShape::NotInterface) {
            return InternalDescriptor::NotFunctional(NotFunctional::IntersectionComponent(part));
        }
        let method_ref = match &shape {
            Some(FunctionalShape::Functional { method, .. }) => Some(*method),
            _ => None,
        };
        match descriptor_from_shape(ctx, part, *base, shape.as_ref(), rule) {
            InternalDescriptor::Function(f) => {
                let Some((owner, index)) = method_ref else {
                    return InternalDescriptor::Unknown;
                };
                let Some(member) = ctx.type_decl(owner).member(ctx.db, index) else {
                    return InternalDescriptor::Unknown;
                };
                let Some(signature) = erased_signature(ctx, member.name.as_str(), &f) else {
                    return InternalDescriptor::Unknown;
                };
                match groups.iter_mut().find(|(s, _)| *s == signature) {
                    Some((_, functions)) => functions.push(f),
                    None => groups.push((signature, vec![f])),
                }
            }
            InternalDescriptor::NotFunctional(NotFunctional::NoAbstracts) => {}
            InternalDescriptor::NotFunctional(NotFunctional::NotFunInterface) => {
                return InternalDescriptor::NotFunctional(NotFunctional::NotFunInterface);
            }
            InternalDescriptor::NotFunctional(NotFunctional::IncompatibleDescriptors) => {
                incompatible = true;
            }
            InternalDescriptor::NotFunctional(NotFunctional::SeveralAbstracts) => {
                several = true;
            }
            InternalDescriptor::NotFunctional(NotFunctional::NotInterface) => {
                return InternalDescriptor::NotFunctional(NotFunctional::IntersectionComponent(
                    part,
                ));
            }
            InternalDescriptor::NotFunctional(NotFunctional::IntersectionComponent(comp)) => {
                return InternalDescriptor::NotFunctional(NotFunctional::IntersectionComponent(
                    comp,
                ));
            }
            InternalDescriptor::Unknown => return InternalDescriptor::Unknown,
        }
    }
    if several || groups.len() > 1 {
        return InternalDescriptor::NotFunctional(NotFunctional::SeveralAbstracts);
    }
    if incompatible {
        return InternalDescriptor::NotFunctional(NotFunctional::IncompatibleDescriptors);
    }
    match groups.pop() {
        None => InternalDescriptor::NotFunctional(NotFunctional::NoAbstracts),
        Some((_, mut functions)) if functions.len() == 1 => {
            InternalDescriptor::Function(functions.swap_remove(0))
        }
        Some((_, functions)) => merge_descriptors(ctx, functions),
    }
}

/// The function type of override-equivalent abstract methods inherited
/// together (JLS 9.9): the first whose return type is substitutable for every
/// other's, throwing what all of them allow, or none when no return fits all.
fn merge_descriptors<'db>(
    ctx: &InferenceContext<'db>,
    methods: Vec<FunctionType<'db>>,
) -> InternalDescriptor<'db> {
    match descriptor_method(ctx, &methods) {
        Ok(chosen) => merge_descriptor_at(ctx, methods, chosen),
        Err(reason) => reason,
    }
}

fn descriptor_method<'db>(
    ctx: &InferenceContext<'db>,
    methods: &[FunctionType<'db>],
) -> Result<usize, InternalDescriptor<'db>> {
    if methods.iter().any(|m| m.ret.has_error(ctx.db)) {
        return Err(InternalDescriptor::Unknown);
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let substitutable = |checker: &mut SubtypeChecker<'db>, r1: Type<'db>, r2: Type<'db>| match (
        r1.kind(ctx.db),
        r2.kind(ctx.db),
    ) {
        (TypeKind::Unit, _) | (_, TypeKind::Unit) => {
            vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, r1)
                && vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, r2)
        }
        (TypeKind::Primitive(a), TypeKind::Primitive(b)) => a == b,
        (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => false,
        _ => checker.is_subtype(r1, r2),
    };
    (0..methods.len())
        .find(|&i| {
            methods
                .iter()
                .all(|other| substitutable(&mut checker, methods[i].ret, other.ret))
        })
        .ok_or(InternalDescriptor::NotFunctional(
            NotFunctional::IncompatibleDescriptors,
        ))
}

fn merge_descriptor_at<'db>(
    ctx: &InferenceContext<'db>,
    mut methods: Vec<FunctionType<'db>>,
    chosen: usize,
) -> InternalDescriptor<'db> {
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let thrown: Vec<Type<'db>> = methods[chosen]
        .thrown
        .iter()
        .copied()
        .filter(|&t| {
            methods
                .iter()
                .all(|other| other.thrown.iter().any(|&o| checker.is_subtype(t, o)))
        })
        .collect();
    let mut function = methods.swap_remove(chosen);
    function.thrown = thrown;
    InternalDescriptor::Function(function)
}

/// The function type of the abstract method `member` of a superinterface of
/// `ty` (or of `ty`'s own declaration `base`), read as a member of `ty`: its
/// declaring interface's type parameters take the arguments `ty` gives them.
fn member_function_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    base: TypeId<'db>,
    (owner, member_index): (TypeId<'db>, u32),
    rule: SamRule,
) -> Option<FunctionType<'db>> {
    let owner_ty = if owner == base {
        ty
    } else {
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty)
            .iter()
            .copied()
            .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner))?
    };
    let TypeKind::Applied { args, outer, .. } = owner_ty.kind(ctx.db) else {
        return None;
    };
    let adaptation = SamDescriptorAdaptation::new(ctx.db, ctx.view, owner, args, *outer)?;
    // The method as its declaration states it, a source one's types resolved
    // in the file that declares it, not the lambda's (JLS 6.5), and the
    // interface's type parameters then taking `ty`'s arguments (or erased for
    // a raw functional interface).
    let declared = Candidate::of(
        ctx,
        &ResolvedName::Member {
            owner,
            member_index,
        },
        Site::Declared,
    )?;
    let adapt = |t: Type<'db>| adaptation.adapt(ctx.db, ctx.view, t);
    Some(FunctionType {
        receiver: declared.extended.filter(|_| rule.is_kotlin()).map(adapt),
        generic: !adaptation.is_raw() && declared.is_generic(),
        params: declared.params.into_iter().map(adapt).collect(),
        ret: adapt(declared.result.read(ctx)),
        suspend: rule.is_kotlin()
            && ctx
                .type_decl(owner)
                .member(ctx.db, member_index)
                .is_some_and(|member| {
                    member
                        .modifiers
                        .contains(vlie_item_tree::Modifiers::SUSPEND)
                }),
        thrown: declared.thrown.into_iter().map(adapt).collect(),
    })
}

/// Whether the Kotlin `sam-with-receiver` compiler plugin applies to the
/// functional interface `base` (either `base` itself or a superinterface
/// carries one of the compilation's configured `samWithReceiver` annotations,
/// such as `org.gradle.api.HasImplicitReceiver` on Gradle `Action`).
fn sam_with_receiver_applies<'db>(ctx: &InferenceContext<'db>, base: TypeId<'db>) -> bool {
    let configured = vlie_salsa::sam_with_receiver_annotations_of(ctx.db, ctx.file);
    if configured.is_empty() {
        return false;
    }
    let mut seen = rustc_hash::FxHashSet::default();
    seen.insert(base);
    let mut queue = vec![base];
    let mut next = 0;
    while let Some(&class) = queue.get(next) {
        next += 1;
        let decl = ctx.type_decl(class);
        if decl
            .class_file_annotations(ctx.db)
            .iter()
            .any(|annotation| {
                configured.iter().any(|target| {
                    vlie_inference_context::utils::binary_annotation_matches(
                        ctx, annotation, target,
                    )
                })
            })
        {
            return true;
        }
        let scope_imports = match class.origin(ctx.db) {
            DeclOrigin::Source(file) => ctx
                .db
                .lookup_file(file)
                .map(|sf| vlie_name_resolution::import_map::file_import_map(ctx.db, sf)),
            _ => None,
        };
        for annotation in decl.annotations(ctx.db).iter() {
            if annotation_matches_fqn(ctx, scope_imports.as_deref(), annotation, &configured) {
                return true;
            }
        }
        for supertype in vlie_name_resolution::direct_supertypes_in(ctx.db, ctx.view, class).iter()
        {
            if seen.insert(supertype) {
                queue.push(supertype);
            }
        }
    }
    false
}

/// Whether `annotation` (from source or bytecode) resolves to one of the
/// fully-qualified annotation names in `targets`.
fn annotation_matches_fqn<'db>(
    ctx: &InferenceContext<'db>,
    scope_imports: Option<&vlie_name_resolution::FileImportMap<'db>>,
    annotation: &vlie_item_tree::Annotation,
    targets: &[smol_str::SmolStr],
) -> bool {
    if let Some(qualifier) = annotation.qualifier.as_deref() {
        let mut fqn = String::new();
        for seg in qualifier {
            fqn.push_str(seg.as_str());
            fqn.push('.');
        }
        fqn.push_str(annotation.name.as_str());
        if targets.iter().any(|t| t.as_str() == fqn) {
            return true;
        }
    }
    let imports = scope_imports.unwrap_or_else(|| ctx.fim());
    let written = TypeRef::named(
        annotation
            .qualifier
            .as_ref()
            .map(|q| q.to_vec())
            .unwrap_or_default(),
        annotation.name.clone(),
    );
    let resolved =
        vlie_inference_context::context::resolve_type_ref_impl(ctx.db, imports, &written);
    if let TypeKind::Applied { base, .. } = resolved.kind(ctx.db) {
        let fqn = base.fqn_ref(ctx.db);
        let dotted = if fqn.package.is_empty() {
            fqn.class_path.join(".")
        } else {
            format!("{}.{}", fqn.package, fqn.class_path.join("."))
        };
        return targets.iter().any(|t| t.as_str() == dotted);
    }
    false
}

/// The target a Java lambda or method reference converts to outside an
/// invocation: the type of the cast it is the operand of, or the target of
/// the assignment context it stands in. An argument's target is the chosen
/// method's parameter, which the call's own checks weigh.
/// `casts` maps each cast's operand to the cast.
fn conversion_target<'db>(
    ctx: &InferenceContext<'db>,
    casts: &rustc_hash::FxHashMap<ExprId<'db>, ExprId<'db>>,
    expr: ExprId<'db>,
) -> Option<Type<'db>> {
    if let Some(&cast) = casts.get(&expr) {
        return match ctx.in_progress.expr_tys.get(cast) {
            Some(InferTy::Resolved(t)) => Some(*t),
            _ => None,
        };
    }
    ctx.in_progress.assignment_targets.get(&expr).copied()
}

/// Whether `ty` is known well enough to decide a conversion to it: no error,
/// no inference variable and no type parameter anywhere in it.
fn decidable<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let mut stack = vec![(ty, 0u8)];
    while let Some((current, depth)) = stack.pop() {
        if depth >= MAX_TYPE_DEPTH {
            return false;
        }
        match current.kind(ctx.db) {
            TypeKind::Error | TypeKind::InferVar { .. } | TypeKind::TypeParam { .. } => {
                return false;
            }
            TypeKind::Applied { args, outer, .. } => {
                for arg in args
                    .iter()
                    .filter_map(vlie_inference_receiver_lookup::call_site::type_arg_inner)
                {
                    stack.push((arg, depth + 1));
                }
                if let Some(o) = *outer {
                    stack.push((o, depth + 1));
                }
            }
            TypeKind::Array(e) => stack.push((*e, depth + 1)),
            TypeKind::Intersection(parts) => {
                for &part in parts.iter() {
                    stack.push((part, depth + 1));
                }
            }
            TypeKind::Primitive(_) | TypeKind::Unit => {}
            _ => return false,
        }
    }
    true
}

/// Checks each Java lambda and method reference of the body against the
/// target it converts to outside an invocation (JLS 15.13.2, 15.27.3): the
/// target must be a functional interface, a lambda must declare the
/// parameters of its function type and implement no generic method, and a
/// method reference's method must return what the function type does.
pub fn check_java_functional_exprs<'db>(ctx: &mut InferenceContext<'db>) {
    let exprs: Vec<ExprId<'db>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, Expr::Lambda { .. } | Expr::MethodRef { .. }))
        .map(|(id, _)| id)
        .collect();
    if exprs.is_empty() {
        return;
    }
    let casts: rustc_hash::FxHashMap<ExprId<'db>, ExprId<'db>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Cast { expr: operand, .. } => Some((*operand, id)),
            _ => None,
        })
        .collect();
    let mut diagnosed_invalid_mrefs: rustc_hash::FxHashSet<rowan::TextRange> = ctx
        .in_progress
        .diagnostics
        .iter()
        .filter(|d| INVALID_METHOD_REFERENCE_KINDS.contains(&d.kind))
        .map(|d| d.range)
        .collect();
    for expr in exprs {
        let Some(target) = conversion_target(ctx, &casts, expr) else {
            continue;
        };
        if !decidable(ctx, target) {
            continue;
        }
        let lambda = matches!(ctx.bwsm.body.exprs[expr], Expr::Lambda { .. });
        let diag_before = ctx.in_progress.diagnostics.len();
        match descriptor(target, ctx) {
            InternalDescriptor::Unknown => {}
            InternalDescriptor::NotFunctional(reason) => {
                report_not_functional(ctx, expr, target, reason);
            }
            InternalDescriptor::Function(function) if lambda => {
                check_lambda(ctx, expr, target, &function);
                if ctx.record_lowering_facts && ctx.in_progress.diagnostics.len() == diag_before {
                    let fn_ty = Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: None,
                            params: function.params.into_boxed_slice(),
                            ret: function.ret,
                            suspend: false,
                        },
                        vlie_type_model::Nullability::NotNull,
                    );
                    ctx.sam_conversions.insert(expr, (fn_ty, target));
                }
            }
            InternalDescriptor::Function(function) => {
                let failed = check_method_ref(ctx, expr, &function, &mut diagnosed_invalid_mrefs);
                if ctx.record_lowering_facts && !failed {
                    let fn_ty = Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: None,
                            params: function.params.into_boxed_slice(),
                            ret: function.ret,
                            suspend: false,
                        },
                        vlie_type_model::Nullability::NotNull,
                    );
                    ctx.sam_conversions.insert(expr, (fn_ty, target));
                }
            }
        }
    }
}

/// Reports the methods the intersection type `ty` of the Java cast `cast`
/// inherits from its components with no way to have both (JLS 8.4.8.4,
/// 9.4.1.3), at the parenthesis before it, where javac's tree for the
/// intersection stands.
pub fn report_intersection_conflict<'db>(
    ctx: &mut InferenceContext<'db>,
    cast: ExprId<'db>,
    ty: Type<'db>,
) {
    let TypeKind::Intersection(parts) = ty.kind(ctx.db) else {
        return;
    };
    let Some(site) = ctx.java_sites().intersection_cast(&cast) else {
        return;
    };
    let [first, .., last] = site.components() else {
        return;
    };
    let at = site.offset_in_body();
    let range = first.range_in_body().cover(last.range_in_body());
    let Some(conflict) =
        vlie_type_overrides::abstract_members::intersection_conflict(ctx.db, ctx.fim().file, parts)
    else {
        return;
    };
    ctx.in_progress.diagnostics.push(
        vlie_diagnostics::Diagnostic::with_args(
            conflict.reason.kind(),
            range,
            [smol_str::SmolStr::new(conflict.name.as_str())],
        )
        .with_reported_at(at),
    );
}

fn report_not_functional<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    target: Type<'db>,
    reason: NotFunctional<'db>,
) {
    use vlie_diagnostics::DiagnosticKind as K;
    let (kind, shown) = match reason {
        NotFunctional::NotInterface | NotFunctional::NotFunInterface => {
            (K::NotAFunctionalInterface, target)
        }
        NotFunctional::NoAbstracts => (K::FunctionalInterfaceWithoutAbstractMethod, target),
        NotFunctional::SeveralAbstracts => {
            (K::FunctionalInterfaceWithSeveralAbstractMethods, target)
        }
        NotFunctional::IncompatibleDescriptors => (K::IncompatibleFunctionDescriptors, target),
        NotFunctional::IntersectionComponent(part) => {
            (K::IntersectionTargetComponentNotInterface, part)
        }
    };
    let shown = ctx.type_printer().display_type(shown);
    let range = ctx.expr_diagnostic_range(expr);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [smol_str::SmolStr::new(shown)],
        ));
}

/// JLS 15.27.3: a lambda is compatible with a function type only when the
/// method is not generic, the lambda has as many parameters as it, and a
/// declared parameter type is the function type's own.
fn check_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    function: &FunctionType<'db>,
) {
    use vlie_diagnostics::DiagnosticKind as K;
    let Expr::Lambda {
        params,
        param_types,
        ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return;
    };
    // A parameter the parser couldn't read leaves the lambda's arity and
    // types unknown, so nothing about them can be judged, as javac leaves an
    // erroneous lambda unchecked (REQ-5352).
    if params
        .iter()
        .any(|&p| matches!(ctx.bwsm.body.pats[p], vlie_hir_queries::Pat::Missing))
    {
        return;
    }
    let range = ctx.expr_diagnostic_range(lambda);
    if function.generic {
        let shown = ctx.type_printer().display_type(target);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                K::GenericLambdaTarget,
                range,
                [smol_str::SmolStr::new(shown)],
            ));
        return;
    }
    let explicit = !param_types.is_empty()
        && param_types
            .iter()
            .all(|t| t.as_ref().is_some_and(|tr| !is_var(tr)));
    let wildcard = matches!(target.kind(ctx.db), TypeKind::Applied { args, .. }
        if args.iter().any(|a| !matches!(a, TypeArg::Invariant(_))));
    // JLS 18.5.3: an explicitly typed lambda's target is the
    // parameterization its parameter types infer, which must be a subtype of
    // the wildcard-parameterized target, and whose function type its
    // parameters must declare, as javac's `instantiateFunctionalInterface`,
    // `checkLambdaCompatible` and target check find in that order.
    if explicit && wildcard && params.len() == function.params.len() {
        let declared: Vec<Type<'db>> = param_types
            .iter()
            .flatten()
            .map(|tr| {
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                    ctx,
                    tr,
                    ctx.expr_position(lambda),
                )
            })
            .collect();
        let shown_target = ctx.type_printer().display_type(target);
        match explicit_parameterization(ctx, target, &declared) {
            None => {}
            Some(Parameterization::NoInstance) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        K::NoFunctionalInterfaceInstance,
                        range,
                        [smol_str::SmolStr::new(shown_target)],
                    ));
            }
            Some(Parameterization::Inferred { inferred, ground }) => {
                if !SubtypeChecker::new(ctx.db, ctx.view).is_subtype(inferred, target) {
                    let shown = ctx.type_printer().display_type(ground);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            K::TypeMismatch,
                            range,
                            [
                                smol_str::SmolStr::new(shown),
                                smol_str::SmolStr::new(shown_target),
                            ],
                        ));
                } else if let InternalDescriptor::Function(grounded) = descriptor(ground, ctx)
                    && grounded.params.len() == declared.len()
                    && grounded
                        .params
                        .iter()
                        .zip(&declared)
                        .any(|(&expected, &own)| {
                            decidable(ctx, own)
                                && decidable(ctx, expected)
                                && !same_type(ctx, own, expected)
                        })
                {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            K::LambdaParameterTypesMismatch,
                            range,
                            [smol_str::SmolStr::new(shown_target)],
                        ));
                }
            }
        }
        return;
    }
    let mismatch = params.len() != function.params.len()
        || param_types
            .iter()
            .zip(&function.params)
            .any(|(declared, &expected)| {
                declared
                    .as_ref()
                    .filter(|tr| !is_var(tr))
                    .is_some_and(|tr| {
                        let declared =
                            vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                                ctx,
                                tr,
                                ctx.expr_position(lambda),
                            );
                        decidable(ctx, declared)
                            && decidable(ctx, expected)
                            && !same_type(ctx, declared, expected)
                    })
            });
    if mismatch {
        let shown = ctx.type_printer().display_type(target);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                K::LambdaParameterTypesMismatch,
                range,
                [smol_str::SmolStr::new(shown)],
            ));
    }
}

/// What JLS 18.5.3 infers for an explicitly typed lambda and its
/// wildcard-parameterized target.
enum Parameterization<'db> {
    /// No parameterization takes the lambda's parameter types: one differs
    /// from a type the function type fixes, or a type argument they infer is
    /// outside its type parameter's bounds (javac's
    /// `no.suitable.functional.intf.inst`).
    NoInstance,
    /// The parameterization `F<A'1, ..., A'm>`, each type argument the
    /// parameter types infer in place of the target's, the others kept, and
    /// `ground`, its JLS 9.9 non-wildcard parameterization, the lambda's
    /// ground target.
    Inferred {
        inferred: Type<'db>,
        ground: Type<'db>,
    },
}

/// The ground target type an explicitly typed lambda whose parameter types are
/// `declared` has against `target` (JLS 15.27.3, 18.2.1): `target` itself
/// unless it is wildcard-parameterized, then the parameterization JLS 18.5.3
/// infers from `declared`, paired with that parameterization, which must be
/// a subtype of `target`. So `(Unit u) -> u.decls()` meets
/// `Function<? super JUnit, R>` as a `Function<Unit, R>`, and `Unit` is no
/// `JUnit`. `None` beside `target` when there is nothing to infer, or no
/// parameterization takes the parameters, which the function type of
/// `target` then fails to declare.
pub fn explicit_lambda_target<'db>(
    ctx: &InferenceContext<'db>,
    target: Type<'db>,
    declared: &[Type<'db>],
) -> (Type<'db>, Option<Type<'db>>) {
    let wildcard = matches!(target.kind(ctx.db), TypeKind::Applied { args, .. }
        if args.iter().any(|a| !matches!(a, TypeArg::Invariant(_))));
    if !wildcard {
        return (target, None);
    }
    match explicit_parameterization(ctx, target, declared) {
        Some(Parameterization::Inferred { inferred, ground }) => (ground, Some(inferred)),
        Some(Parameterization::NoInstance) | None => (target, None),
    }
}

/// JLS 18.5.3 for an explicitly typed lambda whose parameter types are
/// `declared` and whose target `target` is wildcard-parameterized, as javac's
/// `instantiateFunctionalInterface` computes it: each parameter type of the
/// function type of `F<α1, ..., αm>` equals the lambda's, and each `αi` takes
/// the first type an equality gives it, or keeps the target's argument. Two
/// equalities that disagree leave the first, which the lambda's parameters
/// then fail to declare. `None` when the interface or a type can't be read.
fn explicit_parameterization<'db>(
    ctx: &InferenceContext<'db>,
    target: Type<'db>,
    declared: &[Type<'db>],
) -> Option<Parameterization<'db>> {
    let TypeKind::Applied { base, args, outer } = target.kind(ctx.db) else {
        return None;
    };
    let generic_args: Box<[TypeArg<'db>]> = (0..args.len())
        .map(|i| {
            Some(TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam {
                    owner: *base,
                    index: u16::try_from(i).ok()?,
                },
                vlie_type_model::Nullability::NotNull,
            )))
        })
        .collect::<Option<Box<[_]>>>()?;
    let generic = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: generic_args,
            outer: *outer,
        },
        target.nullability(ctx.db),
    );
    let InternalDescriptor::Function(function) = descriptor_for_rule(generic, ctx, ctx.sam_rule())
    else {
        return None;
    };
    let mut instantiation: Vec<Option<Type<'db>>> = vec![None; args.len()];
    for (&param, &own) in function.params.iter().zip(declared) {
        if !decidable(ctx, own) {
            return None;
        }
        if !equate_parameter(ctx, *base, param, own, &mut instantiation)? {
            return Some(Parameterization::NoInstance);
        }
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    for (index, inferred) in instantiation.iter().enumerate() {
        let Some(inferred) = inferred else {
            continue;
        };
        // A class-file interface's bounds are read from its signature as a
        // source one's are from its declaration.
        let idx = u16::try_from(index).ok()?;
        let bounds = vlie_inference_context::utils::resolve_type_param_bound_types(ctx, *base, idx);
        for bound in bounds {
            if decidable(ctx, bound) && !checker.is_subtype(*inferred, bound) {
                return Some(Parameterization::NoInstance);
            }
        }
    }
    let inferred_args: Box<[TypeArg<'db>]> = args
        .iter()
        .zip(&instantiation)
        .map(|(arg, inferred)| inferred.map_or_else(|| arg.clone(), TypeArg::Invariant))
        .collect();
    // JLS 9.9: a wildcard left in place stands for its bound, `?` for the
    // type parameter's declared bound, as the function type reads it.
    let ground_args: Box<[TypeArg<'db>]> = inferred_args
        .iter()
        .enumerate()
        .map(|(index, arg)| match arg {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                Some(TypeArg::Invariant(*t))
            }
            TypeArg::Star => Some(TypeArg::Invariant(unbounded_wildcard_parameter(
                ctx.db,
                ctx.view,
                *base,
                u16::try_from(index).ok()?,
            ))),
        })
        .collect::<Option<Box<[_]>>>()?;
    let parameterized = |args: Box<[TypeArg<'db>]>| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: *base,
                args,
                outer: *outer,
            },
            target.nullability(ctx.db),
        )
    };
    Some(Parameterization::Inferred {
        inferred: parameterized(inferred_args),
        ground: parameterized(ground_args),
    })
}

/// `‹own = param›` (JLS 18.2.4) for a parameter type `param` of the function
/// type of `owner`'s generic declaration and the lambda's own parameter type
/// there, recording in `instantiation` the first type each of `owner`'s type
/// parameters equals, as javac's `instantiateFunctionalInterface` keeps it.
/// `Some(false)` when the two can't be equal, `None` when it can't be told.
fn equate_parameter<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    param: Type<'db>,
    own: Type<'db>,
    instantiation: &mut [Option<Type<'db>>],
) -> Option<bool> {
    equate_parameter_at(ctx, owner, param, own, instantiation, 0)
}

fn equate_parameter_at<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    param: Type<'db>,
    own: Type<'db>,
    instantiation: &mut [Option<Type<'db>>],
    depth: u8,
) -> Option<bool> {
    if depth >= MAX_TYPE_DEPTH {
        return None;
    }
    if let TypeKind::TypeParam { owner: o, index } = param.kind(ctx.db)
        && *o == owner
    {
        let slot = instantiation.get_mut(usize::from(*index))?;
        slot.get_or_insert(own);
        return Some(true);
    }
    if !names_type_param_of(ctx, param, owner) {
        return decidable(ctx, param).then(|| same_type(ctx, param, own));
    }
    match (param.kind(ctx.db), own.kind(ctx.db)) {
        (
            TypeKind::Applied {
                base: pb,
                args: pa,
                outer: po,
            },
            TypeKind::Applied {
                base: ob,
                args: oa,
                outer: oo,
            },
        ) if pb == ob && pa.len() == oa.len() => {
            match (po, oo) {
                (Some(po), Some(oo)) => {
                    if !equate_parameter_at(ctx, owner, *po, *oo, instantiation, depth + 1)? {
                        return Some(false);
                    }
                }
                (Some(po), None) if names_type_param_of(ctx, *po, owner) => {
                    return None;
                }
                (None, None) | (None, Some(_)) | (Some(_), None) => {}
            }
            for (p, o) in pa.iter().zip(oa.iter()) {
                let equal = match (p, o) {
                    (TypeArg::Invariant(p), TypeArg::Invariant(o))
                    | (TypeArg::Covariant(p), TypeArg::Covariant(o))
                    | (TypeArg::Contravariant(p), TypeArg::Contravariant(o)) => {
                        equate_parameter_at(ctx, owner, *p, *o, instantiation, depth + 1)?
                    }
                    (TypeArg::Star, TypeArg::Star) => true,
                    _ => false,
                };
                if !equal {
                    return Some(false);
                }
            }
            Some(true)
        }
        (TypeKind::Array(p), TypeKind::Array(o)) => {
            equate_parameter_at(ctx, owner, *p, *o, instantiation, depth + 1)
        }
        _ => Some(false),
    }
}

/// Whether `ty` names one of `owner`'s type parameters anywhere in it.
fn names_type_param_of<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
) -> bool {
    let mut stack = vec![(ty, 0u8)];
    while let Some((current, depth)) = stack.pop() {
        if depth >= MAX_TYPE_DEPTH {
            continue;
        }
        match current.kind(ctx.db) {
            TypeKind::TypeParam { owner: o, .. } if *o == owner => return true,
            TypeKind::Applied { args, outer, .. } => {
                for arg in args
                    .iter()
                    .filter_map(vlie_inference_receiver_lookup::call_site::type_arg_inner)
                {
                    stack.push((arg, depth + 1));
                }
                if let Some(o) = *outer {
                    stack.push((o, depth + 1));
                }
            }
            TypeKind::Array(elem) => stack.push((*elem, depth + 1)),
            _ => {}
        }
    }
    false
}

/// Whether the lambda parameter type `tr` is `var`, which declares none.
fn is_var(tr: &TypeRef) -> bool {
    tr.is_var()
}

/// Whether `a` and `b` are the same type, each a subtype of the other.
fn same_type<'db>(ctx: &InferenceContext<'db>, a: Type<'db>, b: Type<'db>) -> bool {
    let a = a.with_nullability_stripped(ctx.db);
    let b = b.with_nullability_stripped(ctx.db);
    if a == b {
        return true;
    }
    if matches!(a.kind(ctx.db), TypeKind::Primitive(_))
        || matches!(b.kind(ctx.db), TypeKind::Primitive(_))
    {
        return false;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    checker.is_subtype(a, b) && checker.is_subtype(b, a)
}

/// A method reference against its function type: it must have a compile-time
/// declaration (JLS 15.13.1) whose result fits the function type's
/// (JLS 15.13.2). Returns `true` when the reference is invalid (either
/// diagnosed here or already diagnosed earlier).
fn check_method_ref<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    function: &FunctionType<'db>,
    diagnosed_invalid_mrefs: &mut rustc_hash::FxHashSet<rowan::TextRange>,
) -> bool {
    if check_method_ref_declaration(ctx, mref, function, diagnosed_invalid_mrefs) {
        return true;
    }
    check_method_ref_result(ctx, mref, function)
}

/// Whether `ty` converts to `int` by unary numeric promotion, as an array
/// constructor reference's one argument must (JLS 15.13.1, 15.10.1).
fn promotes_to_int<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    use vlie_type_model::PrimitiveType as P;
    let primitive = match ty.kind(ctx.db) {
        TypeKind::Primitive(p) => Some(*p),
        _ => vlie_inference_type_attribution::operand_attribution::java_operand(
            ctx.db,
            &InferTy::Resolved(ty),
        )
        .and_then(|o| match o {
            vlie_type_model::constant::Operand::Boxed(p) => Some(p),
            _ => None,
        }),
    };
    matches!(primitive, Some(P::Byte | P::Short | P::Char | P::Int))
}

/// The package `tid` is declared in, dotted.
fn package_of<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> &'db str {
    tid.fqn_ref(ctx.db).package.as_str()
}

/// Whether the body under inference may not use the member `member` of
/// `owner` through a method reference whose qualifier is of class
/// `qualifier`, `bound` when an expression supplies it (JLS 6.6): the member
/// is out of reach, or its class is, or it is a protected instance member of
/// a class in another package reached through a qualifier that is no subclass
/// of the class the reference stands in (JLS 6.6.2.1).
fn method_ref_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member: &vlie_declaration_types::MemberDecl,
    qualifier: TypeId<'db>,
    bound: bool,
) -> bool {
    use vlie_item_tree::Visibility;
    if vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
        ctx,
        owner,
        member.visibility,
    ) {
        return true;
    }
    let class_visibility = ctx.type_decl(qualifier).visibility(ctx.db);
    if class_visibility == Visibility::Private
        && vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
            ctx,
            qualifier,
            Visibility::Private,
        )
    {
        return true;
    }
    if member.visibility != Visibility::Protected
        || member.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        || !bound
    {
        return false;
    }
    let Some(from) =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx)
    else {
        return false;
    };
    // Weighed only from a top-level class, whose subclass relation alone
    // decides the access; a nested class may reach the member through any
    // class enclosing it.
    if from.fqn_ref(ctx.db).class_path.len() != 1 || package_of(ctx, from) == package_of(ctx, owner)
    {
        return false;
    }
    let raw = |tid: TypeId<'db>| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    let reaches = qualifier == from
        || vlie_type_hierarchy::supertypes::parameterized_supertypes(
            ctx.db,
            ctx.view,
            raw(qualifier),
        )
        .iter()
        .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == from));
    !reaches
}

/// Pushes `kind` for the method reference `mref` with `args`, and takes its
/// compile-time declaration away, so nothing else weighs the method it has
/// none of.
fn report_method_ref<'db, const N: usize>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    kind: vlie_diagnostics::DiagnosticKind,
    args: [String; N],
    diagnosed_invalid_mrefs: &mut rustc_hash::FxHashSet<rowan::TextRange>,
) {
    let range = ctx.expr_diagnostic_range(mref);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            args.map(smol_str::SmolStr::new),
        ));
    if INVALID_METHOD_REFERENCE_KINDS.contains(&kind) {
        diagnosed_invalid_mrefs.insert(range);
    }
    ctx.in_progress.method_ref_resolutions.insert(mref, None);
}

/// JLS 15.13.1: the compile-time declaration of the method reference `mref`
/// for `function`, reporting the reason it has none. Returns whether it
/// reported (or was already diagnosed earlier).
///
/// A reference whose name no member of its qualifier has, a static method
/// reached through a parameterized qualifier, and a raw constructor reference
/// with explicit type arguments are each an `invalid.mref` of their own; a
/// reference whose methods none applies to the function type's parameters,
/// a bound reference to a static method, and an inaccessible method are a
/// reference incompatible with its target.
fn check_method_ref_declaration<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    function: &FunctionType<'db>,
    diagnosed_invalid_mrefs: &mut rustc_hash::FxHashSet<rowan::TextRange>,
) -> bool {
    use vlie_diagnostics::DiagnosticKind as K;
    use vlie_inference_receiver_lookup::callback_signatures::MethodRefOwner;
    let range = ctx.expr_diagnostic_range(mref);
    if diagnosed_invalid_mrefs.contains(&range) {
        return true;
    }
    let Some(owner) = crate::callable_reference_signatures::method_ref_owner(ctx, mref) else {
        return false;
    };
    let (qualifier_args, method_args) = ctx
        .java_sites()
        .method_ref(&mref)
        .map_or((false, false), |site| {
            (site.qualifier_type_args, site.method_type_args)
        });
    let (tid, bound, name) = match owner {
        MethodRefOwner::Array => {
            if function.params.len() == 1 && promotes_to_int(ctx, function.params[0]) {
                return false;
            }
            let Expr::MethodRef {
                type_ref: Some(array),
                ..
            } = &ctx.bwsm.body.exprs[mref]
            else {
                return false;
            };
            let array = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                &array.clone(),
                ctx.expr_position(mref),
            );
            if array.has_error(ctx.db) {
                return false;
            }
            let shown = ctx.type_printer().display_type(array);
            report_method_ref(
                ctx,
                mref,
                K::MethodReferenceNotApplicable,
                ["new".to_string(), shown],
                diagnosed_invalid_mrefs,
            );
            return true;
        }
        MethodRefOwner::Type { tid, bound, name } => (tid, bound, name),
    };
    let qualifier_shown = if matches!(tid.origin(ctx.db), DeclOrigin::Anonymous { .. }) {
        "<anonymous>".to_string()
    } else {
        ctx.type_printer().display_type(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        ))
    };
    if name == "new" {
        // A raw constructor reference infers its class's type arguments,
        // which explicit constructor type arguments can't join (JLS 15.13.1).
        if method_args
            && !qualifier_args
            && vlie_type_hierarchy::supertypes::is_generic_class(ctx.db, ctx.view, tid)
        {
            report_method_ref(
                ctx,
                mref,
                K::RawConstructorReferenceWithTypeArguments,
                [qualifier_shown],
                diagnosed_invalid_mrefs,
            );
            return true;
        }
        // kotlinc makes each constructor of a value class synthetic, so Java
        // finds none.
        if ctx.type_decl(tid).is_kotlin_value_class() {
            report_method_ref(
                ctx,
                mref,
                K::MethodReferenceNoSuchMethod,
                [qualifier_shown, name.to_string()],
                diagnosed_invalid_mrefs,
            );
            return true;
        }
        return false;
    }
    let Some(site) = crate::callable_reference_signatures::reference_site(ctx, mref)
        .map(std::borrow::Cow::into_owned)
    else {
        return false;
    };
    let candidates = &site.candidates;
    if candidates.is_empty() {
        let qualifier = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        );
        if !vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved(
            ctx, qualifier,
        ) {
            return false;
        }
        report_method_ref(
            ctx,
            mref,
            K::MethodReferenceNoSuchMethod,
            [qualifier_shown, name.to_string()],
            diagnosed_invalid_mrefs,
        );
        return true;
    }
    if !function.params.iter().all(|&p| decidable(ctx, p)) {
        return false;
    }
    let declaration = site.declaration(ctx, &function.params);
    if let vlie_inference_context::state::Declaration::Ambiguous = declaration {
        report_method_ref(
            ctx,
            mref,
            K::MethodReferenceAmbiguous,
            [name.to_string(), qualifier_shown],
            diagnosed_invalid_mrefs,
        );
        return true;
    }
    let Some((owner, member_index)) = declaration.found() else {
        // Weighed only where no candidate is generic, so no inference of its
        // own stands between the parameters and applicability.
        let plain = candidates.iter().all(|c| match c {
            vlie_name_resolution::ResolvedName::Member {
                owner,
                member_index,
            } => {
                !vlie_type_hierarchy::supertypes::is_generic_class(ctx.db, ctx.view, *owner)
                    && !ctx
                        .type_decl(*owner)
                        .member_declares_type_params(ctx.db, *member_index)
                    && !source_method_is_generic(ctx, *owner, *member_index)
            }
            _ => false,
        });
        if !plain {
            return false;
        }
        report_method_ref(
            ctx,
            mref,
            K::MethodReferenceNotApplicable,
            [name.to_string(), qualifier_shown],
            diagnosed_invalid_mrefs,
        );
        return true;
    };
    let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
        return false;
    };
    let is_static = member.modifiers.contains(vlie_item_tree::Modifiers::STATIC);
    if bound && is_static {
        report_method_ref(
            ctx,
            mref,
            K::BoundMethodReferenceToStatic,
            [name.to_string(), qualifier_shown],
            diagnosed_invalid_mrefs,
        );
        return true;
    }
    if !bound && is_static && qualifier_args {
        report_method_ref(
            ctx,
            mref,
            K::StaticMethodReferenceThroughParameterizedType,
            [name.to_string(), qualifier_shown],
            diagnosed_invalid_mrefs,
        );
        return true;
    }
    if method_ref_access_denied(ctx, owner, &member, tid, bound) {
        report_method_ref(
            ctx,
            mref,
            K::MethodReferenceInaccessible,
            [name.to_string(), qualifier_shown],
            diagnosed_invalid_mrefs,
        );
        return true;
    }
    false
}

/// Whether the method `member_index` of the source, local, or anonymous class
/// `owner` declares type parameters of its own.
fn source_method_is_generic<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_declaration_index::class_item_for_fqn;
    use vlie_item_tree::MemberItem;
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| {
                let cls = class_item_for_fqn(ctx.declarations(sf), &owner.fqn(ctx.db))?;
                match cls.members.get(member_index as usize)? {
                    MemberItem::Method(m) => Some(!m.type_params.is_empty()),
                    _ => None,
                }
            })
            .unwrap_or(true),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index)
                .is_none_or(|m| !m.type_params.is_empty())
        }
        _ => false,
    }
}

/// JLS 15.13.2: a method reference is compatible with a function type whose
/// result isn't `void` only when its compile-time declaration returns a value
/// that converts to that result in an assignment context. Weighed for a
/// declaration whose return type names no type variable, so it is the
/// reference's result whatever the function type. Returns `true` when an
/// incompatibility diagnostic was reported.
fn check_method_ref_result<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    function: &FunctionType<'db>,
) -> bool {
    // An exact reference names its one method whatever the function type,
    // so the method's result is the reference's own (JLS 15.13.1).
    if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, function.ret)
        || !decidable(ctx, function.ret)
        || !crate::callable_reference_signatures::method_ref_is_exact(ctx, mref)
    {
        return false;
    }
    let Some(&Some((owner, member_index))) = ctx.in_progress.method_ref_resolutions.get(mref)
    else {
        return false;
    };
    let decl = ctx.type_decl(owner);
    let Some(member) = decl.member(ctx.db, member_index) else {
        return false;
    };
    if !matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    ) {
        return false;
    }
    // A classfile signature names a type variable by its bare name, which
    // reads back as no type variable; a method of a generic class or a
    // generic method is left alone there, unless its result is the one its
    // qualifier gives it, as `Object.getClass`'s `Class<? extends |Q|>` is.
    let generic_class_file_member = matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
        && (!decl.type_params(ctx.db).is_empty()
            || decl.member_declares_type_params(ctx.db, member_index));
    let InferTy::Resolved(signature) =
        crate::member_type_lookup::member_type_from_index(ctx, owner, member_index)
    else {
        return false;
    };
    let declared = match crate::callable_reference_signatures::method_ref_owner(ctx, mref) {
        Some(vlie_inference_receiver_lookup::callback_signatures::MethodRefOwner::Type {
            tid,
            name,
            ..
        }) => vlie_inference_functional::reference_targets::method_ref_declared_result(
            ctx, tid, owner, &name, signature,
        ),
        _ => signature,
    };
    if generic_class_file_member && declared == signature {
        return false;
    }
    let fits = match declared.kind(ctx.db) {
        TypeKind::Unit => false,
        _ if !decidable(ctx, declared) => return false,
        _ => SubtypeChecker::new(ctx.db, ctx.view).is_assignable(declared, function.ret),
    };
    if fits {
        return false;
    }
    let printer = ctx.type_printer();
    let (found, want) = (
        printer.display_type(declared),
        printer.display_type(function.ret),
    );
    let range = ctx.expr_diagnostic_range(mref);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::MethodReferenceReturnIncompatible,
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ));
    true
}
