// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Casting conversion between reference types (JLS 5.5, 5.1.6): whether a
//! value of one type can be cast to another, and whether that cast is
//! checked or unchecked at run time.
//!
//! One relation answers three questions that javac answers with its one
//! `Types.isCastable`: a cast with no casting conversion (J08007), a cast the
//! run time can't check (J09012), and an `instanceof` whose test isn't safe
//! (J09020). A reference cast between two class types related by subclassing
//! fails when the two meet a common class with provably distinct type
//! arguments (JLS 4.5, javac's `disjointTypes`), and is unchecked when the
//! target's arguments aren't implied by the operand's (javac's
//! `giveWarning`). A cast from a type variable reads its bound, and a cast to
//! one is unchecked. Two unrelated classes never cast, and an interface casts
//! to any class that isn't final, or to a final class that implements it.
//!
//! What can't be judged is [`crate::castability::Castability::Unknown`]:
//! a function type, an inference variable or an `Error` anywhere in either
//! type, which the callers read as a checked cast, so a type Vlie doesn't
//! know never makes a cast an error.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use vlie_type_hierarchy::supertypes::SupertypeView;

mod helpers;
mod patterns;

pub use helpers::same;
pub use patterns::{
    is_unconditional_pattern_match, is_unconditionally_exact_primitive, pattern_subtype_applicable,
};

use helpers::{
    all_of, all_params, contains, disjoint_params, is_type_variable, judgeable, strip, subtype,
    unbounded, unchecked_unless_never, upper_bounds,
};
use patterns::{is_final, is_interface};

/// The primitive type whose wrapper class `class` is, or `None`.
pub fn boxed_primitive_of(db: &dyn Db, class: TypeId<'_>) -> Option<PrimitiveType> {
    let fqn = class.fqn_ref(db);
    if fqn.is(WellKnownType::JavaLangBoolean) {
        Some(PrimitiveType::Boolean)
    } else if fqn.is(WellKnownType::JavaLangByte) {
        Some(PrimitiveType::Byte)
    } else if fqn.is(WellKnownType::JavaLangShort) {
        Some(PrimitiveType::Short)
    } else if fqn.is(WellKnownType::JavaLangCharacter) {
        Some(PrimitiveType::Char)
    } else if fqn.is(WellKnownType::JavaLangInteger) {
        Some(PrimitiveType::Int)
    } else if fqn.is(WellKnownType::JavaLangLong) {
        Some(PrimitiveType::Long)
    } else if fqn.is(WellKnownType::JavaLangFloat) {
        Some(PrimitiveType::Float)
    } else if fqn.is(WellKnownType::JavaLangDouble) {
        Some(PrimitiveType::Double)
    } else {
        None
    }
}

/// How a value of one type casts to another (JLS 5.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Castability {
    /// No casting conversion exists: javac's `inconvertible.types`.
    Never,
    /// The cast is checked in full at run time.
    Checked,
    /// The cast is allowed, but the run time can't check the target's type
    /// arguments: javac's `unchecked.cast.to.type` (JLS 5.1.6.2).
    Unchecked,
    /// Vlie can't judge the cast.
    Unknown,
}

