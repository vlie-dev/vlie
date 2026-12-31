// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The property Kotlin makes of a Java getter, and of the setter paired
//! with it (SPC-0600, REQ-9917, REQ-9971): `bean.name` calls `getName()`
//! and `bean.name = v` calls `setName(v)`, by the rules of kotlinc's
//! `FirSyntheticPropertiesScope`. The property is a member of the receiver,
//! so it comes after a field or property the code can access and before an
//! extension.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::call::{ReceiverCall, SelectionLookup};
use super::candidate::Candidate;
use super::kotlin_call::ReceiverMember;

/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
#[derive(Clone, Debug)]
pub(crate) struct JavaProperty<'db> {
    /// The class type the accessors are members of: the receiver's own, or
    /// its Java class for a mapped type that shows the getter.
    receiver: Type<'db>,
    /// The property name used to reach the selected getter.
    name: SmolStr,
    /// Whether a record or annotation declares this property by its own name.
    direct: bool,
    /// The selected getter.
    getter: Accessor<'db>,
}

/// A Java accessor as a member of a receiver.
#[derive(Clone, Debug)]
struct Accessor<'db> {
    /// The class that declares it, and its index there.
    member: (TypeId<'db>, u32),
    /// The method with the receiver's type arguments in its types.
    candidate: Candidate<'db>,
    /// The enclosing type of the class that declares it, whose arguments its
    /// result can name.
    outer: Option<Type<'db>>,
}

impl<'db> Accessor<'db> {
    /// The type it returns, not recorded as read by the body.
    fn result(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        let ty = self.candidate.result.probe();
        self.project_result(ctx, ty)
    }

    fn project_result(&self, ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
        let ty = crate::context::substitute_enclosing(ctx.db, self.outer, ty);
        if ctx.type_decl(self.member.0).kind(ctx.db) == vlie_def::DeclKind::AnnotationDecl
            && super::call::owner_is_java(ctx, self.member.0)
        {
            return super::class_ref::java_annotation_value(ctx, ty);
        }
        ty
    }
}

/// Which getters make a property of a name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Getters {
    /// Each one, so that one the code can't access is reported where the code
    /// can access none.
    Any,
    /// The ones the code can access, where a field or property of the name
    /// is hidden from it and is what a hidden getter leaves to report.
    Accessible,
}

/// The property `name` that a Java getter gives a receiver of type
/// `receiver` at `expr`, as Kotlin reads `getName()` as `name`, `getURL()`
/// as `url` and `isOpen()` as `isOpen`. Only an instance method with no
/// parameters and no type parameters of its own, and a non-`void` result, is
/// a getter, and not one that overrides a member of a mapped type that
/// Kotlin's own type declares as a function, `Collection.isEmpty()`. A
/// Kotlin override of a Java getter keeps the property. `None` when the
/// receiver has no such getter, a Kotlin-declared `getName()` included,
/// which Kotlin never reads as a property.
pub(super) fn find<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    getters: Getters,
) -> Option<JavaProperty<'db>> {
    super::receivers::member_classes(ctx, receiver)
        .into_iter()
        .find_map(|class| {
            let receiver =
                super::mapped_members::java_property_receiver(ctx, class, name).unwrap_or(class);
            let mut hidden = None;
            for getter in getter_names(ctx, receiver, name)
                .into_iter()
                .flat_map(|getter| accessors(ctx, expr, receiver, &getter, 0))
                .filter(|getter| !crate::kotlin_view::is_unit(ctx.db, ctx.view, getter.result(ctx)))
            {
                let (owner, index) = getter.member;
                if !super::resolve::kotlin_member_denied(ctx, owner, index) {
                    return Some(property_for_getter(ctx, receiver, name, getter));
                }
                hidden.get_or_insert(getter);
            }
            hidden
                .filter(|_| getters == Getters::Any)
                .map(|getter| property_for_getter(ctx, receiver, name, getter))
        })
}

