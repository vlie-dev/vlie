// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types one compilation reads from another compilation's declarations.
//!
//! A Kotlin platform compilation reads the `actual` of an `expect` class
//! wherever a common declaration's signature names the `expect` class.
//!
//! javac reads another compilation's classes from its output on the class
//! path, and it searches the platform first, so where the platform holds a
//! class of the same binary name as a workspace declaration the reading
//! compilation reads, it reads the platform class wherever that name appears:
//! in its own sources, which name resolution covers
//! ([`vlie_def::canonical_in_view`]), and in the member signatures and
//! supertypes of the other compilation's classes, which resolve through
//! their declaring files' imports and which this module maps into the
//! reader's view.
//!
//! The same boundary is where Kotlin reads a Java member's `int`, `void` or
//! array as `kotlin.Int`, `kotlin.Unit` or an array class.

use rustc_hash::FxHashMap;
use vlie_def::ClassViewKey;
use vlie_salsa::Db;
use vlie_types::{Type, TypeArg, TypeKind, WarningEnhancement};

/// `ty` as `view`'s compilation reads it: each workspace class at any depth
/// that the view reads from its platform replaced by that platform class,
/// each `expect` class it sees an `actual` of by that `actual`, and to Kotlin
/// each primitive, `void` and array by the class Kotlin reads it as.
/// `ty` itself, rebuilding nothing, when the view replaces nothing.
pub(crate) fn canonicalize_type_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    canonicalize_in_view(db, view, ty, true)
}

/// [`canonicalize_type_in_view`] without projecting Java types (`int`,
/// `java.lang.Integer`, arrays) into Kotlin classes, for callers that still
/// need the declaring Java signature's JVM erasure alongside cross-view class
/// identities.
pub(crate) fn canonicalize_identities_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    canonicalize_in_view(db, view, ty, false)
}

fn canonicalize_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    project_java: bool,
) -> Type<'db> {
    let project_java = project_java && crate::kotlin_view::is_kotlin(view);
    let shadowed = view.compilation(db).is_some() && vlie_def::has_reader_dependent_sources(db);
    if !shadowed && !(project_java && ty.has_java_type(db)) {
        return ty;
    }

    // Interned types are a DAG. Visit each node once, after its children,
    // without using the Rust stack for user-written nesting.
    let mut mapped = FxHashMap::default();
    let mut stack = vec![(ty, false)];
    while let Some((current, ready)) = stack.pop() {
        if mapped.contains_key(&current) {
            continue;
        }
        if !ready {
            stack.push((current, true));
            let mut push = |child| stack.push((child, false));
            if let Some(ew) = current.warning_enhancement(db) {
                push(ew.ty);
            }
            match current.kind(db) {
                TypeKind::Applied { args, outer, .. } => {
                    outer.iter().copied().for_each(&mut push);
                    args.iter().filter_map(TypeArg::inner).for_each(push);
                }
                TypeKind::Function {
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    receiver
                        .iter()
                        .chain(params.iter())
                        .copied()
                        .for_each(&mut push);
                    push(*ret);
                }
                TypeKind::Intersection(parts) => parts.iter().copied().for_each(push),
                TypeKind::Array(element)
                | TypeKind::Alias {
                    expansion: element, ..
                } => push(*element),
                TypeKind::Flexible { lower, upper } => {
                    push(*lower);
                    push(*upper);
                }
                TypeKind::Captured { upper, lower, .. } => {
                    push(*upper);
                    lower.iter().copied().for_each(push);
                }
                _ => {}
            }
            continue;
        }
        let updated = replace(db, view, current, project_java, |t| mapped[&t]);
        mapped.insert(current, updated);
    }
    mapped[&ty]
}

fn replace<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    project_java: bool,
    recur: impl Fn(Type<'db>) -> Type<'db> + Copy,
) -> Type<'db> {
    let warning = ty.warning_enhancement(db).map(|ew| WarningEnhancement {
        ty: recur(ew.ty),
        origin: ew.origin,
    });
    if project_java
        && let Some(read) = crate::kotlin_view::java_type_for_kotlin(db, view, ty, recur)
    {
        return match warning {
            Some(ew) => read.with_warning_enhancement(db, ew.ty, ew.origin),
            None => read,
        };
    }
    let kind = match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: vlie_def::canonical_in_view(db, view, *base),
            args: args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                    TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                    TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                    TypeArg::Star => TypeArg::Star,
                })
                .collect(),
            outer: outer.map(recur),
        },
        TypeKind::Array(e) => TypeKind::Array(recur(*e)),
        TypeKind::Intersection(parts) => {
            TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => TypeKind::Function {
            receiver: receiver.map(recur),
            params: params.iter().map(|p| recur(*p)).collect(),
            ret: recur(*ret),
            suspend: *suspend,
        },
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: recur(*lower),
            upper: recur(*upper),
        },
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site,
        } => TypeKind::Captured {
            owner: *owner,
            index: *index,
            upper: recur(*upper),
            lower: lower.map(recur),
            site: *site,
        },
        TypeKind::Alias {
            alias_id,
            expansion,
        } => TypeKind::Alias {
            alias_id: *alias_id,
            expansion: recur(*expansion),
        },
        _ => {
            return match warning {
                Some(ew) if ty.warning_enhancement(db) != Some(ew) => {
                    ty.with_warning_enhancement(db, ew.ty, ew.origin)
                }
                _ => ty,
            };
        }
    };
    if &kind == ty.kind(db) && warning == ty.warning_enhancement(db) {
        ty
    } else {
        Type::new_with_warning(db, kind, ty.nullability(db), warning)
    }
}