/// How a value of type `from` casts to type `to`, in code
/// that reads library classes through `view` (ADR-0620).
pub fn castability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> Castability {
    // JLS 5.5: a void invocation has no value to convert.
    if matches!(from.kind(db), TypeKind::Unit)
        && (matches!(to.kind(db), TypeKind::Primitive(_)) || judgeable(db, to))
    {
        return Castability::Never;
    }
    // Numeric primitives cast to one another, boolean only to itself.
    if let (TypeKind::Primitive(a), TypeKind::Primitive(b)) = (from.kind(db), to.kind(db)) {
        use vlie_type_model::PrimitiveType::Boolean;
        return if (*a == Boolean) == (*b == Boolean) {
            Castability::Checked
        } else {
            Castability::Never
        };
    }
    // JLS 5.5: a primitive type casts to a reference type only by boxing
    // followed by widening reference conversion (`boxed(p) <: to`).
    if let TypeKind::Primitive(p) = from.kind(db) {
        if matches!(to.kind(db), TypeKind::Never) || !judgeable(db, to) {
            return Castability::Unknown;
        }
        let boxed = crate::subtype_checker::primitives::boxed_type(*p, db, view);
        if !judgeable(db, boxed) {
            return Castability::Unknown;
        }
        return if subtype(db, view, boxed, strip(db, to)) {
            Castability::Checked
        } else {
            Castability::Never
        };
    }
    // JLS 5.5: a reference type casts to a primitive type either by unboxing
    // a wrapper class followed by widening primitive conversion, or by
    // casting the reference to the target primitive's wrapper class.
    if let TypeKind::Primitive(p) = to.kind(db) {
        if !judgeable(db, from) {
            return Castability::Unknown;
        }
        return ref_to_primitive_cast(db, view, strip(db, from), *p, 0);
    }
    if !judgeable(db, from) || !judgeable(db, to) {
        return Castability::Unknown;
    }
    cast(db, view, strip(db, from), strip(db, to), 0)
}

fn ref_to_primitive_cast<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: Type<'db>,
    to: PrimitiveType,
    depth: u8,
) -> Castability {
    if depth > MAX_DEPTH {
        return Castability::Unknown;
    }
    match from.kind(db) {
        TypeKind::Never | TypeKind::Array(_) => Castability::Never,
        TypeKind::Intersection(parts) => {
            if parts.is_empty() {
                return Castability::Unknown;
            }
            all_of(
                parts
                    .iter()
                    .map(|part| ref_to_primitive_cast(db, view, *part, to, depth + 1)),
            )
        }
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } => {
            let Some(uppers) = upper_bounds(db, view, from) else {
                return Castability::Unknown;
            };
            all_of(
                uppers
                    .iter()
                    .map(|upper| ref_to_primitive_cast(db, view, *upper, to, depth + 1)),
            )
        }
        TypeKind::Applied { base, .. } => {
            if !vlie_type_hierarchy::nominal_type_is_readable(db, view, *base) {
                return Castability::Unknown;
            }
            if let Some(q) = boxed_primitive_of(db, *base) {
                return if q == to || crate::subtype_checker::primitives::can_widen_primitive(q, to)
                {
                    Castability::Checked
                } else {
                    Castability::Never
                };
            }
            let boxed = crate::subtype_checker::primitives::boxed_type(to, db, view);
            if !judgeable(db, boxed) {
                return Castability::Unknown;
            }
            if subtype(db, view, boxed, from) {
                Castability::Checked
            } else {
                Castability::Never
            }
        }
        _ => Castability::Unknown,
    }
}

/// Nesting deeper than this is no cast a program writes, and stops an
/// F-bounded variable's bound from recursing for ever.
pub(super) const MAX_DEPTH: u8 = 8;

/// Recursion depth cap for structural type-inspection helpers (`strip`,
/// `judgeable`, `same`, `type_variable_owners`, `all_params`, `unbounded`,
/// `adapt`, `erasure`) so cyclic or adversarial types cannot overflow the
/// stack.
pub(super) const MAX_TYPE_DEPTH: u8 = 32;