fn property_for_getter<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    getter: Accessor<'db>,
) -> JavaProperty<'db> {
    let (owner, index) = getter.member;
    let direct = getter.candidate.method_name == name
        && ctx
            .type_decl(owner)
            .member(ctx.db, index)
            .is_some_and(|member| is_direct_read_accessor(ctx, owner, &member));
    JavaProperty {
        receiver,
        name: name.into(),
        direct,
        getter,
    }
}

/// The type of the read of `property` at `expr`, which resolves to a call of
/// the getter. A write to the same expression pairs the setter with it
/// ([`super::setter_access::check`]).
pub(super) fn read<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    property: JavaProperty<'db>,
) -> InferTy<'db> {
    let ty = property.use_getter(ctx, expr);
    ctx.java_properties.insert(expr, property);
    InferTy::Resolved(ty)
}

/// Record that the call `expr` calls the value of `property`: it resolves to
/// a call of the getter, whose type the body then reads.
pub(super) fn call_value<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    property: &JavaProperty<'db>,
) {
    property.use_getter(ctx, expr);
    ctx.java_property_calls.insert(expr);
}

impl<'db> JavaProperty<'db> {
    /// The class type the accessors are members of.
    pub(super) fn receiver(&self) -> Type<'db> {
        self.receiver
    }

    /// The property's name.
    pub(super) fn name(&self) -> SmolStr {
        self.name.clone()
    }

    /// The property's type, for a lookup that may not choose the property.
    pub(super) fn ty(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        self.getter.result(ctx)
    }

    /// The owner and member index of the getter backing this property.
    pub(super) fn getter_member(&self) -> (TypeId<'db>, u32) {
        self.getter.member
    }

    /// Whether a write to the property at `expr` has a setter to call.
    /// `None` when it finds none and a supertype that doesn't resolve may
    /// declare it.
    pub(super) fn is_writable(
        &self,
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> Option<bool> {
        if self.setter(ctx, expr).is_some() {
            return Some(true);
        }
        crate::supertypes::hierarchy_resolved(ctx.db, ctx.view, self.receiver).then_some(false)
    }

    /// Whether the code under inference can't access the getter.
    pub(super) fn is_hidden(&self, ctx: &InferenceContext<'db>) -> bool {
        let (owner, index) = self.getter.member;
        super::resolve::kotlin_member_denied(ctx, owner, index)
    }

    /// Resolve `expr` to the getter, report it where the code can't access
    /// it, and record its type as read by the body, the property's type.
    fn use_getter(&self, ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) -> Type<'db> {
        let (owner, index) = self.getter.member;
        ctx.in_progress
            .call_resolutions
            .insert(expr, Some((owner, index)));
        ctx.in_progress
            .dispatch_receiver_types
            .insert(expr, self.receiver);
        super::resolve::check_member_visible(ctx, owner, index, expr);
        let ty = self.getter.candidate.result.read(ctx);
        self.getter.project_result(ctx, ty)
    }

    /// The setter a write to the property at `expr` calls: `setName` for
    /// `getName` and `setOpen` for `isOpen`, an instance method with one
    /// parameter that is no `vararg`, no type parameters of its own and any
    /// result, as a fluent setter returns its receiver. Its parameter has
    /// the getter's type, or a supertype of it where a supertype of the
    /// receiver pairs the two accessors. `None` for a read-only property.
    pub(super) fn setter(
        &self,
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> Option<(TypeId<'db>, u32)> {
        if self.direct {
            return None;
        }
        let name = vlie_def::jvm_names::setter_of_java_getter(&self.getter.candidate.method_name)?;
        setter_for(ctx, expr, self.receiver, &self.getter, &name).or_else(|| {
            // A wildcard argument is captured in the parameter and
            // projected in the result, so `Box<*>` is asked as `Box<T>`.
            let TypeKind::Applied { base, args, .. } = self.receiver.kind(ctx.db) else {
                return None;
            };
            if args.iter().all(|arg| matches!(arg, TypeArg::Invariant(_))) {
                return None;
            }
            let declared = super::resolve::identity_class_type(ctx, *base);
            let getter = accessors(ctx, expr, declared, &self.getter.candidate.method_name, 0)
                .into_iter()
                .find(|getter| getter.member == self.getter.member)?;
            setter_for(ctx, expr, declared, &getter, &name)
        })
    }
}

