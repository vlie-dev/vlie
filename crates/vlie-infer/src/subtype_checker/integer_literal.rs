// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's integer literal type among the other types: the integer types an
//! untyped constant can take, and the common supertype of two of them.

use vlie_def::ClassViewKey;
use vlie_salsa::Db;
use vlie_types::{IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use crate::kotlin_view::{builtin, primitive_of, unsigned_name, value_type};

/// The type of `constant` where its context asks for none: `Int` or `UInt`.
pub(crate) fn default_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    constant: IntegerConstant,
) -> Type<'db> {
    if constant.unsigned {
        builtin(db, view, "UInt")
    } else {
        value_type(db, view, PrimitiveType::Int)
    }
}

/// The size in bits of the integer type `ty`, the unsigned types' where
/// `unsigned` and the signed ones' otherwise. `None` for any other type.
fn integer_bits<'db>(db: &'db dyn Db, ty: Type<'db>, unsigned: bool) -> Option<u32> {
    if unsigned {
        return match unsigned_name(db, ty)? {
            "UByte" => Some(8),
            "UShort" => Some(16),
            "UInt" => Some(32),
            _ => Some(64),
        };
    }
    match primitive_of(db, ty)? {
        PrimitiveType::Byte => Some(8),
        PrimitiveType::Short => Some(16),
        PrimitiveType::Int => Some(32),
        PrimitiveType::Long => Some(64),
        _ => None,
    }
}

/// Whether `constant` can be the integer type of `bits` bits: each constant
/// can be one of 32 and of 64, one with a value a narrower one that holds
/// it, and the result of an operator, which has none, neither.
fn fits(constant: IntegerConstant, bits: u32) -> bool {
    if bits >= 32 {
        return true;
    }
    let (min, max) = if constant.unsigned {
        (0, (1_i64 << bits) - 1)
    } else {
        (-(1_i64 << (bits - 1)), (1_i64 << (bits - 1)) - 1)
    };
    constant.value.is_some_and(|v| (min..=max).contains(&v))
}

/// Whether `ty` is one of the unsigned integer types where `unsigned`, and
/// one of the signed ones otherwise.
pub(crate) fn is_integer_type<'db>(db: &'db dyn Db, ty: Type<'db>, unsigned: bool) -> bool {
    integer_bits(db, ty, unsigned).is_some()
}

/// Whether `ty` is an integer type of `constant`'s signedness that holds
/// `constant` (for example, `Long` holds `1`, while `Byte` rejects `300` and
/// signed `Long` rejects `1u`).
pub(crate) fn accepts_constant<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    constant: IntegerConstant,
) -> bool {
    integer_bits(db, ty, constant.unsigned).is_some_and(|bits| fits(constant, bits))
}

/// The constant standing for both of two untyped ones of one signedness: the
/// one fewer integer types hold, without a value when either has none.
/// `None` for a signed and an unsigned constant, which share no integer type.
pub(crate) fn common_constant(a: IntegerConstant, b: IntegerConstant) -> Option<IntegerConstant> {
    if a.unsigned != b.unsigned {
        return None;
    }
    let held = |c| [8, 16].into_iter().filter(|bits| fits(c, *bits)).count();
    Some(
        if a.value.is_none() || b.value.is_some() && held(a) <= held(b) {
            a
        } else {
            b
        },
    )
}

impl<'db> super::SubtypeChecker<'db> {
    /// Whether the untyped integer `constant` is a `sup`.
    pub(super) fn check_integer_literal_subtype(
        &mut self,
        constant: IntegerConstant,
        sup: Type<'db>,
    ) -> bool {
        if let TypeKind::IntegerLiteral(other) = sup.kind(self.db) {
            return constant.unsigned == other.unsigned;
        }
        let bare = sup.with_nullability_stripped(self.db);
        match integer_bits(self.db, bare, constant.unsigned) {
            Some(bits) => fits(constant, bits),
            None => {
                let default = default_type(self.db, self.view, constant);
                self.check_subtype(default, sup)
            }
        }
    }