pub(super) fn cast<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: Type<'db>,
    s: Type<'db>,
    depth: u8,
) -> Castability {
    if depth > MAX_DEPTH {
        return Castability::Unknown;
    }
    if same(db, t, s) {
        return Castability::Checked;
    }
    match (t.kind(db), s.kind(db)) {
        (TypeKind::Never, _) => Castability::Checked,
        (TypeKind::Intersection(parts), _) => {
            if parts.is_empty() {
                return Castability::Unknown;
            }
            all_of(parts.iter().map(|part| cast(db, view, *part, s, depth + 1)))
        }
        (_, TypeKind::Intersection(parts)) => {
            if parts.is_empty() {
                return Castability::Unknown;
            }
            all_of(parts.iter().map(|part| cast(db, view, t, *part, depth + 1)))
        }
        // A variable whose bound is an intersection casts as each of the
        // intersection's types does, javac's `visitCompoundType`.
        (TypeKind::TypeParam { .. } | TypeKind::Captured { .. }, _) => {
            let Some(uppers) = upper_bounds(db, view, t) else {
                return Castability::Unknown;
            };
            let from_bounds = all_of(
                uppers
                    .iter()
                    .map(|upper| cast(db, view, *upper, s, depth + 1)),
            );
            if is_type_variable(db, s) {
                if subtype(db, view, t, s) {
                    return Castability::Checked;
                }
                return unchecked_unless_never(from_bounds);
            }
            from_bounds
        }
        (TypeKind::Applied { .. } | TypeKind::Array(_), TypeKind::TypeParam { .. })
        | (TypeKind::Applied { .. } | TypeKind::Array(_), TypeKind::Captured { .. }) => {
            let Some(uppers) = upper_bounds(db, view, s) else {
                return Castability::Unknown;
            };
            unchecked_unless_never(all_of(
                uppers
                    .iter()
                    .map(|upper| cast(db, view, t, *upper, depth + 1)),
            ))
        }
        (TypeKind::Applied { .. }, TypeKind::Applied { .. }) => class_cast(db, view, t, s, depth),
        (TypeKind::Array(te), TypeKind::Array(se)) => match (te.kind(db), se.kind(db)) {
            (TypeKind::Primitive(a), TypeKind::Primitive(b)) => {
                if a == b {
                    Castability::Checked
                } else {
                    Castability::Never
                }
            }
            (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => Castability::Never,
            _ => cast(db, view, *te, *se, depth + 1),
        },
        // A downcast from an array's supertype to an array type (JLS
        // 4.10.3): the run time checks the array's class, so the cast is
        // unchecked when the element type isn't reifiable, `(E[]) Array.
        // newInstance(type, 0)` among them (javac's `visitClassType`).
        // Any other class or interface has no casting conversion to an array.
        (TypeKind::Applied { base, .. }, TypeKind::Array(_)) => {
            if is_array_supertype(db, *base) {
                if s.is_reifiable(db) {
                    Castability::Checked
                } else {
                    Castability::Unchecked
                }
            } else {
                Castability::Never
            }
        }
        // An array type casts only to `Object`, `Cloneable`, or
        // `java.io.Serializable` among class/interface types (JLS 4.10.3, 5.5).
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) => {
            if is_array_supertype(db, *base) {
                Castability::Checked
            } else {
                Castability::Never
            }
        }
        _ => Castability::Unknown,
    }
}

/// Whether `class` is a supertype of every array type: `Object`,
/// `Cloneable` or `java.io.Serializable` (JLS 4.10.3).
pub fn is_array_supertype<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    let fqn = class.fqn_ref(db);
    fqn.is(WellKnownType::JavaLangObject)
        || fqn.is(WellKnownType::JavaLangCloneable)
        || fqn.is(WellKnownType::JavaIoSerializable)
}

