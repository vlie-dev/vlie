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

mod unsigned;

pub use unsigned::{UnsignedConstant, UnsignedType};

/// The typed value of a Java or Kotlin constant expression.
///
/// Equality and hashing compare floating-point values by their bits, so a
/// value is equal to itself, `NaN` included, and `0.0` differs from `-0.0`;
/// Java's numeric `==` is [`fold_binary`]'s business, not this one's.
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
    String(JvmString),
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
            (C::Float(a), C::Float(b)) => a.to_bits() == b.to_bits(),
            (C::Double(a), C::Double(b)) => a.to_bits() == b.to_bits(),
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
            Constant::Float(v) => v.to_bits().hash(state),
            Constant::Double(v) => v.to_bits().hash(state),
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
    pub fn java_string(&self) -> JvmString {
        match self {
            Constant::Boolean(b) => if *b { "true" } else { "false" }.into(),
            Constant::Char(c) => JvmString::from_units(&[*c]),
            Constant::Float(f) => java_float_text(f64::from(*f), true).into(),
            Constant::Double(d) => java_float_text(*d, false).into(),
            Constant::String(s) => s.clone(),
            Constant::Unsigned(v) => v.jvm_value().java_string(),
            other => other.as_i64().unwrap_or(0).to_string().into(),
        }
    }
}

