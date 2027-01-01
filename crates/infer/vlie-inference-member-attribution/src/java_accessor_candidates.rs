// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds Java getter and setter candidates corresponding to a property name.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
use vlie_inference_receiver_lookup::java_accessor_shapes::declares_function;
use vlie_inference_receiver_lookup::java_accessor_shapes::has_accessor_shape;
use vlie_inference_receiver_lookup::java_accessor_shapes::kotlin_side_of_mapped;
use vlie_inference_type_attribution::java_accessor_type_checks::is_direct_read_accessor;

/// Operations on [`vlie_inference_context::state::JavaPropertyAccessor`].
pub trait JavaPropertyAccessorOps<'db>: Sized {
    /// The type it returns, not recorded as read by the body.
    fn result(&self, ctx: &InferenceContext<'db>) -> Type<'db>;
    fn project_result(&self, ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db>;
}

impl<'db> JavaPropertyAccessorOps<'db>
    for vlie_inference_context::state::JavaPropertyAccessor<'db>
{
    /// The type it returns, not recorded as read by the body.
    fn result(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        let ty = self.candidate.result.probe();
        self.project_result(ctx, ty)
    }

    fn project_result(&self, ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
        let ty = vlie_inference_context::context::substitute_enclosing(ctx.db, self.outer, ty);
        if ctx.type_decl(self.member.0).kind(ctx.db)
            == vlie_declaration_types::DeclKind::AnnotationDecl
            && vlie_inference_context::utils::owner_is_java(ctx, self.member.0)
        {
            return crate::class_ref::java_annotation_value(ctx, ty);
        }
        ty
    }
}

/// The names of the getters `receiver` has from a Java class that Kotlin
/// reads as the property `name`. The property's name doesn't give back its
/// getter's (`url` is read from `getURL` and `getUrl` alike), so the getters
/// are found among the Java methods by the property each one is read as.
pub fn getter_names<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Vec<SmolStr> {
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return Vec::new();
    };
    let mut getters: Vec<SmolStr> = Vec::new();
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver);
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
        if !vlie_inference_context::utils::owner_is_java(ctx, owner) {
            continue;
        }
        if seen_exposed.insert(owner) {
            java_exposed_owners.push(owner);
        }
        let owner_ty = vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            owner,
            vlie_type_model::Nullability::NotNull,
        );
        for sup in
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, owner_ty)
                .iter()
        {
            if let TypeKind::Applied { base: sup_base, .. } = sup.kind(ctx.db)
                && seen_exposed.insert(*sup_base)
            {
                java_exposed_owners.push(*sup_base);
            }
        }
    }
    for &owner in &java_exposed_owners {
        let decl = ctx.type_decl(owner);
        let owner_is_kotlin_decl = !vlie_inference_context::utils::owner_is_java(ctx, owner);
        for member in decl.members(ctx.db).iter() {
            // Skip Kotlin JVM property parts / compiler-synthesized methods
            // (metadata classification) and members denied by Kotlin access
            // visibility (such as private Kotlin `fun getX()`), while keeping
            // accessible Kotlin `fun getX()` declarations exposed through a
            // Java subclass as synthetic properties.
            if owner_is_kotlin_decl
                && (decl.member_is_kotlin_synthetic_or_property_part(ctx.db, member.member_index)
                    || crate::member_access_and_type_resolution::kotlin_member_denied(
                        ctx,
                        owner,
                        member.member_index,
                    ))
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
                && (vlie_item_tree::jvm_names::kotlin_property_of_java_getter(getter).as_deref()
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