/// A cast between two class types (javac's `isCastable` on a class type).
fn class_cast<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: Type<'db>,
    s: Type<'db>,
    depth: u8,
) -> Castability {
    let (TypeKind::Applied { base: tb, .. }, TypeKind::Applied { base: sb, .. }) =
        (t.kind(db), s.kind(db))
    else {
        return Castability::Unknown;
    };
    let (tb, sb) = (*tb, *sb);
    if !vlie_type_hierarchy::nominal_type_is_readable(db, view, tb)
        || !vlie_type_hierarchy::nominal_type_is_readable(db, view, sb)
    {
        return Castability::Unknown;
    }
    let erased = |c: TypeId<'db>| {
        vlie_type_hierarchy::supertypes::erased_class_type(db, view, c, Nullability::NotNull)
    };
    let upcast = tb == sb || subtype(db, view, erased(tb), erased(sb));
    let downcast = !upcast && subtype(db, view, erased(sb), erased(tb));
    if upcast || downcast {
        if vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, s) {
            return Castability::Checked;
        }
        if vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, t) {
            return if unbounded(db, view, s) {
                Castability::Checked
            } else {
                Castability::Unchecked
            };
        }
        // `a`'s class is the subclass; the two meet at `b`'s class.
        let (a, b) = if upcast { (t, s) } else { (s, t) };
        let TypeKind::Applied { base: bb, .. } = b.kind(db) else {
            return Castability::Unknown;
        };
        let Some(a_as_b) = as_super(db, view, a, *bb) else {
            return Castability::Unknown;
        };
        if disjoint_params(db, view, &all_params(db, a_as_b), &all_params(db, b), depth) {
            return Castability::Never;
        }
        return if give_warning(db, view, t, s) {
            Castability::Unchecked
        } else {
            Castability::Checked
        };
    }
    let (t_interface, s_interface) = (is_interface(db, view, tb), is_interface(db, view, sb));
    if !t_interface && !s_interface {
        return Castability::Never;
    }
    // A side cast between an interface and a class or another interface. The
    // run time checks the target's class, so a reifiable target is checked;
    // otherwise the cast is unchecked when the arguments the two types imply
    // at what they share don't settle the target's (javac's `sideCast` and
    // `sideCastFinal`). `reverse` says the target is the class side.
    let reverse = !s_interface;
    let (from, interface) = if reverse { (s, t) } else { (t, s) };
    let unchecked = |warn: bool| {
        if warn && !(unbounded(db, view, s) || s.is_reifiable(db)) {
            Castability::Unchecked
        } else {
            Castability::Checked
        }
    };
    let give = |t1: Type<'db>, t2: Type<'db>| {
        if reverse {
            give_warning(db, view, t2, t1)
        } else {
            give_warning(db, view, t1, t2)
        }
    };
    if let TypeKind::Applied { base: cb, .. } = from.kind(db)
        && !is_interface(db, view, *cb)
        && is_final(db, view, *cb)
    {
        // A final class casts only to an interface it implements, with
        // arguments its own don't contradict (`sideCastFinal`).
        let TypeKind::Applied { base: ib, .. } = interface.kind(db) else {
            return Castability::Unknown;
        };
        let Some(class_as_interface) = as_super(db, view, from, *ib) else {
            return Castability::Never;
        };
        if disjoint_params(
            db,
            view,
            &all_params(db, class_as_interface),
            &all_params(db, interface),
            depth,
        ) {
            return Castability::Never;
        }
        return unchecked(give(class_as_interface, interface));
    }
    // Two non-final types meet at the interfaces of the interface side that
    // the other side's class implements (`sideCast`, `superClosure`).
    let TypeKind::Applied { base: fb, .. } = from.kind(db) else {
        return Castability::Unknown;
    };
    let common = super_closure(db, view, interface, erased(*fb), 0);
    let mut warn = common.is_empty();
    for shared in common {
        let TypeKind::Applied { base: sb, .. } = shared.kind(db) else {
            return Castability::Unknown;
        };
        let Some(from_as_shared) = as_super(db, view, from, *sb) else {
            return Castability::Unknown;
        };
        if disjoint_params(
            db,
            view,
            &all_params(db, from_as_shared),
            &all_params(db, shared),
            depth,
        ) {
            return Castability::Never;
        }
        warn = warn || give(from_as_shared, shared);
    }
    unchecked(warn)
}

