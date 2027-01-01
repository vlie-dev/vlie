// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's operator typing and constant folding as pure functions over
//! primitive types and constant values: the numeric promotions of JLS 5.6,
//! the operand rules of JLS 15.15 to 15.24, and the constant expressions of
//! JLS 15.29, with Java's string conversion (JLS 5.1.11) for `+`.
//!
//! The functions read no database, so typing and the constant evaluator
//! agree on every operator because they read the same table.

use vlie_salsa::JvmString;

use crate::PrimitiveType;

/// A binary operator of the Java expression language.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOperator {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    UShr,
    BitAnd,
    BitOr,
    BitXor,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    CondAnd,
    CondOr,
}

/// A unary operator of the Java expression language.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOperator {
    Plus,
    Neg,
    BitNot,
    Not,
}

/// An operand as the operator table sees it, after unboxing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    Primitive(PrimitiveType),
    /// A wrapper class such as `Integer`: a reference type that unboxes to
    /// the primitive (JLS 5.1.8). Every operator but `==` and `!=` reads it
    /// as that primitive.
    Boxed(PrimitiveType),
    String,
    /// A reference type other than `String` or a wrapper, which only `==`,
    /// `!=` and string concatenation accept.
    Reference,
}

impl Operand {
    /// The operand after unboxing, as every operator but `==` reads it.
    fn unboxed(self) -> Operand {
        match self {
            Operand::Boxed(p) => Operand::Primitive(p),
            other => other,
        }
    }
}

/// What an operator gives its operands.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OperatorResult {
    Primitive(PrimitiveType),
    String,
    /// `==` or `!=` between references, whose operands the caller checks.
    ReferenceComparison,
    /// `==` or `!=` between a primitive and a value of the other kind,
    /// numeric against boolean: javac's `incomparable.types`.
    Incomparable,
    /// No rule of JLS 15 applies, javac's `operator.cant.be.applied`.
    NotApplicable,
}

/// The type `==` and `!=` give two operands (JLS 15.21): a numeric or a
/// boolean comparison when one operand has a primitive type and the other
/// converts to the same kind, a reference comparison when both are
/// references, wrappers included, and none when a primitive meets a
/// reference that doesn't unbox.
fn equality_result(l: Operand, r: Operand) -> OperatorResult {
    use Operand as O;
    use OperatorResult as R;
    let kind = |o: Operand| match o {
        O::Primitive(p) | O::Boxed(p) => Some(is_numeric(p)),
        _ => None,
    };
    let raw = |o: Operand| matches!(o, O::Primitive(_));
    if !raw(l) && !raw(r) {
        return R::ReferenceComparison;
    }
    match (kind(l), kind(r)) {
        (Some(a), Some(b)) if a == b => R::Primitive(PrimitiveType::Boolean),
        (Some(_), Some(_)) => R::Incomparable,
        _ => R::NotApplicable,
    }
}

fn is_numeric(p: PrimitiveType) -> bool {
    !matches!(p, PrimitiveType::Boolean)
}

fn is_integral(p: PrimitiveType) -> bool {
    matches!(
        p,
        PrimitiveType::Byte
            | PrimitiveType::Short
            | PrimitiveType::Char
            | PrimitiveType::Int
            | PrimitiveType::Long
    )
}

/// Unary numeric promotion (JLS 5.6): `byte`, `short` and `char` become
/// `int`; `None` for `boolean`.
pub fn unary_promotion(p: PrimitiveType) -> Option<PrimitiveType> {
    match p {
        PrimitiveType::Boolean => None,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char | PrimitiveType::Int => {
            Some(PrimitiveType::Int)
        }
        other => Some(other),
    }
}

/// Binary numeric promotion (JLS 5.6): `double` if either operand is,
/// else `float`, else `long`, else `int`; `None` unless both are numeric.
pub fn binary_promotion(a: PrimitiveType, b: PrimitiveType) -> Option<PrimitiveType> {
    if !is_numeric(a) || !is_numeric(b) {
        return None;
    }
    let either = |p| a == p || b == p;
    Some(if either(PrimitiveType::Double) {
        PrimitiveType::Double
    } else if either(PrimitiveType::Float) {
        PrimitiveType::Float
    } else if either(PrimitiveType::Long) {
        PrimitiveType::Long
    } else {
        PrimitiveType::Int
    })
}

