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
//! a function type, an intersection, an inference variable or an
//! `Error` anywhere in either type, which the callers read as a checked
//! cast, so a type Vlie doesn't know never makes a cast an error.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::subtype_checker::SubtypeChecker;
use vlie_type_hierarchy::supertypes::SupertypeView;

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
            | TypeKind::Never,
            TypeKind::Primitive(_),
        ) => Some(false),
        (TypeKind::Applied { base: s, .. }, TypeKind::Applied { base: p, .. }) => {
            if vlie_declaration_index::type_decl_in(db, view, *s).kind(db) == vlie_declaration_types::DeclKind::Error
                || vlie_declaration_index::type_decl_in(db, view, *p).kind(db) == vlie_declaration_types::DeclKind::Error
            {
                return None;
            }
            let erased = |c: TypeId<'db>| {
                vlie_type_hierarchy::supertypes::erased_class_type(db, view, c, Nullability::NotNull)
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
/// 18.5.5). Test the subtype with its declared type parameters and compare
/// constraints on repeated parameters. `None` for incomplete types.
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
    let TypeKind::Applied {
        base: selector_base,
        args,
        ..
    } = selector.kind(db)
    else {
        return None;
    };
    if args.is_empty() {
        return Some(true);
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
    // type constrains the same argument. Pairwise disjoint constraints
    // exclude the subtype even when each occurrence casts on its own.
    let inherited = as_super(db, view, candidate, *selector_base)?;
    let TypeKind::Applied {
        args: inherited_args,
        ..
    } = inherited.kind(db)
    else {
        return None;
    };
    let mut constraints = vec![Vec::new(); usize::from(count)];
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
    Some(true)
}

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
            cast(db, view, from, boxed, depth + 1)
        }
        _ => Castability::Unknown,
    }
}

/// Nesting deeper than this is no cast a program writes, and stops an
/// F-bounded variable's bound from recursing for ever.
const MAX_DEPTH: u8 = 8;

/// Recursion depth cap for structural type-inspection helpers (`strip`,
/// `judgeable`, `same`, `type_variable_owners`, `all_params`, `unbounded`,
/// `adapt`, `erasure`) so cyclic or adversarial types cannot overflow the
/// stack.
const MAX_TYPE_DEPTH: u8 = 32;

fn cast<'db>(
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
    let solved = unsolved_as_param_or_wildcard(db, from, class, solved);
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
                args: unsolved_as_param_or_wildcard(db, from, enclosing, solved).into_boxed_slice(),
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

/// `owner`'s type arguments from `solved`, each one the adaptation left
/// unsolved taken as javac's `Types.asSub` takes it: the rigid parameter
/// itself when `from` already names it (`!t.contains(l.head)`), else `?`.
fn unsolved_as_param_or_wildcard<'db>(
    db: &'db dyn Db,
    from: Type<'db>,
    owner: TypeId<'db>,
    solved: Vec<Option<TypeArg<'db>>>,
) -> Vec<TypeArg<'db>> {
    solved
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            s.unwrap_or_else(|| {
                let named = u16::try_from(i)
                    .ok()
                    .filter(|&index| from.mentions_type_param(db, owner, index));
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
    (decl.kind(db).is_class_like() && !decl.modifiers(db).contains(vlie_item_tree::Modifiers::STATIC))
        .then(|| vlie_declaration_index::enclosing_class_type_id_in(db, view, class))
        .flatten()
}

/// Visit each type parameter of `class` that `pattern` mentions with the
/// part of `actual` at its place, at any depth (javac's `Types.adapt`). The
/// binder either solves the argument or tests it against its other
/// constraints, returning `None` for an incompatible argument.
fn adapt<'db>(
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
fn as_super<'db>(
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
    let args = match vlie_type_hierarchy::supertypes::supertype_view(db, view, *base, args, target)? {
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

/// The type arguments of a class type and of each class type enclosing it,
/// outermost first (javac's `allparams`).
fn all_params<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeArg<'db>> {
    all_params_depth(db, ty, 0)
}

fn all_params_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> Vec<TypeArg<'db>> {
    if depth >= MAX_TYPE_DEPTH {
        return Vec::new();
    }
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            let mut params = outer
                .map(|o| all_params_depth(db, o, depth + 1))
                .unwrap_or_default();
            params.extend(args.iter().cloned());
            params
        }
        _ => Vec::new(),
    }
}