/// The superinterfaces of the interface type `ty`, at any depth, that the
/// class `class` (an erased class type) implements, each the nearest one on
/// its path, parameterized as `ty` sees them (javac's `superClosure`).
fn super_closure<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    class: Type<'db>,
    depth: u8,
) -> Vec<Type<'db>> {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return Vec::new();
    };
    let mut out: Vec<Type<'db>> = Vec::new();
    for interface in vlie_type_hierarchy::supertypes::direct_supertypes(db, view, *base) {
        if !is_interface(db, view, interface) {
            continue;
        }
        let Some(seen) = as_super(db, view, ty, interface) else {
            continue;
        };
        let erased = vlie_type_hierarchy::supertypes::erased_class_type(
            db,
            view,
            interface,
            Nullability::NotNull,
        );
        let found = if subtype(db, view, class, erased) {
            vec![seen]
        } else if depth < MAX_DEPTH {
            super_closure(db, view, seen, class, depth + 1)
        } else {
            Vec::new()
        };
        for f in found {
            if !out.iter().any(|o| same(db, *o, f)) {
                out.push(f);
            }
        }
    }
    out
}

/// Whether casting `from` to `to` leaves `to`'s type arguments unchecked
/// (javac's `giveWarning`): `to` is parameterized with an argument other
/// than `?`, `from` is no subtype of it, and the parameterization of `to`'s
/// class that `from`'s arguments imply isn't contained in `to`.
fn give_warning<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    if unbounded(db, view, to) || all_params(db, to).is_empty() || subtype(db, view, from, to) {
        return false;
    }
    let TypeKind::Applied { base: to_base, .. } = to.kind(db) else {
        return false;
    };
    let Some(sub) = as_sub(db, view, from, *to_base) else {
        return true;
    };
    let (to_params, sub_params) = (all_params(db, to), all_params(db, sub));
    to_params.len() != sub_params.len()
        || to_params
            .iter()
            .zip(&sub_params)
            .any(|(t, s)| !contains(db, view, t, s))
}

/// The parameterization of `class`, a subclass of `from`'s class, whose
/// supertype at `from`'s class has `from`'s arguments: a type parameter of
/// `class` that reaches no argument of `from` is a `?` (javac's `asSub`).
/// `None` when `from`'s class isn't reached with arguments.
pub fn as_sub<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: Type<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied {
        base: from_base,
        args: from_args,
        ..
    } = from.kind(db)
    else {
        return None;
    };
    if *from_base == class {
        return Some(from);
    }
    let count = u16::try_from(vlie_hir_queries::class_type_params(db, view, class).len()).ok()?;
    let own: Vec<TypeArg<'db>> = (0..count)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index,
                },
                Nullability::NotNull,
            ))
        })
        .collect();
    let SupertypeView::Args(seen) =
        vlie_type_hierarchy::supertypes::supertype_view(db, view, class, &own, *from_base)?
    else {
        return None;
    };
    if seen.len() != from_args.len() {
        return None;
    }
    let mut solved: Vec<Option<TypeArg<'db>>> = vec![None; usize::from(count)];
    for (v, actual) in seen.iter().zip(from_args.iter()) {
        adapt(db, v, actual, class, &mut |index, arg| {
            bind_argument(db, &mut solved, index, arg)
        })?;
    }
    let solved = unsolved_as_param_or_wildcard(db, &[from], class, solved);
    // An inner class's supertype can name its enclosing class's type
    // variables, which `from` decides too, as javac's `asSub` reads every
    // parameter a class has: `UnicastProcessor<T>.UnicastQueueSubscription
    // extends BasicIntQueueSubscription<T>` seen from a
    // `BasicIntQueueSubscription<Integer>` is
    // `UnicastProcessor<Integer>.UnicastQueueSubscription`.
    let outer = inner_class_enclosing(db, view, class).and_then(|enclosing| {
        let count = vlie_hir_queries::class_type_params(db, view, enclosing).len();
        if count == 0 {
            return None;
        }
        let mut solved: Vec<Option<TypeArg<'db>>> = vec![None; count];
        for (v, actual) in seen.iter().zip(from_args.iter()) {
            adapt(db, v, actual, enclosing, &mut |index, arg| {
                bind_argument(db, &mut solved, index, arg)
            })?;
        }
        Some(Type::new(
            db,
            TypeKind::Applied {
                base: enclosing,
                args: unsolved_as_param_or_wildcard(db, &[from], enclosing, solved)
                    .into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        ))
    });
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: solved.into_boxed_slice(),
            outer,
        },
        Nullability::NotNull,
    ))
}

