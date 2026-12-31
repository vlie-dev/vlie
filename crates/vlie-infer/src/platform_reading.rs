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
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::{CaptureBounds, Type, TypeArg, TypeKind, WarningEnhancement};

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

/// Replace class identities throughout a type with the identities from
/// the reader's view, preserving Java primitive, box, and array types.
/// Returns the original type when its class identities already match.
pub fn canonicalize_identities_in_view<'db>(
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
                captured @ TypeKind::Captured { .. } => captured.capture_bounds().for_each(push),
                _ => {}
            }
            continue;
        }
        let updated = replace(db, view, current, project_java, |t| {
            mapped.get(&t).copied().unwrap_or(t)
        });
        mapped.insert(current, updated);
    }
    mapped.get(&ty).copied().unwrap_or(ty)
}

fn is_class_origin(origin: &DeclOrigin) -> bool {
    matches!(
        origin,
        DeclOrigin::Source(_) | DeclOrigin::Bytecode | DeclOrigin::Error
    )
}

fn unchanged_with_warning<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    orig_warning: Option<WarningEnhancement<'db>>,
    warning: Option<WarningEnhancement<'db>>,
) -> Type<'db> {
    match warning {
        Some(ew) if orig_warning != Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
        _ => ty,
    }
}

fn map_arg<'db>(arg: &TypeArg<'db>, recur: impl Fn(Type<'db>) -> Type<'db>) -> TypeArg<'db> {
    match arg {
        TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
        TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
        TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
        TypeArg::Star => TypeArg::Star,
    }
}

