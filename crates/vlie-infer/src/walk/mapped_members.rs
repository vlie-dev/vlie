// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a mapped Kotlin type has from its Java class (SPC-0530).
//!
//! `kotlin.collections.MutableMap` declares no `computeIfAbsent`, and a
//! Kotlin call finds the one `java.util.Map` declares, since the two are one
//! type on the JVM. Which Java members a Kotlin type shows is a fixed list
//! ([`vlie_def::shown_java_members`]).

use vlie_types::{Nullability, Type, TypeKind};

use super::candidate::{Candidate, Receiver, Site};
use crate::context::InferenceContext;

/// `receiver` as the Java class whose member `name` a mapped type it is or
/// inherits from shows to Kotlin, with the arguments that type has.
pub(super) fn java_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<Type<'db>> {
    java_receiver_where(ctx, receiver, &|member| member == name)
}

/// [`java_receiver`] for the getter Kotlin reads as the property `name`:
/// `getLocalizedMessage` for `localizedMessage`.
pub(super) fn java_property_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<Type<'db>> {
    java_receiver_where(ctx, receiver, &|member| {
        vlie_def::jvm_names::kotlin_property_of_java_getter(member).as_deref() == Some(name)
    })
}

fn java_receiver_where<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    shows: &dyn Fn(&str) -> bool,
) -> Option<Type<'db>> {
    let db = ctx.db;
    if !crate::kotlin_view::is_kotlin(ctx.view) || !ctx.view.target_platform(db).uses_jvm() {
        return None;
    }
    super::receivers::member_classes(ctx, receiver)
        .into_iter()
        .find_map(|class| {
            let supertypes = crate::supertypes::parameterized_supertypes(db, ctx.view, class);
            std::iter::once(class)
                .chain(supertypes.iter().copied())
                .find_map(|class| java_class_showing(ctx, class, shows))
        })
}

/// `class` as its Java class when `class` is a mapped type that shows a Java
/// member `shows` accepts.
fn java_class_showing<'db>(
    ctx: &InferenceContext<'db>,
    class: Type<'db>,
    shows: &dyn Fn(&str) -> bool,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = class.kind(ctx.db) else {
        return None;
    };
    let fqn = base.fqn_ref(ctx.db);
    let [simple] = &fqn.class_path[..] else {
        return None;
    };
    vlie_def::shown_java_members(&fqn.package, simple)
        .iter()
        .find(|member| shows(member))?;
    let platform = ctx.view.target_platform(ctx.db);
    let kotlin = format!("{}.{simple}", fqn.package);
    let (package, java) = vlie_def::jvm_mapped_name(&kotlin, platform).rsplit_once('.')?;
    let java = vlie_def::resolve_type_id_in_view(ctx.db, ctx.view, package, java)?;
    Some(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: java,
            args: args.clone(),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Whether a call with `args` has the shape one of the extensions
/// `candidates` takes on `receiver`: `map.forEach { (k, v) -> }` is the
/// standard library's, and `map.forEach { k, v -> }` is Java's.
pub(super) fn takes_shape<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    candidates: &[vlie_resolve::ResolvedName<'db>],
    expr: vlie_hir::ExprId<'db>,
    args: &[vlie_hir::ExprId<'db>],
) -> bool {
    let site = Site::Receiver(Receiver::written(receiver));
    candidates
        .iter()
        .filter_map(|name| {
            let mut candidate = Candidate::of(ctx, name, site)?;
            super::kotlin_call::apply_argument_mapping(ctx, &mut candidate, expr, args);
            Some(candidate)
        })
        .any(|c| c.takes_arity(args.len()) && super::func::potentially_applicable(ctx, &c, args))
}