/// The parameterization of `class` implied jointly by every applicable
/// supertype bound in `bounds` (for example, `Left<S> & Right<S2>` or a
/// bounded type variable whose upper bounds constrain distinct type
/// parameters of `class`). Each parameter unconstrained by `bounds` becomes
/// the rigid parameter itself when any bound already names it, else `?`.
///
/// Returns `None` when `bounds` supplies no applicable constraint, supplies
/// contradictory arguments for the same type parameter, or contains a raw
/// occurrence of `class` without a parameterized occurrence of `class`.
pub fn as_sub_from_bounds<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    bounds: &[Type<'db>],
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let count = u16::try_from(vlie_hir_queries::class_type_params(db, view, class).len()).ok()?;
    let own: Vec<TypeArg<'db>> = (0..count)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index,
                },
                Nullability::NotNull,
            ))
        })
        .collect();
    let canonical_class = vlie_declaration_index::canonical_in_view(db, view, class);
    let mut solved: Vec<Option<TypeArg<'db>>> = vec![None; usize::from(count)];
    let mut outer_solved = inner_class_enclosing(db, view, class).and_then(|enclosing| {
        let enclosing_count = vlie_hir_queries::class_type_params(db, view, enclosing).len();
        (enclosing_count > 0).then(|| (enclosing, vec![None; enclosing_count]))
    });
    let mut matched_any = false;
    let mut saw_direct = false;
    let mut saw_raw_target = false;

    for &bound in bounds {
        let TypeKind::Applied {
            base: from_base,
            args: from_args,
            outer: from_outer,
        } = bound.kind(db)
        else {
            continue;
        };
        let canonical_from = vlie_declaration_index::canonical_in_view(db, view, *from_base);
        let from_is_generic = !vlie_hir_queries::class_type_params(db, view, *from_base).is_empty();
        // A genuinely raw generic bound supplies no type arguments.
        if from_args.is_empty() && from_is_generic {
            if canonical_from == canonical_class {
                saw_raw_target = true;
            }
            continue;
        }
        if canonical_from == canonical_class {
            if from_args.len() != usize::from(count) {
                return None;
            }
            for (i, actual) in from_args.iter().enumerate() {
                let idx = u16::try_from(i).ok()?;
                merge_bound_argument(db, view, &mut solved, idx, actual)?;
            }
            if let (Some((enclosing, outer_slots)), Some(bound_outer)) =
                (outer_solved.as_mut(), from_outer)
                && let TypeKind::Applied {
                    base: outer_base,
                    args: outer_args,
                    ..
                } = bound_outer.kind(db)
                && vlie_declaration_index::canonical_in_view(db, view, *outer_base)
                    == vlie_declaration_index::canonical_in_view(db, view, *enclosing)
                && outer_args.len() == outer_slots.len()
            {
                for (i, actual) in outer_args.iter().enumerate() {
                    let idx = u16::try_from(i).ok()?;
                    merge_bound_argument(db, view, outer_slots, idx, actual)?;
                }
            }
            saw_direct = true;
            matched_any = true;
            continue;
        }
        if pattern_subtype_applicable(db, view, bound, class) != Some(true) {
            continue;
        }
        let Some(SupertypeView::Args(seen)) =
            vlie_type_hierarchy::supertypes::supertype_view(db, view, class, &own, *from_base)
        else {
            continue;
        };
        if seen.len() != from_args.len() {
            continue;
        }
        let mut bound_solved: Vec<Option<TypeArg<'db>>> = vec![None; usize::from(count)];
        for (v, actual) in seen.iter().zip(from_args.iter()) {
            adapt(db, v, actual, class, &mut |index, arg| {
                bind_argument(db, &mut bound_solved, index, arg)
            })?;
        }
        for (i, maybe_arg) in bound_solved.into_iter().enumerate() {
            if let Some(arg) = maybe_arg {
                let idx = u16::try_from(i).ok()?;
                merge_bound_argument(db, view, &mut solved, idx, &arg)?;
            }
        }
        if let Some((enclosing, outer_slots)) = outer_solved.as_mut() {
            let mut bound_outer: Vec<Option<TypeArg<'db>>> = vec![None; outer_slots.len()];
            for (v, actual) in seen.iter().zip(from_args.iter()) {
                adapt(db, v, actual, *enclosing, &mut |index, arg| {
                    bind_argument(db, &mut bound_outer, index, arg)
                })?;
            }
            for (i, maybe_arg) in bound_outer.into_iter().enumerate() {
                if let Some(arg) = maybe_arg {
                    let idx = u16::try_from(i).ok()?;
                    merge_bound_argument(db, view, outer_slots, idx, &arg)?;
                }
            }
        }
        matched_any = true;
    }

    if !matched_any || (saw_raw_target && !saw_direct) {
        return None;
    }
    let solved = unsolved_as_param_or_wildcard(db, bounds, class, solved);
    let outer = outer_solved.map(|(enclosing, outer_slots)| {
        Type::new(
            db,
            TypeKind::Applied {
                base: enclosing,
                args: unsolved_as_param_or_wildcard(db, bounds, enclosing, outer_slots)
                    .into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        )
    });
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: solved.into_boxed_slice(),
            outer,
        },
        Nullability::NotNull,
    ))
}

