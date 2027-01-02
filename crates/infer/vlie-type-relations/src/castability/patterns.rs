// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pattern-match unconditionality, sealed-subtype applicability, and Java
//! nominal finality/interface classification for castability.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::helpers::{as_wildcard, disjoint, judgeable, strip, subtype, upper_bounds};
use super::{Castability, adapt, as_super, castability, is_array_supertype};

/// Whether converting a primitive value of type `from` to `to` is
/// unconditionally exact (JLS 5.5, JEP 507): identity on every primitive type,
/// widening from `byte`/`short`/`char` to any wider numeric type, `int` to
/// `long` or `double`, and `float` to `double`. Lossy widenings (`int` to
/// `float`, `long` to `float` or `double`) are not unconditionally exact.
pub fn is_unconditionally_exact_primitive(from: PrimitiveType, to: PrimitiveType) -> bool {
    use PrimitiveType as P;
    from == to
        || matches!(
            (from, to),
            (P::Byte, P::Short | P::Int | P::Long | P::Float | P::Double)
                | (P::Short, P::Int | P::Long | P::Float | P::Double)
                | (P::Char, P::Int | P::Long | P::Float | P::Double)
                | (P::Int, P::Long | P::Double)
                | (P::Float, P::Double)
        )
}

/// Whether a type pattern of type `pattern` is unconditional for a value of
/// type `matched` (JLS 14.30.3, JEP 507):
///
/// - primitive `matched` to primitive `pattern`: unconditionally exact;
/// - primitive `matched` to reference `pattern`: `boxed(matched)` is a subtype
///   of `pattern`;
/// - reference `matched` to primitive `pattern`: never unconditional (a
///   reference value may be `null`);
/// - reference `matched` to reference `pattern`: `erasure(matched)` is a
///   subtype of `erasure(pattern)`.
///
/// Returns `None` when either type cannot be judged.
pub fn is_unconditional_pattern_match<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    matched: Type<'db>,
    pattern: Type<'db>,
) -> Option<bool> {
    let (matched, pattern) = (strip(db, matched), strip(db, pattern));
    match (matched.kind(db), pattern.kind(db)) {
        (TypeKind::Primitive(p), TypeKind::Primitive(q)) => {
            Some(is_unconditionally_exact_primitive(*p, *q))
        }
        (TypeKind::Primitive(p), _) => {
            if matches!(pattern.kind(db), TypeKind::Never) || !judgeable(db, pattern) {
                return None;
            }
            let boxed = crate::subtype_checker::primitives::boxed_type(*p, db, view);
            if !judgeable(db, boxed) {
                return None;
            }
            Some(subtype(db, view, boxed, pattern))
        }
        (
            TypeKind::Applied { .. }
            | TypeKind::Array(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::Captured { .. }
            | TypeKind::Intersection(_)
            | TypeKind::Never,
            TypeKind::Primitive(_),
        ) => Some(false),
        (
            TypeKind::Intersection(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::Captured { .. }
            | TypeKind::Flexible { .. },
            _,
        ) => {
            let leaves = vlie_type_hierarchy::expand_java_upper_bounds(db, view, matched)?;
            let mut saw_unknown = false;
            for leaf in leaves {
                match is_unconditional_pattern_match(db, view, leaf, pattern) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => saw_unknown = true,
                }
            }
            (!saw_unknown).then_some(false)
        }
        (TypeKind::Applied { base: s, .. }, TypeKind::Applied { base: p, .. }) => {
            if !vlie_type_hierarchy::nominal_type_is_readable(db, view, *s)
                || !vlie_type_hierarchy::nominal_type_is_readable(db, view, *p)
            {
                return None;
            }
            let erased = |c: TypeId<'db>| {
                vlie_type_hierarchy::supertypes::erased_class_type(
                    db,
                    view,
                    c,
                    Nullability::NotNull,
                )
            };
            Some(s == p || subtype(db, view, erased(*s), erased(*p)))
        }
        (TypeKind::Array(_), TypeKind::Applied { base: p, .. }) if is_array_supertype(db, *p) => {
            Some(true)
        }
        _ => None,
    }
}