/// Whether two argument lists hold a pair of provably distinct arguments,
/// so no type has both parameterizations (JLS 4.5, javac's
/// `disjointTypes`). Lists of different lengths, a raw side among them,
/// decide nothing.
fn disjoint_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: &[TypeArg<'db>],
    b: &[TypeArg<'db>],
    depth: u8,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .any(|(x, y)| disjoint(db, view, &as_wildcard(db, x), &as_wildcard(db, y), depth))
}

/// A capture in a type-argument position as the wildcard it stands for, as
/// javac's `isCastable` rewrites one before comparing arguments
/// (`Types.rewriteQuantifiers`): `? super L` for a capture with the lower
/// bound `L`, `?` for one bounded by `Object`, and `? extends U` for its upper
/// bound `U` otherwise. A bound that is itself a capture reads as that
/// capture's own bound on the same side, as javac's rewriter visits it.
fn as_wildcard<'db>(db: &'db dyn Db, arg: &TypeArg<'db>) -> TypeArg<'db> {
    as_wildcard_within(db, arg, 0, &mut Vec::new())
}

/// [`as_wildcard`] of an argument in the bounds of the captures `within`,
/// `depth` levels down. An argument that leads back to one of them reads as
/// `?`.
fn as_wildcard_within<'db>(
    db: &'db dyn Db,
    arg: &TypeArg<'db>,
    depth: u8,
    within: &mut Vec<Type<'db>>,
) -> TypeArg<'db> {
    let TypeArg::Invariant(t) = arg else {
        return arg.clone();
    };
    let TypeKind::Captured { lower, .. } = t.kind(db) else {
        return arg.clone();
    };
    if within.contains(t) {
        return TypeArg::Star;
    }
    if let Some(lower) = lower {
        let outside = within.len();
        within.push(*t);
        let mut lower = *lower;
        while let TypeKind::Captured { lower: deeper, .. } = lower.kind(db) {
            if within.contains(&lower) {
                within.truncate(outside);
                return TypeArg::Star;
            }
            within.push(lower);
            match deeper {
                Some(deeper) => lower = *deeper,
                None => {
                    within.truncate(outside);
                    return TypeArg::Star;
                }
            }
        }
        let wildcard = if within.contains(&lower) {
            TypeArg::Star
        } else {
            TypeArg::Contravariant(rewrite_captures(db, lower, depth + 1, within))
        };
        within.truncate(outside);
        return wildcard;
    }
    let outside = within.len();
    let mut upper = *t;
    while let Some(deeper) = upper.captured_upper(db)
        && !within.contains(&upper)
    {
        within.push(upper);
        upper = deeper;
    }
    let wildcard = if upper.is_bare(db, WellKnownType::JavaLangObject) || within.contains(&upper) {
        TypeArg::Star
    } else {
        TypeArg::Covariant(rewrite_captures(db, upper, depth + 1, within))
    };
    within.truncate(outside);
    wildcard
}