/// `Double.toString` or `Float.toString`: the shortest decimal that reads
/// back as the value, never fewer than two significant digits before
/// trailing zeros are dropped, written plainly for a magnitude from 10^-3
/// up to 10^7 and as `d.dddEn` otherwise.
fn java_float_text(value: f64, is_float: bool) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_string();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let magnitude = value.abs();
    let scientific = |two_digits: bool| match (is_float, two_digits) {
        (true, false) => format!("{:e}", magnitude as f32),
        (true, true) => format!("{:.1e}", magnitude as f32),
        (false, false) => format!("{magnitude:e}"),
        (false, true) => format!("{magnitude:.1e}"),
    };
    let split = |text: &str| {
        let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
        let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
        (digits, exponent.parse::<i32>().unwrap_or(0))
    };
    let (mut digits, mut exponent) = split(&scientific(false));
    if digits.len() == 1 {
        (digits, exponent) = split(&scientific(true));
    }
    let digits = {
        let trimmed = digits.trim_end_matches('0');
        if trimmed.is_empty() { "0" } else { trimmed }.to_string()
    };
    let body = if (-3..7).contains(&exponent) {
        if exponent >= 0 {
            let int_len = exponent as usize + 1;
            let (int_part, frac) = if digits.len() > int_len {
                (digits[..int_len].to_string(), digits[int_len..].to_string())
            } else {
                (format!("{digits:0<int_len$}"), "0".to_string())
            };
            format!("{int_part}.{frac}")
        } else {
            let zeros = "0".repeat((-exponent - 1) as usize);
            format!("0.{zeros}{digits}")
        }
    } else {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{}.{rest}E{exponent}", &digits[..1])
    };
    format!("{sign}{body}")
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
/// nothing (`ConstFold`), and `==` between strings compares references.
pub fn fold_binary(op: BinaryOperator, l: &Constant, r: &Constant) -> Option<Constant> {
    use BinaryOperator as B;
    if matches!(l, Constant::Unsigned(_)) || matches!(r, Constant::Unsigned(_)) {
        return None;
    }
    match binary_result(op, l.operand(), r.operand()) {
        OperatorResult::String => {
            return Some(Constant::String(l.java_string().concat(&r.java_string())));
        }
        OperatorResult::Primitive(_) => {}
        OperatorResult::ReferenceComparison
        | OperatorResult::Incomparable
        | OperatorResult::NotApplicable => return None,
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

#[cfg(test)]
mod tests {
    use super::*;

    use PrimitiveType as P;

    /// The texts are what `String.valueOf` printed on Java 25.0.5.
    #[test]
    fn string_conversion_writes_floating_values_as_java_does() {
        let d = |v: f64| {
            Constant::Double(v)
                .java_string()
                .to_string_lossy()
                .into_owned()
        };
        let f = |v: f32| {
            Constant::Float(v)
                .java_string()
                .to_string_lossy()
                .into_owned()
        };
        for (value, text) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (100.0, "100.0"),
            (1e7, "1.0E7"),
            (9_999_999.0, "9999999.0"),
            (1e-3, "0.001"),
            (1e-4, "1.0E-4"),
            (123_456.789, "123456.789"),
            (1e21, "1.0E21"),
            (2e23, "2.0E23"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (1.0 / 3.0, "0.3333333333333333"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::from_bits(1), "4.9E-324"),
            (12_345_678.9, "1.23456789E7"),
            (0.001_234, "0.001234"),
            (4.35, "4.35"),
            (1e100, "1.0E100"),
            (f64::INFINITY, "Infinity"),
            (f64::NAN, "NaN"),
        ] {
            assert_eq!(d(value), text, "{value:e}");
        }
        for (value, text) in [
            (1.0f32, "1.0"),
            (0.1, "0.1"),
            (1e7, "1.0E7"),
            (9_999_999.0, "9999999.0"),
            (1e-3, "0.001"),
            (f32::MAX, "3.4028235E38"),
            (f32::from_bits(1), "1.4E-45"),
            (1.0 / 3.0, "0.33333334"),
            (16_777_216.0, "1.6777216E7"),
            (0.3, "0.3"),
        ] {
            assert_eq!(f(value), text, "{value:e}");
        }
    }

    /// Integer arithmetic wraps, a shift masks its distance, and a cast keeps
    /// low bits or saturates, as Java 25.0.5 computed them.
    #[test]
    fn folding_follows_java_arithmetic() {
        let int = |v| Constant::Int(v);
        let fold = |op, l: Constant, r: Constant| fold_binary(op, &l, &r);
        use BinaryOperator as B;
        assert_eq!(fold(B::Div, int(i32::MIN), int(-1)), Some(int(i32::MIN)));
        assert_eq!(fold(B::Rem, int(i32::MIN), int(-1)), Some(int(0)));
        assert_eq!(fold(B::Shl, int(1), int(33)), Some(int(2)));
        assert_eq!(fold(B::UShr, int(-1), int(28)), Some(int(15)));
        assert_eq!(fold(B::Shr, int(-8), int(1)), Some(int(-4)));
        assert_eq!(
            fold(B::Shl, Constant::Long(1), int(65)),
            Some(Constant::Long(2))
        );
        assert_eq!(fold(B::Div, int(1), int(0)), None);
        assert_eq!(
            fold(B::Rem, Constant::Double(-5.5), int(2)),
            Some(Constant::Double(-1.5))
        );
        assert_eq!(
            fold(B::Add, Constant::String("a".into()), Constant::Double(1e7)),
            Some(Constant::String("a1.0E7".into()))
        );
        assert_eq!(
            fold(B::Add, Constant::Byte(1), Constant::Byte(2)),
            Some(int(3))
        );
        assert_eq!(Constant::Int(-1).cast(P::Char), Some(Constant::Char(65535)));
        assert_eq!(Constant::Int(200).cast(P::Byte), Some(Constant::Byte(-56)));
        assert_eq!(
            Constant::Int(70_000).cast(P::Short),
            Some(Constant::Short(4464))
        );
        assert_eq!(Constant::Double(3.9e10).cast(P::Int), Some(int(i32::MAX)));
        assert_eq!(Constant::Double(f64::NAN).cast(P::Int), Some(int(0)));
        assert_eq!(
            Constant::Double(-1e30).cast(P::Long),
            Some(Constant::Long(i64::MIN))
        );
        assert_eq!(
            Constant::Double(1e40).cast(P::Float),
            Some(Constant::Float(f32::INFINITY))
        );
    }

    /// The operator table promotes `byte`, `short` and `char` and rejects
    /// what javac reports as `operator.cant.be.applied`.
    #[test]
    fn operator_table_follows_jls_15() {
        use BinaryOperator as B;
        use Operand as O;
        use OperatorResult as R;
        let p = O::Primitive;
        assert_eq!(
            binary_result(B::Add, p(P::Byte), p(P::Byte)),
            R::Primitive(P::Int)
        );
        assert_eq!(
            binary_result(B::Shl, p(P::Byte), p(P::Long)),
            R::Primitive(P::Int)
        );
        assert_eq!(
            binary_result(B::Shl, p(P::Long), p(P::Int)),
            R::Primitive(P::Long)
        );
        assert_eq!(
            binary_result(B::Add, p(P::Int), p(P::Boolean)),
            R::NotApplicable
        );
        assert_eq!(binary_result(B::Add, p(P::Int), O::String), R::String);
        assert_eq!(
            binary_result(B::BitAnd, p(P::Boolean), p(P::Boolean)),
            R::Primitive(P::Boolean)
        );
        assert_eq!(
            binary_result(B::BitAnd, p(P::Boolean), p(P::Int)),
            R::NotApplicable
        );
        assert_eq!(
            binary_result(B::Shl, p(P::Float), p(P::Int)),
            R::NotApplicable
        );
        assert_eq!(
            binary_result(B::Lt, p(P::Char), p(P::Double)),
            R::Primitive(P::Boolean)
        );
        assert_eq!(
            unary_result(UnaryOperator::Neg, p(P::Short)),
            R::Primitive(P::Int)
        );
        assert_eq!(
            unary_result(UnaryOperator::BitNot, p(P::Char)),
            R::Primitive(P::Int)
        );
        assert_eq!(
            unary_result(UnaryOperator::Neg, p(P::Boolean)),
            R::NotApplicable
        );
        assert_eq!(
            unary_result(UnaryOperator::BitNot, p(P::Double)),
            R::NotApplicable
        );
        assert_eq!(
            unary_result(UnaryOperator::Not, p(P::Int)),
            R::NotApplicable
        );
        assert_eq!(
            binary_result(B::Add, O::Boxed(P::Int), p(P::Byte)),
            R::Primitive(P::Int)
        );
    }

    /// `==` and `!=` as javac 25 decides them (JLS 15.21): a boxed operand
    /// is a reference unless the other side is a primitive.
    #[test]
    fn equality_follows_jls_15_21() {
        use BinaryOperator as B;
        use Operand as O;
        use OperatorResult as R;
        let eq = |l, r| binary_result(B::Eq, l, r);
        let (int, boolean) = (O::Primitive(P::Int), O::Primitive(P::Boolean));
        let (boxed_int, boxed_boolean) = (O::Boxed(P::Int), O::Boxed(P::Boolean));
        assert_eq!(eq(boxed_int, int), R::Primitive(P::Boolean));
        assert_eq!(eq(boxed_boolean, boolean), R::Primitive(P::Boolean));
        assert_eq!(eq(boxed_int, boxed_int), R::ReferenceComparison);
        assert_eq!(eq(O::String, boxed_int), R::ReferenceComparison);
        assert_eq!(eq(boxed_int, boxed_boolean), R::ReferenceComparison);
        assert_eq!(eq(int, O::String), R::NotApplicable);
        assert_eq!(eq(O::Reference, int), R::NotApplicable);
        assert_eq!(eq(int, boxed_boolean), R::Incomparable);
        assert_eq!(eq(boolean, boxed_int), R::Incomparable);
        assert_eq!(eq(boolean, int), R::Incomparable);
    }
}