/// The setter `name` of the class type `receiver` that kotlinc pairs with
/// `getter` (`setterTypeIsConsistentWithGetterType`).
fn setter_for<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Type<'db>,
    getter: &Accessor<'db>,
    name: &str,
) -> Option<(TypeId<'db>, u32)> {
    let read = getter.result(ctx);
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let mut receiver_supers = None;
    accessors(ctx, expr, receiver, name, 1)
        .into_iter()
        .find(|setter| {
            let Some(&written) = setter.candidate.params.first() else {
                return false;
            };
            same_type(ctx, read, written)
                || checker.is_subtype(read, written)
                    && paired_above(
                        ctx,
                        expr,
                        receiver_supers
                            .get_or_insert_with(|| {
                                crate::supertypes::parameterized_supertypes(
                                    ctx.db, ctx.view, receiver,
                                )
                            })
                            .as_ref(),
                        getter,
                        setter,
                    )
        })
        .map(|setter| setter.member)
}

/// Whether a supertype of `receiver` has a property of the getter `getter`
/// overrides and of the setter that `setter` is or overrides, as
/// `getPart(): String` narrows the `Object` that `setPart(Object)` takes.
fn paired_above<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    supertypes: &[Type<'db>],
    getter: &Accessor<'db>,
    setter: &Accessor<'db>,
) -> bool {
    let erased =
        |ty: Type<'db>| super::overload::erasure(ctx, ty).with_nullability_stripped(ctx.db);
    let Some(&setter_param) = setter.candidate.params.first() else {
        return false;
    };
    let written = erased(setter_param);
    supertypes.iter().any(|&class| {
        let call = ReceiverCall {
            expr_id: expr,
            method_name: &setter.candidate.method_name,
            args: &[],
            arg_tys: &[],
            type_args: &[],
            pass: super::call::Pass::Final,
        };
        let Some(lookup) = SelectionLookup::at_site(ctx, &call, class) else {
            return false;
        };
        let setters = accessors_from_lookup(ctx, &lookup, &setter.candidate.method_name, 1);
        if setters.is_empty() {
            return false;
        }
        accessors_from_lookup(ctx, &lookup, &getter.candidate.method_name, 0)
            .iter()
            .any(|getter| {
                let read = getter.result(ctx);
                setters.iter().any(|setter| {
                    let Some(&param) = setter.candidate.params.first() else {
                        return false;
                    };
                    erased(param) == written && same_type(ctx, read, param)
                })
            })
    })
}

/// Maximum structural recursion depth for [`same_type`].
const MAX_TYPE_DEPTH: usize = 64;

/// Whether `a` and `b` are one type to kotlinc's `equalTypes`: a type whose
/// nullness Java leaves open equals the type of either nullness, at any depth,
/// and a mapped class equals its Kotlin side. A type that didn't resolve may
/// be either.
fn same_type<'db>(ctx: &InferenceContext<'db>, a: Type<'db>, b: Type<'db>) -> bool {
    same_type_bounded(ctx, a, b, 0)
}

fn same_type_bounded<'db>(
    ctx: &InferenceContext<'db>,
    a: Type<'db>,
    b: Type<'db>,
    depth: usize,
) -> bool {
    if a == b {
        return true;
    }
    let unresolved = |ty: Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Error);
    if unresolved(a) || unresolved(b) {
        return true;
    }
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let (a_null, b_null) = (a.nullability(ctx.db), b.nullability(ctx.db));
    if a_null != b_null && a_null != Nullability::Unknown && b_null != Nullability::Unknown {
        return false;
    }
    let next = depth + 1;
    let same_arg = |a: &TypeArg<'db>, b: &TypeArg<'db>| match (a, b) {
        (TypeArg::Invariant(a), TypeArg::Invariant(b))
        | (TypeArg::Covariant(a), TypeArg::Covariant(b))
        | (TypeArg::Contravariant(a), TypeArg::Contravariant(b)) => {
            same_type_bounded(ctx, *a, *b, next)
        }
        (a, b) => a == b,
    };
    match (a.kind(ctx.db), b.kind(ctx.db)) {
        (
            TypeKind::Applied {
                base: a_base,
                args: a_args,
                outer: a_outer,
            },
            TypeKind::Applied {
                base: b_base,
                args: b_args,
                outer: b_outer,
            },
        ) => {
            let platform = ctx.view.target_platform(ctx.db);
            vlie_def::same_mapped_type(ctx.db, platform, *a_base, *b_base)
                && a_args.len() == b_args.len()
                && a_args.iter().zip(b_args).all(|(a, b)| same_arg(a, b))
                && match (a_outer, b_outer) {
                    (Some(a), Some(b)) => same_type_bounded(ctx, *a, *b, next),
                    _ => true,
                }
        }
        (TypeKind::Array(a), TypeKind::Array(b)) => same_type_bounded(ctx, *a, *b, next),
        (a, b) => a == b,
    }
}