/// `t` with each capture in a type-argument position, at any depth, read as
/// the wildcard it stands for, as javac's rewriter visits a bound's own
/// arguments: the capture of `AbstractProject<?, ?>`'s `R extends
/// AbstractBuild<P, R>` is bounded by `AbstractBuild<CAP of P, ?>`, which
/// reads as `AbstractBuild<? extends AbstractProject<?, ?>, ?>`, so a
/// `MatrixBuild` is no provably distinct argument. `t` is in the bounds of
/// the captures `within`.
fn rewrite_captures<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    depth: u8,
    within: &mut Vec<Type<'db>>,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = t.kind(db) else {
        return t;
    };
    if depth > MAX_DEPTH {
        return t;
    }
    let args: Box<[TypeArg<'db>]> = args
        .iter()
        .map(|a| match a {
            TypeArg::Invariant(x) if matches!(x.kind(db), TypeKind::Captured { .. }) => {
                if depth >= MAX_DEPTH {
                    TypeArg::Star
                } else {
                    as_wildcard_within(db, a, depth + 1, within)
                }
            }
            TypeArg::Invariant(x) => {
                TypeArg::Invariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Covariant(x) => {
                TypeArg::Covariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Contravariant(x) => {
                TypeArg::Contravariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Star => TypeArg::Star,
        })
        .collect();
    let outer = outer.map(|o| rewrite_captures(db, o, depth + 1, within));
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args,
            outer,
        },
        t.nullability(db),
    )
}

/// Whether no type is contained in both arguments (javac's `disjointType`).
fn disjoint<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: &TypeArg<'db>,
    b: &TypeArg<'db>,
    depth: u8,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant, Star};
    match (a, b) {
        (Star, _) | (_, Star) => false,
        (Invariant(x), Invariant(y)) => {
            not_soft_subtype(db, view, *x, *y, depth) || not_soft_subtype(db, view, *y, *x, depth)
        }
        (Covariant(upper), Invariant(x)) | (Invariant(x), Covariant(upper)) => {
            not_soft_subtype(db, view, *x, *upper, depth)
        }
        (Contravariant(lower), Invariant(x)) | (Invariant(x), Contravariant(lower)) => {
            not_soft_subtype(db, view, *lower, *x, depth)
        }
        (Covariant(u1), Covariant(u2)) => cast(db, view, *u1, *u2, depth + 1) == Castability::Never,
        (Covariant(upper), Contravariant(lower)) | (Contravariant(lower), Covariant(upper)) => {
            not_soft_subtype(db, view, *lower, *upper, depth)
        }
        (Contravariant(_), Contravariant(_)) => false,
    }
}

/// Whether `t` provably isn't a subtype of `s` where either may stand for
/// some type (javac's `notSoftSubtype`): a type variable `t` stands for any
/// type its bound casts to, and a type variable or captured `s` for its
/// bound.
fn not_soft_subtype<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: Type<'db>,
    s: Type<'db>,
    depth: u8,
) -> bool {
    if same(db, t, s) || depth > MAX_DEPTH {
        return false;
    }
    // javac's `relaxBound`: a type variable reads as the erasure of the first
    // bound up its chain of variable bounds that isn't itself a variable
    // (`skipTypeVars`), so `V1 extends V` relaxes to `Object`, not to `V`.
    let relaxed = |s: Type<'db>| -> Option<Type<'db>> {
        if !is_type_variable(db, s) {
            return Some(s);
        }
        let mut s = s;
        for _ in 0..=MAX_DEPTH {
            if !is_type_variable(db, s) {
                return Some(erasure(db, view, s));
            }
            s = upper_bound(db, view, s)?;
        }
        None
    };
    if is_type_variable(db, t) {
        let (Some(upper), Some(s)) = (upper_bound(db, view, t), relaxed(s)) else {
            return false;
        };
        return cast(db, view, upper, s, depth + 1) == Castability::Never;
    }
    let Some(s) = relaxed(s) else {
        return false;
    };
    !subtype(db, view, t, s)
}

/// Whether the argument `outer` contains the argument `inner` (JLS 4.5.1).
fn contains<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: &TypeArg<'db>,
    inner: &TypeArg<'db>,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant};
    if outer.is_unbounded_wildcard(db) {
        return true;
    }
    match (outer, inner) {
        (Invariant(o), Invariant(i)) => same(db, *o, *i),
        (Covariant(o), Invariant(i) | Covariant(i)) => subtype(db, view, *i, *o),
        (Contravariant(o), Invariant(i) | Contravariant(i)) => subtype(db, view, *o, *i),
        _ => false,
    }
}

/// The upper bounds of a type variable or a captured variable (JLS 4.4,
/// 5.1.10): its declared bounds, each type of an intersection apart, or
/// `Object` when it declares none. `None` for a bound that can't be read.
fn upper_bounds<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let declared: Vec<Type<'db>> = match ty.kind(db) {
        TypeKind::TypeParam { owner, index } => {
            let bounds = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                db, view, *owner, *index,
            )?;
            if bounds.is_empty() {
                return Some(vec![vlie_type_hierarchy::supertypes::object_type(db, view)]);
            }
            bounds.to_vec()
        }
        TypeKind::Captured { .. } => vec![ty.captured_upper(db)?],
        _ => return None,
    };
    declared
        .into_iter()
        .flat_map(|d| match d.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![d],
        })
        .map(|d| judgeable(db, d).then(|| strip(db, d)))
        .collect()
}