/// `owner`'s type arguments from `solved`, each one the adaptation left
/// unsolved taken as javac's `Types.asSub` takes it: the rigid parameter
/// itself when any bound in `bounds` already names it (`!t.contains(l.head)`),
/// else `?`.
fn unsolved_as_param_or_wildcard<'db>(
    db: &'db dyn Db,
    bounds: &[Type<'db>],
    owner: TypeId<'db>,
    solved: Vec<Option<TypeArg<'db>>>,
) -> Vec<TypeArg<'db>> {
    solved
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            s.unwrap_or_else(|| {
                let named = u16::try_from(i).ok().filter(|&index| {
                    bounds
                        .iter()
                        .any(|bound| bound.mentions_type_param(db, owner, index))
                });
                match named {
                    Some(index) => TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::TypeParam { owner, index },
                        Nullability::NotNull,
                    )),
                    None => TypeArg::Star,
                }
            })
        })
        .collect()
}

/// The class enclosing `class` when `class` is an inner class, a member class
/// with no `static` modifier, whose instances have an enclosing instance.
fn inner_class_enclosing<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let decl = vlie_declaration_index::type_decl_in(db, view, class);
    (decl.kind(db).is_class_like()
        && !decl
            .modifiers(db)
            .contains(vlie_item_tree::Modifiers::STATIC))
    .then(|| vlie_declaration_index::enclosing_class_type_id_in(db, view, class))
    .flatten()
}

/// Visit each type parameter of `class` that `pattern` mentions with the
/// part of `actual` at its place, at any depth (javac's `Types.adapt`). The
/// binder either solves the argument or tests it against its other
/// constraints, returning `None` for an incompatible argument.
pub(super) fn adapt<'db>(
    db: &'db dyn Db,
    pattern: &TypeArg<'db>,
    actual: &TypeArg<'db>,
    class: TypeId<'db>,
    bind: &mut impl FnMut(u16, &TypeArg<'db>) -> Option<()>,
) -> Option<()> {
    adapt_depth(db, pattern, actual, class, bind, 0)
}