/// The methods named `name` that the class type `receiver` has and that have
/// an accessor's shape: instance methods with `arity` parameters, none a
/// `vararg`, and no type parameters of their own, the only kind kotlinc
/// makes a property of.
fn accessors<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    arity: usize,
) -> Vec<Accessor<'db>> {
    let call = ReceiverCall {
        expr_id: expr,
        method_name: name,
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    let Some(lookup) = SelectionLookup::at_site(ctx, &call, receiver) else {
        return Vec::new();
    };
    accessors_from_lookup(ctx, &lookup, name, arity)
}

fn accessors_from_lookup<'db>(
    ctx: &InferenceContext<'db>,
    lookup: &SelectionLookup<'_, 'db>,
    name: &str,
    arity: usize,
) -> Vec<Accessor<'db>> {
    super::kotlin_call::receiver_members(
        ctx,
        lookup.tid,
        &lookup.receiver_args,
        lookup.written,
        &lookup.supers,
        name,
    )
    .into_iter()
    .filter_map(|ReceiverMember { candidate, outer }| {
        let ResolvedName::Member {
            owner,
            member_index,
        } = candidate.name
        else {
            return None;
        };
        let decl = ctx.type_decl(owner);
        let declared = decl.member(ctx.db, member_index)?;
        (candidate.params.len() == arity
            && !candidate.varargs
            && has_accessor_shape(ctx, owner, &declared, arity))
        .then_some(Accessor {
            member: (owner, member_index),
            candidate,
            outer,
        })
    })
    .collect()
}

/// Whether `member` of `owner` is an instance method with `arity` parameters
/// and no type parameters of its own. The arity is the provider's, since a
/// classpath member's [`vlie_def::MemberDeclKind`] lists no parameters.
fn has_accessor_shape(
    ctx: &InferenceContext<'_>,
    owner: TypeId<'_>,
    member: &vlie_def::MemberDecl,
    arity: usize,
) -> bool {
    let vlie_def::MemberDeclKind::Method { params, .. } = &member.kind else {
        return false;
    };
    let decl = ctx.type_decl(owner);
    let declared = decl
        .member_param_count(ctx.db, member.member_index)
        .unwrap_or(params.len());
    declared == arity
        && !member.modifiers.contains(vlie_def::Modifiers::STATIC)
        && !decl.member_declares_type_params(ctx.db, member.member_index)
}

