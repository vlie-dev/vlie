// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nullness kotlinc knows of a Java library's methods, whose class files
//! carry no nullness annotations (`predefinedEnhancementInfo.kt`).

use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::Nullability;

/// Give the method `name` of the Java class `owner` the nullness Kotlin
/// reads its parameter types `params` and its result type `ret` with.
///
/// A `java.util.Optional` never holds null, so `ofNullable` takes a `T?` and
/// gives an `Optional<T & Any>`, itself never null. Returns whether the
/// signature has predefined enhancement information.
pub fn enhance<'db>(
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
    for (param, mut qualifiers) in params.iter_mut().zip(parameters.iter().copied()) {
        qualify(param, &mut qualifiers, 0);
    }
    if let Some(ret) = ret {
        let mut result = result;
        qualify(ret, &mut result, 0);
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

impl Qualifier {
    fn nullability(self) -> Nullability {
        match self {
            Self::Platform => Nullability::Unknown,
            Self::Nullable => Nullability::Nullable,
            Self::NonNull | Self::DefinitelyNonNull => Nullability::NotNull,
        }
    }
}

fn next_qualifier(qualifiers: &mut &[Qualifier]) -> Option<Qualifier> {
    let (&first, rest) = qualifiers.split_first()?;
    *qualifiers = rest;
    Some(first)
}

/// Apply the qualifiers in signature order, visiting a wildcard's bound
/// in the argument's position.
fn qualify(ty: &mut TypeRef, qualifiers: &mut &[Qualifier], depth: usize) {
    const MAX_DEPTH: usize = 64;
    if depth >= MAX_DEPTH {
        return;
    }
    let ty = ty.unannotated_mut();
    if let TypeRef::Wildcard {
        bound: Some((_, inner)),
    } = ty
    {
        qualify(inner, qualifiers, depth + 1);
        return;
    }
    let Some(qualifier) = next_qualifier(qualifiers) else {
        return;
    };
    apply_qualifier(ty, qualifier, qualifiers, depth);
}

fn apply_qualifier(
    ty: &mut TypeRef,
    qualifier: Qualifier,
    qualifiers: &mut &[Qualifier],
    depth: usize,
) {
    const MAX_DEPTH: usize = 64;
    if depth >= MAX_DEPTH {
        return;
    }
    let ty = ty.unannotated_mut();
    match ty {
        TypeRef::Wildcard {
            bound: Some((_, inner)),
        } => apply_qualifier(inner, qualifier, qualifiers, depth + 1),
        TypeRef::Named {
            nullable,
            type_args,
            ..
        } => {
            *nullable = qualifier.nullability();
            for arg in type_args {
                qualify(arg, qualifiers, depth + 1);
            }
            // Source Java type variables are named references until resolved.
            if matches!(qualifier, Qualifier::DefinitelyNonNull) {
                let owned = std::mem::replace(ty, TypeRef::Error);
                *ty = TypeRef::DefinitelyNonNull(Box::new(owned));
            }
        }
        TypeRef::Array { element, nullable } => {
            *nullable = qualifier.nullability();
            qualify(element, qualifiers, depth + 1);
        }
        TypeRef::TypeVariable { nullable, .. } => match qualifier {
            Qualifier::DefinitelyNonNull => exclude_null(ty),
            _ => *nullable = qualifier.nullability(),
        },
        TypeRef::DefinitelyNonNull(inner) if matches!(qualifier, Qualifier::DefinitelyNonNull) => {
            apply_qualifier(inner, Qualifier::NonNull, qualifiers, depth + 1);
        }
        TypeRef::DefinitelyNonNull(_) => {
            let TypeRef::DefinitelyNonNull(inner) = std::mem::replace(ty, TypeRef::Error) else {
                return;
            };
            *ty = *inner;
            apply_qualifier(ty, qualifier, qualifiers, depth + 1);
        }
        _ => {}
    }
}

/// Make the type variable `ty` its definitely non-null type.
fn exclude_null(ty: &mut TypeRef) {
    if let TypeRef::TypeVariable { nullable, .. } = ty {
        *nullable = Nullability::NotNull;
        let owned = std::mem::replace(ty, TypeRef::Error);
        *ty = TypeRef::DefinitelyNonNull(Box::new(owned));
    }
}