fn adapt_depth<'db>(
    db: &'db dyn Db,
    pattern: &TypeArg<'db>,
    actual: &TypeArg<'db>,
    class: TypeId<'db>,
    bind: &mut impl FnMut(u16, &TypeArg<'db>) -> Option<()>,
    depth: u8,
) -> Option<()> {
    if depth >= MAX_TYPE_DEPTH {
        return Some(());
    }
    let (p, a) = match (pattern, actual) {
        (TypeArg::Invariant(p), _) => {
            if let TypeKind::TypeParam { owner, index } = p.kind(db)
                && *owner == class
            {
                return bind(*index, actual);
            }
            let TypeArg::Invariant(a) = actual else {
                return Some(());
            };
            (*p, *a)
        }
        (TypeArg::Covariant(p), TypeArg::Covariant(a))
        | (TypeArg::Contravariant(p), TypeArg::Contravariant(a)) => (*p, *a),
        _ => return Some(()),
    };
    match (p.kind(db), a.kind(db)) {
        (
            TypeKind::Applied {
                base: pb,
                args: pargs,
                ..
            },
            TypeKind::Applied {
                base: ab,
                args: aargs,
                ..
            },
        ) if pb == ab && pargs.len() == aargs.len() => {
            for (pa, aa) in pargs.iter().zip(aargs.iter()) {
                adapt_depth(db, pa, aa, class, bind, depth + 1)?;
            }
            Some(())
        }
        (TypeKind::Array(pe), TypeKind::Array(ae)) => adapt_depth(
            db,
            &TypeArg::Invariant(*pe),
            &TypeArg::Invariant(*ae),
            class,
            bind,
            depth + 1,
        ),
        _ => Some(()),
    }
}

/// Solve a type parameter's exact argument, rejecting conflicting bindings.
fn bind_argument<'db>(
    db: &'db dyn Db,
    solved: &mut [Option<TypeArg<'db>>],
    index: u16,
    actual: &TypeArg<'db>,
) -> Option<()> {
    let Some(slot) = solved.get_mut(usize::from(index)) else {
        return Some(());
    };
    match slot {
        Some(bound) if !same_arg(db, bound, actual) => None,
        _ => {
            // Store the argument for the lifetime of the adaptation.
            *slot = Some(actual.clone());
            Some(())
        }
    }
}

/// Merge a solved type parameter argument across distinct upper bounds:
/// identical or narrower arguments refine the slot; mutually incomparable
/// arguments conflict and return `None`.
fn merge_bound_argument<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    solved: &mut [Option<TypeArg<'db>>],
    index: u16,
    actual: &TypeArg<'db>,
) -> Option<()> {
    let Some(slot) = solved.get_mut(usize::from(index)) else {
        return Some(());
    };
    match slot {
        None => {
            *slot = Some(actual.clone());
            Some(())
        }
        Some(bound) if same_arg(db, bound, actual) => Some(()),
        Some(bound) if contains(db, view, bound, actual) => {
            *slot = Some(actual.clone());
            Some(())
        }
        Some(bound) if contains(db, view, actual, bound) => Some(()),
        Some(_) => None,
    }
}

/// Whether two type arguments are the same, by variance and by type.
fn same_arg<'db>(db: &'db dyn Db, a: &TypeArg<'db>, b: &TypeArg<'db>) -> bool {
    match (a, b) {
        (TypeArg::Star, TypeArg::Star) => true,
        (TypeArg::Invariant(x), TypeArg::Invariant(y))
        | (TypeArg::Covariant(x), TypeArg::Covariant(y))
        | (TypeArg::Contravariant(x), TypeArg::Contravariant(y)) => same(db, *x, *y),
        _ => false,
    }
}

/// The supertype of the class type `ty` at the class `target`, `ty` itself
/// when it is of that class (javac's `asSuper`).
pub(super) fn as_super<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    target: TypeId<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return None;
    };
    if *base == target {
        return Some(ty);
    }
    let args = match vlie_type_hierarchy::supertypes::supertype_view(db, view, *base, args, target)?
    {
        SupertypeView::Args(args) => args,
        SupertypeView::Raw => Box::new([]),
    };
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: target,
            args,
            outer: None,
        },
        Nullability::NotNull,
    ))
}