/// The one upper bound of a type variable or a captured variable; `None`
/// for an intersection, which `not_soft_subtype` doesn't judge.
fn upper_bound<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    match upper_bounds(db, view, ty)?.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// How a cast goes that must go as each of several casts does: never when
/// one never does, unknown when one is unknown, and unchecked when one is.
fn all_of(casts: impl Iterator<Item = Castability>) -> Castability {
    let mut acc = Castability::Checked;
    for cast in casts {
        match cast {
            Castability::Never => return Castability::Never,
            Castability::Unknown => acc = Castability::Unknown,
            Castability::Unchecked if acc == Castability::Checked => acc = Castability::Unchecked,
            Castability::Unchecked | Castability::Checked => {}
        }
    }
    acc
}

/// The erasure of a reference type (JLS 4.6), as `not_soft_subtype` relaxes
/// a type variable's bound.
fn erasure<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Type<'db> {
    erasure_depth(db, view, ty, 0)
}

fn erasure_depth<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: u8,
) -> Type<'db> {
    if depth >= MAX_TYPE_DEPTH {
        return ty;
    }
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            vlie_type_hierarchy::supertypes::erased_class_type(db, view, *base, Nullability::NotNull)
        }
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(erasure_depth(db, view, *elem, depth + 1)),
            Nullability::NotNull,
        ),
        _ => ty,
    }
}

fn unchecked_unless_never(c: Castability) -> Castability {
    match c {
        Castability::Never => Castability::Never,
        Castability::Unknown => Castability::Unknown,
        Castability::Checked | Castability::Unchecked => Castability::Unchecked,
    }
}

fn is_type_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(
        ty.kind(db),
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
    )
}

/// Whether a class type's arguments, and its enclosing types', are all
/// unbounded or absent (javac's `isUnbounded`): each contains the unbounded
/// wildcard of its parameter, so a `? extends B` whose parameter's declared
/// bound is within `B` counts, as `NodeList<? extends Node>` of a
/// `NodeList<N extends Node>` does.
fn unbounded<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    unbounded_depth(db, view, ty, 0)
}

fn unbounded_depth<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: u8,
) -> bool {
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return true;
    };
    outer.is_none_or(|o| unbounded_depth(db, view, o, depth + 1))
        && args.iter().enumerate().all(|(index, arg)| {
            arg.is_unbounded_wildcard(db)
                || matches!(arg, TypeArg::Covariant(bound)
                    if declared_bound_within(db, view, *base, index, *bound))
        })
}

/// Whether the declared bound of `class`'s `index`-th type parameter is a
/// subtype of `bound`, so `? extends bound` contains every argument the
/// parameter admits.
fn declared_bound_within<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    index: usize,
    bound: Type<'db>,
) -> bool {
    let Ok(index) = u16::try_from(index) else {
        return false;
    };
    let Some(declared) =
        vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(db, view, class, index)
    else {
        return false;
    };
    declared
        .iter()
        .flat_map(|d| match d.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![*d],
        })
        .any(|d| judgeable(db, d) && subtype(db, view, d, bound))
}

fn is_interface<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    matches!(
        vlie_declaration_index::type_decl_in(db, view, class).kind(db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::AnnotationDecl
            | vlie_declaration_types::DeclKind::FunInterface
    )
}

/// Whether no class can extend `class`: it is declared final, or it is a
/// record, or an enum none of whose constants has a body.
fn is_final<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    let decl = vlie_declaration_index::type_decl_in(db, view, class);
    decl.modifiers(db).contains(vlie_item_tree::Modifiers::FINAL)
        || decl.kind(db) == vlie_declaration_types::DeclKind::Record
}

/// Subtyping alone (JLS 4.10), with every type variable in either type one
/// unknown type of its own, as it is where the cast is written: `List<T>` is
/// no `List<U>`. A Java type has no nullness (JLS 4.1), and a supertype or a
/// bound read along the way carries the nullness of its declaration, so both
/// sides are stripped of it first: `PrivateBuilder` read from a supertype's
/// arguments is a subtype of the raw `Builder` whatever its declaration says.
fn subtype<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, sub: Type<'db>, sup: Type<'db>) -> bool {
    let (sub, sup) = (strip(db, sub), strip(db, sup));
    if same(db, sub, sup) {
        return true;
    }
    let mut rigid = rustc_hash::FxHashSet::default();
    type_variable_owners(db, sub, &mut rigid);
    type_variable_owners(db, sup, &mut rigid);
    SubtypeChecker::with_distinct_rigid(db, view, rigid)
        .strict()
        .is_subtype(sub, sup)
}