/// Whether a Java method is itself named as a Kotlin property, as with
/// record components or the properties of JVM-mapped Kotlin classes.
pub(super) fn is_direct_read_accessor<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member: &vlie_def::MemberDecl,
) -> bool {
    use vlie_def::{DeclKind, MemberDeclKind, Modifiers};
    if !has_accessor_shape(ctx, owner, member, 0) || !super::call::owner_is_java(ctx, owner) {
        return false;
    }
    let decl = ctx.type_decl(owner);
    // Java annotations declare their element methods as read-only Kotlin
    // properties. A record's instance fields identify its components.
    if decl.kind(ctx.db) == DeclKind::AnnotationDecl {
        return true;
    }
    if decl.kind(ctx.db) == DeclKind::Record
        && decl
            .members_named_in(ctx.db, vlie_common::Language::Java, &member.name)
            .iter()
            .any(|field| {
                matches!(field.kind, MemberDeclKind::Field { .. })
                    && !field.modifiers.contains(Modifiers::STATIC)
            })
    {
        return true;
    }
    // A concrete Java override evicts the inherited accessor from ordinary
    // member lookup, but keeps its mapped Kotlin property. Test the actual
    // JVM method of the mapped ancestor as well as its Kotlin property:
    // properties backed by differently named getters do not qualify here.
    let receiver = super::resolve::identity_class_type(ctx, owner);
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver);
    std::iter::once(owner)
        .chain(supertypes.iter().filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }))
        .any(|mapped| {
            let Some(kotlin) = kotlin_side_of_mapped(ctx, mapped) else {
                return false;
            };
            ctx.type_decl(mapped)
                .members_named_in(ctx.db, vlie_common::Language::Java, &member.name)
                .iter()
                .any(|candidate| has_accessor_shape(ctx, mapped, candidate, 0))
                && ctx
                    .type_decl(kotlin)
                    .members_named_in(ctx.db, vlie_common::Language::Kotlin, &member.name)
                    .iter()
                    .any(|property| matches!(property.kind, MemberDeclKind::Property { .. }))
        })
}

/// The names of the getters `receiver` has from a Java class that Kotlin
/// reads as the property `name`. The property's name doesn't give back its
/// getter's (`url` is read from `getURL` and `getUrl` alike), so the getters
/// are found among the Java methods by the property each one is read as.
fn getter_names<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>, name: &str) -> Vec<SmolStr> {
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return Vec::new();
    };
    let mut getters: Vec<SmolStr> = Vec::new();
    let supertypes = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver);
    let closure: Vec<TypeId<'db>> = std::iter::once(*base)
        .chain(supertypes.iter().filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }))
        .collect();
    // A Java class in `closure` exposes not only its own getters as Kotlin
    // synthetic properties, but also getter methods it inherits from a Kotlin
    // superclass (e.g. `Or : CommutativeOperator(Java) : BinaryOperator(Kt)`).
    let mut java_exposed_owners: Vec<TypeId<'db>> = Vec::new();
    let mut seen_exposed: FxHashSet<TypeId<'db>> = FxHashSet::default();
    for &owner in &closure {
        if !super::call::owner_is_java(ctx, owner) {
            continue;
        }
        if seen_exposed.insert(owner) {
            java_exposed_owners.push(owner);
        }
        let owner_ty = crate::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            owner,
            vlie_types::Nullability::NotNull,
        );
        for sup in crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, owner_ty).iter() {
            if let TypeKind::Applied { base: sup_base, .. } = sup.kind(ctx.db)
                && seen_exposed.insert(*sup_base)
            {
                java_exposed_owners.push(*sup_base);
            }
        }
    }
    for &owner in &java_exposed_owners {
        let decl = ctx.type_decl(owner);
        let owner_is_kotlin_decl = !super::call::owner_is_java(ctx, owner);
        for member in decl.members(ctx.db).iter() {
            // Skip Kotlin JVM property parts / compiler-synthesized methods
            // (metadata classification) and members denied by Kotlin access
            // visibility (such as private Kotlin `fun getX()`), while keeping
            // accessible Kotlin `fun getX()` declarations exposed through a
            // Java subclass as synthetic properties.
            if owner_is_kotlin_decl
                && (decl.member_is_kotlin_synthetic_or_property_part(ctx.db, member.member_index)
                    || super::resolve::kotlin_member_denied(ctx, owner, member.member_index))
            {
                continue;
            }
            let getter = member.name.as_str();
            // A property's name is its getter's, or differs from the rest of
            // it only in the case of ASCII letters.
            let similar = getter == name
                || getter
                    .strip_prefix("get")
                    .is_some_and(|rest| rest.eq_ignore_ascii_case(name));
            if similar
                && has_accessor_shape(ctx, owner, member, 0)
                && (vlie_def::jvm_names::kotlin_property_of_java_getter(getter).as_deref()
                    == Some(name)
                    || getter == name && is_direct_read_accessor(ctx, owner, member))
                && !getters.iter().any(|g| g == getter)
            {
                getters.push(getter.into());
            }
        }
    }
    if getters.is_empty() {
        return getters;
    }
    // A getter of a mapped type, `java.util.Collection.isEmpty()`, is what
    // the type's Kotlin side, `kotlin.collections.Collection`, declares.
    let kotlin_sides: Vec<TypeId<'db>> = closure
        .iter()
        .filter_map(|&owner| kotlin_side_of_mapped(ctx, owner))
        .collect();
    getters.retain(|getter| {
        !kotlin_sides
            .iter()
            .any(|&kotlin| declares_function(ctx, kotlin, getter))
    });
    getters
}