/// The type a binary operator gives two operands (JLS 15.17 to 15.24).
pub fn binary_result(op: BinaryOperator, l: Operand, r: Operand) -> OperatorResult {
    use BinaryOperator as B;
    use Operand as O;
    use OperatorResult as R;
    let prim = |p: Option<PrimitiveType>| p.map_or(R::NotApplicable, R::Primitive);
    if matches!(op, B::Eq | B::Ne) {
        return equality_result(l, r);
    }
    let (l, r) = (l.unboxed(), r.unboxed());
    match (op, l, r) {
        (B::Add, O::String, _) | (B::Add, _, O::String) => R::String,
        (B::Add | B::Sub | B::Mul | B::Div | B::Rem, O::Primitive(a), O::Primitive(b)) => {
            prim(binary_promotion(a, b))
        }
        (B::Shl | B::Shr | B::UShr, O::Primitive(a), O::Primitive(b))
            if is_integral(a) && is_integral(b) =>
        {
            prim(unary_promotion(a))
        }
        (B::BitAnd | B::BitOr | B::BitXor, O::Primitive(a), O::Primitive(b)) => {
            if a == PrimitiveType::Boolean && b == PrimitiveType::Boolean {
                R::Primitive(PrimitiveType::Boolean)
            } else if is_integral(a) && is_integral(b) {
                prim(binary_promotion(a, b))
            } else {
                R::NotApplicable
            }
        }
        (B::Lt | B::Gt | B::Le | B::Ge, O::Primitive(a), O::Primitive(b))
            if is_numeric(a) && is_numeric(b) =>
        {
            R::Primitive(PrimitiveType::Boolean)
        }
        (
            B::CondAnd | B::CondOr,
            O::Primitive(PrimitiveType::Boolean),
            O::Primitive(PrimitiveType::Boolean),
        ) => R::Primitive(PrimitiveType::Boolean),
        _ => R::NotApplicable,
    }
}

/// The type a unary operator gives its operand (JLS 15.15).
pub fn unary_result(op: UnaryOperator, operand: Operand) -> OperatorResult {
    let Operand::Primitive(p) = operand.unboxed() else {
        return OperatorResult::NotApplicable;
    };
    let result = match op {
        UnaryOperator::Plus | UnaryOperator::Neg => unary_promotion(p),
        UnaryOperator::BitNot => is_integral(p).then(|| unary_promotion(p)).flatten(),
        UnaryOperator::Not => (p == PrimitiveType::Boolean).then_some(PrimitiveType::Boolean),
    };
    result.map_or(OperatorResult::NotApplicable, OperatorResult::Primitive)
}

mod float_text;
mod text;
mod unsigned;

use float_text::java_float_text;
pub use text::{ConstantString, MAX_KEPT_UNITS};
pub use unsigned::{UnsignedConstant, UnsignedType};

/// The typed value of a Java or Kotlin constant expression.
///
/// Equality and hashing compare floating-point values as `Double.equals`
/// does, which is how kotlinc folds `==` too: every `NaN` is one value,
/// whatever bits the processor that computed it gave it, and `0.0` differs
/// from `-0.0`. Java's numeric `==` is [`fold_binary`]'s.
#[derive(Clone, Debug)]
pub enum Constant {
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Unsigned(UnsignedConstant),
    Float(f32),
    Double(f64),
    String(ConstantString),
}

/// The bits of `value` as `Float.floatToIntBits` gives them: one `NaN`.
fn float_bits(value: f32) -> u32 {
    if value.is_nan() { f32::NAN } else { value }.to_bits()
}

/// The bits of `value` as `Double.doubleToLongBits` gives them: one `NaN`.
fn double_bits(value: f64) -> u64 {
    if value.is_nan() { f64::NAN } else { value }.to_bits()
}