    /// The common supertype of `a` and `b` when one is an untyped integer
    /// constant's type: another such type, the integer type the other names,
    /// or else what the constant's default type and the other share.
    pub(super) fn integer_literal_supertype(
        &mut self,
        a: Type<'db>,
        b: Type<'db>,
    ) -> Option<Type<'db>> {
        let (constant, other) = match (a.kind(self.db), b.kind(self.db)) {
            (TypeKind::IntegerLiteral(a), TypeKind::IntegerLiteral(b)) => {
                match common_constant(*a, *b) {
                    Some(common) => return Some(self.literal(common)),
                    None => (*a, default_type(self.db, self.view, *b)),
                }
            }
            (TypeKind::IntegerLiteral(constant), _) => (*constant, b),
            (_, TypeKind::IntegerLiteral(constant)) => (*constant, a),
            _ => return None,
        };
        if accepts_constant(self.db, other.with_nullability_stripped(self.db), constant) {
            return Some(other);
        }
        let default = default_type(self.db, self.view, constant);
        Some(self.compute_common_supertype(default, other))
    }

    /// The type of the untyped `constant`.
    fn literal(&self, constant: IntegerConstant) -> Type<'db> {
        Type::new(
            self.db,
            TypeKind::IntegerLiteral(constant),
            Nullability::NotNull,
        )
    }

    /// Joins the untyped integer constants among `operands`, whose lub is
    /// asked for: those of one signedness are one constant, which a type
    /// beside it that holds it absorbs, and its default type beside any
    /// other.
    pub(super) fn settle_integer_literals(&mut self, operands: &mut Vec<Type<'db>>) {
        let mut joined: [Option<IntegerConstant>; 2] = [None, None];
        operands.retain(|t| {
            let TypeKind::IntegerLiteral(constant) = t.kind(self.db) else {
                return true;
            };
            let slot = &mut joined[usize::from(constant.unsigned)];
            *slot = slot.map_or(Some(*constant), |other| common_constant(other, *constant));
            false
        });
        match joined {
            [Some(only), None] | [None, Some(only)] if operands.is_empty() => {
                operands.push(self.literal(only));
            }
            _ => {
                for constant in joined.into_iter().flatten() {
                    if !operands.iter().any(|t| {
                        accepts_constant(self.db, t.with_nullability_stripped(self.db), constant)
                    }) {
                        operands.push(default_type(self.db, self.view, constant));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;
    use crate::SubtypeChecker;

    fn constant<'db>(db: &'db dyn Db, value: Option<i64>) -> Type<'db> {
        constant_of(db, value, false)
    }

    fn constant_of<'db>(db: &'db dyn Db, value: Option<i64>, unsigned: bool) -> Type<'db> {
        let constant = IntegerConstant { value, unsigned };
        Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull)
    }

    /// A constant is each integer type that holds it, and an operator's
    /// result an `Int` or a `Long` alone.
    #[test]
    fn a_constant_is_each_integer_type_that_holds_it() {
        use PrimitiveType::{Byte, Char, Double, Int, Long, Short};
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        for (value, accepted) in [
            (Some(1), &[Byte, Short, Int, Long][..]),
            (Some(-129), &[Short, Int, Long]),
            (Some(40_000), &[Int, Long]),
            (None, &[Int, Long]),
        ] {
            for target in [Byte, Short, Int, Long, Char, Double] {
                let ty = value_type(db, ClassViewKey::POOL, target);
                assert_eq!(
                    checker.is_subtype(constant(db, value), ty),
                    accepted.contains(&target),
                    "{value:?} as {target:?}"
                );
            }
        }
    }

    /// An unsigned constant is each unsigned type that holds it and no signed
    /// one, and has no integer type in common with a signed constant.
    #[test]
    fn an_unsigned_constant_is_each_unsigned_type_that_holds_it() {
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        for (value, accepted) in [
            (Some(200), &["UByte", "UShort", "UInt", "ULong"][..]),
            (Some(300), &["UShort", "UInt", "ULong"]),
            (Some(70_000), &["UInt", "ULong"]),
            (None, &["UInt", "ULong"]),
        ] {
            for target in ["UByte", "UShort", "UInt", "ULong", "Int", "Long"] {
                assert_eq!(
                    checker.is_subtype(
                        constant_of(db, value, true),
                        builtin(db, ClassViewKey::POOL, target)
                    ),
                    accepted.contains(&target),
                    "{value:?} as {target}"
                );
            }
        }
        let (signed, unsigned) = (constant(db, Some(1)), constant_of(db, Some(1), true));
        assert!(!checker.is_subtype(signed, unsigned));
        assert!(!checker.is_subtype(unsigned, signed));
        let both = checker.jls_lub(&[signed, unsigned]);
        assert!(!matches!(both.kind(db), TypeKind::IntegerLiteral(_)));
    }

    /// Constants join to the one fewer types hold, and take the integer type
    /// beside them, in either order.
    #[test]
    fn a_constant_takes_the_integer_type_beside_it() {
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        let long = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
        let byte = value_type(db, ClassViewKey::POOL, PrimitiveType::Byte);
        let (one, wide) = (constant(db, Some(1)), constant(db, Some(300)));
        assert_eq!(checker.common_supertype(one, wide), wide);
        assert_eq!(checker.common_supertype(wide, one), wide);
        assert_eq!(checker.common_supertype(one, long), long);
        assert_eq!(checker.jls_lub(&[long, one]), long);
        assert_eq!(checker.jls_lub(&[one, byte]), byte);
        assert_eq!(checker.jls_lub(&[one, wide]), wide);
    }
}