/// The Kotlin side of `owner` when it is a mapped JVM type:
/// `kotlin.collections.Collection` for `java.util.Collection`.
fn kotlin_side_of_mapped<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = owner.fqn_ref(ctx.db);
    let pkg = fqn.package.as_str();
    if !pkg.starts_with("java.") {
        return None;
    }
    let mut buf = [0u8; 64];
    let mut len = 0usize;
    let mut push_bytes = |bytes: &[u8]| -> Option<()> {
        let end = len.checked_add(bytes.len())?;
        buf.get_mut(len..end)?.copy_from_slice(bytes);
        len = end;
        Some(())
    };
    push_bytes(pkg.as_bytes())?;
    for seg in fqn.class_path.iter() {
        push_bytes(b".")?;
        push_bytes(seg.as_bytes())?;
    }
    let jvm = std::str::from_utf8(buf.get(..len)?).ok()?;
    // The package is the leading lowercase segments; a nested class such as
    // `Map.Entry` keeps its outer class in the name.
    let kotlin = vlie_def::kotlin_mapped_name(jvm)?;
    let class_start = kotlin
        .split('.')
        .take_while(|seg| !seg.starts_with(char::is_uppercase))
        .map(|seg| seg.len() + 1)
        .sum::<usize>();
    let split = class_start.checked_sub(1)?;
    let package = kotlin.get(..split)?;
    let name = kotlin.get(split..)?.strip_prefix('.')?;
    vlie_def::resolve_type_id_from(ctx.db, ctx.file, package, name)
}

/// Whether `kotlin_type` declares a function named `name`, as Kotlin's
/// `Collection` declares `isEmpty()`.
fn declares_function(ctx: &InferenceContext<'_>, kotlin_type: TypeId<'_>, name: &str) -> bool {
    ctx.type_decl(kotlin_type)
        .members_named_in(
            ctx.db,
            vlie_common::Language::Kotlin,
            &vlie_def::Name::new(name),
        )
        .iter()
        .any(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))
}

#[cfg(test)]
mod tests {
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;
    use vlie_types::PrimitiveType;

    use super::*;

    #[test]
    fn same_type_handles_deeply_nested_applied_and_array_types_without_overflow() {
        let (mut fixture, sf) = TestDb::single_kotlin("class Box<T>\nfun f() {}");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(1), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, body, imports);
        let box_id = vlie_def::resolve_type_id(db, "", "Box").expect("Box resolves");

        let mut applied_a = Type::new_primitive(db, PrimitiveType::Int);
        let mut applied_b = Type::new_primitive(db, PrimitiveType::Long);
        let mut array_a = Type::new_primitive(db, PrimitiveType::Int);
        let mut array_b = Type::new_primitive(db, PrimitiveType::Long);
        for _ in 0..200 {
            applied_a = Type::new(
                db,
                TypeKind::Applied {
                    base: box_id,
                    args: Box::new([TypeArg::Invariant(applied_a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            applied_b = Type::new(
                db,
                TypeKind::Applied {
                    base: box_id,
                    args: Box::new([TypeArg::Invariant(applied_b)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            array_a = Type::new(db, TypeKind::Array(array_a), Nullability::NotNull);
            array_b = Type::new(db, TypeKind::Array(array_b), Nullability::NotNull);
        }

        assert!(same_type(&ctx, applied_a, applied_a));
        assert!(same_type(&ctx, array_a, array_a));
        assert!(!same_type(&ctx, applied_a, applied_b));
        assert!(!same_type(&ctx, array_a, array_b));
    }
}