/// The owners of the type variables `ty` names.
fn type_variable_owners<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    out: &mut rustc_hash::FxHashSet<TypeId<'db>>,
) {
    type_variable_owners_depth(db, ty, out, 0);
}

fn type_variable_owners_depth<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    out: &mut rustc_hash::FxHashSet<TypeId<'db>>,
    depth: u8,
) {
    if depth >= MAX_TYPE_DEPTH {
        return;
    }
    match ty.kind(db) {
        TypeKind::TypeParam { owner, .. } => {
            out.insert(*owner);
        }
        TypeKind::Applied { args, outer, .. } => {
            for arg in args.iter() {
                if let TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) =
                    arg
                {
                    type_variable_owners_depth(db, *t, out, depth + 1);
                }
            }
            if let Some(outer) = outer {
                type_variable_owners_depth(db, *outer, out, depth + 1);
            }
        }
        TypeKind::Array(elem) => type_variable_owners_depth(db, *elem, out, depth + 1),
        captured @ TypeKind::Captured { .. } => {
            for bound in captured.capture_bounds() {
                type_variable_owners_depth(db, bound, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// Whether two types are one, compared by the qualified names of their
/// classes and without nullness, which no Java type has, so one class
/// reached through two classpath entries stays one type.
pub fn same<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
    same_depth(db, a, b, 0)
}

fn same_depth<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>, depth: u8) -> bool {
    if a == b {
        return true;
    }
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let same_arg = |x: &TypeArg<'db>, y: &TypeArg<'db>| match (x, y) {
        (TypeArg::Invariant(x), TypeArg::Invariant(y))
        | (TypeArg::Covariant(x), TypeArg::Covariant(y))
        | (TypeArg::Contravariant(x), TypeArg::Contravariant(y)) => {
            same_depth(db, *x, *y, depth + 1)
        }
        (TypeArg::Star, TypeArg::Star) => true,
        _ => false,
    };
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::Applied {
                base: ab,
                args: aa,
                outer: ao,
            },
            TypeKind::Applied {
                base: bb,
                args: ba,
                outer: bo,
            },
        ) => {
            (ab == bb || ab.fqn_ref(db) == bb.fqn_ref(db))
                && aa.len() == ba.len()
                && aa.iter().zip(ba.iter()).all(|(x, y)| same_arg(x, y))
                && match (ao, bo) {
                    (Some(x), Some(y)) => same_depth(db, *x, *y, depth + 1),
                    (None, None) => true,
                    _ => false,
                }
        }
        (TypeKind::Array(x), TypeKind::Array(y)) => same_depth(db, *x, *y, depth + 1),
        (TypeKind::Primitive(x), TypeKind::Primitive(y)) => x == y,
        (
            TypeKind::TypeParam {
                owner: ao,
                index: ai,
            },
            TypeKind::TypeParam {
                owner: bo,
                index: bi,
            },
        ) => ao == bo && ai == bi,
        (TypeKind::Captured { .. }, TypeKind::Captured { .. }) => {
            strip_depth(db, a, depth + 1) == strip_depth(db, b, depth + 1)
        }
        _ => false,
    }
}

/// `ty` with every nullness made `NotNull`.
fn strip<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    strip_depth(db, ty, 0)
}

fn strip_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> Type<'db> {
    if depth >= MAX_TYPE_DEPTH {
        return ty;
    }
    let strip_arg = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) => TypeArg::Invariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Covariant(t) => TypeArg::Covariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Contravariant(t) => TypeArg::Contravariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Star => TypeArg::Star,
    };
    let kind = match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: *base,
            args: args.iter().map(strip_arg).collect(),
            outer: outer.map(|o| strip_depth(db, o, depth + 1)),
        },
        TypeKind::Array(elem) => TypeKind::Array(strip_depth(db, *elem, depth + 1)),
        captured @ TypeKind::Captured { .. } => {
            captured.map_capture_bounds(|bound| strip_depth(db, bound, depth + 1))
        }
        other => other.clone(),
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// Whether the relation can judge `ty`: a class, array, type variable or
/// captured type, the null type or a primitive array element, with no
/// `Error`, inference variable, function type or intersection in it.
fn judgeable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    judgeable_depth(db, ty, 0)
}

