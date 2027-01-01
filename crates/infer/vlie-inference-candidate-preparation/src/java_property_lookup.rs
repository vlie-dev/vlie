// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds Java accessor members exposed as Kotlin properties.

use smol_str::SmolStr;
use vlie_hir_queries::ExprId;
use vlie_inference_member_attribution::java_accessor_candidates::JavaPropertyAccessorOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ReceiverMember;

use vlie_inference_context::state::JavaProperty;
/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
use vlie_inference_context::state::JavaPropertyAccessor as Accessor;
use vlie_inference_functional::java_getter_mapping::property_for_getter;
use vlie_inference_functional::java_getter_mapping::same_type;
use vlie_inference_member_attribution::java_accessor_candidates::getter_names;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_inference_receiver_lookup::java_accessor_shapes::has_accessor_shape;

/// Operations on [`vlie_inference_context::state::JavaProperty`].
pub trait JavaPropertyOps<'db>: Sized {
    /// The class type the accessors are members of.
    fn receiver(&self) -> Type<'db>;
    /// The property's name.
    fn name(&self) -> SmolStr;
    /// The property's type, for a lookup that may not choose the property.
    fn ty(&self, ctx: &InferenceContext<'db>) -> Type<'db>;
    /// The owner and member index of the getter backing this property.
    fn getter_member(&self) -> (TypeId<'db>, u32);
    /// Whether a write to the property at `expr` has a setter to call.
    /// `None` when it finds none and a supertype that doesn't resolve may
    /// declare it.
    fn is_writable(&self, ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<bool>;
    /// Whether the code under inference can't access the getter.
    fn is_hidden(&self, ctx: &InferenceContext<'db>) -> bool;
    /// Resolve `expr` to the getter, report it where the code can't access
    /// it, and record its type as read by the body, the property's type.
    fn use_getter(&self, ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) -> Type<'db>;
    /// The setter a write to the property at `expr` calls: `setName` for
    /// `getName` and `setOpen` for `isOpen`, an instance method with one
    /// parameter that is no `vararg`, no type parameters of its own and any
    /// result, as a fluent setter returns its receiver. Its parameter has
    /// the getter's type, or a supertype of it where a supertype of the
    /// receiver pairs the two accessors. `None` for a read-only property.
    fn setter(&self, ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<(TypeId<'db>, u32)>;
}

impl<'db> JavaPropertyOps<'db> for vlie_inference_context::state::JavaProperty<'db> {
    /// The class type the accessors are members of.
    fn receiver(&self) -> Type<'db> {
        self.receiver
    }

    /// The property's name.
    fn name(&self) -> SmolStr {
        self.name.clone()
    }

    /// The property's type, for a lookup that may not choose the property.
    fn ty(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        self.getter.result(ctx)
    }

    /// The owner and member index of the getter backing this property.
    fn getter_member(&self) -> (TypeId<'db>, u32) {
        self.getter.member
    }

    /// Whether a write to the property at `expr` has a setter to call.
    /// `None` when it finds none and a supertype that doesn't resolve may
    /// declare it.
    fn is_writable(&self, ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<bool> {
        if self.setter(ctx, expr).is_some() {
            return Some(true);
        }
        vlie_type_hierarchy::supertypes::hierarchy_resolved(ctx.db, ctx.view, self.receiver)
            .then_some(false)
    }

    /// Whether the code under inference can't access the getter.
    fn is_hidden(&self, ctx: &InferenceContext<'db>) -> bool {
        let (owner, index) = self.getter.member;
        vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_denied(
            ctx, owner, index,
        )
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
        vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
            ctx, owner, index, expr,
        );
        let ty = self.getter.candidate.result.read(ctx);
        self.getter.project_result(ctx, ty)
    }

    /// The setter a write to the property at `expr` calls: `setName` for
    /// `getName` and `setOpen` for `isOpen`, an instance method with one
    /// parameter that is no `vararg`, no type parameters of its own and any
    /// result, as a fluent setter returns its receiver. Its parameter has
    /// the getter's type, or a supertype of it where a supertype of the
    /// receiver pairs the two accessors. `None` for a read-only property.
    fn setter(&self, ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<(TypeId<'db>, u32)> {
        if self.direct {
            return None;
        }
        let name =
            vlie_item_tree::jvm_names::setter_of_java_getter(&self.getter.candidate.method_name)?;
        setter_for(ctx, expr, self.receiver, &self.getter, &name).or_else(|| {
            // A wildcard argument is captured in the parameter and
            // projected in the result, so `Box<*>` is asked as `Box<T>`.
            let TypeKind::Applied { base, args, .. } = self.receiver.kind(ctx.db) else {
                return None;
            };
            if args.iter().all(|arg| matches!(arg, TypeArg::Invariant(_))) {
                return None;
            }
            let declared =
                vlie_inference_type_attribution::member_type_projection::identity_class_type(
                    ctx, *base,
                );
            let getter = accessors(ctx, expr, declared, &self.getter.candidate.method_name, 0)
                .into_iter()
                .find(|getter| getter.member == self.getter.member)?;
            setter_for(ctx, expr, declared, &getter, &name)
        })
    }
}

/// The methods named `name` that the class type `receiver` has and that have
/// an accessor's shape: instance methods with `arity` parameters, none a
/// `vararg`, and no type parameters of their own, the only kind kotlinc
/// makes a property of.
pub fn accessors<'db>(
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
        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
    };
    let Some(lookup) = SelectionLookup::at_site(ctx, &call, receiver) else {
        return Vec::new();
    };
    accessors_from_lookup(ctx, &lookup, name, arity)
}

/// Accessors from lookup.
pub fn accessors_from_lookup<'db>(
    ctx: &InferenceContext<'db>,
    lookup: &SelectionLookup<'_, 'db>,
    name: &str,
    arity: usize,
) -> Vec<Accessor<'db>> {
    crate::kotlin_receiver_members::receiver_members(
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

/// The property `name` that a Java getter gives a receiver of type
/// `receiver` at `expr`, as Kotlin reads `getName()` as `name`, `getURL()`
/// as `url` and `isOpen()` as `isOpen`. Only an instance method with no
/// parameters and no type parameters of its own, and a non-`void` result, is
/// a getter, and not one that overrides a member of a mapped type that
/// Kotlin's own type declares as a function, `Collection.isEmpty()`. A
/// Kotlin override of a Java getter keeps the property. `None` when the
/// receiver has no such getter, a Kotlin-declared `getName()` included,
/// which Kotlin never reads as a property.
pub fn find<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    getters: Getters,
) -> Option<JavaProperty<'db>> {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver)
        .into_iter()
        .find_map(|class| {
            let receiver =
                crate::mapped_member_projection::java_property_receiver(ctx, class, name).unwrap_or(class);
            let mut hidden = None;
            for getter in getter_names(ctx, receiver, name)
                .into_iter()
                .flat_map(|getter| accessors(ctx, expr, receiver, &getter, 0))
                .filter(|getter| {
                    !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, getter.result(ctx))
                })
            {
                let (owner, index) = getter.member;
                if !vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_denied(ctx, owner, index) {
                    return Some(property_for_getter(ctx, receiver, name, getter));
                }
                hidden.get_or_insert(getter);
            }
            hidden
                .filter(|_| getters == Getters::Any)
                .map(|getter| property_for_getter(ctx, receiver, name, getter))
        })
}

/// Whether a supertype of `receiver` has a property of the getter `getter`
/// overrides and of the setter that `setter` is or overrides, as
/// `getPart(): String` narrows the `Object` that `setPart(Object)` takes.
pub fn paired_above<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    supertypes: &[Type<'db>],
    getter: &Accessor<'db>,
    setter: &Accessor<'db>,
) -> bool {
    let erased = |ty: Type<'db>| {
        vlie_inference_type_attribution::application_diagnostics::erasure(ctx, ty)
            .with_nullability_stripped(ctx.db)
    };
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
            pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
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

/// The type of the read of `property` at `expr`, which resolves to a call of
/// the getter. A write to the same expression pairs the setter with it
/// (`vlie_inference_candidate_mapping::setter_access::check`).
pub fn read<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    property: JavaProperty<'db>,
) -> InferTy<'db> {
    let ty = property.use_getter(ctx, expr);
    ctx.java_properties.insert(expr, property);
    InferTy::Resolved(ty)
}

/// The setter `name` of the class type `receiver` that kotlinc pairs with
/// `getter` (`setterTypeIsConsistentWithGetterType`).
pub fn setter_for<'db>(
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
                                vlie_type_hierarchy::supertypes::parameterized_supertypes(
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
