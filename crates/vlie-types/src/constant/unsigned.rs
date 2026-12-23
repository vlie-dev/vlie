// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{BinaryOperator, Constant, UnaryOperator};
use crate::PrimitiveType;

/// A Kotlin unsigned integer type from the standard library.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UnsignedType {
    Byte,
    Short,
    Int,
    Long,
}

impl UnsignedType {
    /// Recognize a simple name from the `kotlin` package.
    pub fn from_kotlin_name(name: &str) -> Option<Self> {
        Some(match name {
            "UByte" => Self::Byte,
            "UShort" => Self::Short,
            "UInt" => Self::Int,
            "ULong" => Self::Long,
            _ => return None,
        })
    }

    /// The number of bits in the unsigned type.
    pub fn bits(self) -> u32 {
        match self {
            Self::Byte => u8::BITS,
            Self::Short => u16::BITS,
            Self::Int => u32::BITS,
            Self::Long => u64::BITS,
        }
    }

    /// Keep the low bits of an integer conversion to this type.
    pub fn from_bits(self, value: u64) -> UnsignedConstant {
        match self {
            Self::Byte => UnsignedConstant::Byte(value as u8),
            Self::Short => UnsignedConstant::Short(value as u16),
            Self::Int => UnsignedConstant::Int(value as u32),
            Self::Long => UnsignedConstant::Long(value),
        }
    }

    /// Convert a Kotlin number to this unsigned type. Integer overloads
    /// keep the low bits and floating-point overloads saturate.
    pub fn convert(self, value: &Constant) -> Option<Constant> {
        let bits = match *value {
            Constant::Byte(v) => v as u64,
            Constant::Short(v) => v as u64,
            Constant::Int(v) => v as u64,
            Constant::Long(v) => v as u64,
            Constant::Unsigned(v) => v.magnitude(),
            Constant::Float(v) if self >= Self::Int => (v as u64).min(self.max_value()),
            Constant::Double(v) if self >= Self::Int => (v as u64).min(self.max_value()),
            _ => return None,
        };
        Some(Constant::Unsigned(self.from_bits(bits)))
    }

    /// The maximum unsigned value of this type.
    pub fn max_value(self) -> u64 {
        u64::MAX >> (u64::BITS - self.bits())
    }
}

/// A Kotlin unsigned integer constant, with its source width.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnsignedConstant {
    Byte(u8),
    Short(u16),
    Int(u32),
    Long(u64),
}

impl UnsignedConstant {
    /// The source type of this constant.
    pub fn ty(self) -> UnsignedType {
        match self {
            Self::Byte(_) => UnsignedType::Byte,
            Self::Short(_) => UnsignedType::Short,
            Self::Int(_) => UnsignedType::Int,
            Self::Long(_) => UnsignedType::Long,
        }
    }

    /// The zero-extended numeric value.
    pub fn magnitude(self) -> u64 {
        match self {
            Self::Byte(v) => u64::from(v),
            Self::Short(v) => u64::from(v),
            Self::Int(v) => u64::from(v),
            Self::Long(v) => v,
        }
    }

    /// The signed value of the underlying JVM field.
    pub fn jvm_value(self) -> Constant {
        match self {
            Self::Byte(v) => Constant::Byte(v as i8),
            Self::Short(v) => Constant::Short(v as i16),
            Self::Int(v) => Constant::Int(v as i32),
            Self::Long(v) => Constant::Long(v as i64),
        }
    }

    /// Kotlin's explicit conversions from unsigned to signed numbers.
    pub fn to_signed(self, target: PrimitiveType) -> Option<Constant> {
        let v = self.magnitude();
        match target {
            // The Kotlin standard library rounds ULong through Double first.
            PrimitiveType::Float => Some(Constant::Float(v as f64 as f32)),
            PrimitiveType::Double => Some(Constant::Double(v as f64)),
            PrimitiveType::Boolean | PrimitiveType::Char => None,
            _ => Constant::Long(v as i64).cast(target),
        }
    }

    /// The standard library's unsigned `inv()`.
    pub fn fold_unary(self, op: UnaryOperator) -> Option<Constant> {
        (op == UnaryOperator::BitNot)
            .then(|| Constant::Unsigned(self.ty().from_bits(!self.magnitude())))
    }

    /// Kotlin unsigned arithmetic, comparisons, and bitwise functions.
    pub fn fold_binary(self, op: BinaryOperator, right: &Constant) -> Option<Constant> {
        use BinaryOperator as B;
        let ty = self.ty();
        let a = self.magnitude();
        if matches!(op, B::Shl | B::Shr) {
            let Constant::Int(distance) = *right else {
                return None;
            };
            if ty < UnsignedType::Int {
                return None;
            }
            // UInt and ULong shift like their JVM storage types, with
            // zero-fill on a right shift.
            let shift = distance as u32 & (ty.bits() - 1);
            let result = if op == B::Shl { a << shift } else { a >> shift };
            return Some(Constant::Unsigned(ty.from_bits(result)));
        }
        let Constant::Unsigned(right) = *right else {
            return None;
        };
        let b = right.magnitude();
        // The small widths promote to UInt for arithmetic. Bitwise
        // functions take and return the receiver's exact source type.
        let promoted = ty.max(right.ty()).max(UnsignedType::Int);
        let (result_ty, value) = match op {
            B::Add => (promoted, a.wrapping_add(b)),
            B::Sub => (promoted, a.wrapping_sub(b)),
            B::Mul => (promoted, a.wrapping_mul(b)),
            B::Div => (promoted, a.checked_div(b)?),
            B::Rem => (promoted, a.checked_rem(b)?),
            B::BitAnd if ty == right.ty() => (ty, a & b),
            B::BitOr if ty == right.ty() => (ty, a | b),
            B::BitXor if ty == right.ty() => (ty, a ^ b),
            B::Lt => return Some(Constant::Boolean(a < b)),
            B::Gt => return Some(Constant::Boolean(a > b)),
            B::Le => return Some(Constant::Boolean(a <= b)),
            B::Ge => return Some(Constant::Boolean(a >= b)),
            B::Eq if ty == right.ty() => return Some(Constant::Boolean(a == b)),
            B::Ne if ty == right.ty() => return Some(Constant::Boolean(a != b)),
            _ => return None,
        };
        Some(Constant::Unsigned(result_ty.from_bits(value)))
    }
}