impl PartialEq for Constant {
    fn eq(&self, other: &Self) -> bool {
        use Constant as C;
        match (self, other) {
            (C::Boolean(a), C::Boolean(b)) => a == b,
            (C::Byte(a), C::Byte(b)) => a == b,
            (C::Short(a), C::Short(b)) => a == b,
            (C::Char(a), C::Char(b)) => a == b,
            (C::Int(a), C::Int(b)) => a == b,
            (C::Long(a), C::Long(b)) => a == b,
            (C::Unsigned(a), C::Unsigned(b)) => a == b,
            (C::Float(a), C::Float(b)) => float_bits(*a) == float_bits(*b),
            (C::Double(a), C::Double(b)) => double_bits(*a) == double_bits(*b),
            (C::String(a), C::String(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Constant {}

impl std::hash::Hash for Constant {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Constant::Boolean(v) => v.hash(state),
            Constant::Byte(v) => v.hash(state),
            Constant::Short(v) => v.hash(state),
            Constant::Char(v) => v.hash(state),
            Constant::Int(v) => v.hash(state),
            Constant::Long(v) => v.hash(state),
            Constant::Unsigned(v) => v.hash(state),
            Constant::Float(v) => float_bits(*v).hash(state),
            Constant::Double(v) => double_bits(*v).hash(state),
            Constant::String(v) => v.hash(state),
        }
    }
}

impl Constant {
    /// The constant's type as the operator table reads it.
    pub fn operand(&self) -> Operand {
        match self {
            Constant::String(_) => Operand::String,
            other => other
                .primitive()
                .map_or(Operand::Reference, Operand::Primitive),
        }
    }

    /// The constant's Java primitive type, if it has one.
    pub fn primitive(&self) -> Option<PrimitiveType> {
        Some(match self {
            Constant::Boolean(_) => PrimitiveType::Boolean,
            Constant::Byte(_) => PrimitiveType::Byte,
            Constant::Short(_) => PrimitiveType::Short,
            Constant::Char(_) => PrimitiveType::Char,
            Constant::Int(_) => PrimitiveType::Int,
            Constant::Long(_) => PrimitiveType::Long,
            Constant::Float(_) => PrimitiveType::Float,
            Constant::Double(_) => PrimitiveType::Double,
            Constant::String(_) | Constant::Unsigned(_) => return None,
        })
    }

    fn as_i64(&self) -> Option<i64> {
        Some(match self {
            Constant::Byte(v) => i64::from(*v),
            Constant::Short(v) => i64::from(*v),
            Constant::Char(v) => i64::from(*v),
            Constant::Int(v) => i64::from(*v),
            Constant::Long(v) => *v,
            _ => return None,
        })
    }

    fn as_f64(&self) -> Option<f64> {
        Some(match self {
            Constant::Float(v) => f64::from(*v),
            Constant::Double(v) => *v,
            other => other.as_i64()? as f64,
        })
    }

    fn as_f32(&self) -> Option<f32> {
        Some(match self {
            Constant::Float(v) => *v,
            Constant::Double(v) => *v as f32,
            other => other.as_i64()? as f32,
        })
    }

    /// The value converted to `target` as a cast does (JLS 5.1.2, 5.1.3,
    /// 5.5), or `None` where no cast between the two exists. A cast to
    /// `String` keeps a string; a cast to `boolean` keeps a boolean.
    pub fn cast(&self, target: PrimitiveType) -> Option<Constant> {
        if let Constant::Boolean(b) = self {
            return (target == PrimitiveType::Boolean).then_some(Constant::Boolean(*b));
        }
        if matches!(self, Constant::String(_)) || target == PrimitiveType::Boolean {
            return None;
        }
        // An integral value narrows by keeping its low bits; a floating
        // value converts to `long` or `int` saturating, `NaN` to zero, which
        // is what Rust's `as` does (JLS 5.1.3).
        let integral = |v: i64| match target {
            PrimitiveType::Byte => Constant::Byte(v as i8),
            PrimitiveType::Short => Constant::Short(v as i16),
            PrimitiveType::Char => Constant::Char(v as u16),
            PrimitiveType::Int => Constant::Int(v as i32),
            PrimitiveType::Long => Constant::Long(v),
            PrimitiveType::Float => Constant::Float(v as f32),
            PrimitiveType::Double => Constant::Double(v as f64),
            PrimitiveType::Boolean => unreachable!("handled above"),
        };
        Some(match self {
            Constant::Float(_) | Constant::Double(_) => {
                let d = self.as_f64()?;
                match target {
                    PrimitiveType::Float => Constant::Float(self.as_f32()?),
                    PrimitiveType::Double => Constant::Double(d),
                    PrimitiveType::Long => Constant::Long(d as i64),
                    // A floating value narrows to `int` first, then to the
                    // smaller type by its low bits (JLS 5.1.3).
                    _ => integral(i64::from(d as i32)),
                }
            }
            other => integral(other.as_i64()?),
        })
    }

    /// Whether the constant, of type `byte`, `short`, `char` or `int`, can be
    /// assigned to the narrower `target` (JLS 5.2): its value fits.
    pub fn fits(&self, target: PrimitiveType) -> bool {
        let Some(v) = (match self {
            Constant::Byte(_) | Constant::Short(_) | Constant::Char(_) | Constant::Int(_) => {
                self.as_i64()
            }
            _ => None,
        }) else {
            return false;
        };
        match target {
            PrimitiveType::Byte => i8::try_from(v).is_ok(),
            PrimitiveType::Short => i16::try_from(v).is_ok(),
            PrimitiveType::Char => u16::try_from(v).is_ok(),
            PrimitiveType::Int => i32::try_from(v).is_ok(),
            _ => false,
        }
    }

    /// The string that string conversion gives the value (JLS 5.1.11), as
    /// `String.valueOf` writes it.
    pub fn java_string(&self) -> ConstantString {
        match self {
            Constant::Boolean(b) => if *b { "true" } else { "false" }.into(),
            Constant::Char(c) => JvmString::from_units(&[*c]).into(),
            Constant::Float(f) => java_float_text(f64::from(*f), true).into(),
            Constant::Double(d) => java_float_text(*d, false).into(),
            Constant::String(s) => s.clone(),
            Constant::Unsigned(v) => v.jvm_value().java_string(),
            other => other.as_i64().unwrap_or(0).to_string().into(),
        }
    }
}

/// The constant a unary operator gives a constant operand, or `None` where
/// the operator doesn't apply.
pub fn fold_unary(op: UnaryOperator, c: &Constant) -> Option<Constant> {
    let OperatorResult::Primitive(ty) = unary_result(op, c.operand()) else {
        return None;
    };
    let promoted = c.cast(ty)?;
    Some(match (op, promoted) {
        (UnaryOperator::Plus, v) => v,
        (UnaryOperator::Neg, Constant::Int(v)) => Constant::Int(v.wrapping_neg()),
        (UnaryOperator::Neg, Constant::Long(v)) => Constant::Long(v.wrapping_neg()),
        (UnaryOperator::Neg, Constant::Float(v)) => Constant::Float(-v),
        (UnaryOperator::Neg, Constant::Double(v)) => Constant::Double(-v),
        (UnaryOperator::BitNot, Constant::Int(v)) => Constant::Int(!v),
        (UnaryOperator::BitNot, Constant::Long(v)) => Constant::Long(!v),
        (UnaryOperator::Not, Constant::Boolean(v)) => Constant::Boolean(!v),
        _ => return None,
    })
}

/// The constant a binary operator gives two constant operands, or `None`
/// where the operator doesn't apply or the result isn't a constant: an
/// integer division or remainder by zero throws, so javac folds it to
/// nothing (`ConstFold`).
/// `==` between two strings compares their contents, because equal constant
/// strings are one object (JLS 3.10.5, 15.29).
pub fn fold_binary(op: BinaryOperator, l: &Constant, r: &Constant) -> Option<Constant> {
    use BinaryOperator as B;
    if matches!(l, Constant::Unsigned(_)) || matches!(r, Constant::Unsigned(_)) {
        return None;
    }
    match binary_result(op, l.operand(), r.operand()) {
        OperatorResult::String => {
            return Some(Constant::String(l.java_string().concat(&r.java_string())));
        }
        // The two strings are the only constants of a reference type.
        OperatorResult::ReferenceComparison => {
            return Some(Constant::Boolean((l == r) == (op == B::Eq)));
        }
        OperatorResult::Primitive(_) => {}
        OperatorResult::Incomparable | OperatorResult::NotApplicable => return None,
    }
    if let (Constant::Boolean(a), Constant::Boolean(b)) = (l, r) {
        let (a, b) = (*a, *b);
        return Some(Constant::Boolean(match op {
            B::BitAnd | B::CondAnd => a & b,
            B::BitOr | B::CondOr => a | b,
            B::BitXor | B::Ne => a ^ b,
            B::Eq => a == b,
            _ => return None,
        }));
    }
    // Comparisons and shifts promote their operands as arithmetic does: a
    // comparison by binary promotion, a shift's left operand alone.
    let (lp, rp) = (l.primitive()?, r.primitive()?);
    if matches!(op, B::Shl | B::Shr | B::UShr) {
        let distance = r.as_i64()?;
        return Some(match l.cast(unary_promotion(lp)?)? {
            Constant::Int(v) => {
                let s = (distance & 0x1f) as u32;
                Constant::Int(match op {
                    B::Shl => v.wrapping_shl(s),
                    B::Shr => v >> s,
                    _ => ((v as u32) >> s) as i32,
                })
            }
            Constant::Long(v) => {
                let s = (distance & 0x3f) as u32;
                Constant::Long(match op {
                    B::Shl => v.wrapping_shl(s),
                    B::Shr => v >> s,
                    _ => ((v as u64) >> s) as i64,
                })
            }
            _ => return None,
        });
    }
    let ty = binary_promotion(lp, rp)?;
    let compare = |ord: Option<std::cmp::Ordering>| -> Option<Constant> {
        use std::cmp::Ordering as O;
        Some(Constant::Boolean(match op {
            B::Lt => ord == Some(O::Less),
            B::Gt => ord == Some(O::Greater),
            B::Le => matches!(ord, Some(O::Less | O::Equal)),
            B::Ge => matches!(ord, Some(O::Greater | O::Equal)),
            B::Eq => ord == Some(O::Equal),
            B::Ne => ord != Some(O::Equal),
            _ => return None,
        }))
    };
    match (l.cast(ty)?, r.cast(ty)?) {
        (Constant::Int(a), Constant::Int(b)) => match op {
            B::Add => Some(Constant::Int(a.wrapping_add(b))),
            B::Sub => Some(Constant::Int(a.wrapping_sub(b))),
            B::Mul => Some(Constant::Int(a.wrapping_mul(b))),
            B::Div => (b != 0).then(|| Constant::Int(a.wrapping_div(b))),
            B::Rem => (b != 0).then(|| Constant::Int(a.wrapping_rem(b))),
            B::BitAnd => Some(Constant::Int(a & b)),
            B::BitOr => Some(Constant::Int(a | b)),
            B::BitXor => Some(Constant::Int(a ^ b)),
            _ => compare(a.partial_cmp(&b)),
        },
        (Constant::Long(a), Constant::Long(b)) => match op {
            B::Add => Some(Constant::Long(a.wrapping_add(b))),
            B::Sub => Some(Constant::Long(a.wrapping_sub(b))),
            B::Mul => Some(Constant::Long(a.wrapping_mul(b))),
            B::Div => (b != 0).then(|| Constant::Long(a.wrapping_div(b))),
            B::Rem => (b != 0).then(|| Constant::Long(a.wrapping_rem(b))),
            B::BitAnd => Some(Constant::Long(a & b)),
            B::BitOr => Some(Constant::Long(a | b)),
            B::BitXor => Some(Constant::Long(a ^ b)),
            _ => compare(a.partial_cmp(&b)),
        },
        (Constant::Float(a), Constant::Float(b)) => match op {
            B::Add => Some(Constant::Float(a + b)),
            B::Sub => Some(Constant::Float(a - b)),
            B::Mul => Some(Constant::Float(a * b)),
            B::Div => Some(Constant::Float(a / b)),
            B::Rem => Some(Constant::Float(a % b)),
            _ => compare(a.partial_cmp(&b)),
        },
        (Constant::Double(a), Constant::Double(b)) => match op {
            B::Add => Some(Constant::Double(a + b)),
            B::Sub => Some(Constant::Double(a - b)),
            B::Mul => Some(Constant::Double(a * b)),
            B::Div => Some(Constant::Double(a / b)),
            B::Rem => Some(Constant::Double(a % b)),
            _ => compare(a.partial_cmp(&b)),
        },
        _ => None,
    }
}