/// Whether a subtype can have a value of the selector type (JLS 14.11.1.1,
/// 18.5.5). Test the subtype with its declared type parameters against the
/// selector (including companion intersection bounds) and compare constraints
/// on repeated parameters. `None` for incomplete types.
pub fn pattern_subtype_applicable<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    selector: Type<'db>,
    subtype: TypeId<'db>,
) -> Option<bool> {
    if selector.has_error(db)
        || !vlie_type_hierarchy::supertypes::supertypes_resolved(db, view, subtype)
    {
        return None;
    }
    match selector.kind(db) {
        TypeKind::Applied { args, .. } if args.is_empty() => return Some(true),
        TypeKind::Applied { .. }
        | TypeKind::Intersection(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::Captured { .. } => {}
        _ => return None,
    }
    let count = u16::try_from(vlie_hir_queries::class_type_params(db, view, subtype).len()).ok()?;
    let candidate = Type::new(
        db,
        TypeKind::Applied {
            base: subtype,
            args: (0..count)
                .map(|index| {
                    TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: subtype,
                            index,
                        },
                        Nullability::NotNull,
                    ))
                })
                .collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    match castability(db, view, selector, candidate) {
        Castability::Never => return Some(false),
        Castability::Unknown => return None,
        Castability::Checked | Castability::Unchecked => {}
    }
    if count == 0 {
        return Some(true);
    }
    // Each occurrence of a subtype parameter in its inherited selector
    // components constrains the same argument. Pairwise disjoint constraints
    // exclude the subtype even when each occurrence casts on its own.
    let mut constraints = vec![Vec::new(); usize::from(count)];
    let mut pending = vec![selector];
    let mut seen = rustc_hash::FxHashSet::default();
    while let Some(cur) = pending.pop() {
        if !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::TypeParam { .. } | TypeKind::Captured { .. } => {
                if let Some(uppers) = upper_bounds(db, view, cur) {
                    pending.extend(uppers);
                }
            }
            TypeKind::Applied {
                base: selector_base,
                args,
                ..
            } if !args.is_empty() => {
                let Some(inherited) = as_super(db, view, candidate, *selector_base) else {
                    continue;
                };
                let TypeKind::Applied {
                    args: inherited_args,
                    ..
                } = inherited.kind(db)
                else {
                    return None;
                };
                for (pattern, actual) in inherited_args.iter().zip(args.iter()) {
                    if adapt(db, pattern, actual, subtype, &mut |index, arg| {
                        let Some(prior) = constraints.get_mut(usize::from(index)) else {
                            return Some(());
                        };
                        let arg = as_wildcard(db, arg);
                        if prior.iter().any(|other| disjoint(db, view, other, &arg, 0)) {
                            return None;
                        }
                        prior.push(arg);
                        Some(())
                    })
                    .is_none()
                    {
                        return Some(false);
                    }
                }
            }
            _ => {}
        }
    }
    Some(true)
}

pub(super) fn is_interface<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    match class.origin_ref(db) {
        vlie_salsa::DeclOrigin::Anonymous { .. } => false,
        vlie_salsa::DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, class)
            .is_some_and(|item| {
                matches!(
                    item.kind,
                    vlie_item_tree::ClassKind::Interface
                        | vlie_item_tree::ClassKind::AnnotationDecl
                )
            }),
        _ => matches!(
            vlie_declaration_index::type_decl_in(db, view, class).kind(db),
            vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::AnnotationDecl
                | vlie_declaration_types::DeclKind::FunInterface
        ),
    }
}

/// Whether no class can extend `class` with new supertypes: it is declared
/// final, or it is a record or enum (even an enum with constant bodies cannot
/// add new interface implementations on its anonymous constant classes).
pub(super) fn is_final<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    match class.origin_ref(db) {
        vlie_salsa::DeclOrigin::Anonymous { .. } => false,
        vlie_salsa::DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, class)
            .is_some_and(|item| {
                item.modifiers.contains(vlie_item_tree::Modifiers::FINAL)
                    || matches!(
                        item.kind,
                        vlie_item_tree::ClassKind::Record | vlie_item_tree::ClassKind::Enum
                    )
            }),
        _ => {
            let decl = vlie_declaration_index::type_decl_in(db, view, class);
            decl.modifiers(db)
                .contains(vlie_item_tree::Modifiers::FINAL)
                || matches!(
                    decl.kind(db),
                    vlie_declaration_types::DeclKind::Record
                        | vlie_declaration_types::DeclKind::Enum
                )
        }
    }
}
