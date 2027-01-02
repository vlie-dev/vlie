// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping of a declared type variable through its bounds (JLS 18.2.3).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};
use vlie_type_hierarchy::declared_bounds;
use vlie_type_model::{Type, TypeKind};
use vlie_type_relations::subtype_checker::SubtypeChecker;
use vlie_type_views::type_keys::raw;

use super::ReduceCtx;
use crate::Constraint;

/// §18.2.3 with a type variable `S` — a declared type parameter, not a
/// variable of this problem — on the left of `S <: T`, `T` a class or array
/// type that still mentions a variable: `S`'s supertypes are its declared
/// bounds, so the bound that has `T`'s class among its supertypes is reduced
/// against `T` (`SPC-0580`, "Type variables in reduction (JLS 18.2.3)").
///
/// An unbounded `S` has only the top class above it, so it is `false` against
/// any other class and every array type — `of(T[])` can never take a bare
/// `U`, which is what makes it more specific than `of(T)`. When no bound is a
/// parameterization of `T`'s class, whether any of them is a subtype of it at
/// all is the subtype checker's nominal answer, the one a proper pair gets.
/// Nothing is decided by an owner whose bounds cannot be read, or by a bound
/// the declaration could not resolve (invariant 1).
pub(super) fn reduce_type_variable<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    owner: TypeId<'db>,
    index: u16,
    c: Constraint<'db>,
) -> bool {
    let db = ctx.db;
    let view = ctx.sess.view;
    let target = match c.rhs.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        // No declared bound of a type variable is an array type.
        _ => None,
    };
    let is_top = target.is_some_and(|target| is_top_class(db, target));
    let (bounds, classes) = match class_bounds(ctx, owner, index) {
        ClassBounds::Unknown => return true,
        ClassBounds::Cyclic => return is_top,
        ClassBounds::Known { bounds, classes } => (bounds, classes),
    };
    let Some(target) = target else {
        return false;
    };
    if classes.is_empty() {
        return is_top;
    }
    let platform = view.target_platform(db);
    let reaches_target = |t: &Type<'db>| {
        matches!(t.kind(db), TypeKind::Applied { base, .. }
            if vlie_declaration_types::same_mapped_type(db, platform, *base, target))
    };
    let reaching = bounds.into_iter().find(|bound| {
        reaches_target(bound)
            || vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, *bound)
                .iter()
                .any(reaches_target)
    });
    match reaching {
        Some(bound) => ctx.reduce(Constraint { lhs: bound, ..c }),
        // No bound is a parameterization of `T`'s class: whether any of them
        // is a subtype of it at all is the subtype checker's nominal answer,
        // the one a proper pair gets. Answering "no information" instead made
        // a variable bounded only by `Object` look like an `Iterable`, so
        // `assertThat(T)` and `assertThat(Iterable<? extends E>)` were each
        // more specific than the other.
        None => {
            let mut checker = SubtypeChecker::new(db, view);
            classes
                .iter()
                .any(|class| checker.is_subtype(raw(db, *class), raw(db, target)))
        }
    }
}

/// The class types above a type variable, through the variables that bound it.
enum ClassBounds<'db> {
    /// A declaration that can't be read, or a bound that doesn't resolve.
    Unknown,
    /// The variable bounds itself through others, which names no class.
    Cyclic,
    /// The classes of the bounds, and the bounds with their own arguments, so
    /// `T <: Tr<α>` for `<A, T extends Tr<A>>` gives `α = A`: a raw bound
    /// would say nothing of `α`.
    Known {
        bounds: Vec<Type<'db>>,
        classes: std::sync::Arc<[TypeId<'db>]>,
    },
}

/// Follows declared type-variable bounds iteratively with a cycle guard,
/// including cross-owner bounds (`<S extends T>` inside `class Insert<T>`) as
/// well as sibling bounds (`<T, U extends T>`), so cyclic declarations never
/// overflow the stack (`REQ-9889`).
fn class_bounds<'db>(
    ctx: &ReduceCtx<'_, 'db>,
    mut owner: TypeId<'db>,
    mut index: u16,
) -> ClassBounds<'db> {
    let db = ctx.db;
    let view = ctx.sess.view;
    let mut visited = FxHashSet::default();
    loop {
        if matches!(owner.origin(db), DeclOrigin::Error) {
            return ClassBounds::Unknown;
        }
        if !visited.insert((owner, index)) {
            return ClassBounds::Cyclic;
        }
        let Some(declared) = vlie_hir_queries::class_type_params(db, view, owner)
            .get(usize::from(index))
            .map(|tp| tp.bounds.len())
        else {
            return ClassBounds::Unknown;
        };
        let classes = declared_bounds::type_param_bound_classes(db, view, owner, index);
        let siblings = declared_bounds::type_param_bound_siblings(db, view, owner, index);
        if classes.len() + siblings.len() < declared {
            // A bound that is neither is the variable of an enclosing
            // declaration, or doesn't resolve.
            let written = declared_bounds::declared_bounds_as_written(db, view, owner, index);
            let enclosing = written.iter().flatten().find_map(|b| match b.kind(db) {
                TypeKind::TypeParam { owner, index } => Some((*owner, *index)),
                _ => None,
            });
            let Some(next) = enclosing else {
                return ClassBounds::Unknown;
            };
            (owner, index) = next;
            continue;
        }
        if let Some(&sibling) = siblings.first() {
            index = sibling;
            continue;
        }
        let bounds = declared_bounds::declared_bound_types(db, view, owner, index)
            .filter(|typed| typed.len() == classes.len())
            .unwrap_or_else(|| classes.iter().map(|class| raw(db, *class)).collect());
        return ClassBounds::Known { bounds, classes };
    }
}

/// Whether `class` is the top class every reference type has as a supertype:
/// `java.lang.Object` or `kotlin.Any`.
fn is_top_class<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    class.is(db, WellKnownType::JavaLangObject) || class.is(db, WellKnownType::KotlinAny)
}
