// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nullness kotlinc knows of a Java library's methods, whose class files
//! carry no nullness annotations (`predefinedEnhancementInfo.kt`).

use vlie_def::TypeRef;
use vlie_salsa::{Db, TypeId};
use vlie_types::Nullability;

/// Give the method `name` of the Java class `owner` the nullness Kotlin
/// reads its parameter types `params` and its result type `ret` with.
///
/// A `java.util.Optional` never holds null, so `ofNullable` takes a `T?` and
/// gives an `Optional<T & Any>`, itself never null. Returns whether the
/// signature has predefined enhancement information.
pub(crate) fn enhance<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    params: &mut [TypeRef],
    ret: &mut Option<TypeRef>,
) -> bool {
    let class = owner.fqn_ref(db);
    let [simple] = class.class_path.as_ref() else {
        return false;
    };
    use Qualifier::{DefinitelyNonNull as D, NonNull as N, Nullable as U, Platform as P};
    // The declaring class, method name and arity uniquely identify these JDK
    // overloads. These qualifiers follow Kotlin's predefined enhancement
    // of the additional members exposed by mapped collection types.
    let (parameters, result): (&[&[Qualifier]], &[Qualifier]) =
        match (class.package.as_str(), simple.as_str(), name, params.len()) {
            ("java.util", "Map", "computeIfAbsent", 2) => (&[&[N], &[N, N, N]], &[N]),
            ("java.util", "Map", "computeIfPresent", 2) => (&[&[N], &[N, N, D, U]], &[U]),
            ("java.util", "Map", "compute", 2) => (&[&[N], &[N, N, U, U]], &[U]),
            ("java.util", "Map", "merge", 3) => (&[&[N], &[D], &[N, D, D, U]], &[U]),
            ("java.util", "Map", "putIfAbsent" | "replace", 2) => (&[&[N], &[N]], &[U]),
            ("java.util", "Map", "replace", 3) => (&[&[N], &[N], &[N]], &[]),
            ("java.util", "Map", "replaceAll", 1) => (&[&[N, N, N, N]], &[]),
            ("java.util", "Map", "forEach", 1) => (&[&[N, N, N]], &[]),
            ("java.util", "Collection", "stream" | "parallelStream", 0) => (&[], &[N, N]),
            ("java.util", "Collection", "spliterator", 0) => (&[], &[N, P]),
            ("java.lang", "Iterable", "spliterator", 0) => (&[], &[N, N]),
            ("java.util", "Collection", "removeIf", 1) => (&[&[N, N]], &[]),
            ("java.util", "Iterator", "forEachRemaining", 1) => (&[&[N, N]], &[]),
            ("java.util", "List", "replaceAll", 1) => (&[&[N, N]], &[]),
            ("java.util", "List", "addFirst" | "addLast", 1) => (&[&[N]], &[]),
            ("java.util", "List", "removeFirst" | "removeLast", 0) => (&[], &[N]),
            ("java.util.function", "Function", "apply", 1) => (&[&[N]], &[N]),
            ("java.util.function", "BiFunction", "apply", 2) => (&[&[N], &[N]], &[N]),
            ("java.util.function", "Consumer", "accept", 1) => (&[&[N]], &[]),
            ("java.util.function", "BiConsumer", "accept", 2) => (&[&[N], &[N]], &[]),
            ("java.util.function", "Predicate", "test", 1) => (&[&[N]], &[]),
            ("java.util.function", "BiPredicate", "test", 2) => (&[&[N], &[N]], &[]),
            ("java.util.function", "Supplier", "get", 0) => (&[], &[N]),
            ("java.util", "Optional", "of", 1) => (&[&[D]], &[N, D]),
            ("java.util", "Optional", "ofNullable", 1) => (&[&[U]], &[N, D]),
            ("java.util", "Optional", "empty", 0) => (&[], &[N, D]),
            ("java.util", "Optional", "get", 0) => (&[], &[D]),
            _ => return false,
        };
    for (param, qualifiers) in params.iter_mut().zip(parameters) {
        qualify(param, &mut qualifiers.iter().copied());
    }
    if let Some(ret) = ret {
        qualify(ret, &mut result.iter().copied());
    }
    true
}

#[derive(Copy, Clone)]
enum Qualifier {
    Platform,
    NonNull,
    Nullable,
    DefinitelyNonNull,
}

/// Apply the qualifiers in signature order, visiting a wildcard's bound
/// in the argument's position.
fn qualify(ty: &mut TypeRef, qualifiers: &mut impl Iterator<Item = Qualifier>) {
    let ty = ty.unannotated_mut();
    if let TypeRef::Wildcard {
        bound: Some((_, inner)),
    } = ty
    {
        qualify(inner, qualifiers);
        return;
    }
    let Some(qualifier) = qualifiers.next() else {
        return;
    };
    match ty {
        TypeRef::Named {
            nullable,
            type_args,
            ..
        } => {
            *nullable = match qualifier {
                Qualifier::Platform => Nullability::Unknown,
                Qualifier::Nullable => Nullability::Nullable,
                _ => Nullability::NotNull,
            };
            for arg in type_args {
                qualify(arg, qualifiers);
            }
            // Source Java type variables are named references until resolved.
            if matches!(qualifier, Qualifier::DefinitelyNonNull) {
                *ty = TypeRef::DefinitelyNonNull(Box::new(ty.clone()));
            }
        }
        TypeRef::TypeVariable { nullable, .. } => match qualifier {
            Qualifier::DefinitelyNonNull => exclude_null(ty),
            Qualifier::Nullable => *nullable = Nullability::Nullable,
            Qualifier::NonNull => *nullable = Nullability::NotNull,
            Qualifier::Platform => *nullable = Nullability::Unknown,
        },
        _ => {}
    }
}

/// Make the type variable `ty` its definitely non-null type.
fn exclude_null(ty: &mut TypeRef) {
    if let TypeRef::TypeVariable { nullable, .. } = ty {
        *nullable = Nullability::NotNull;
        *ty = TypeRef::DefinitelyNonNull(Box::new(ty.clone()));
    }
}