fn replace<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    project_java: bool,
    recur: impl Fn(Type<'db>) -> Type<'db> + Copy,
) -> Type<'db> {
    let orig_warning = ty.warning_enhancement(db);
    let warning = orig_warning.map(|ew| WarningEnhancement {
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
        TypeKind::Applied { base, args, outer } => {
            let new_base = vlie_def::canonical_in_view(db, view, *base);
            let new_outer = outer.map(recur);
            let args_changed = args
                .iter()
                .any(|a| a.inner().is_some_and(|t| recur(t) != t));
            if new_base == *base && new_outer == *outer && !args_changed {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            let new_args = if args_changed {
                args.iter().map(|a| map_arg(a, recur)).collect()
            } else {
                args.clone()
            };
            TypeKind::Applied {
                base: new_base,
                args: new_args,
                outer: new_outer,
            }
        }
        TypeKind::Array(e) => {
            let new_e = recur(*e);
            if new_e == *e {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            TypeKind::Array(new_e)
        }
        TypeKind::Intersection(parts) => {
            if !parts.iter().any(|&p| recur(p) != p) {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            TypeKind::Intersection(parts.iter().map(|&p| recur(p)).collect())
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let new_receiver = receiver.map(recur);
            let new_ret = recur(*ret);
            let params_changed = params.iter().any(|&p| recur(p) != p);
            if new_receiver == *receiver && new_ret == *ret && !params_changed {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            let new_params = if params_changed {
                params.iter().map(|&p| recur(p)).collect()
            } else {
                params.clone()
            };
            TypeKind::Function {
                receiver: new_receiver,
                params: new_params,
                ret: new_ret,
                suspend: *suspend,
            }
        }
        TypeKind::Flexible { lower, upper } => {
            let new_lower = recur(*lower);
            let new_upper = recur(*upper);
            if new_lower == *lower && new_upper == *upper {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            TypeKind::Flexible {
                lower: new_lower,
                upper: new_upper,
            }
        }
        TypeKind::TypeParam { owner, index } => {
            let new_owner = if is_class_origin(owner.origin_ref(db)) {
                vlie_def::canonical_in_view(db, view, *owner)
            } else {
                *owner
            };
            if new_owner == *owner {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            TypeKind::TypeParam {
                owner: new_owner,
                index: *index,
            }
        }
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site,
            siblings,
        } => {
            let new_owner = if is_class_origin(owner.origin_ref(db)) {
                vlie_def::canonical_in_view(db, view, *owner)
            } else {
                *owner
            };
            let new_upper = recur(*upper);
            let new_lower = lower.map(recur);
            let siblings_changed = siblings
                .iter()
                .any(|s| recur(s.upper) != s.upper || s.lower.map(recur) != s.lower);
            if new_owner == *owner
                && new_upper == *upper
                && new_lower == *lower
                && !siblings_changed
            {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            let new_siblings = if siblings_changed {
                siblings
                    .iter()
                    .map(|s| CaptureBounds {
                        index: s.index,
                        upper: recur(s.upper),
                        lower: s.lower.map(recur),
                    })
                    .collect()
            } else {
                siblings.clone()
            };
            TypeKind::Captured {
                owner: new_owner,
                index: *index,
                upper: new_upper,
                lower: new_lower,
                site: *site,
                siblings: new_siblings,
            }
        }
        TypeKind::Alias {
            alias_id,
            expansion,
        } => {
            let new_alias_id = vlie_def::canonical_in_view(db, view, *alias_id);
            let new_expansion = recur(*expansion);
            if new_alias_id == *alias_id && new_expansion == *expansion {
                return unchanged_with_warning(db, ty, orig_warning, warning);
            }
            TypeKind::Alias {
                alias_id: new_alias_id,
                expansion: new_expansion,
            }
        }
        _ => return unchanged_with_warning(db, ty, orig_warning, warning),
    };
    Type::new_with_warning(db, kind, ty.nullability(db), warning)
}

#[cfg(test)]
mod tests {
    use vlie_def::resolve_type_id_in_view;
    use vlie_salsa::TestDb;
    use vlie_types::{Nullability, PrimitiveType, WarningEnhancementOrigin};

    use super::*;

    #[test]
    fn canonicalize_type_in_view_projects_java_types_and_preserves_warning_enhancement() {
        let (mut db, sf) = TestDb::single_kotlin("class Box");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let box_ty = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let java_int = Type::new_primitive(db, PrimitiveType::Int);
        let java_int_array = Type::new(db, TypeKind::Array(java_int), Nullability::NotNull);

        let kotlin_int = canonicalize_type_in_view(db, view, java_int);
        assert_eq!(
            crate::kotlin_view::primitive_of(db, kotlin_int),
            Some(PrimitiveType::Int)
        );
        assert!(matches!(kotlin_int.kind(db), TypeKind::Applied { .. }));

        // Unchanged base type carrying a Java-typed WarningEnhancement must
        // project the enhancement's type while preserving the base type.
        let enhanced = box_ty.with_warning_enhancement(
            db,
            java_int_array,
            WarningEnhancementOrigin::JavaAnnotation,
        );
        let canonical = canonicalize_type_in_view(db, view, enhanced);
        let ew = canonical
            .warning_enhancement(db)
            .expect("warning enhancement preserved");
        assert_eq!(ew.origin, WarningEnhancementOrigin::JavaAnnotation);
        assert_eq!(
            crate::kotlin_view::array_element(db, view, ew.ty)
                .and_then(|e| crate::kotlin_view::primitive_of(db, e)),
            Some(PrimitiveType::Int)
        );
    }

    #[test]
    fn canonicalize_identities_in_view_survives_deep_nesting_without_projecting_primitives() {
        let (mut db, sf) = TestDb::single_kotlin("class Box");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let java_int = Type::new_primitive(db, PrimitiveType::Int);

        assert_eq!(
            canonicalize_identities_in_view(db, view, java_int),
            java_int
        );

        let mut deep = java_int;
        for _ in 0..200 {
            deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
        }
        let projected = canonicalize_type_in_view(db, view, deep);
        assert!(matches!(projected.kind(db), TypeKind::Flexible { .. }));
        assert!(!projected.has_java_type(db));
    }
}