fn judgeable_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> bool {
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let arg_ok = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
            judgeable_depth(db, *t, depth + 1)
        }
        TypeArg::Star => true,
    };
    match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            !matches!(base.origin_ref(db), vlie_salsa::DeclOrigin::Error)
                && args.iter().all(arg_ok)
                && outer.is_none_or(|o| judgeable_depth(db, o, depth + 1))
        }
        TypeKind::Array(elem) => {
            matches!(elem.kind(db), TypeKind::Primitive(_)) || judgeable_depth(db, *elem, depth + 1)
        }
        TypeKind::TypeParam { .. } | TypeKind::Never => true,
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .all(|bound| judgeable_depth(db, bound, depth + 1)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb};

    use super::*;

    fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::from(args),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    #[test]
    fn array_class_castability_follows_jls_5_5() {
        let mut db = TestDb::new();
        let (_, java_file) = db.add_java(
            "package java.lang; public class Object {} public interface Cloneable {} \
             public class String {}",
        );
        db.add_java("package java.io; public interface Serializable {}");
        db.add_java("package java.util; public interface List<E> {}");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let lookup = |pkg: &str, name: &str| {
            vlie_declaration_index::workspace_type_index(db)
                .lookup(pkg, name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let object = applied(db, lookup("java.lang", "Object"), &[]);
        let cloneable = applied(db, lookup("java.lang", "Cloneable"), &[]);
        let serializable = applied(db, lookup("java.io", "Serializable"), &[]);
        let string = applied(db, lookup("java.lang", "String"), &[]);
        let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
        let list_of_string = applied(
            db,
            lookup("java.util", "List"),
            &[TypeArg::Invariant(string)],
        );
        let non_reifiable_array =
            Type::new(db, TypeKind::Array(list_of_string), Nullability::NotNull);

        for sup in [object, cloneable, serializable] {
            assert_eq!(
                castability(db, view, string_array, sup),
                Castability::Checked
            );
            assert_eq!(
                castability(db, view, sup, string_array),
                Castability::Checked
            );
            assert_eq!(
                castability(db, view, sup, non_reifiable_array),
                Castability::Unchecked
            );
        }
        assert_eq!(
            castability(db, view, string_array, string),
            Castability::Never
        );
        assert_eq!(
            castability(db, view, string, string_array),
            Castability::Never
        );
    }

    #[test]
    fn unconditional_pattern_match_handles_primitives_errors_and_arrays() {
        let mut db = TestDb::new();
        let (_, java_file) =
            db.add_java("package java.lang; public class Object {} public class String {}");
        db.add_java("class Animal {} class Dog extends Animal {}");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let lookup = |pkg: &str, name: &str| {
            vlie_declaration_index::workspace_type_index(db)
                .lookup(pkg, name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let long_ty = Type::new_primitive(db, PrimitiveType::Long);
        let float_ty = Type::new_primitive(db, PrimitiveType::Float);
        let object = applied(db, lookup("java.lang", "Object"), &[]);
        let string = applied(db, lookup("java.lang", "String"), &[]);
        let animal = applied(db, lookup("", "Animal"), &[]);
        let dog = applied(db, lookup("", "Dog"), &[]);
        let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
        let error_applied = applied(
            db,
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("", &["Missing"]),
            ),
            &[],
        );

        assert_eq!(
            is_unconditional_pattern_match(db, view, int_ty, long_ty),
            Some(true)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, int_ty, float_ty),
            Some(false)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, string, int_ty),
            Some(false)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, dog, animal),
            Some(true)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, animal, dog),
            Some(false)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, string_array, object),
            Some(true)
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, error_applied, animal),
            None
        );
        assert_eq!(
            is_unconditional_pattern_match(db, view, animal, error_applied),
            None
        );
    }
}
